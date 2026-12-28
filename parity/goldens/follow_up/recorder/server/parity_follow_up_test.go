package server

// The work that no request carries: creates whose answer never came, creates that failed while the supplier may
// have booked, and changes that waited for a hotel. The rows are made up and written straight into the tables,
// at ages that decide what is due; then one pass runs. What a lookup finds is written in the state of the line:
// see internal/search/parity_made_up_cancel.go.

import (
	"compress/gzip"
	"context"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"math/rand"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"

	"abeds/internal/avail"
	"abeds/internal/search"
	"abeds/internal/sessionlog"
)

// followStory is some rows and the passes over them.
type followStory struct {
	// Guarded is whether a change that costs the client money is refused.
	Guarded bool          `json:"guarded,omitempty"`
	Setup   []string      `json:"setup"`
	Steps   []*followStep `json:"steps"`
	// Session is the one of <session>, after everything. Its first step is a create that failed.
	Session map[string]any `json:"session,omitempty"`
}

type followStep struct {
	// Before is SQL that runs first.
	Before []string `json:"before,omitempty"`
	// Do is "open", or "rest" for the failed creates and the changes.
	Do    string           `json:"do"`
	Asked []map[string]any `json:"asked,omitempty"`
	Rows  json.RawMessage  `json:"rows"`
}

func TestParityFollowUp(t *testing.T) {
	dir, dsn := os.Getenv("FOLLOW_UP_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("FOLLOW_UP_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	ctx, r := context.Background(), rand.New(rand.NewSource(97))
	server := newParityServer(t, dsn)
	must, pool := server.must, server.pool
	server.bookings.SetUnknownCreateSessionResumer(func(ctx context.Context, id string) (context.Context, func(error)) {
		recorder, resumed, ok := sessionlog.Resume(ctx, server.store, id)
		if !ok {
			return ctx, func(error) {}
		}
		return resumed, func(err error) { recorder.Finish(0, err) }
	})
	script := func(name string) string {
		raw, err := os.ReadFile(filepath.Join(dir, name))
		must(err)
		return string(raw)
	}
	cleanSQL, rowsSQL := script("clean.sql"), script("rows.sql")
	exec := func(sql string) {
		if _, err := pool.Exec(ctx, sql); err != nil {
			t.Fatalf("%v: %s", err, sql)
		}
	}
	exec(cleanSQL)
	defer exec(cleanSQL)

	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	chance := func(one, of int) bool { return r.Intn(of) < one }
	text := func(v string) string { return "'" + strings.ReplaceAll(v, "'", "''") + "'" }
	seal := func(state any) string {
		raw, err := json.Marshal(state)
		must(err)
		hidden, err := avail.ParitySeal(string(raw))
		must(err)
		return `'\x` + hex.EncodeToString(hidden) + "'"
	}
	ago := func(seconds int) string { return fmt.Sprintf("now() - interval '%d seconds'", seconds) }

	var story *followStory
	var stories []*followStory
	setup := func(sql string, values ...any) {
		if len(values) > 0 {
			sql = fmt.Sprintf(sql, values...)
		}
		story.Setup = append(story.Setup, sql)
	}
	hasSession := func() bool {
		return slices.ContainsFunc(story.Setup, func(sql string) bool { return strings.Contains(sql, "<session>") })
	}
	places := 0
	next := func() (place int, booking, itinerary string) {
		places++
		return places, fmt.Sprintf("ABD-BKG-PARITY%05d", places), fmt.Sprintf("10767%06d", 7919*places%1000000)
	}

	// found is what a supplier has for an attempt that was sold for total.
	found := func(total float64, currency string) *search.ParityFound {
		switch r.Intn(10) {
		case 0, 1:
			return &search.ParityFound{Error: pick("unavailable", "ambiguous", "rejected", "pending", "not_supported")}
		case 2, 3:
			return &search.ParityFound{Missing: true}
		case 4:
			return &search.ParityFound{Status: pick("rejected", "failed", "cancelled"), SupplierStatus: pick("", "XX", "Kapalı & <gone>")}
		}
		f := &search.ParityFound{Status: pick("confirmed", "confirmed", "confirmed", "pending", "on_request", "pending_payment", "unknown"),
			SupplierStatus: pick("", "OK", "Booked & <paid>", "ein neues Wort für etwas, das länger ist als die Spalte, in der es steht: äöü"), HCN: pick("", "", " HCN 7 ", "HCN 8")}
		if chance(3, 4) {
			f.Total, f.Currency = float64(int(total*[]float64{0.8, 0.8, 0.9, 1, 1.07, 1.3}[r.Intn(6)]*100))/100, pick(currency, currency, currency, strings.ToLower(currency), "GBP", "")
		}
		switch r.Intn(10) {
		case 0:
			f.ID, f.State = "NEW-1", `{"new":true}`
		case 1:
			f.ID = "NEW-2"
		case 2:
			f.State = `{"new":true}`
		case 3:
			f.Silent = true
		}
		return f
	}

	type attempt struct {
		status, check, next, created, unknown, attempts, client, session string
	}
	// write makes up an attempt with its hold and its line, and says how the booking is named.
	write := func(a attempt) (booking, itinerary string) {
		at, booking, itinerary := next()
		id, currency := text(booking), pick("USD", "USD", "EUR", "SAR")
		total := 100 + float64(r.Intn(40000))/100
		supplier := pick("expedia", "expedia", "iol", "iol", "hyperguest", "juniper", "juniper_uat")
		account := "NULL"
		switch {
		case supplier == "iol" && chance(1, 3):
			account = pick("7", "8")
		case supplier == "expedia" && chance(1, 3):
			account = pick("4", "5", "6")
		}
		claimed, consumed := "now()", "NULL"
		if a.check == "'confirming'" {
			switch r.Intn(12) {
			case 0:
				consumed = "now()"
			case 1:
				claimed = "NULL"
			}
		}
		price := func(factors ...float64) string {
			f := factors[r.Intn(len(factors))]
			if f == 0 {
				return "NULL"
			}
			return fmt.Sprintf("%.4f", total*f)
		}
		setup(`INSERT INTO own_portal.live_offer_holds (organization_id, token_hash, client_id, supplier_id, supplier_code, supplier_account_id, canonical_hotel_id, property_id, room_id, rate_id, checkin_date, checkout_date,
			occupancy, currency, total_amount, searched_total_amount, supplier_total_amount, refundable, confirmation, supplier_context, context_key_version, expires_at, claimed_at, consumed_at)
			SELECT s.organization_id, '\x%08x', 'parity', s.id, s.code, %s, p.hotel_id, p.property_id, 'r0', 'rate', '2027-06-01', '2027-06-03', '{"total": 2, "rooms": [{"adults": 2}]}', '%s', %.4f, %s, %s, true, 'instant', '\x00', 1, now() + interval '1 hour', %s, %s
			FROM own_portal.suppliers s, (SELECT hotel_id, primary_property_id AS property_id FROM own_portal.hotels WHERE primary_property_id IS NOT NULL ORDER BY hotel_id LIMIT 1) p WHERE s.code = '%s'`,
			at, account, currency, total, price(0, 0.95, 1), price(0, 0.9, 1, 1.05), claimed, consumed, supplier)
		reservation := "NULL"
		if a.status == "BOOKING" && chance(1, 2) {
			setup(`INSERT INTO own_portal.client_credit_reservations (client_id, amount_usd, expires_at) SELECT min(id), 26.6712, now() + interval '1 hour' FROM own_portal.clients`)
			reservation = "(SELECT max(id) FROM own_portal.client_credit_reservations)"
			if chance(1, 6) {
				reservation = "987654321"
			}
		}
		reference := "NULL"
		if a.client != "NULL" && chance(1, 2) {
			reference = text(fmt.Sprintf("REF %d", at))
		}
		key := pick("'key-of-"+booking+"'", "'key-of-"+booking+"'", "'key-of-"+booking+"'", "NULL")
		setup(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, client_reference, property_id, property_name, room_id, room_name, rate_plan_id, checkin_date, checkout_date, occupancy, room_count, status,
			total_amount, currency, refundable, customer_first_name, customer_last_name, customer_email, hcn, supplier_id, supplier_code, rooms, create_hold_id, create_idempotency_key, supplier_lookup_key, request_session_id,
			supplier_check, supplier_check_next_at, supplier_check_attempts, create_unknown_at, create_credit_reservation_id, created_at, updated_at)
			SELECT %s, '%s', %s, %s, 'made-up', 'Hotel <A>', 'r0', 'Deluxe & Co', 'rate', '2027-06-01', '2027-06-03', 2, 1, '%s', %.2f, '%s', true, 'Jane', 'Doe', 'jane@guest.example', '', id, code,
			'[{"room_index": 0, "room_id": "r0", "adults": 2, "total_amount": %.2f, "refundable": true}]', %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, '2026-09-02T08:00:00Z' FROM own_portal.suppliers WHERE code = '%s'`,
			id, itinerary, a.client, reference, a.status, total, currency, total, fmt.Sprintf(`(SELECT id FROM own_portal.live_offer_holds WHERE token_hash = '\x%08x')`, at), key, pick("'LOOK "+booking+"'", "'LOOK "+booking+"'", "NULL"), a.session,
			a.check, a.next, a.attempts, a.unknown, reservation, a.created, supplier)

		state, name, version := seal(search.ParityCancels{Retrieve: found(total, currency)}), text(fmt.Sprintf("SUP %d", at)), "1"
		switch r.Intn(16) {
		case 0, 1:
			state, name, version = "NULL", "NULL", "NULL"
		case 2:
			name = pick("NULL", "''")
		case 3:
			state, version = "NULL", "NULL"
		}
		if a.unknown == "NULL" && a.status == "BOOKING" && chance(3, 4) {
			state, name, version = "NULL", "NULL", "NULL"
		}
		change, amount := "NULL", "NULL"
		if a.unknown != "NULL" && chance(5, 6) {
			confirmed := total * []float64{0.8, 0.95, 1}[r.Intn(3)]
			amount = fmt.Sprintf("%.4f", confirmed)
			if chance(5, 6) {
				change = text(fmt.Sprintf(`{"currency":"%s","sale":%.2f,"book_revalidated":%.2f}`, currency, total, confirmed))
			}
		}
		status := a.status
		if a.check == "'confirming'" && chance(1, 25) {
			// A line that is not open keeps its reference in Go and gets the answered one here.
			status, state, version = "FAILED", seal(search.ParityCancels{Retrieve: &search.ParityFound{Status: "confirmed", Total: total, Currency: currency}}), "1"
		}
		setup(`INSERT INTO own_portal.booking_lines (booking_id, line_number, supplier_id, supplier_code, supplier_account_id, supplier_ref_id, status, supplier_reference_context, supplier_reference_context_key_version, is_active,
			supplier_amount, price_change, cost, cost_currency, cost_sar, cost_to_sar_rate, cost_usd, cost_to_usd_rate, cost_eur, cost_to_eur_rate, created_at, updated_at)
			SELECT %s, 1, id, code, %s, %s, '%s', %s, %s, false, %s, %s, 80, 'USD', 300, 3.75, 80, 1, 73.6, 0.92, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z' FROM own_portal.suppliers WHERE code = '%s'`,
			id, account, name, status, state, version, amount, change, supplier)
		return booking, itinerary
	}
	client := func() string {
		return pick("'key-free'", "'key-free'", "'key-some'", "'key-some'", "NULL", "'retail:agency:777'")
	}
	open := func() attempt {
		a := attempt{status: "BOOKING", check: "'confirming'", next: ago(r.Intn(3) * 5), attempts: "1", client: client(), session: "NULL"}
		if chance(1, 12) {
			a.next = "now() + interval '20 seconds'"
		}
		age := []int{45, 45, 50, 60, 80, 85, 95, 95, 100, 120, 300, 7200}[r.Intn(12)]
		a.unknown, a.created = ago(age), ago(age+10)
		if age >= 95 {
			a.attempts = "2"
		}
		if chance(1, 8) {
			a.unknown, a.created, a.attempts = "NULL", ago([]int{100, 150, 160, 400}[r.Intn(4)]), "0"
		}
		// One attempt at most, because several are looked up in any order.
		if chance(1, 5) && !hasSession() {
			a.session = "'<session>'"
		}
		return a
	}
	failed := func() attempt {
		return attempt{status: "FAILED", check: "'pending'", next: pick("NULL", ago(5), ago(5), ago(600), "now() + interval '20 seconds'"), created: ago(900), unknown: pick("NULL", "NULL", ago(800)),
			attempts: fmt.Sprint([]int{0, 0, 1, 2, 3, 4, 5, 5, 6}[r.Intn(9)]), client: client(), session: "NULL"}
	}
	abandoned := func() attempt {
		return attempt{status: "BOOKING", check: "NULL", next: "NULL", created: ago([]int{590, 610, 700, 90000}[r.Intn(4)]), unknown: "NULL", attempts: "0", client: client(), session: "NULL"}
	}

	// change makes up two bookings and the change between them.
	change := func() {
		at, old, oldItinerary := next()
		owner := client()
		total, currency := 100+float64(r.Intn(40000))/100, pick("USD", "USD", "EUR", "SAR")
		rooms := []int{1, 1, 1, 2, 2}[r.Intn(5)]
		figures := func() *search.ParityFigures {
			f := &search.ParityFigures{Currency: "USD"}
			refund, penalty := float64(r.Intn(20000))/100, float64(r.Intn(3))*5
			f.Refund, f.Penalty = &refund, &penalty
			return f
		}
		state := search.ParityCancels{Cancel: figures(), Quote: figures(), Rooms: &search.ParityRooms{}}
		for range rooms {
			state.Rooms.Figures, state.RoomsQuote = append(state.Rooms.Figures, *figures()), append(state.RoomsQuote, *figures())
		}
		switch r.Intn(7) {
		case 0:
			state.Cancel = &search.ParityFigures{Error: pick("unavailable", "rejected", "ambiguous", "pending")}
			state.Rooms = &search.ParityRooms{Error: pick("unavailable", "rejected", "ambiguous", "partial_not_allowed")}
		case 1:
			state.Quote = &search.ParityFigures{Error: pick("unavailable", "rejected")}
			state.RoomsQuote[0] = *state.Quote
		}
		var list []any
		lost := false
		for index := range rooms {
			room := map[string]any{"room_index": index, "room_id": fmt.Sprintf("r%d", index), "adults": 2, "total_amount": float64(int(total*100)/rooms) / 100, "refundable": true, "refundability": "refundable"}
			switch r.Intn(5) {
			case 0:
				room["refundable"], room["refundability"] = false, "non_refundable"
			case 1:
				delete(room, "refundability")
				room["cancel_penalties"] = []any{map[string]any{"start": "2020-01-01T00:00:00Z", "percent": 20}}
			}
			if index > 0 && chance(1, 2) {
				lost = true
				room["status"], room["cancelled_at"], room["refund_amount"], room["penalty_amount"] = "CANCELLED", "2026-11-05T09:08:07Z", 20.25, 4.5
			}
			list = append(list, room)
		}
		raw, err := json.Marshal(list)
		must(err)
		status := pick("CONFIRMED", "CONFIRMED", "CONFIRMED", "CONFIRMED", "CONFIRMED", "PENDING", "CANCELLED")
		if !chance(1, 15) {
			setup(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, property_id, property_name, room_id, room_name, checkin_date, checkout_date, occupancy, room_count, status,
				total_amount, currency, refundable, customer_first_name, customer_last_name, customer_email, supplier_id, supplier_code, rooms, created_at, updated_at)
				SELECT '%s', '%s', %s, 'made-up', 'Hotel <A>', 'r0', 'Deluxe', '2027-06-01', '2027-06-03', 2, %d, '%s', %.2f, '%s', true, 'Jane', 'Doe', 'jane@guest.example', id, code, %s, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z'
				FROM own_portal.suppliers WHERE code = 'expedia'`, old, oldItinerary, owner, rooms, status, total, currency, text(string(raw)))
			setup(`INSERT INTO own_portal.booking_lines (booking_id, line_number, supplier_id, supplier_code, supplier_ref_id, status, supplier_reference_context, supplier_reference_context_key_version,
				is_active, cost, cost_currency, cost_sar, cost_to_sar_rate, cost_usd, cost_to_usd_rate, cost_eur, cost_to_eur_rate, created_at, updated_at)
				SELECT '%s', 1, id, code, 'SUP %d', '%s', %s, 1, %t, 80, 'USD', 300, 3.75, 80, 1, 73.6, 0.92, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z' FROM own_portal.suppliers WHERE code = '%s'`,
				old, at, status, seal(state), status != "CANCELLED", pick("iol", "iol", "expedia", "juniper"))
			if lost {
				setup(`INSERT INTO own_portal.booking_room_cancellations (booking_id, itinerary_id, line_id, room_index, status, claim_id, sale_amount)
					SELECT booking_id, '%s', id, 1, 'cancelled', 'earlier', 24.75 FROM own_portal.booking_lines WHERE booking_id = '%s'`, oldItinerary, old)
			}
		}
		_, booking, itinerary := next()
		switch kind := r.Intn(12); {
		case kind < 9:
			setup(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, property_id, checkin_date, checkout_date, occupancy, room_count, status, total_amount, currency, refundable,
				customer_first_name, customer_last_name, customer_email, created_at, updated_at)
				VALUES ('%s', '%s', %s, 'made-up', '2027-07-01', '2027-07-03', 2, 1, '%s', 150, 'USD', true, 'Jane', 'Doe', 'jane@guest.example', '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z')`,
				booking, itinerary, owner, pick("CONFIRMED", "CONFIRMED", "CONFIRMED", "CONFIRMED", "CONFIRMED", "PENDING", "FAILED", "CANCELLED", "HELD"))
		case kind < 11:
			// The new booking is itself an attempt that nobody finished.
			a := abandoned()
			a.client = owner
			if chance(1, 2) {
				a = open()
				a.client = owner
			}
			_, itinerary = write(a)
		}
		oldTotal, money := "NULL", "NULL"
		if !chance(1, 8) {
			oldTotal, money = fmt.Sprintf("%.4f", total), text(currency)
		}
		setup(`INSERT INTO own_portal.booking_changes (change_id, client_id, kind, status, old_itinerary_id, new_itinerary_id, old_total, old_currency, new_total, new_currency, created_at, updated_at)
			VALUES ('PARITY-%05d', coalesce(%s, ''), 'rebook', '%s', '%s', '%s', %s, %s, 150, 'USD', '2026-11-05T09:08:07Z'::timestamptz + interval '%d seconds', '2026-11-05T09:08:07Z')`,
			at, owner, pick("awaiting_new_confirmation", "awaiting_new_confirmation", "awaiting_new_confirmation", "awaiting_new_confirmation", "awaiting_new_confirmation", "in_progress"), oldItinerary, itinerary, oldTotal, money, at)
	}

	guarded := false
	run := func(do string, before ...string) {
		step := &followStep{Before: before, Do: do}
		story.Steps = append(story.Steps, step)
		for _, sql := range before {
			exec(sql)
		}
		search.ParityAsked.List = nil
		if do == "open" {
			server.bookings.SettleUnknownCreates(ctx)
		} else {
			server.bookings.Reconcile(ctx)
		}
		step.Asked = search.ParityAsked.List
		var rows string
		must(pool.QueryRow(ctx, rowsSQL).Scan(&rows))
		step.Rows = json.RawMessage(rows)
	}
	begin := func() {
		story = &followStory{Guarded: guarded}
		stories = append(stories, story)
	}
	// tell runs the story: the rows, then the passes with some time between them.
	tell := func(passes ...string) {
		if chance(1, 2) {
			setup(`INSERT INTO own_portal.partner_webhook_subscriptions (client_id, url, events, test_mode, secret_ciphertext, secret_nonce) VALUES ('%s', 'https://partner.example/hook', %s, false, '\x00', '\x00')`,
				pick("key-free", "key-some"), pick("NULL", "NULL", "ARRAY['booking.created']", "ARRAY['booking.cancelled']"))
		}
		exec(cleanSQL)
		session := ""
		if hasSession() {
			_, _, headers := server.send("POST", "/client/v1/bookings", "key-free", `{"prebook_token": "unknown"}`, "")
			if session = headers.Get("X-Abeds-Session"); session == "" {
				t.Fatal("a create has no session")
			}
			server.session(session)
		}
		for _, sql := range story.Setup {
			exec(strings.ReplaceAll(sql, "<session>", session))
		}
		for n, pass := range passes {
			if n == 0 {
				run(pass)
				continue
			}
			// A little more than two minutes later, because one of the waits is as long, or after all of them.
			later := pick("125 seconds", "125 seconds", "2 hours")
			run(pass, fmt.Sprintf(`UPDATE own_portal.bookings SET supplier_check_next_at = supplier_check_next_at - interval '%s', create_unknown_at = create_unknown_at - interval '%s',
				created_at = created_at - interval '%s' WHERE booking_id LIKE 'ABD-BKG-PARITY%%'`, later, later, later))
		}
		if session != "" {
			for tries := 0; ; tries++ {
				must(server.store.Sync(ctx))
				log, entries, err := server.store.GetSession(ctx, session)
				must(err)
				notes := []any{}
				for _, entry := range entries[2:] {
					notes = append(notes, map[string]any{"step": entry.Step, "name": entry.Name, "status": entry.Status, "meta": entry.Meta})
				}
				links, err := server.store.Links(ctx, session)
				must(err)
				linked := []string{}
				for _, link := range links {
					linked = append(linked, link.Relation+" "+link.ItineraryID)
				}
				slices.Sort(linked)
				story.Session = map[string]any{"kind": log.Kind, "status": log.Status, "steps": log.Steps, "itinerary_id": log.ItineraryID, "links": linked, "notes": notes}
				if tries > 3 {
					break
				}
				time.Sleep(time.Millisecond)
			}
		}
	}

	for range 480 {
		begin()
		write(open())
		tell([][]string{{"open"}, {"open", "open"}, {"open", "open", "rest"}}[r.Intn(3)]...)
	}
	for range 260 {
		begin()
		write(failed())
		tell([][]string{{"rest"}, {"rest", "rest"}, {"open", "rest", "rest"}}[r.Intn(3)]...)
	}
	for range 80 {
		begin()
		write(abandoned())
		tell([][]string{{"rest"}, {"open", "rest", "rest"}}[r.Intn(2)]...)
	}
	for range 40 {
		begin()
		for range 3 + r.Intn(4) {
			write([]func() attempt{open, open, failed, failed, abandoned}[r.Intn(5)]())
		}
		tell("open", "rest", "open", "rest")
	}
	for at := range 400 {
		if at == 200 {
			guarded = true
			server.bookings.SetChangeGuard(true)
		}
		begin()
		for range []int{1, 1, 1, 3}[r.Intn(4)] {
			change()
		}
		tell([][]string{{"rest"}, {"rest"}, {"open", "rest", "rest"}}[r.Intn(3)]...)
	}

	file, err := os.Create(filepath.Join(dir, "follow_ups.jsonl.gz"))
	must(err)
	defer file.Close()
	packed := gzip.NewWriter(file)
	encoder := json.NewEncoder(packed)
	encoder.SetEscapeHTML(false)
	passes := map[string]int{}
	for _, story := range stories {
		must(encoder.Encode(story))
		for _, step := range story.Steps {
			passes[step.Do]++
		}
	}
	must(packed.Close())
	t.Logf("%d stories, passes: %v", len(stories), passes)
}
