package server

// Bookings of made-up agencies that are paid by card, from the quote to the refund. The card provider is the fake of
// the Go service, with a list of what it was asked. What the browser, the bank and the provider do in between is
// recorded as events, so that the reader's fake lives through the same.

import (
	"compress/gzip"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"math"
	"math/rand"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"sort"
	"strconv"
	"strings"
	"testing"
	"time"

	"abeds/internal/content"
	"abeds/internal/payments"
	"abeds/internal/retail"
	"abeds/internal/search"
)

// parityCards is the fake provider whose cards the browser confirms by itself.
type parityCards struct {
	*payments.Fake
	asked *[]string
	// made is the number of the last card.
	made *int
	// fails has what becomes of the next calls of a kind: "" for a good one, or the name of a failure.
	fails map[string][]string
}

func (p parityCards) ask(format string, args ...any) {
	*p.asked = append(*p.asked, fmt.Sprintf(format, args...))
}

func (p parityCards) failure(call string) (payments.Authorisation, error) {
	next := p.fails[call]
	if len(next) == 0 {
		return payments.Authorisation{}, nil
	}
	p.fails[call] = next[1:]
	switch next[0] {
	case "":
		return payments.Authorisation{}, nil
	case "declined":
		return payments.Authorisation{Status: payments.StatusAuthorised}, &payments.ErrDeclined{Message: "Do not <honour>", Code: "20005"}
	case "ended":
		return payments.Authorisation{Status: payments.StatusCanceled}, &payments.ErrDeclined{Message: "The hold has ended", Code: "expired"}
	}
	return payments.Authorisation{}, errors.New("the provider does not answer")
}

func about(metadata map[string]string) string {
	texts := []string{}
	for name, value := range metadata {
		texts = append(texts, name+"="+value)
	}
	sort.Strings(texts)
	return strings.Join(texts, " ")
}

func (p parityCards) Authorise(ctx context.Context, q payments.AuthRequest) (payments.Authorisation, error) {
	p.ask("open %d %s %q %s %s", q.Amount, q.Currency, q.Description, about(q.Metadata), q.IdempotencyKey)
	if a, err := p.failure("open"); err != nil {
		return a, err
	}
	*p.made++
	return p.Fake.Authorise(ctx, q)
}

func (p parityCards) Get(ctx context.Context, id string) (payments.Authorisation, error) {
	if a, err := p.failure("find"); err != nil {
		return a, err
	}
	return p.Fake.Get(ctx, id)
}

func (p parityCards) Capture(ctx context.Context, id string, amount int64, key string) (payments.Authorisation, error) {
	p.ask("capture %s %d %s", id, amount, key)
	if a, err := p.failure("capture"); err != nil {
		return a, err
	}
	return p.Fake.Capture(ctx, id, amount, key)
}

func (p parityCards) Release(ctx context.Context, id, key string) error {
	p.ask("release %s %s", id, key)
	if _, err := p.failure("release"); err != nil {
		return err
	}
	return p.Fake.Release(ctx, id, key)
}

func (p parityCards) Refund(ctx context.Context, id string, amount int64, key string) (payments.Refund, error) {
	p.ask("refund %s %d %s", id, amount, key)
	if _, err := p.failure("refund"); err != nil {
		return payments.Refund{}, err
	}
	return p.Fake.Refund(ctx, id, amount, key)
}

// parityNotice is what the provider sends by itself.
type parityNotice struct {
	Card            string `json:"card"`
	Kind            string `json:"kind"`
	Status          string `json:"status"`
	Amount          int64  `json:"amount"`
	CaptureDeclined bool   `json:"capture_declined"`
	Reason          string `json:"reason"`
	Code            string `json:"code"`
	Flagged         bool   `json:"flagged"`
}

func (p parityCards) VerifyWebhook(body []byte, signature string) (payments.Event, error) {
	var n parityNotice
	if signature != "signed" || json.Unmarshal(body, &n) != nil {
		return payments.Event{}, payments.ErrBadSignature
	}
	return payments.Event{ID: "evt", Type: n.Kind, AuthorisationID: n.Card, Status: payments.Status(n.Status), Amount: n.Amount,
		CaptureDeclined: n.CaptureDeclined, Reason: n.Reason, Code: n.Code, Flagged: n.Flagged}, nil
}

// parityTokenCards is the fake provider that holds a card by the token of the browser.
type parityTokenCards struct {
	parityCards
	tokens *payments.FakeToken
}

func (p parityTokenCards) Name() string { return p.tokens.Name() }

func (p parityTokenCards) Authorise(ctx context.Context, q payments.AuthRequest) (payments.Authorisation, error) {
	a, err := p.parityCards.Authorise(ctx, q)
	a.ClientSecret = ""
	return a, err
}

func (p parityTokenCards) AuthoriseToken(ctx context.Context, q payments.TokenAuthRequest) (payments.Authorisation, error) {
	p.ask("hold %s %s %d %s %q %q %s %s %s %s", q.Reference, q.Token, q.Amount, q.Currency, q.Description, q.PayerName, about(q.Metadata), q.SuccessURL, q.FailureURL, q.IdempotencyKey)
	a, err := p.tokens.AuthoriseToken(ctx, q)
	if err == nil {
		*p.made++
	}
	return a, err
}

// retailCardsCase is a search and what became of the quotes of what it found.
type retailCardsCase struct {
	User  int64 `json:"user"`
	Token bool  `json:"token,omitempty"`
	// Made is how many cards the provider had before.
	Made  int                `json:"made"`
	Steps []*retailCardsStep `json:"steps,omitempty"`
}

// retailCardsStep is a request, or the pass of the server over what is open when there is none. A request without a user
// is the provider's, and one to /api is an operator's. What the service gives a name is written as <quote>, <payment> and
// <itinerary>.
type retailCardsStep struct {
	Before []string `json:"before,omitempty"`
	// Events are what the world outside does before the request.
	Events  [][]string `json:"events,omitempty"`
	User    int64      `json:"user,omitempty"`
	Request string     `json:"request,omitempty"`
	Body    string     `json:"body,omitempty"`

	Status int              `json:"status,omitempty"`
	Answer string           `json:"answer,omitempty"`
	Asked  []map[string]any `json:"asked,omitempty"`
	// Cards is what the provider was asked to do.
	Cards []string `json:"cards,omitempty"`
	// Session tells whether the request belongs to the session of the search.
	Session bool            `json:"session,omitempty"`
	Booking int64           `json:"booking,omitempty"`
	Rows    json.RawMessage `json:"rows,omitempty"`
}

type retailCardsBooked struct {
	Status     string  `json:"status"`
	Confirming bool    `json:"confirming"`
	Total      float64 `json:"supplier_total"`
	Rooms      []any   `json:"rooms"`
}

// OnRequest says that the hotel has not confirmed yet. Such a booking can only be cancelled as a whole.
func (b retailCardsBooked) OnRequest() bool { return b.Status == "on_request" }

func TestParityRetailCards(t *testing.T) {
	dir, dsn := os.Getenv("RETAIL_CARDS_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("RETAIL_CARDS_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	ctx, r := context.Background(), rand.New(rand.NewSource(101))
	// Which suppliers an agency has is read at the start, so the agencies come first.
	early := newParityServer(t, dsn)
	must, pool := early.must, early.pool
	exec := func(sql string) {
		t.Helper()
		if _, err := pool.Exec(ctx, sql); err != nil {
			t.Fatalf("%v: %s", err, sql)
		}
	}
	script := func(name string) string {
		raw, err := os.ReadFile(filepath.Join(dir, name))
		must(err)
		return string(raw)
	}
	clean, rowsSQL := script("../retail_bookings/clean.sql"), script("rows.sql")
	exec(clean)
	defer exec(clean)
	for _, key := range []string{"default_markup_percent", "cancel_buffer_hours", "search_stage_timeouts_ms"} {
		var value string
		must(pool.QueryRow(ctx, `SELECT value FROM own_portal.retail_settings WHERE key = $1`, key).Scan(&value))
		defer exec(`UPDATE own_portal.retail_settings SET value = '` + value + `' WHERE key = '` + key + `'`)
	}
	exec(script("agencies.sql"))

	server := newParityServer(t, dsn)
	log := slog.New(slog.DiscardHandler)
	sessions := retail.NewSessions([]byte("synthetic-session-secret"), false)
	searcher := retail.NewSearcher(completeSearch{server.bookings}, content.New(server.shop.Repo), server.shop.Repo, log)
	booker := retail.NewBooker(searcher, server.bookings, server.shop.Repo, log)
	handler := retail.NewHandler(retail.NewService(server.shop.Repo, log), searcher, booker, sessions, log)
	handler.SetSessionLogger(server.server.retailSessionLogger)
	server.server.retailCancel = retail.NewPlatformCancel(booker)
	server.server.retailActions = server.shop.Repo

	var asked []string
	made := 0
	browser := parityCards{payments.NewFake(), &asked, &made, map[string][]string{}}
	tokens := &payments.FakeToken{Fake: browser.Fake, Pending: map[string]string{}}
	booker.SetReturnBaseURL("https://agents.example.com/")

	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	marshal := func(value any) string {
		raw, err := json.Marshal(value)
		must(err)
		return string(raw)
	}
	var cases []*retailCardsCase
	var c *retailCardsCase
	// said is the last answer as it was.
	var quote, payment, sid, said string
	var booking int64
	var before []string
	var events [][]string

	// event is something that happens outside. It is done here and told to the reader.
	event := func(words ...string) {
		events = append(events, words)
		card := browser.Auths[words[1]]
		switch words[0] {
		case "confirm":
			browser.Confirm(words[1])
		case "decline":
			card.Status, card.DeclineReason, card.DeclineCode = payments.StatusRequiresPaymentMethod, "Insufficient funds", "20051"
		case "flag":
			card.Flagged, card.DeclineCode = true, "10000"
		case "amount":
			card.Amount += 100
		case "expire":
			card.Status = payments.StatusCanceled
		case "bank":
			tokens.FinishChallenge(words[1], words[2] == "yes")
		case "pending":
			browser.CapturePending = words[1] == "yes"
		case "finish":
			browser.FinishCapture(words[1], words[2] == "yes")
		case "fail":
			browser.fails[words[1]] = words[2:]
		default:
			t.Fatalf("no such event: %v", words)
		}
	}
	// written is a text without the ids that are new each time.
	written := func(v string) string {
		v = retailRunID.ReplaceAllString(named(v), `"<search>"`)
		for name, id := range map[string]string{"<quote>": quote, "<payment>": payment} {
			if id != "" {
				v = strings.ReplaceAll(v, id, name)
			}
		}
		return v
	}
	run := func(step *retailCardsStep, do func()) *retailCardsStep {
		step.Before, step.Events, before, events = before, events, nil, nil
		c.Steps = append(c.Steps, step)
		for _, sql := range step.Before {
			exec(sql)
		}
		search.ParityAsked.List, asked = nil, nil
		do()
		step.Cards = slices.Clone(asked)
		// What is left of a failure must not reach the next step.
		clear(browser.fails)
		if booking != 0 {
			var raw string
			must(pool.QueryRow(ctx, rowsSQL, booking).Scan(&raw))
			step.Booking, step.Rows = booking, json.RawMessage(named(raw))
		}
		return step
	}
	// settled waits until a request is written to its session. The next one looks for it there.
	reached := map[string]int{}
	settled := func(id string) {
		if id == "" {
			return
		}
		reached[id]++
		for tries := 0; tries < 2000; tries++ {
			must(server.store.Sync(ctx))
			session, entries, err := server.store.GetSession(ctx, id)
			if err == nil && session.Steps == reached[id] && len(entries) > 0 {
				if last := entries[len(entries)-1]; last.Kind == "client_response" && last.Step == reached[id] {
					return
				}
			}
			time.Sleep(time.Millisecond)
		}
		t.Fatalf("step %d of session %s does not end", reached[id], id)
	}
	send := func(user int64, request, body string) *retailCardsStep {
		step := &retailCardsStep{User: user, Request: written(request), Body: written(body)}
		return run(step, func() {
			method, target, _ := strings.Cut(request, " ")
			q := httptest.NewRequest(method, target, strings.NewReader(body))
			q.Header.Set("Content-Type", "application/json")
			if user == 0 {
				q.Header.Set("Stripe-Signature", "signed")
			} else {
				q.Header.Set("Cookie", retail.SessionCookieName+"="+sessions.Issue(user, time.Now().Add(time.Hour)))
			}
			w := httptest.NewRecorder()
			handler.ServeHTTP(w, q)
			said = w.Body.String()
			step.Status, step.Answer = w.Code, named(said)
			session := w.Header().Get("X-Abeds-Session")
			settled(session)
			if strings.HasSuffix(request, "/searches") {
				sid = session
			} else {
				step.Session = session != "" && session == sid
				step.Asked = search.ParityAsked.List
			}
			if booking == 0 && strings.HasSuffix(request, "/complete") {
				must(pool.QueryRow(ctx, `SELECT coalesce(max(id), 0) FROM own_portal.retail_bookings WHERE payment_session_id = $1`, payment).Scan(&booking))
			}
		})
	}
	operate := func(method, query string) {
		var itinerary string
		must(pool.QueryRow(ctx, `SELECT itinerary_id FROM own_portal.retail_bookings WHERE id = $1`, booking).Scan(&itinerary))
		step := &retailCardsStep{Request: method + " /api/v1/bookings/<itinerary>" + query}
		run(step, func() {
			step.Status, said, _ = server.send(method, "/api/v1/bookings/"+itinerary+query, "portal:operator", "", "")
			step.Answer = named(said)
			step.Asked = search.ParityAsked.List
		})
	}
	pass := func() {
		run(&retailCardsStep{}, func() {
			booker.ReleaseStaleCardPayments(ctx)
			booker.SettlePendingCaptures(ctx)
			booker.SyncSupplierConfirmations(ctx)
			booker.SettleRoomCancelReviews(ctx)
		})
	}
	notice := func(n parityNotice) { send(0, "POST /retail/v1/payments/webhook", marshal(n)) }

	sealed := func(rooms int, total float64) string { return parityCancelState(t, r, rooms, total) }

	form := func(request map[string]any) map[string]any {
		in := map[string]any{}
		for _, name := range []string{"checkin", "checkout", "occupancies", "destination", "region_id", "nationality"} {
			if value, ok := request[name]; ok {
				in[name] = value
			}
		}
		if ids, ok := request["property_ids"].([]string); ok {
			in["property_id"] = ids[0]
		}
		if in["occupancies"] == nil {
			in["adults"], in["rooms"] = 1+r.Intn(3), 1+r.Intn(4)
		}
		in["currency"] = pick("USD", "USD", "EUR", "SAR", "TRY")
		if r.Intn(2) == 0 {
			in["markup_percent"] = []float64{0, 5, 12.5}[r.Intn(3)]
		}
		return in
	}
	choose := func(found retailFound, rooms int) []string {
		var rates []retailRate
		for _, room := range found.Hotels[r.Intn(len(found.Hotels))].Rooms {
			rates = append(rates, room.Rates...)
		}
		first := rates[r.Intn(len(rates))]
		if len(first.Rooms) == 0 || rooms == 1 {
			return []string{first.Offer}
		}
		var ids []string
		for room := range rooms {
			for _, rate := range rates {
				if len(rate.Rooms) == 1 && rate.Rooms[0] == room && rate.Group == first.Group {
					ids = append(ids, rate.Offer)
					break
				}
			}
		}
		return ids
	}
	guest := map[string]any{"first_name": " Jane ", "last_name": "Doe", "email": "jane@guest.example", "phone": "5550102"}
	cents := func(v float64) float64 { return math.Round(v*100) / 100 }
	// split shares a total among cards, now and then not quite.
	split := func(total float64) []float64 {
		cards := []int{1, 1, 2, 2, 3, 4}[r.Intn(6)]
		if total < float64(cards)*3 {
			cards = 1
		}
		if cards == 1 && r.Intn(3) > 0 {
			return nil
		}
		parts, left := []float64{}, total
		for at := range cards - 1 {
			share := cents(1 + r.Float64()*(left-float64(cards-at)*1.01))
			parts, left = append(parts, share), cents(left-share)
		}
		parts = append(parts, left)
		switch r.Intn(30) {
		case 0:
			parts[0] = cents(parts[0] + []float64{0.01, -0.01, 5}[r.Intn(3)])
		case 1:
			parts[0] += 0.001
		case 2:
			parts = []float64{0.5, cents(total - 0.5)}
		case 3:
			parts = []float64{1, 1, 1, 1, cents(total - 4)}
		}
		return parts
	}
	others := func(user int64) int64 {
		for {
			if other := int64(9000001 + r.Intn(5)); other != user {
				return other
			}
		}
	}

	type card struct {
		seq int
		ref string
	}
	// cards are the parts of the payment, as the provider knows them now.
	cards := func() (list []card) {
		rows, err := pool.Query(ctx, `SELECT seq, gateway_ref FROM own_portal.retail_payment_parts WHERE session_id = $1 ORDER BY seq`, payment)
		must(err)
		defer rows.Close()
		for rows.Next() {
			var one card
			must(rows.Scan(&one.seq, &one.ref))
			list = append(list, one)
		}
		return list
	}
	const all = "POST /retail/v1/payments/sessions"
	// hold brings one card to where it can be charged, or not quite when it is not easy.
	hold := func(user int64, one card, easy bool) {
		luck := r.Intn(50)
		if easy {
			luck = 23
		}
		if !c.Token {
			switch luck {
			case 0:
			case 1:
				event("confirm", one.ref)
				event("flag", one.ref)
			case 2:
				event("decline", one.ref)
			case 3:
				event("confirm", one.ref)
				event("amount", one.ref)
			case 4:
				event("confirm", one.ref)
				event("expire", one.ref)
			default:
				event("confirm", one.ref)
			}
			if luck < 5 || r.Intn(6) == 0 {
				send(user, fmt.Sprintf("GET /retail/v1/payments/sessions/%s/parts/%d", payment, one.seq), "")
			}
			return
		}
		at := fmt.Sprintf("%s/%s/parts/%d/authorise", all, payment, one.seq)
		token := func(token string) {
			send(user, at, marshal(map[string]any{"token": token, "name": pick("Jane Doe", " ", strings.Repeat("ş", 60))}))
		}
		switch luck {
		case 0:
		case 1:
			token("tok_flagged")
		case 2:
			token("tok_decline")
			token("tok_ok")
		case 3:
			token("tok_nobody_knows")
		case 4:
			token(pick("", " ", strings.Repeat("t", 201)))
		case 5:
			token("tok_ok")
			token("tok_ok")
		case 6, 7, 8, 9:
			token("tok_3ds")
			ref := cards()[one.seq-1].ref
			passes := pick("yes", "yes", "no")
			event("bank", ref, passes)
			if r.Intn(4) == 0 {
				event("flag", ref)
			}
			send(user, fmt.Sprintf("GET /retail/v1/payments/sessions/%s/parts/%d", payment, one.seq), "")
			if passes == "no" {
				token("tok_ok")
			}
		default:
			token("tok_ok")
		}
	}

	requests := slices.DeleteFunc(server.shop.Requests, func(request map[string]any) bool { return request["geo"] != nil })
	for _, request := range requests[:min(len(requests), 900)] {
		user := []int64{9000001, 9000002, 9000003, 9000003, 9000004, 9000005}[r.Intn(6)]
		c = &retailCardsCase{User: user, Token: r.Intn(2) == 0, Made: made}
		if c.Token {
			booker.SetGateway(parityTokenCards{browser, tokens})
		} else {
			booker.SetGateway(browser)
		}
		quote, payment, booking, before, events = "", "", 0, nil, nil
		in := form(request)
		step := send(user, "POST /retail/v1/searches", marshal(in))
		var found retailFound
		must(json.Unmarshal([]byte(said), &found))
		if step.Status != 200 || len(found.Hotels) == 0 {
			continue
		}
		cases = append(cases, c)
		step.Answer = ""
		var party struct {
			Rooms       int   `json:"rooms"`
			Occupancies []any `json:"occupancies"`
		}
		must(json.Unmarshal([]byte(marshal(in)), &party))

		for range 3 {
			quote, payment, booking = "", "", 0
			ids := choose(found, max(1, party.Rooms, len(party.Occupancies)))
			step = send(user, "POST /retail/v1/quotes", marshal(map[string]any{"search_id": found.Search, "offer_ids": ids}))
			if step.Status != 200 {
				continue
			}
			var priced struct {
				ID     string  `json:"quote_id"`
				Charge float64 `json:"card_charge"`
			}
			must(json.Unmarshal([]byte(step.Answer), &priced))
			quote = priced.ID
			if r.Intn(12) == 0 {
				send(user, "GET /retail/v1/payments/config", "")
			}

			form := map[string]any{"quote_id": quote, "guest": guest}
			if parts := split(priced.Charge); parts != nil {
				form["parts"] = parts
			}
			switch r.Intn(25) {
			case 0:
				form["guest"] = map[string]any{"first_name": "J0hn"}
			case 1:
				form["special_requests"] = strings.Repeat("ç", 501)
			case 2:
				form["quote_id"] = "rq_unknown"
			case 3, 4, 5, 6:
				form["special_requests"] = " Late arrival "
			case 7:
				send(others(user), all, marshal(form))
			case 8:
				event("fail", "open", pick("", "broken"), "declined")
			case 9:
				event("fail", "open", "", "broken", "")
				event("fail", "release", pick("", "broken"))
			}
			step = send(user, all, marshal(form))
			var opened struct {
				ID string `json:"session_id"`
			}
			if step.Status != 201 {
				if delete(form, "parts"); r.Intn(2) == 0 {
					continue
				}
				form["guest"], form["quote_id"] = guest, quote
				delete(form, "special_requests")
				if step = send(user, all, marshal(form)); step.Status != 201 {
					continue
				}
			}
			must(json.Unmarshal([]byte(step.Answer), &opened))
			payment = opened.ID

			one := all + "/" + payment
			for _, card := range cards() {
				hold(user, card, false)
			}
			if r.Intn(20) == 0 {
				send(others(user), one+"/complete", "{}")
				send(others(user), one+"/parts/1/authorise", `{"token":"tok_ok"}`)
				send(others(user), one+"/abort", "{}")
				send(user, "GET "+strings.TrimPrefix(one, "POST ")+"/parts/"+pick("0", "4", "5", "x"), "")
				send(user, one+"/parts/"+pick("0", "4", "5", "x")+"/authorise", `{"token":"tok_ok"}`)
			}
			if r.Intn(12) == 0 {
				ref := cards()[0].ref
				notice([]parityNotice{{Card: ref, Kind: "authorised", Status: "requires_capture"}, {Card: ref, Kind: "declined", Status: "requires_payment_method", Reason: "Card <expired>"},
					{Card: ref, Kind: "flagged", Reason: "looks odd", Flagged: true}, {Card: "nobody", Kind: "declined", Reason: "x"}, {Kind: "ping"}, {Card: ref, Kind: "voided", Status: "canceled"}}[r.Intn(6)])
			}
			switch r.Intn(24) {
			case 0:
				send(user, one+"/abort", "{}")
				send(user, one+"/abort", "{}")
				send(user, one+"/complete", "{}")
				send(user, "GET "+strings.TrimPrefix(one, "POST ")+"/parts/1", "")
				continue
			case 1:
				// The column has the real clock also where the reader lives at the moment of the recording.
				before = append(before, "UPDATE own_portal.retail_payment_sessions SET created_at = created_at - interval '100 years' WHERE status = 'open'")
				pass()
				send(user, one+"/complete", "{}")
				continue
			case 2:
				// The quote is booked on credit meanwhile.
				before = append(before, "UPDATE own_portal.retail_agencies SET credit_limit = 100000000 WHERE id >= 9000000")
				send(user, "POST /retail/v1/bookings", marshal(map[string]any{"quote_id": quote, "guest": guest}))
				before = append(before, "UPDATE own_portal.retail_agencies SET credit_limit = 10 WHERE id >= 9000000")
			case 3:
				event("fail", "find", "broken")
			}

			pending := pick("yes", "no", "no")
			event("pending", pending)
			switch r.Intn(14) {
			case 0:
				event("fail", "capture", pick("", "declined"), "declined", "")
			case 1:
				event("fail", "capture", "broken", "", "broken")
			case 2:
				event("fail", "capture", "ended")
			}
			for tries := 0; booking == 0 && tries < 3; tries++ {
				step = send(user, one+"/complete", "{}")
				if step.Status != 409 && step.Status != 500 || r.Intn(4) == 0 {
					break
				}
				for _, card := range cards() {
					hold(user, card, true)
				}
			}
			if booking == 0 {
				continue
			}
			show := fmt.Sprintf("GET /retail/v1/bookings/%d", booking)
			platform := fmt.Sprintf(`(SELECT itinerary_id FROM own_portal.retail_bookings WHERE id = %d)`, booking)
			var answer retailCardsBooked
			if step.Status == 201 {
				must(json.Unmarshal([]byte(step.Answer), &answer))
			}
			if r.Intn(8) == 0 {
				send(user, one+"/complete", "{}")
			}
			if answer.Confirming {
				send(user, show, "")
				outcome := pick("CONFIRMED", "CONFIRMED", "PENDING", "FAILED", "gone")
				if outcome == "gone" {
					before = append(before, `UPDATE own_portal.bookings SET itinerary_id = 'gone ' || itinerary_id WHERE itinerary_id = `+platform)
				} else {
					before = append(before, fmt.Sprintf(`UPDATE own_portal.bookings SET status = '%s' WHERE itinerary_id = %s`, outcome, platform))
				}
				send(user, show, "")
				if outcome == "FAILED" || outcome == "gone" {
					continue
				}
			}
			if step.Status != 201 {
				send(user, show, "")
				continue
			}

			// The provider has the last word about a capture, sooner or later.
			late := r.Intn(3) == 0
			finish := func() {
				for _, card := range cards() {
					takes := pick("yes", "yes", "yes", "no")
					event("finish", card.ref, takes)
					n := parityNotice{Card: card.ref, Kind: "payment_captured", Status: "succeeded", Amount: browser.Auths[card.ref].Amount}
					if takes == "no" {
						n = parityNotice{Card: card.ref, Kind: "capture_declined", CaptureDeclined: true, Reason: "Capture <declined>", Code: "20006"}
					}
					switch r.Intn(5) {
					case 0, 1:
						notice(n)
					case 2:
						notice(parityNotice{Card: card.ref, Kind: "payment_expired", Status: "canceled"})
					}
				}
				if r.Intn(2) == 0 {
					event("fail", "find", pick("", "broken"))
				}
				pass()
			}
			if pending == "yes" && !late {
				finish()
			}
			if r.Intn(3) == 0 {
				send(user, show, "")
			}
			if r.Intn(8) == 0 {
				continue
			}

			// A sales agent may book and not cancel.
			canceller := user
			if user == 9000002 && r.Intn(10) > 0 {
				canceller = 9000005
			}
			rooms := len(answer.Rooms)
			before = append(before, fmt.Sprintf("UPDATE own_portal.booking_lines SET supplier_reference_context = %s, supplier_reference_context_key_version = 1 WHERE booking_id = (SELECT booking_id FROM own_portal.bookings WHERE itinerary_id = %s)",
				sealed(rooms, answer.Total), platform))
			if r.Intn(3) == 0 {
				before = append(before, fmt.Sprintf("UPDATE own_portal.retail_bookings SET agency_deadline = '%s' WHERE id = %d", pick("2020-01-01T00:00:00Z", "2090-01-01T00:00:00Z"), booking))
			}
			if r.Intn(3) == 0 {
				send(canceller, show+"/cancellation", "")
			}
			left := make([]int, rooms)
			for at := range left {
				left[at] = at
			}
			for range 1 + r.Intn(3) {
				switch r.Intn(12) {
				case 0:
					event("fail", "refund", "broken")
				case 1:
					event("fail", "refund", "", pick("broken", "declined"))
				}
				var which []int
				if rooms > 1 && len(left) > 0 && !answer.OnRequest() && r.Intn(3) > 0 {
					at := r.Intn(len(left))
					which = append(which, left[at])
					left = slices.Delete(left, at, at+1)
					if len(left) > 1 && r.Intn(3) == 0 {
						which = append(which, left[0])
						left = left[1:]
					}
				}
				texts := []string{}
				for _, room := range which {
					texts = append(texts, strconv.Itoa(room))
				}
				if r.Intn(4) == 0 {
					query := ""
					if which != nil {
						query = "?room_indexes=" + strings.Join(texts, ",")
					}
					operate("DELETE", query)
				} else {
					body := map[string]any{}
					if which != nil {
						body["room_indexes"] = which
					}
					send(canceller, "POST"+strings.TrimPrefix(show, "GET")+"/cancel", marshal(body))
				}
			}
			if pending == "yes" && late {
				finish()
			}
			if r.Intn(2) == 0 {
				settled := pick("status = 'released'", "status = 'cancelled', partner_refund = 7.5, partner_penalty = 2.5")
				mine := "booking_id = (SELECT booking_id FROM own_portal.bookings WHERE itinerary_id = " + platform + ")"
				before = append(before, "UPDATE own_portal.booking_room_cancellations SET "+settled+", updated_at = now() WHERE status = 'unknown' AND "+mine,
					"UPDATE own_portal.booking_lines SET cancellation_claim_id = NULL, cancellation_claimed_at = NULL WHERE "+mine)
				pass()
			}
			send(user, show, "")
		}
	}

	// Nothing here depends on a booking.
	c = &retailCardsCase{User: 9000001, Made: made}
	cases = append(cases, c)
	quote, payment, booking, before, events = "", "", 0, nil, nil
	booker.SetGateway(browser)
	send(9000006, all, `{"quote_id":"x"}`)
	send(9000001, all+"/ps_unknown/complete", "{}")
	send(9000001, all+"/ps_unknown/abort", "{}")
	send(9000001, all+"/ps_unknown/parts/1/authorise", "{}")
	send(9000001, all, `{"amount":1}`)
	send(0, "POST /retail/v1/payments/webhook", `{"card":[]}`)
	send(0, "POST /retail/v1/payments/webhook", `{"card":7}`)

	file, err := os.Create(filepath.Join(dir, "cards.jsonl.gz"))
	must(err)
	defer file.Close()
	packed, _ := gzip.NewWriterLevel(file, gzip.BestCompression)
	defer packed.Close()
	out := json.NewEncoder(packed)
	out.SetEscapeHTML(false)
	counts, steps, calls := map[string]int{}, 0, map[string]int{}
	digits := regexp.MustCompile(`[0-9.]*[0-9]`)
	for _, c := range cases {
		must(out.Encode(c))
		for _, step := range c.Steps {
			steps++
			for _, call := range step.Cards {
				name, _, _ := strings.Cut(call, " ")
				calls[name]++
			}
			var said struct {
				Error struct {
					Message string `json:"message"`
				} `json:"error"`
				Status  string `json:"status"`
				Payment struct {
					Status string `json:"status"`
				} `json:"payment"`
			}
			_ = json.Unmarshal([]byte(step.Answer), &said)
			what, _, _ := strings.Cut(step.Request, "?")
			counts[fmt.Sprintf("%-60s %3d %.120s", digits.ReplaceAllString(what, "#"), step.Status, digits.ReplaceAllString(strings.TrimSpace(said.Error.Message+" "+said.Status+" "+said.Payment.Status), "#"))]++
		}
	}
	names := []string{}
	for name := range counts {
		names = append(names, name)
	}
	slices.Sort(names)
	for _, name := range names {
		t.Logf("%5d  %s", counts[name], name)
	}
	t.Logf("%d cases, %d steps, the provider was asked %v", len(cases), steps, calls)
}
