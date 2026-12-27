package server

// Quotes and bookings of made-up agencies over the API of the retail host: what the agent is told, what the supplier is
// asked, and every row that is left. Ids and moments are recorded as they were; the reader masks them on both sides.
//
// The same is recorded twice: once every booking stands for itself, and once most of them are changed to another stay.

import (
	"compress/gzip"
	"context"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"log/slog"
	"math"
	"math/rand"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/jackc/pgx/v5/pgxpool"

	"abeds/internal/apierr"
	"abeds/internal/auth"
	"abeds/internal/avail"
	"abeds/internal/content"
	"abeds/internal/retail"
	"abeds/internal/search"
)

// retailCase is a search and what was done with what it found. Between two cases runs SQL.
type retailCase struct {
	SQL   []string          `json:"sql,omitempty"`
	User  int64             `json:"user,omitempty"`
	Steps []*retailCaseStep `json:"steps,omitempty"`
	// Sessions are those of the steps, as they are at the end.
	Sessions []map[string]any `json:"sessions,omitempty"`
}

var retailRunID = regexp.MustCompile(`"rs_[0-9a-f]{32}"`)

// retailCaseStep is a request, or what a server does by itself every few minutes when it has none. The id of the nth quote that was given is written as <quote n>.
type retailCaseStep struct {
	// Before is SQL that runs first.
	Before  []string `json:"before,omitempty"`
	User    int64    `json:"user"`
	Request string   `json:"request"`
	Body    string   `json:"body,omitempty"`

	Status int    `json:"status"`
	Answer string `json:"answer,omitempty"`
	// Session is the place of the step's session in Sessions, or -1.
	Session int              `json:"session"`
	Asked   []map[string]any `json:"asked,omitempty"`
	// Booking is the one whose rows are recorded.
	Booking int64           `json:"booking,omitempty"`
	Rows    json.RawMessage `json:"rows,omitempty"`
	Letters []parityLetter  `json:"letters,omitempty"`
	// Client is the itinerary of an API client's booking whose rows are recorded too.
	Client     int64           `json:"client,omitempty"`
	ClientRows json.RawMessage `json:"client_rows,omitempty"`
}

// parityLetter is an e-mail to an agency with what the journal says about it.
type parityLetter struct {
	To      []string `json:"to"`
	Subject string   `json:"subject"`
	Text    string   `json:"text"`
	HTML    string   `json:"html"`
	Tag     string   `json:"tag"`
	// Files are the names of what is attached.
	Files []string        `json:"files"`
	Noted json.RawMessage `json:"noted"`
}

// parityPost gives a booker its e-mails, and returns what takes those that were sent since the last time. Only the
// recordings of retail_mail set it.
var parityPost func(t *testing.T, pool *pgxpool.Pool, store retail.Store, booker *retail.Booker) func() []parityLetter

type retailRate struct {
	Offer string `json:"offer_id"`
	Rooms []int  `json:"room_indexes"`
	Group string `json:"group"`
	Beds  []struct {
		Offer string `json:"offer_id"`
	} `json:"bed_options"`
}

type retailFound struct {
	Search string `json:"search_id"`
	Hotels []struct {
		Rooms []struct {
			Rates []retailRate `json:"rates"`
		} `json:"rooms"`
	} `json:"hotels"`
}

// parityAPILinks gives two agencies a client each: one of the clone, with a live key, and one with a test key.
var parityAPILinks = []string{
	`INSERT INTO own_portal.clients (id, organization_id, name, api_key, status) OVERRIDING SYSTEM VALUE VALUES (9000002, 1, 'Made up test', 'key-test', 'active')`,
	`INSERT INTO own_portal.client_retail_links (client_id, agency_id, credit_source) SELECT id, CASE api_key WHEN 'key-free' THEN 9000001 ELSE 9000010 END, 'retail_ledger' FROM own_portal.clients WHERE api_key IN ('key-free', 'key-test')`,
	`INSERT INTO own_portal.partner_webhook_subscriptions (client_id, url, events, test_mode, secret_ciphertext, secret_nonce) VALUES ('key-free', 'https://partner.example/hook', NULL, false, '\x00', '\x00')`,
}

func parityKeyIsLive(key string) bool { return key == "key-free" || key == "key-some" }

// completeSearch hides the states before the last one: how many there are depends on the clock.
type completeSearch struct{ retail.SearchRunner }

func (s completeSearch) SearchProgressive(ctx context.Context, req *search.Request, emit func(search.Snapshot)) *apierr.Error {
	return s.SearchRunner.SearchProgressive(ctx, req, func(state search.Snapshot) {
		if state.Complete {
			emit(state)
		}
	})
}

var retailQuoteID = regexp.MustCompile(`"quote_id":"(rq_[0-9a-f]+)"`)

func TestParityRetailBookings(t *testing.T) { recordRetailBookings(t, "retail_bookings", 89, 700) }

func TestParityRetailChange(t *testing.T) { recordRetailBookings(t, "retail_change", 107, 900) }

// recordRetailBookings writes the recording of one of the two folders.
func recordRetailBookings(t *testing.T, name string, seed int64, searches int) {
	goldens, dsn := os.Getenv("RETAIL_BOOKINGS_GOLDENS"), os.Getenv("CATALOGUE_DSN")
	if goldens == "" || dsn == "" {
		t.Skip("RETAIL_BOOKINGS_GOLDENS or CATALOGUE_DSN is not set")
	}
	changes, mails, linked := name == "retail_change", name == "retail_mail", name == "retail_api"
	ctx, r := context.Background(), rand.New(rand.NewSource(seed))
	pool, err := pgxpool.New(ctx, dsn)
	if err != nil {
		t.Fatal(err)
	}
	defer pool.Close()
	must := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	script := func(name string) string {
		text, err := os.ReadFile(filepath.Join(goldens, "retail_bookings", name))
		must(err)
		return string(text)
	}
	exec := func(sql string) {
		t.Helper()
		if _, err := pool.Exec(ctx, sql); err != nil {
			t.Fatalf("%v: %s", err, sql)
		}
	}
	rowsSQL, cleanSQL := script("rows.sql"), script("clean.sql")
	if linked {
		cleanSQL = script("../retail_api/clean.sql") + cleanSQL
	}
	exec(cleanSQL)
	defer exec(cleanSQL)
	for _, key := range []string{"default_markup_percent", "cancel_buffer_hours", "search_stage_timeouts_ms"} {
		var value string
		must(pool.QueryRow(ctx, `SELECT value FROM own_portal.retail_settings WHERE key = $1`, key).Scan(&value))
		defer func() {
			_, err := pool.Exec(ctx, `UPDATE own_portal.retail_settings SET value = $2 WHERE key = $1`, key, value)
			must(err)
		}()
	}

	c := &retailCase{}
	cases := []*retailCase{c}
	sql := func(format string, args ...any) {
		text := fmt.Sprintf(format, args...)
		exec(text)
		c.SQL = append(c.SQL, text)
	}
	set := func(key, value string) {
		sql(`UPDATE own_portal.retail_settings SET value = '%s' WHERE key = '%s'`, value, key)
	}
	set("default_markup_percent", "12.5")
	set("cancel_buffer_hours", "24")
	// One stage, so that no supplier is asked twice.
	set("search_stage_timeouts_ms", "8000")

	parents := map[int64]int64{}
	for _, a := range []struct {
		id, parent                                int64
		name, language, currency, credit, percent string
		mode                                      string
	}{
		{9000001, 0, "Root <A> & Co", "en", "USD", "USD", "NULL", "invoice_refund"}, {9000002, 9000001, "Çınar Turizm", "tr", "TRY", "TRY", "4", "deduct_at_payment"},
		{9000003, 9000002, "Third", "en", "SAR", "EUR", "0", "invoice_refund"}, {9000010, 0, "Other Root", "en", "EUR", "SAR", "7.25", "deduct_at_payment"},
	} {
		parent := "NULL"
		if a.parent != 0 {
			parent, parents[a.id] = fmt.Sprint(a.parent), a.parent
		}
		sql(`INSERT INTO own_portal.retail_agencies (id, organization_id, parent_id, name, default_language, default_currency, status, commission_percent, credit_currency, credit_limit, card_commission_mode, created_by)
			OVERRIDING SYSTEM VALUE VALUES (%d, 1, %s, '%s', '%s', '%s', 'active', %s, '%s', 100000000, '%s', 'setup')`, a.id, parent, a.name, a.language, a.currency, a.percent, a.credit, a.mode)
		for up, depth := a.id, 0; up != 0; up, depth = parents[up], depth+1 {
			sql(`INSERT INTO own_portal.retail_agency_closure (ancestor_id, descendant_id, depth) VALUES (%d, %d, %d)`, up, a.id, depth)
		}
	}
	for agency, suppliers := range map[int64]string{9000001: "expedia,juniper,hyperguest,iol", 9000010: "juniper,iol"} {
		sql(`INSERT INTO own_portal.supplier_access_rules (organization_id, retail_agency_id, supplier_codes, updated_by) VALUES (1, %d, '{%s}', 'setup')`, agency, suppliers)
	}
	hash, err := auth.HashPortalPassword("synthetic password 1")
	must(err)
	agencies := map[int64]int64{}
	for _, u := range []struct {
		id, agency int64
		role       string
	}{{9000001, 9000001, "admin"}, {9000002, 9000002, "sales_agent"}, {9000003, 9000003, "admin"}, {9000004, 9000010, "sales_agent"}, {9000005, 9000002, "admin"}, {9000006, 9000001, "accounting"},
		{9000007, 9000002, "operations"}, {9000008, 9000001, "viewer"}, {9000009, 9000001, "sales_agent"}, {9000010, 9000010, "admin"}} {
		agencies[u.id] = u.agency
		sql(`INSERT INTO own_portal.retail_users (id, agency_id, email, full_name, password_hash, role, status, created_by)
			OVERRIDING SYSTEM VALUE VALUES (%d, %d, 'user%d@parity.example', 'Jane Doe %d', '%s', '%s', 'active', 'setup')`, u.id, u.agency, u.id, u.id, hash, u.role)
	}

	if linked {
		for _, text := range parityAPILinks {
			sql("%s", text)
		}
	}
	// Only now: which suppliers an agency has is read at the start.
	server := newParityServer(t, dsn)
	log := slog.New(slog.DiscardHandler)
	sessions := retail.NewSessions([]byte("synthetic-session-secret"), false)
	searcher := retail.NewSearcher(completeSearch{server.bookings}, content.New(server.shop.Repo), server.shop.Repo, log)
	booker := retail.NewBooker(searcher, server.bookings, server.shop.Repo, log)
	if linked {
		booker.SetAPIBookings(server.bookings, parityKeyIsLive)
	}
	handler := retail.NewHandler(retail.NewService(server.shop.Repo, log), searcher, booker, sessions, log)
	handler.SetSessionLogger(server.server.retailSessionLogger)
	letters := func() []parityLetter { return nil }
	if mails || linked {
		letters = parityPost(t, pool, server.shop.Repo, booker)
	}

	// raw is the last answer as it was. restore runs before the next request.
	var raw, restore string
	var quotes, seen []string
	var counted []int
	place := func(id string) int {
		if id == "" {
			return -1
		}
		at := slices.Index(seen, id)
		if at < 0 {
			at = len(seen)
			seen, counted = append(seen, id), append(counted, 0)
		}
		counted[at]++
		// A request that comes earlier gets the number of the step before it.
		for tries := 0; ; tries++ {
			must(server.store.Sync(ctx))
			session, entries, err := server.store.GetSession(ctx, id)
			if err == nil && len(entries) > 0 && session.Steps == counted[at] {
				if last := entries[len(entries)-1]; last.Kind == "client_response" && last.Step == counted[at] {
					return at
				}
			}
			if tries > 2000 {
				t.Fatalf("step %d of session %s does not end: %v", counted[at], id, err)
			}
			time.Sleep(time.Millisecond)
		}
	}
	send := func(user int64, request, body string, before ...string) *retailCaseStep {
		if restore != "" {
			before, restore = append([]string{restore}, before...), ""
		}
		step := &retailCaseStep{Before: before, User: user, Request: request, Body: retailRunID.ReplaceAllString(named(body), `"<search>"`)}
		for i, id := range quotes {
			step.Body = strings.ReplaceAll(step.Body, id, fmt.Sprintf("<quote %d>", i))
		}
		c.Steps = append(c.Steps, step)
		for _, text := range before {
			exec(text)
		}
		search.ParityAsked.List = nil
		method, target, _ := strings.Cut(request, " ")
		q := httptest.NewRequest(method, target, strings.NewReader(body))
		q.Header.Set("Content-Type", "application/json")
		q.Header.Set("Cookie", retail.SessionCookieName+"="+sessions.Issue(user, time.Now().Add(time.Hour)))
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, q)
		raw = w.Body.String()
		step.Status, step.Answer = w.Code, named(raw)
		step.Letters = letters()
		step.Session = place(w.Header().Get("X-Abeds-Session"))
		if !strings.HasSuffix(request, "/searches") {
			step.Asked = search.ParityAsked.List
		}
		if id := retailQuoteID.FindStringSubmatch(step.Answer); id != nil && step.Status == 200 {
			quotes = append(quotes, id[1])
		}
		return step
	}
	pass := func(before ...string) {
		if restore != "" {
			before, restore = append([]string{restore}, before...), ""
		}
		for _, text := range before {
			exec(text)
		}
		search.ParityAsked.List = nil
		if linked {
			server.bookings.ReconcileChanges(ctx)
		}
		booker.SyncSupplierConfirmations(ctx)
		booker.SettleConfirmingBookings(ctx)
		booker.SettlePendingReplacements(ctx)
		booker.SettleRoomCancelReviews(ctx)
		c.Steps = append(c.Steps, &retailCaseStep{Before: before, Session: -1, Asked: search.ParityAsked.List, Letters: letters()})
	}
	marshal := func(value any) string {
		raw, err := json.Marshal(value)
		must(err)
		return string(raw)
	}
	kept := func(step *retailCaseStep, id int64) {
		var raw string
		must(pool.QueryRow(ctx, rowsSQL, id).Scan(&raw))
		step.Booking, step.Rows = id, json.RawMessage(named(raw))
	}
	last := func() (id int64) {
		must(pool.QueryRow(ctx, `SELECT coalesce(max(id), 0) FROM own_portal.retail_bookings WHERE agency_id >= 9000000`).Scan(&id))
		return id
	}
	begin := func(user int64) {
		c = &retailCase{User: user}
		cases = append(cases, c)
		quotes, seen, counted = nil, nil, nil
	}
	end := func() {
		for _, id := range seen {
			session, entries, err := server.store.GetSession(ctx, id)
			must(err)
			links, err := server.store.Links(ctx, id)
			must(err)
			linked, notes := []string{}, []map[string]any{}
			for _, link := range links {
				linked = append(linked, link.Relation+" "+link.ItineraryID)
			}
			for _, entry := range entries {
				if entry.Kind == "note" && entry.Step > 1 {
					notes = append(notes, map[string]any{"step": entry.Step, "name": entry.Name, "status": entry.Status, "meta": entry.Meta})
				}
			}
			c.Sessions = append(c.Sessions, map[string]any{"kind": session.Kind, "status": session.Status, "itinerary_id": session.ItineraryID,
				"supplier_codes": session.SupplierCodes, "steps": session.Steps, "links": linked, "notes": notes, "client": session.ClientID, "summary": session.Summary})
		}
	}

	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	form := func(request map[string]any) map[string]any {
		in := map[string]any{}
		for _, name := range []string{"checkin", "checkout", "occupancies", "destination", "region_id", "bbox", "nationality"} {
			if value, ok := request[name]; ok {
				in[name] = value
			}
		}
		if ids, ok := request["property_ids"].([]string); ok {
			in["property_id"] = ids[0]
		}
		if in["occupancies"] == nil && r.Intn(3) == 0 {
			in["adults"], in["rooms"] = 1+r.Intn(3), 1+r.Intn(3)
		}
		if r.Intn(2) == 0 {
			in["currency"] = pick("USD", "EUR", "SAR", "TRY")
		}
		if r.Intn(2) == 0 {
			in["markup_percent"] = []float64{5, 12.5, 100}[r.Intn(3)]
		}
		return in
	}
	// choose returns the ids of rates that can be booked together, or not quite.
	choose := func(found retailFound, rooms int) []string {
		hotel := found.Hotels[r.Intn(len(found.Hotels))]
		var rates []retailRate
		for _, room := range hotel.Rooms {
			rates = append(rates, room.Rates...)
		}
		id := func(rate retailRate) string {
			if len(rate.Beds) > 0 && r.Intn(2) == 0 {
				return rate.Beds[r.Intn(len(rate.Beds))].Offer
			}
			return rate.Offer
		}
		first := rates[r.Intn(len(rates))]
		if len(first.Rooms) == 0 || rooms == 1 {
			ids := []string{id(first)}
			if r.Intn(25) == 0 {
				ids = append(ids, id(rates[r.Intn(len(rates))]))
			}
			return ids
		}
		var ids []string
		for room := range rooms {
			fits := slices.DeleteFunc(slices.Clone(rates), func(rate retailRate) bool {
				return len(rate.Rooms) != 1 || rate.Rooms[0] != room || rate.Group != first.Group
			})
			if len(fits) > 0 && r.Intn(20) > 0 {
				ids = append(ids, id(fits[r.Intn(len(fits))]))
			}
		}
		switch r.Intn(20) {
		case 0:
			ids = append(ids, id(rates[r.Intn(len(rates))]))
		case 1:
			if len(ids) > 0 {
				ids[0] = id(rates[r.Intn(len(rates))])
			}
		case 2:
			r.Shuffle(len(ids), func(a, b int) { ids[a], ids[b] = ids[b], ids[a] })
		}
		return ids
	}
	quote := func(user int64, sid string, ids []string, before ...string) *retailCaseStep {
		body := map[string]any{"search_id": sid, "offer_ids": ids}
		if len(ids) == 1 && r.Intn(3) > 0 {
			body = map[string]any{"search_id": sid, "offer_id": ids[0]}
		}
		return send(user, "POST /retail/v1/quotes", marshal(body), before...)
	}
	guest := func() map[string]any {
		g := map[string]any{"first_name": pick("Jane", " Ömer ", "Mary Ann", "Jean-Luc"), "last_name": pick("Doe", "O'Neil", "Yılmaz", " van der Berg "),
			"email": pick("jane@guest.example", " jane@guest.example ", "a.b+c@mail.guest.example")}
		if r.Intn(3) > 0 {
			g["phone"] = pick("+90 212 555 01 02", "5550102", " +966 (55) 555-0102 ")
		}
		return g
	}
	badGuest := func() map[string]any {
		g := guest()
		name := pick("first_name", "last_name", "email", "phone")
		switch name {
		case "first_name", "last_name":
			g[name] = pick("", "  ", strings.Repeat("Ab", 51), "J0hn", "J@ne", "علي", "X")
		case "email":
			g[name] = pick("", "jane", "jane@", "Jane <jane@guest.example>", "ja ne@guest.example", strings.Repeat("a", 260)+"@guest.example", "jane@guest")
		case "phone":
			g[name] = pick(strings.Repeat("5", 41), "abc", "12", "+")
		}
		return g
	}
	book := func(user int64, quote string, guest map[string]any, before ...string) *retailCaseStep {
		body := map[string]any{"quote_id": quote, "guest": guest}
		if r.Intn(3) == 0 {
			body["special_requests"] = pick("Late <arrival> & quiet", " High floor\nplease ", "çok sessiz")
		}
		switch r.Intn(30) {
		case 0:
			body["payment_method"] = "card"
		case 1:
			body["special_requests"] = strings.Repeat("ç", 501)
		case 2, 3, 4:
			body["payment_method"] = "credit"
		}
		was := last()
		step := send(user, "POST /retail/v1/bookings", strings.NewReplacer(`\u003c`, "<", `\u003e`, ">").Replace(marshal(body)), before...)
		if id := last(); id != was {
			kept(step, id)
		}
		return step
	}
	// Who else looks at a booking of this user.
	others := func(user int64) int64 {
		all := []int64{9000001, 9000002, 9000003, 9000004, 9000005, 9000006, 9000007, 9000008, 9000009, 9000010}
		for {
			if other := all[r.Intn(len(all))]; other != user {
				return other
			}
		}
	}
	// Runs right before a step. The next one has all the credit again.
	limits := func(agency int64, limit string) string {
		return fmt.Sprintf(`UPDATE own_portal.retail_agencies SET credit_limit = (SELECT coalesce(sum(amount), 0) FROM own_portal.retail_ledger WHERE agency_id = %d) + %s WHERE id = %d`, agency, limit, agency)
	}

	// change books a stay, and then another one in its place.
	change := func(user int64, found retailFound, rooms int) {
		quoted := func(user int64) string {
			if quote(user, found.Search, choose(found, rooms)).Status != 200 {
				return ""
			}
			return quotes[len(quotes)-1]
		}
		type booked struct {
			ID         int64   `json:"id"`
			Status     string  `json:"status"`
			Confirming bool    `json:"confirming"`
			Total      float64 `json:"net_total"`
			Rooms      []any   `json:"rooms"`
		}
		var old booked
		// Many offers are gone or refused.
		for tries := 0; old.ID == 0 || old.Confirming && r.Intn(10) > 0; tries++ {
			if tries == 10 {
				return
			}
			id := quoted(user)
			if id == "" {
				continue
			}
			body := map[string]any{"quote_id": id, "guest": guest(), "special_requests": pick("", "High floor")}
			if send(user, "POST /retail/v1/bookings", marshal(body)).Status == 201 {
				old = booked{}
				must(json.Unmarshal([]byte(raw), &old))
			}
		}
		platform := func(booking int64) string {
			return fmt.Sprintf(`(SELECT itinerary_id FROM own_portal.retail_bookings WHERE id = %d)`, booking)
		}
		// What the supplier of a booking does when it is cancelled.
		cancels := func(b booked) string {
			return fmt.Sprintf(`UPDATE own_portal.booking_lines SET supplier_reference_context = %s, supplier_reference_context_key_version = 1 WHERE booking_id = (SELECT booking_id FROM own_portal.bookings WHERE itinerary_id = %s)`,
				parityCancelState(t, r, len(b.Rooms), b.Total), platform(b.ID))
		}
		show := func(user, booking int64, before ...string) {
			kept(send(user, fmt.Sprintf("GET /retail/v1/bookings/%d", booking), "", before...), booking)
		}
		cancel := func(b booked, body string, before ...string) {
			send(user, fmt.Sprintf("POST /retail/v1/bookings/%d/cancel", b.ID), body, append([]string{cancels(b)}, before...)...)
		}
		before := []string{cancels(old)}
		if r.Intn(3) == 0 {
			before = append(before, fmt.Sprintf(`UPDATE own_portal.retail_bookings SET agency_deadline = '%s' WHERE id = %d`, pick("2020-01-01T00:00:00Z", "2090-01-01T00:00:00Z"), old.ID))
		}
		switch r.Intn(25) {
		case 0:
			before = append(before, fmt.Sprintf(`UPDATE own_portal.retail_bookings SET payment_method = 'card' WHERE id = %d`, old.ID))
		case 1:
			before = append(before, fmt.Sprintf(`UPDATE own_portal.retail_bookings SET status = '%s' WHERE id = %d`, pick("cancelled", "cancel_review", "cancelling", "failed"), old.ID))
		case 2, 3:
			if len(old.Rooms) > 1 {
				cancel(old, `{"room_indexes":[0]}`)
			}
		case 4:
			before = append(before, limits(agencies[user], pick("0", "10")))
		case 5:
			before = append(before, limits(9000001, pick("0", "10")))
		}

		var step *retailCaseStep
		who := user
		for tries := 0; step == nil || step.Status != 201 && tries < 6; tries++ {
			who = user
			if r.Intn(25) == 0 {
				who = others(user)
			}
			id := "rq_unknown"
			if who == user && r.Intn(25) > 0 {
				for range 5 {
					if id = quoted(user); id != "" {
						break
					}
				}
			}
			body := map[string]any{"quote_id": id}
			switch r.Intn(12) {
			case 0, 1, 2:
				body["special_requests"] = pick("Late <arrival> & quiet", " High floor\nplease ", "")
			case 3:
				body["special_requests"] = nil
			case 4:
				if r.Intn(3) == 0 {
					body["special_requests"] = strings.Repeat("ç", 501)
				}
			}
			was := last()
			step = send(who, fmt.Sprintf("POST /retail/v1/bookings/%d/change", old.ID), strings.NewReplacer(`\u003c`, "<", `\u003e`, ">").Replace(marshal(body)), before...)
			restore = `UPDATE own_portal.retail_agencies SET credit_limit = 100000000 WHERE id >= 9000000`
			if made := last(); made != was {
				kept(step, made)
			}
			before = nil
		}
		show(user, old.ID)
		if r.Intn(8) == 0 && !strings.Contains(step.Answer, "stays active") {
			// The quote is used, and the old booking gone. While both stay the Go service would go on to a third one.
			send(who, step.Request, step.Body)
		}
		if step.Status != 201 {
			return
		}
		var changed struct {
			Booking  booked `json:"booking"`
			Previous any    `json:"previous"`
			Warning  string `json:"warning"`
		}
		must(json.Unmarshal([]byte(raw), &changed))
		stay := changed.Booking
		if stay.ID == 0 || stay.Status == "confirmed" {
			if stay.ID != 0 && r.Intn(4) == 0 {
				cancel(stay, "{}")
				show(user, stay.ID)
			}
			return
		}

		// Both stay until the hotel has answered.
		if r.Intn(3) == 0 {
			pass()
			show(user, old.ID)
		}
		switch r.Intn(8) {
		case 0:
			cancel(old, "{}")
		case 1:
			if !stay.Confirming {
				cancel(stay, "{}")
			}
		}
		answers := []string{"CONFIRMED", "CONFIRMED", "CONFIRMED", "CONFIRMED", "FAILED"}
		if stay.Confirming {
			answers[1] = "PENDING"
		}
		answer := answers[r.Intn(len(answers))]
		if answer == "FAILED" && !stay.Confirming {
			answer = "PENDING"
		}
		answered := fmt.Sprintf(`UPDATE own_portal.bookings SET status = '%s' WHERE itinerary_id = %s AND status IN ('BOOKING', 'PENDING')`, answer, platform(stay.ID))
		if r.Intn(4) == 0 {
			show(user, stay.ID, answered)
			answered = "SELECT 1"
		}
		pass(answered)
		show(user, stay.ID)
		show(user, old.ID)
		if answer == "PENDING" {
			pass(strings.Replace(answered, "PENDING'", "CONFIRMED'", 1))
			show(user, stay.ID)
			show(user, old.ID)
		}
		pass()
	}

	// changeClients moves a booking of the agency's API client to a stay that is booked on the site.
	clientRowsSQL := ""
	if linked {
		clientRowsSQL = script("../retail_api/rows.sql")
	}
	changeClients := func(user int64, found retailFound, at, rooms int) {
		old := int64(10880000000 + 7919*at%1000000)
		one := fmt.Sprintf("/retail/v1/api-bookings/%d", old)
		// keep records what is left of the client's booking.
		keep := func(step *retailCaseStep) *retailCaseStep {
			var rows string
			must(pool.QueryRow(ctx, clientRowsSQL, old).Scan(&rows))
			step.Client, step.ClientRows = old, json.RawMessage(named(rows))
			return step
		}
		cents := func(v float64) float64 { return math.Round(v*100) / 100 }
		status, client := pick("CONFIRMED", "CONFIRMED", "CONFIRMED", "CONFIRMED", "CONFIRMED", "PENDING", "CANCELLED"), "key-free"
		if agencies[user] == 9000010 {
			client = "key-test"
		}
		var theirs []any
		total, gone := 0.0, 0
		for index := range rooms {
			price := cents(50 + r.Float64()*400)
			total += price
			room := map[string]any{"room_index": index, "room_id": "r", "room_name": "Deluxe", "board_type": "BB", "adults": 2, "total_amount": price, "refundable": true}
			switch r.Intn(4) {
			case 0:
				room["refundable"], room["refundability"] = false, "non_refundable"
			case 1:
				room["cancel_penalties"] = []any{map[string]any{"start": "2020-01-01T00:00:00Z", "percent": 40}}
			}
			if status == "CANCELLED" || rooms > 1 && gone < rooms-1 && r.Intn(4) == 0 {
				gone++
				back := cents(price / 4)
				room["status"], room["cancelled_at"], room["refund_amount"], room["penalty_amount"] = "CANCELLED", "2026-11-05T09:08:07Z", back, cents(price-back)
			}
			theirs = append(theirs, room)
		}
		if r.Intn(8) == 0 {
			theirs = nil
		}
		sqlRooms := "NULL"
		if theirs != nil {
			sqlRooms = "'" + marshal(theirs) + "'"
		}
		first, checkout := pick("Jane", "Jane", "Jane", "Jane", "Jane", "J0hn"), pick("2027-06-04", "2027-06-04", "2027-06-04", "2027-06-04", "2026-12-01")
		before := []string{
			fmt.Sprintf(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, client_reference, property_id, property_name, room_id, room_name, checkin_date, checkout_date, occupancy, room_count, status,
				total_amount, currency, refundable, customer_first_name, customer_last_name, customer_email, customer_phone, special_instructions, sale_sar, sale_to_sar_rate, sale_usd, sale_to_usd_rate, sale_eur, sale_to_eur_rate, rooms, supplier_code, created_at, updated_at)
				VALUES ('ABD-BKG-LINKED%04d', '%d', '%s', 'REF-%d', 'made-up', 'Hotel <A>', 'r0', 'Deluxe', '2026-11-28', '%s', 2, %d, '%s', %.2f, '%s', true, '%s', 'Doe', 'jane@guest.example', '+90 212 555 01 02', %s, 100, 3.75, 26.67, 1, 24.5, 0.92, %s, 'iol', '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z')`,
				at, old, client, at, checkout, rooms, status, total, pick("USD", "SAR"), first, pick("NULL", "'High <floor>'"), sqlRooms),
			fmt.Sprintf(`INSERT INTO own_portal.booking_lines (booking_id, line_number, supplier_id, supplier_code, supplier_ref_id, status, supplier_reference_context, supplier_reference_context_key_version,
				is_active, cost, cost_currency, cost_sar, cost_to_sar_rate, cost_usd, cost_to_usd_rate, cost_eur, cost_to_eur_rate, created_at, updated_at)
				SELECT 'ABD-BKG-LINKED%04d', 1, id, code, 'SUP %d', '%s', %s, 1, %t, 80, 'USD', 300, 3.75, 80, 1, 73.6, 0.92, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z' FROM own_portal.suppliers WHERE code = 'iol'`,
				at, at, status, parityCancelState(t, r, rooms, total), status != "CANCELLED"),
		}
		switch r.Intn(12) {
		case 0:
			before = append(before, limits(agencies[user], pick("0", "10")))
		case 1:
			before = append(before, fmt.Sprintf(`INSERT INTO own_portal.booking_changes (change_id, client_id, status, old_itinerary_id, new_itinerary_id) VALUES ('PARITY-%d', '%s', '%s', '%d', '10999999999')`,
				at, client, pick("in_progress", "completed", "failed"), old))
		}

		var step *retailCaseStep
		var answer string
		for tries := 0; step == nil || step.Status != 201 && tries < 5; tries++ {
			who, id := user, "rq_unknown"
			if r.Intn(12) == 0 {
				who = others(user)
			}
			for range 5 {
				if quote(user, found.Search, choose(found, rooms)).Status == 200 {
					id = quotes[len(quotes)-1]
					break
				}
			}
			body := map[string]any{"quote_id": id}
			switch r.Intn(6) {
			case 0:
				body["special_requests"] = pick("Late <arrival> & quiet", " High floor\nplease ", "")
			case 1:
				body["special_requests"] = nil
			}
			was := last()
			step = send(who, "POST "+one+"/change", strings.NewReplacer(`\u003c`, "<", `\u003e`, ">").Replace(marshal(body)), before...)
			answer = raw
			keep(step)
			restore = `UPDATE own_portal.retail_agencies SET credit_limit = 100000000 WHERE id >= 9000000`
			if made := last(); made != was {
				kept(step, made)
			}
			before = nil
			if strings.Contains(step.Answer, "cannot be changed again") || strings.Contains(step.Answer, "can be changed") || strings.Contains(step.Answer, "the stay has ended") || strings.Contains(step.Answer, "must be a name") {
				break
			}
		}
		keep(send(user, "GET "+one, ""))
		if step.Status != 201 {
			return
		}
		var changed struct {
			Booking struct {
				ID         int64  `json:"id"`
				Status     string `json:"status"`
				Confirming bool   `json:"confirming"`
			} `json:"booking"`
		}
		must(json.Unmarshal([]byte(answer), &changed))
		stay := changed.Booking
		if r.Intn(5) == 0 {
			// It is over, or the hotel is still thinking.
			if quote(user, found.Search, choose(found, rooms)).Status == 200 {
				keep(send(user, "POST "+one+"/change", marshal(map[string]any{"quote_id": quotes[len(quotes)-1]})))
			}
		}
		if stay.Status == "confirmed" {
			return
		}
		show := func(before ...string) {
			keep(send(user, "GET "+one, "", before...))
			kept(send(user, fmt.Sprintf("GET /retail/v1/bookings/%d", stay.ID), ""), stay.ID)
		}
		if r.Intn(3) == 0 {
			pass()
			show()
		}
		outcomes := []string{"CONFIRMED", "CONFIRMED", "CONFIRMED", "CANCELLED"}
		if stay.Confirming {
			outcomes = []string{"CONFIRMED", "PENDING", "FAILED"}
		}
		outcome := outcomes[r.Intn(len(outcomes))]
		told := fmt.Sprintf(`UPDATE own_portal.bookings SET status = '%s' WHERE itinerary_id = (SELECT itinerary_id FROM own_portal.retail_bookings WHERE id = %d)`, outcome, stay.ID)
		if r.Intn(5) == 0 {
			// The client gives its booking back meanwhile.
			keep(send(user, "POST "+one+"/cancel", "{}"))
		}
		pass(told)
		show()
		if outcome == "PENDING" {
			pass(strings.Replace(told, "PENDING'", "CONFIRMED'", 1))
			show()
		}
	}

	// share sends the voucher of a booking to somebody and looks at its e-mails.
	share := func(user, booking int64) {
		one := fmt.Sprintf("/retail/v1/bookings/%d", booking)
		for range r.Intn(3) {
			body := map[string]any{"email": pick("jane@guest.example", " jane@guest.example ", "bounce@parity.example", "jane", "")}
			if r.Intn(2) == 0 {
				body["lang"] = pick("en", "tr", "", "de")
			}
			if r.Intn(2) == 0 {
				body["show_price"] = r.Intn(2) == 0
			}
			who := user
			if r.Intn(6) == 0 {
				who = others(user)
			}
			send(who, "POST "+one+"/voucher/share", marshal(body))
		}
		if r.Intn(2) == 0 {
			send(user, "GET "+one+"/notifications", "")
			send(others(user), "GET "+one+"/notifications", "")
		}
	}

	buyers := []int64{9000001, 9000002, 9000002, 9000003, 9000004, 9000005, 9000009, 9000010}
	if mails {
		sql(`UPDATE own_portal.retail_agencies SET contact_email = 'office@parity.example' WHERE id = 9000001`)
		// One of its admins has the same address.
		sql(`UPDATE own_portal.retail_agencies SET contact_email = ' USER5@parity.example ' WHERE id = 9000002`)
		sql(`UPDATE own_portal.retail_agencies SET contact_email = 'bounce@parity.example' WHERE id = 9000010`)
		sql(`INSERT INTO own_portal.retail_users (id, agency_id, email, full_name, password_hash, role, status, created_by)
			OVERRIDING SYSTEM VALUE SELECT 9000011, 9000003, 'gone@parity.example', full_name, password_hash, 'admin', 'disabled', 'setup' FROM own_portal.retail_users WHERE id = 9000001`)
	}
	if changes || mails {
		// A sales agent may book and not change.
		buyers = []int64{9000001, 9000003, 9000003, 9000005, 9000005, 9000007, 9000007, 9000010, 9000010, 9000002}
	}
	if linked {
		sql(`UPDATE own_portal.retail_agencies SET contact_email = 'office@parity.example' WHERE id = 9000001`)
		buyers = []int64{9000001, 9000001, 9000001, 9000001, 9000009, 9000010}
	}
	requests := slices.DeleteFunc(server.shop.Requests, func(request map[string]any) bool { return request["geo"] != nil })
	if len(requests) > searches {
		requests = requests[:searches]
	}
	for i, request := range requests {
		switch i {
		case 200:
			c = &retailCase{}
			cases = append(cases, c)
			set("default_markup_percent", "0")
			set("cancel_buffer_hours", "0")
		case 350:
			c = &retailCase{}
			cases = append(cases, c)
			set("default_markup_percent", "20")
			set("cancel_buffer_hours", "168")
		}
		user := buyers[r.Intn(len(buyers))]
		begin(user)
		in := form(request)
		step := send(user, "POST /retail/v1/searches", marshal(in))
		var found retailFound
		must(json.Unmarshal([]byte(raw), &found))
		step.Answer = ""
		if step.Status != 200 || len(found.Hotels) == 0 {
			// What ran before it is not in the recording, so it runs again before the next one.
			if step.Before != nil {
				restore = step.Before[0]
			}
			cases = cases[:len(cases)-1]
			continue
		}
		var party struct {
			Rooms       int   `json:"rooms"`
			Occupancies []any `json:"occupancies"`
		}
		must(json.Unmarshal([]byte(marshal(in)), &party))
		rooms := max(1, party.Rooms, len(party.Occupancies))
		if changes || mails || linked {
			// The passes have nothing to do with the cases before this one.
			sql(`UPDATE own_portal.retail_bookings SET cancel_replaced_on_confirm = FALSE, status = CASE WHEN status IN ('pending', 'on_request', 'cancel_review') THEN 'cancelled' ELSE status END WHERE id < %d AND agency_id >= 9000000`, last()+1)
		}
		if linked {
			changeClients(user, found, i, rooms)
			end()
			continue
		}
		if changes || mails && r.Intn(2) == 0 {
			change(user, found, rooms)
			if mails && last() > 9100000 {
				share(user, last())
			}
			end()
			continue
		}
		for range 1 + r.Intn(3) {
			ids := choose(found, rooms)
			var before []string
			if r.Intn(12) == 0 {
				chain := []int64{agencies[user], 9000001, 9000002}
				before = append(before, limits(chain[r.Intn(3)], pick("0", "10", "400")))
			}
			step := quote(user, found.Search, ids, before...)
			if before != nil {
				restore = `UPDATE own_portal.retail_agencies SET credit_limit = 100000000 WHERE id >= 9000000`
			}
			if step.Status != 200 {
				continue
			}
			id := quotes[len(quotes)-1]
			who := guest()
			switch r.Intn(14) {
			case 0:
				who = badGuest()
			case 1:
				book(others(user), id, who)
			}
			before = nil
			switch r.Intn(16) {
			case 0:
				before = append(before, limits(agencies[user], pick("0", "10")))
			case 1:
				before = append(before, limits(9000001, pick("0", "10")))
			}
			if mails && r.Intn(2) == 0 {
				// So little is left above the tenth that the booking takes it below.
				agency := pick(fmt.Sprint(agencies[user]), "9000001")
				before = []string{limits(agencies[user], fmt.Sprintf(`(SELECT coalesce(sum(amount), 0) / 9 + %s FROM own_portal.retail_ledger WHERE agency_id = %s)`, pick("100", "1000", "10000"), agency))}
			}
			step = book(user, id, who, before...)
			if before != nil {
				restore = `UPDATE own_portal.retail_agencies SET credit_limit = 100000000 WHERE id >= 9000000`
			}
			if r.Intn(10) == 0 {
				book(user, id, who)
			}
			if step.Booking == 0 {
				continue
			}
			booking := step.Booking
			one := fmt.Sprintf("GET /retail/v1/bookings/%d", booking)
			// The ids of the other service are not the same.
			platform := fmt.Sprintf(`WHERE itinerary_id = (SELECT itinerary_id FROM own_portal.retail_bookings WHERE id = %d)`, booking)
			var answer struct {
				Confirming bool   `json:"confirming"`
				Status     string `json:"status"`
			}
			if step.Status == 201 {
				must(json.Unmarshal([]byte(step.Answer), &answer))
			}
			if answer.Confirming {
				send(user, one, "")
				outcome := pick("CONFIRMED", "PENDING", "FAILED", "gone")
				after := fmt.Sprintf(`UPDATE own_portal.bookings SET status = '%s' %s`, outcome, platform)
				if outcome == "gone" {
					after = `UPDATE own_portal.bookings SET itinerary_id = 'gone ' || itinerary_id ` + platform
				}
				kept(send(user, one, "", after), booking)
				continue
			}
			if r.Intn(3) == 0 {
				send(others(user), one, "")
			}
			if step.Status != 201 {
				continue
			}
			if mails {
				if r.Intn(3) == 0 {
					pass(fmt.Sprintf(`UPDATE own_portal.bookings SET status = 'CONFIRMED' %s AND status = 'PENDING'`, platform))
				}
				share(user, booking)
				continue
			}
			if r.Intn(4) == 0 {
				who := guest()
				if r.Intn(4) == 0 {
					who = badGuest()
				}
				editor := user
				if r.Intn(3) == 0 {
					editor = others(user)
				}
				kept(send(editor, "PUT "+strings.TrimPrefix(one, "GET ")+"/guest", marshal(who)), booking)
			}
			if r.Intn(4) == 0 {
				var before []string
				switch n := r.Intn(6); n {
				case 0:
					before = append(before, `UPDATE own_portal.bookings SET hcn = ' HCN-1 ' `+platform)
				case 1:
					before = append(before, fmt.Sprintf(`INSERT INTO own_portal.retail_booking_invoices (booking_id, invoice_number, invoice_date, amount, currency, source, filename, content_type, data, uploaded_by, uploaded_at)
						VALUES (%d, 'INV-%d', '2027-04-01', 12.5, 'USD', 'manual_upload', 'a.pdf', 'application/pdf', 'abc', 'operator', '2027-05-02T10:00:00Z')`, booking, booking))
				case 2:
					before = append(before, fmt.Sprintf(`INSERT INTO own_portal.retail_operator_actions (action, agency_id, retail_booking_id, operator, organization_id) VALUES ('%s', %d, %d, 'operator', 1)`,
						pick("book", "cancel"), agencies[user], booking))
				case 3, 4:
					status := pick("cancelled", "cancel_review")
					before = append(before, fmt.Sprintf(`UPDATE own_portal.retail_bookings SET rooms = jsonb_set(rooms, '{0,status}', '"%s"'), agency_refund = 1.5 WHERE id = %d`, status, booking))
				case 5:
					before = append(before, fmt.Sprintf(`UPDATE own_portal.retail_bookings SET status = '%s', cancelled_at = '2027-05-02T10:00:00Z', cancelled_by = 'somebody', buffer_hours = 0 WHERE id = %d`,
						pick("cancelled", "cancelling", "cancel_review"), booking))
				}
				send(user, one, "", before...)
				send(others(user), one, "")
			}
		}
		if i%25 == 0 {
			sid := found.Search
			send(user, "POST /retail/v1/quotes", marshal(map[string]any{"search_id": sid, "offer_id": "x", "offer_ids": []string{"y"}}))
			send(user, "POST /retail/v1/quotes", marshal(map[string]any{"search_id": sid}))
			send(user, "POST /retail/v1/quotes", marshal(map[string]any{"search_id": sid, "offer_ids": []string{"nothing"}}))
			send(user, "POST /retail/v1/quotes", marshal(map[string]any{"search_id": "rs_unknown", "offer_id": "x"}))
			send(9000006, "POST /retail/v1/quotes", marshal(map[string]any{"search_id": sid, "offer_id": "x"}))
			send(9000006, "POST /retail/v1/bookings", marshal(map[string]any{"quote_id": "x", "guest": guest()}))
		}
		end()
	}

	begin(9000001)
	if mails {
		for _, target := range []string{"0", "x", "99999999"} {
			send(9000001, "GET /retail/v1/bookings/"+target+"/notifications", "")
			send(9000001, "POST /retail/v1/bookings/"+target+"/voucher/share", `{"email":"jane@guest.example"}`)
		}
		for _, body := range []string{"", "[]", `{"email":1}`, `{"mail":"jane@guest.example"}`} {
			send(9000001, "POST /retail/v1/bookings/99999999/voucher/share", body)
		}
	} else if linked {
		// What is refused before a quote is looked at is in bookings.jsonl.gz.
		send(9000001, "GET /retail/v1/api-bookings/x", "")
	} else if changes {
		for _, target := range []string{"0", "x", "99999999"} {
			send(9000001, "POST /retail/v1/bookings/"+target+"/change", `{"quote_id":"x"}`)
		}
		for _, body := range []string{"", "[]", `{"quote_id":1}`, `{"special_requests":1}`} {
			send(9000001, "POST /retail/v1/bookings/99999999/change", body)
		}
	} else {
		for _, user := range []int64{9000001, 9000002, 9000003, 9000004, 9000005, 9000006, 9000007, 9000008, 9000009, 9000010} {
			for _, query := range []string{"", "?limit=5&offset=3", "?status=failed&limit=3", "?status=confirmed&sort=checkin_asc&limit=7", "?q=jane&limit=4", "?q=%20yılm%20&limit=4", "?agency_id=9000003&limit=5", "?agency_id=9000010&limit=2",
				"?from=2027-06-03&to=2027-06-20&limit=4", "?sort=price", "?limit=201", "?limit=-1&offset=-1", "?q=mail.guest&status=on_request", "?agency_id=0&limit=1"} {
				send(user, "GET /retail/v1/bookings"+query, "")
			}
		}
		for _, target := range []string{"0", "x", "1", "99999999"} {
			send(9000001, "GET /retail/v1/bookings/"+target, "")
			send(9000001, "PUT /retail/v1/bookings/"+target+"/guest", marshal(guest()))
		}
	}

	to := strings.TrimPrefix(name, "retail_")
	if linked {
		to = "change"
	}
	file, err := os.Create(filepath.Join(goldens, name, to+".jsonl.gz"))
	must(err)
	defer file.Close()
	packed := gzip.NewWriter(file)
	defer packed.Close()
	lines, count, said := json.NewEncoder(packed), map[string]int{}, map[string]int{}
	for _, c := range cases {
		must(lines.Encode(c))
		for _, step := range c.Steps {
			method, target, _ := strings.Cut(step.Request, " ")
			target = regexp.MustCompile(`\d+|\?.*`).ReplaceAllString(target, "")
			count[fmt.Sprintf("%s %s %d", method, target, step.Status)]++
			var refusal struct {
				Error struct {
					Message string `json:"message"`
				} `json:"error"`
				Status string `json:"status"`
			}
			if json.Unmarshal([]byte(step.Answer), &refusal) == nil {
				said[strings.TrimSpace(fmt.Sprintf("%s %d %s%s", target, step.Status, refusal.Error.Message, refusal.Status))]++
			}
		}
	}
	for _, counts := range []map[string]int{count, said} {
		names := []string{}
		for name := range counts {
			names = append(names, name)
		}
		slices.Sort(names)
		for _, name := range names {
			t.Logf("%5d  %s", counts[name], name)
		}
	}
	t.Logf("%d cases", len(cases))
}

// parityCancelState is what a supplier does when a booking or some of its rooms are cancelled, sealed as SQL.
func parityCancelState(t *testing.T, r *rand.Rand, rooms int, total float64) string {
	amount := func(most float64) *float64 {
		v := math.Round(r.Float64()*most*100) / 100
		return &v
	}
	figures := func(total float64) search.ParityFigures {
		f := search.ParityFigures{Currency: "USD"}
		if r.Intn(6) > 0 {
			f.Refund = amount(total)
		}
		if r.Intn(3) == 0 {
			f.Penalty = amount(total)
		}
		return f
	}
	f, quote := figures(total), figures(total)
	each := &search.ParityRooms{}
	state := search.ParityCancels{Cancel: &f, Quote: &quote, Rooms: each}
	for at := range rooms {
		each.Figures, state.RoomsQuote = append(each.Figures, figures(total/float64(rooms))), append(state.RoomsQuote, figures(total/float64(rooms)))
		if rooms > 1 && r.Intn(12) == 0 {
			each.Error = "incomplete"
			each.Unknown = append(each.Unknown, at)
		}
	}
	if each.Error != "" {
		for at := range rooms {
			if !slices.Contains(each.Unknown, at) {
				each.Cancelled = append(each.Cancelled, at)
			}
		}
	}
	if r.Intn(15) == 0 {
		state.Cancel = &search.ParityFigures{Error: []string{"unavailable", "rejected", "ambiguous", "pending"}[r.Intn(4)]}
	}
	raw, err := json.Marshal(state)
	if err != nil {
		t.Fatal(err)
	}
	hidden, err := avail.ParitySeal(string(raw))
	if err != nil {
		t.Fatal(err)
	}
	return `'\x` + hex.EncodeToString(hidden) + "'"
}
