package server

// Bookings moved to another stay, and small wishes for them, over HTTP: what the partner is told, what the
// suppliers are asked and written, and every row that is left. The old booking is made up and written
// straight into the tables; the new one is searched, quoted and booked. Ids and moments are recorded as they
// were; the reader masks them on both sides.

import (
	"compress/gzip"
	"context"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"math/rand"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"

	"abeds/internal/avail"
	"abeds/internal/commerce"
	"abeds/internal/notify"
	"abeds/internal/search"
)

// changeCase is one old booking, a search for its new stay and what is done with both.
type changeCase struct {
	Key string `json:"key"`
	// Guarded is whether a change that costs the client money is refused.
	Guarded bool `json:"guarded,omitempty"`
	// Itinerary is that of the old booking, or nothing in test mode, where the first steps make it.
	Itinerary string        `json:"itinerary,omitempty"`
	Target    string        `json:"target,omitempty"`
	Search    string        `json:"search,omitempty"`
	Steps     []*changeStep `json:"steps"`
	// Sessions are those of the steps, as they are at the end.
	Sessions []map[string]any `json:"sessions"`
}

// changeStep is one request. <token n> stands for the token of the nth quote, <id n> for the nth itinerary
// or change request that an answer named; the old itinerary is the first.
type changeStep struct {
	// Before is SQL that runs first.
	Before []string `json:"before,omitempty"`
	// Key is who asks, when it is not the key of the case.
	Key     string `json:"key,omitempty"`
	Target  string `json:"target"`
	Request string `json:"request,omitempty"`

	Status int `json:"status"`
	// Session is the place of the step's session in Sessions.
	Session int              `json:"session"`
	Body    string           `json:"body"`
	Asked   []map[string]any `json:"asked,omitempty"`
	Mails   []map[string]any `json:"mails,omitempty"`
	Rows    json.RawMessage  `json:"rows,omitempty"`
}

// parityMails keeps what is sent. An address at refused.example is one the provider does not take.
type parityMails struct {
	sync.Mutex
	sent []map[string]any
}

func (*parityMails) Live() bool { return true }

func (m *parityMails) Send(_ context.Context, message notify.Message) (string, error) {
	m.Lock()
	defer m.Unlock()
	m.sent = append(m.sent, map[string]any{"to": message.To, "subject": message.Subject, "text": message.Text, "tag": message.Tag, "reply_to": message.ReplyTo})
	for _, to := range message.To {
		if strings.HasSuffix(to, "@refused.example") {
			return "", errors.New("mailgun: 400 made up <refusal>")
		}
	}
	return "<made-up@mg.example>", nil
}

var parityNamed = regexp.MustCompile(`\b(?:(?:TEST-)?10\d{9}|(?:ABD|TEST)-CRQ-[0-9A-F]{12})\b`)

func TestParityChange(t *testing.T) {
	dir, dsn := os.Getenv("CHANGE_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("CHANGE_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	ctx, r := context.Background(), rand.New(rand.NewSource(83))
	server := newParityServer(t, dsn)
	must, pool := server.must, server.pool
	mails := &parityMails{}
	server.bookings.SetChangeRequestMailer(mails, []string{"ops@abeds.example", "second@abeds.example"})
	script := func(name string) string {
		text, err := os.ReadFile(filepath.Join(dir, name))
		must(err)
		return string(text)
	}
	exec := func(sql string) {
		if _, err := pool.Exec(ctx, sql); err != nil {
			t.Fatalf("%v: %s", err, sql)
		}
	}
	rowsSQL, cleanSQL := script("rows.sql"), script("clean.sql")
	clean := func() {
		conn, err := pool.Acquire(ctx)
		must(err)
		defer conn.Release()
		// One connection, because the script has temporary tables.
		_, err = conn.Exec(ctx, cleanSQL)
		must(err)
	}
	clean()
	defer clean()

	var c *changeCase
	var cases []*changeCase
	var sessions, tokens, ids []string
	var steps []int
	place := func(id string) int {
		at := slices.Index(sessions, id)
		if at < 0 {
			at = len(sessions)
			sessions, steps = append(sessions, id), append(steps, 0)
		}
		steps[at]++
		for tries := 0; id != ""; tries++ {
			must(server.store.Sync(ctx))
			session, entries, err := server.store.GetSession(ctx, id)
			if err == nil && len(entries) > 0 && session.Steps == steps[at] {
				if last := entries[len(entries)-1]; last.Kind == "client_response" && last.Step == steps[at] {
					break
				}
			}
			if tries > 500 {
				t.Fatalf("step %d of session %s does not end: %v", steps[at], id, err)
			}
			time.Sleep(time.Millisecond)
		}
		return at
	}
	insert := func(text string) string {
		for i, token := range tokens {
			text = strings.ReplaceAll(text, fmt.Sprintf("<token %d>", i), token)
		}
		for i, id := range ids {
			text = strings.ReplaceAll(text, fmt.Sprintf("<id %d>", i), id)
		}
		return text
	}
	remove := func(text string) string {
		for i, token := range tokens {
			text = strings.ReplaceAll(text, token, fmt.Sprintf("<token %d>", i))
		}
		return named(text)
	}
	run := func(key, target, request string, before ...string) (*changeStep, string) {
		step := &changeStep{Before: before, Target: target, Request: named(request)}
		if key != c.Key {
			step.Key = key
		}
		c.Steps = append(c.Steps, step)
		for _, sql := range before {
			exec(insert(sql))
		}
		search.ParityAsked.List = nil
		mails.Lock()
		mails.sent = nil
		mails.Unlock()
		method, path, _ := strings.Cut(insert(target), " ")
		code, answer, headers := server.send(method, path, key, insert(request), "")
		step.Status, step.Body, step.Session = code, remove(answer), place(headers.Get("X-Abeds-Session"))
		if strings.HasSuffix(path, "/change-requests") && code == 202 {
			for tries := 0; ; tries++ {
				var waiting int
				must(pool.QueryRow(ctx, `SELECT count(*) FROM own_portal.booking_change_requests WHERE channel = 'email' AND coalesce(email_status, 'pending') = 'pending'`).Scan(&waiting))
				if waiting == 0 {
					break
				}
				if tries > 2000 {
					t.Fatal("an e-mail does not leave")
				}
				time.Sleep(time.Millisecond)
			}
		}
		mails.Lock()
		step.Mails = mails.sent
		mails.Unlock()
		step.Asked = search.ParityAsked.List
		var raw string
		must(pool.QueryRow(ctx, rowsSQL).Scan(&raw))
		step.Rows = json.RawMessage(remove(raw))
		return step, answer
	}
	do := func(key, target, request string, before ...string) *changeStep {
		step, answer := run(key, target, request, before...)
		for _, id := range parityNamed.FindAllString(answer, -1) {
			if !slices.Contains(ids, id) {
				ids = append(ids, id)
			}
		}
		return step
	}
	type quoted struct {
		Token    string  `json:"prebook_token"`
		Total    float64 `json:"total_rate"`
		Currency string  `json:"currency"`
	}
	// quote returns the place of its token, or -1.
	quote := func(key string, request map[string]any, before ...string) (int, quoted) {
		raw, err := json.Marshal(request)
		must(err)
		step, answer := run(key, "POST /client/v1/bookings/quote", string(raw), before...)
		step.Rows = nil
		var got quoted
		must(json.Unmarshal([]byte(answer), &got))
		if got.Token == "" {
			return -1, got
		}
		tokens = append(tokens, got.Token)
		return len(tokens) - 1, got
	}
	begin := func(key string) {
		c = &changeCase{Key: key}
		cases = append(cases, c)
		sessions, steps, tokens, ids = nil, nil, nil, nil
	}
	end := func() {
		for at, id := range sessions {
			if id == "" {
				c.Sessions = append(c.Sessions, nil)
				continue
			}
			session, entries, err := server.store.GetSession(ctx, id)
			must(err)
			links, err := server.store.Links(ctx, id)
			must(err)
			linked, notes := []string{}, []map[string]any{}
			for _, link := range links {
				linked = append(linked, link.Relation+" "+link.ItineraryID)
			}
			for _, entry := range entries {
				// What the search noted is recorded with the searches. Its session is the first one.
				if entry.Kind == "note" && (entry.Step > 1 || at > 0 || c.Search == "") {
					notes = append(notes, map[string]any{"step": entry.Step, "name": entry.Name, "status": entry.Status, "meta": entry.Meta})
				}
			}
			c.Sessions = append(c.Sessions, map[string]any{"kind": session.Kind, "status": session.Status, "itinerary_id": session.ItineraryID,
				"supplier_codes": session.SupplierCodes, "summary": session.Summary, "steps": session.Steps, "links": linked, "notes": notes})
		}
		clean()
	}

	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	text := func(v string) string { return "'" + strings.ReplaceAll(v, "'", "''") + "'" }
	encode := func(v any) string {
		raw, err := json.Marshal(v)
		must(err)
		return strings.NewReplacer(`\u003c`, "<", `\u003e`, ">").Replace(string(raw))
	}
	seal := func(state search.ParityCancels) string {
		raw, err := json.Marshal(state)
		must(err)
		hidden, err := avail.ParitySeal(string(raw))
		must(err)
		return `'\x` + hex.EncodeToString(hidden) + "'"
	}
	failures := []string{"unavailable", "rejected", "ambiguous", "pending", "not_supported", "offer_unavailable"}
	// state is what the supplier of a booking does with it.
	state := func(rooms int, currency string) string {
		figures := func(refund float64) search.ParityFigures {
			penalty := 0.0
			return search.ParityFigures{Refund: &refund, Penalty: &penalty, Currency: currency}
		}
		whole, one := figures(100), figures(30)
		s := search.ParityCancels{Cancel: &whole, Quote: &whole, Rooms: &search.ParityRooms{}}
		for range rooms {
			s.Rooms.Figures, s.RoomsQuote = append(s.Rooms.Figures, one), append(s.RoomsQuote, one)
		}
		switch r.Intn(8) {
		case 0, 1:
			failed := search.ParityFigures{Error: pick(failures...)}
			s.Cancel, s.Rooms = &failed, &search.ParityRooms{Error: pick(failures...)}
		case 2:
			failed := search.ParityFigures{Error: pick(failures...)}
			s.Quote = &failed
		case 3:
			penalty := 12.5
			s.Quote.Penalty = &penalty
		}
		if r.Intn(3) == 0 {
			s.Details = pick(append(failures, "offer_changed")...)
		}
		return seal(s)
	}
	guest := func() map[string]any {
		return map[string]any{"first_name": pick("Jane", "Ömer"), "last_name": pick("Roe", "Yılmaz"), "email": "other@guest.example", "phone": pick("", "+90 212 555 01 02")}
	}
	at := 0
	// old writes a booking for the property, sold for about what the new stay costs.
	old := func(key, property string, total float64, currency string) []string {
		at++
		c.Itinerary = fmt.Sprintf("10778%06d", 7919*at%1000000)
		ids = append(ids, c.Itinerary)
		id := text(fmt.Sprintf("ABD-BKG-PARITY%04d", at))
		client, first, last := text(key), "Jane", "Doe"
		if strings.HasPrefix(key, "portal:") {
			client, first, last = "NULL", "Test", "Test"
		}
		switch r.Intn(12) {
		case 0:
			client = pick("'key-another'", "NULL")
		case 1:
			currency = pick("EUR", "SAR", "XXX", "TRY")
		}
		total = float64(int(total*[]float64{0.5, 1, 1, 1, 1.4, 1.4, 2, 3}[r.Intn(8)]*100)) / 100
		if r.Intn(8) == 0 {
			total -= []float64{0.01, 0.004}[r.Intn(2)]
		}
		status := "CONFIRMED"
		switch r.Intn(12) {
		case 0:
			status = "PENDING"
		case 1:
			status = pick("CANCELLED", "HELD", "BOOKING", "FAILED")
		}
		rooms := []int{1, 1, 1, 2, 2, 3}[r.Intn(6)]
		var list []any
		isFree := r.Intn(3) > 0
		for index := range rooms {
			room := map[string]any{"room_index": index, "room_id": "r" + strconv.Itoa(index), "room_name": pick("Deluxe & Co", "Çift kişilik"), "adults": 2, "total_amount": float64(int(total*100)/rooms) / 100, "refundable": true}
			if isFree {
				room["refundability"], room["cancel_deadline"] = "refundable", "2090-01-01T00:00:00Z"
			} else if r.Intn(2) == 0 {
				room["refundable"], room["refundability"] = false, "non_refundable"
			} else {
				room["cancel_penalties"] = []any{map[string]any{"start": "2020-01-01T00:00:00Z", "percent": 20}}
			}
			if index > 0 && r.Intn(4) == 0 {
				room["status"], room["cancelled_at"], room["refund_amount"], room["penalty_amount"] = "CANCELLED", "2026-11-05T09:08:07Z", 20.25, 4.5
			}
			list = append(list, room)
		}
		document := "NULL"
		if r.Intn(5) > 0 {
			document = text(encode(list))
		}
		checkin, checkout := "2027-06-01", pick("2027-06-02", "2027-06-04")
		if r.Intn(10) == 0 {
			checkin, checkout = "2026-11-01", pick("2026-11-04", "2099-01-01")
		}
		phone, wishes, hcn := pick("NULL", "'+90 212 555 01 02'"), pick("NULL", "'High floor <please>'"), pick("NULL", "'HCN 7'")
		setup := []string{fmt.Sprintf(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, property_id, property_name, room_id, room_name, checkin_date, checkout_date, occupancy, room_count, status,
			total_amount, currency, refundable, customer_first_name, customer_last_name, customer_email, customer_phone, special_instructions, hcn, supplier_id, supplier_code, rooms, created_at, updated_at)
			SELECT %s, '%s', %s, %s, %s, 'r0', %s, '%s', '%s', 2, %d, '%s', %.4f, '%s', true, '%s', '%s', 'jane@guest.example', %s, %s, %s, id, code, %s, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z'
			FROM own_portal.suppliers WHERE code = 'expedia'`,
			id, c.Itinerary, client, text(property), pick("'Hotel <A>'", "''", "NULL"), pick("'Deluxe'", "NULL"), checkin, checkout, rooms, status, total, currency, first, last, phone, wishes, hcn, document)}
		lines := []int{1, 1, 1, 1, 1, 1, 1, 2, 0}[r.Intn(9)]
		for line := range lines {
			reference := text(fmt.Sprintf("SUP %d-%d", at, line))
			if r.Intn(15) == 0 {
				reference = pick("NULL", "''")
			}
			setup = append(setup, fmt.Sprintf(`INSERT INTO own_portal.booking_lines (booking_id, line_number, supplier_id, supplier_code, supplier_ref_id, hcn, status, supplier_reference_context, supplier_reference_context_key_version,
				is_active, cost, cost_currency, cost_sar, cost_to_sar_rate, cost_usd, cost_to_usd_rate, cost_eur, cost_to_eur_rate, created_at, updated_at)
				SELECT %s, %d, id, code, %s, %s, '%s', %s, 1, %t, 80, 'USD', 300, 3.75, 80, 1, 73.6, 0.92, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z' FROM own_portal.suppliers WHERE code = '%s'`,
				id, line+1, reference, pick("NULL", "'LINE 9'"), map[bool]string{true: status, false: "CONFIRMED"}[status == "CONFIRMED" || status == "PENDING" || status == "CANCELLED" || status == "BOOKING" || status == "FAILED"],
				state(rooms, currency), status != "CANCELLED", pick("expedia", "expedia", "expedia", "iol", "juniper", "hyperguest")))
		}
		if r.Intn(2) == 0 && strings.HasPrefix(key, "key-") {
			setup = append(setup, fmt.Sprintf(`INSERT INTO own_portal.partner_webhook_subscriptions (client_id, url, events, test_mode, secret_ciphertext, secret_nonce)
				VALUES ('%s', 'https://partner.example/hook', %s, false, '\x00', '\x00')`, key, pick("NULL", "NULL", "NULL", "ARRAY['booking.change_request.updated']", "ARRAY['booking.updated']", "ARRAY['booking.cancelled']")))
		}
		switch r.Intn(5) {
		case 0, 1:
			setup = append(setup, fmt.Sprintf(`UPDATE own_portal.supplier_adapter_profiles SET configuration = configuration || '{"change_request_email": "%s"}'`,
				pick(" hotel@supplier.example ", "hotel@supplier.example", "OPS@abeds.example", "hotel@refused.example", " ")))
		case 2:
			setup = append(setup, fmt.Sprintf(`UPDATE own_portal.supplier_adapter_profiles SET configuration = configuration || '{"change_request_email": "hotel@supplier.example", "change_request_online": %s}'`, pick("false", "false", "true", `"no"`)))
		}
		if r.Intn(15) == 0 {
			from, to := c.Itinerary, "10999999999"
			if r.Intn(2) == 0 {
				from, to = to, from
			}
			setup = append(setup, fmt.Sprintf(`INSERT INTO own_portal.booking_changes (change_id, client_id, status, old_itinerary_id, new_itinerary_id, created_at, completed_at) VALUES ('PARITY-%d', %s, '%s', '%s', '%s', '2026-11-05T09:08:07Z', %s)`,
				at, map[bool]string{true: "''", false: client}[client == "NULL"], pick("in_progress", "completed", "new_booked_old_cancel_unknown", "failed", "awaiting_new_confirmation", "awaiting_new_confirmation"), from, to, pick("NULL", "'2026-11-05T10:00:00Z'")))
		}
		return setup
	}
	path := func(n int, rest string) string {
		return fmt.Sprintf("/client/v1/bookings/<id %d>%s", n, rest)
	}
	// wish is a change request, good or not.
	long := func(n int) string { return strings.Repeat("ş", n) }
	wish := func() string {
		fields := map[string]any{}
		switch r.Intn(3) {
		case 0:
			fields["type"], fields["guest"] = "guest_name", map[string]any{"first_name": pick("Ayşe", " Mary Ann ", "O'Neil"), "last_name": pick("Kaya", "van der Berg")}
		case 1:
			fields["type"], fields["special_request"] = pick("special_request", " special_request "), pick("Late <arrival> & quiet", " High floor\nplease ", "çok\tsessiz")
		case 2:
			fields["type"], fields["message"] = "other", pick("Please add a cot", " line one\r\nline two ")
		}
		if r.Intn(3) == 0 {
			fields["message"] = pick("For the grandmother", " ", "Q & A <b>")
		}
		if r.Intn(2) == 0 {
			fields["room_index"] = pick2(r, 0, 0, 0, 1, 2, 7)
		}
		if r.Intn(4) == 0 {
			switch r.Intn(12) {
			case 0:
				fields["type"] = pick("", "GUEST_NAME", "refund")
			case 1:
				fields["guest"] = map[string]any{"first_name": pick("", " ", "J0hn", "A\nB", long(100), long(101), "٣", "Jane"), "last_name": pick("Doe", "", "J0hn", long(101))}
			case 2:
				delete(fields, "guest")
			case 3:
				fields["special_request"] = pick("", " ", "a\x01b", long(2000), long(2001), "a\u0085b")
			case 4:
				delete(fields, "special_request")
			case 5:
				fields["message"] = pick("", "\x07", long(2000), long(2001))
			case 6:
				delete(fields, "message")
			case 7:
				fields["room_index"] = pick2(r, -1, 99)
			case 8:
				fields["guest"], fields["special_request"] = nil, nil
			case 9:
				fields["guest"] = map[string]any{}
			case 10:
				fields["special_request"] = "again"
			case 11:
				fields["message"], fields["room_index"] = nil, nil
			}
		}
		return encode(fields)
	}
	// change is the body of a change, or of its preview.
	change := func(n int, isPreview bool) string {
		token := fmt.Sprintf("<token %d>", n)
		fields := map[string]any{pick("prebook_token", "prebook_token", "hold_token"): token}
		switch r.Intn(24) {
		case 0:
			fields["prebook_token"], fields["hold_token"] = token, token
		case 1:
			fields["prebook_token"], fields["hold_token"] = token, "another"
		case 2:
			fields = map[string]any{pick("prebook_token", "hold_token"): pick("", " ", "unknown", strings.Repeat("0", 64), "TEST-HOLD-0123")}
		}
		if !isPreview {
			if r.Intn(3) == 0 {
				fields["guest"] = guest()
			}
			if r.Intn(4) == 0 {
				fields["special_instructions"] = pick("", "Quiet <please>", " x ")
			}
			if r.Intn(6) == 0 {
				fields["rooms"] = []any{map[string]any{"room_index": pick2(r, 0, 0, 0, 1, -1), "guests": []any{map[string]any{"first_name": pick("Ali", "Ali", "J0hn", ""), "last_name": "Kaya"}}}}
			}
			if r.Intn(25) == 0 {
				fields["guest"] = map[string]any{"first_name": pick("", "J0hn"), "last_name": "Doe", "email": pick("jane", "jane@guest.example")}
			}
		}
		return encode(fields)
	}
	resealed := func() string {
		return fmt.Sprintf(`UPDATE own_portal.booking_lines SET supplier_reference_context = %s WHERE booking_id IN (SELECT booking_id FROM own_portal.bookings WHERE client_id LIKE 'key-%%' OR created_at > now() - interval '1 hour')`, state(4, "USD"))
	}
	hashed := func(n int) string { return fmt.Sprintf("sha256(convert_to('<token %d>', 'UTF8'))", n) }
	// follow does some of what a partner can do with a booking and a quote.
	follow := func(key string, n int, again func(string) int, setup []string) {
		isChanged := false
		for range 2 + r.Intn(5) {
			who, target := key, r.Intn(max(len(ids), 1))
			if strings.Contains(ids[target], "-CRQ-") {
				target = 0
			}
			if r.Intn(25) == 0 {
				who = pick("key-free", "key-some", "key-test", "portal:operator", "portal:viewer")
			}
			before := setup
			setup = nil
			if isChanged {
				before = append(before, resealed())
			}
			switch r.Intn(16) {
			case 0, 1, 2, 3:
				do(who, "POST "+path(target, "/changes/preview"), change(n, true), before...)
			case 4, 5, 6, 7:
				if isChanged && r.Intn(3) > 0 {
					if next := again(key); next >= 0 {
						n = next
					}
				}
				if r.Intn(12) == 0 {
					before = append(before, "UPDATE own_portal.live_offer_holds SET "+pick("expires_at = now() - interval '1 second'", "claimed_at = now() - interval '1 second'", "checkin_date = '2024-02-29'",
						"canonical_hotel_id = (SELECT min(hotel_id) FROM own_portal.hotel_members)", "confirmation = 'on_request'", "currency = 'XXX'")+" WHERE token_hash = "+hashed(n))
				}
				do(who, "POST "+path(target, "/changes"), change(n, false), before...)
				isChanged = true
			case 8, 9, 10, 11:
				do(who, "POST "+path(target, "/change-requests"), wish(), before...)
			case 12:
				do(who, "GET "+path(target, "/changes"), "", before...)
			case 13:
				do(who, "GET "+path(target, "/change-requests"), "", before...)
				for at, id := range ids {
					if strings.Contains(id, "-CRQ-") && r.Intn(2) == 0 {
						do(who, "GET "+path(target, fmt.Sprintf("/change-requests/<id %d>", at)), "")
					}
				}
			case 14:
				do(who, "GET "+path(target, ""), "", before...)
			case 15:
				do(who, "DELETE "+path(target, pick("", "", "?room_indexes=0")), "", before...)
				isChanged = true
			}
		}
	}

	requests := slices.Clip(server.shop.Requests[150:])
	rows, err := pool.Query(ctx, `SELECT array_agg(hotel_id) FROM (SELECT m.hotel_id, s.code, row_number() OVER (PARTITION BY s.code ORDER BY md5(m.hotel_id)) AS place
		FROM own_portal.hotel_members m JOIN own_portal.properties p USING (property_id) JOIN own_portal.suppliers s ON s.id = p.supplier_id WHERE s.code IN ('hyperguest', 'iol', 'expedia')) h
		WHERE place <= 120 GROUP BY place % 60 ORDER BY place % 60`)
	must(err)
	for rows.Next() {
		var hotels []string
		must(rows.Scan(&hotels))
		in := time.Date(2027, 6, 1+r.Intn(20), 0, 0, 0, 0, time.UTC)
		requests = append(requests, map[string]any{"property_ids": hotels, "checkin": in.Format("2006-01-02"), "checkout": in.AddDate(0, 0, 1+r.Intn(4)).Format("2006-01-02")})
	}
	must(rows.Err())
	member := func(sql string, argument string) string {
		var property string
		if err := pool.QueryRow(ctx, sql, argument).Scan(&property); err != nil {
			return "made-up"
		}
		return property
	}
	for _, guarded := range []bool{false, true} {
		server.bookings.SetChangeGuard(guarded)
		for i, request := range requests {
			key := []string{"key-free", "key-free", "key-some", "key-some", "key-test", "portal:operator"}[r.Intn(6)]
			request["limit"], request["offset"], request["show_best_rate_only"] = 1+r.Intn(4), 0, false
			if i%4 == 0 {
				delete(request, "occupancy")
				delete(request, "rooms")
				delete(request, "children_ages")
				request["occupancies"] = []any{map[string]any{"adults": 2}, map[string]any{"adults": 1 + r.Intn(3), "children_ages": []int{3, 9}}}
			}
			raw, err := json.Marshal(request)
			must(err)
			target := "/client/v1/search/by-location"
			if _, ok := request["property_ids"]; ok {
				target = "/client/v1/search/by-property"
			}
			for range 2 {
				begin(key)
				c.Guarded, c.Target, c.Search = guarded, target, string(raw)
				_, answer, headers := server.post(target, key, c.Search, "")
				place(headers.Get("X-Abeds-Session"))
				type found struct {
					id string
					commerce.LiveOffer
				}
				var offers []found
				seen := map[string]bool{}
				for _, id := range parityID.FindAllString(answer, -1) {
					offer, err := search.ParityOffers.ResolveLiveOffer(ctx, key, id)
					if err == nil && !seen[id] {
						seen[id] = true
						offers = append(offers, found{id, offer})
					}
				}
				if len(offers) == 0 {
					cases = cases[:len(cases)-1]
					break
				}
				o := offers[r.Intn(len(offers))]
				offer := func() map[string]any {
					if rooms := o.Identity.PartySize(); len(o.Identity.RoomIndexes) > 0 && rooms > 1 {
						ids := make([]string, rooms)
						for _, other := range offers {
							if at := other.Identity.RoomIndexes; len(at) > 0 && other.SupplierCode == o.SupplierCode && other.Identity.PropertyID == o.Identity.PropertyID && (ids[at[0]] == "" || r.Intn(2) == 0) {
								ids[at[0]] = other.id
							}
						}
						return map[string]any{"rate_ids": ids}
					}
					return map[string]any{"rate_id": o.id}
				}
				n, stay := quote(key, offer())
				if n < 0 {
					cases = cases[:len(cases)-1]
					clean()
					continue
				}
				again := func(key string) int {
					n, _ := quote(key, offer())
					return n
				}
				if key == "key-test" && r.Intn(4) > 0 {
					// The old booking of a test key is one it has made, and is remembered.
					do(key, "POST /client/v1/bookings", fmt.Sprintf(`{"prebook_token":"<token %d>","guest":{"first_name":"Test","last_name":"Test","email":"jane@guest.example"},"special_instructions":"Quiet"}`, n))
					if len(ids) > 0 {
						if n = again(key); n >= 0 {
							follow(key, n, again, nil)
						}
					}
					end()
					continue
				}
				property := o.Identity.PropertyID
				switch r.Intn(10) {
				case 0, 1:
					property = member(`SELECT o.property_id FROM own_portal.hotel_members m JOIN own_portal.hotel_members o USING (hotel_id) WHERE m.property_id = $1 AND o.property_id <> m.property_id ORDER BY o.property_id LIMIT 1`, property)
				case 2:
					property = member(`SELECT hotel_id FROM own_portal.hotel_members WHERE property_id = $1`, property)
				case 3:
					property = member(`SELECT property_id FROM own_portal.hotel_members WHERE property_id > $1 ORDER BY property_id LIMIT 1`, property)
				case 4:
					property = pick("made-up", "", " "+property+" ")
				}
				follow(key, n, again, old(key, property, stay.Total, stay.Currency))
				end()
			}
		}
	}
	server.bookings.SetChangeGuard(false)

	// What is wrong before anything is looked at, and what is nobody's booking.
	for _, key := range []string{"key-free", "key-test", "portal:operator"} {
		begin(key)
		exists := old(key, "made-up", 100, "USD")
		for i, body := range []string{"", " ", "null", "[]", "{", "{}", `"text"`, `{"prebook_token":7}`, `{"guest":"x"}`, `{"guest":null}`, `{"rooms":{}}`, `{"rooms":null}`, `{"type":5}`, `{"room_index":"0"}`,
			`{"room_index":1.5}`, `{"type":"other","message":"x"}`, `{"type":"other","message":"x","room_index":null}`, `{"type":"guest_name","guest":{"first_name":"A","last_name":5}}`, `{"special_instructions":7}`} {
			for _, rest := range []string{"/changes", "/changes/preview", "/change-requests"} {
				before := []string(nil)
				if i == 0 && rest == "/changes" {
					before = exists
				}
				do(key, "POST "+path(0, rest), body, before...)
			}
		}
		for _, itinerary := range []string{"unknown", "TEST-abc", "TEST-10123456789", "%2010999999999%20", "10999999999", "%20"} {
			for _, rest := range []string{"/changes", "/change-requests", "/change-requests/ABD-CRQ-0123456789AB", "/change-requests/%20x%20"} {
				do(key, "GET /client/v1/bookings/"+itinerary+rest, "")
			}
			do(key, "POST /client/v1/bookings/"+itinerary+"/changes", `{"prebook_token":"x"}`)
			do(key, "POST /client/v1/bookings/"+itinerary+"/changes/preview", `{"hold_token":"x"}`)
			do(key, "POST /client/v1/bookings/"+itinerary+"/change-requests", `{"type":"other","message":"x"}`)
		}
		for _, target := range []string{"GET " + path(0, "/changes/preview"), "PUT " + path(0, "/changes"), "DELETE " + path(0, "/change-requests"), "GET /api/v1/bookings/<id 0>/changes", "POST /api/v1/bookings/<id 0>/change-requests", "GET " + path(0, "/change-requests/")} {
			do(key, target, "")
		}
		end()
	}

	file, err := os.Create(filepath.Join(dir, "changes.jsonl.gz"))
	must(err)
	defer file.Close()
	zip, _ := gzip.NewWriterLevel(file, gzip.BestCompression)
	defer zip.Close()
	out := json.NewEncoder(zip)
	out.SetEscapeHTML(false)
	counts, total := map[string]int{}, 0
	message := regexp.MustCompile(`"message": ?"((?:[^"\\]|\\.)*)"`)
	status := regexp.MustCompile(`"kind":"rebook","status":"(\w+)"`)
	for _, c := range cases {
		for _, step := range c.Steps {
			total++
			if step.Target == "POST /client/v1/bookings/quote" {
				continue
			}
			said := ""
			if found := message.FindAllStringSubmatch(step.Body, -1); found != nil {
				said = found[len(found)-1][1]
			}
			if found := status.FindStringSubmatch(step.Body); found != nil {
				said = found[1]
			}
			said = regexp.MustCompile(`<[^>]*>|[0-9A-F.-]*[0-9]+[0-9A-F.]*`).ReplaceAllString(said, "#")
			_, rest, _ := strings.Cut(step.Target, " ")
			rest = regexp.MustCompile(`^.*?/bookings(?:/[^/?]*)?`).ReplaceAllString(rest, "")
			counts[fmt.Sprintf("%-22.22s %3d %.120s", strings.Fields(step.Target)[0]+rest, step.Status, said)]++
		}
		must(out.Encode(c))
	}
	names := []string{}
	for said := range counts {
		names = append(names, said)
	}
	slices.Sort(names)
	for _, said := range names {
		t.Logf("%5d  %s", counts[said], said)
	}
	t.Logf("%d cases, %d steps", len(cases), total)
}
