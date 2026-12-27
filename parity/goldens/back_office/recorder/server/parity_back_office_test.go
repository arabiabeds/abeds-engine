package server

// The back office: operators look after the bookings of everybody, and settle what waits for one of them. Every booking is
// made up, and its rows come with the first request about it.
//
// At most one thing is wrong with a request, because the two services need not look at its mistakes in the same order.

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"math"
	"math/rand"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"abeds/internal/backoffice"
	"abeds/internal/booking"
	"abeds/internal/config"
	"abeds/internal/content"
	"abeds/internal/fx"
	"abeds/internal/notify"
	"abeds/internal/retail"
)

// parityWish is an e-mail to a supplier.
type parityWish struct {
	To      []string `json:"to"`
	ReplyTo string   `json:"reply_to"`
	Subject string   `json:"subject"`
	Text    string   `json:"text"`
	Tag     string   `json:"tag"`
}

type keptWishes struct{ wishes []parityWish }

func (k *keptWishes) Live() bool { return true }

func (k *keptWishes) Send(_ context.Context, m notify.Message) (string, error) {
	k.wishes = append(k.wishes, parityWish{To: m.To, ReplyTo: m.ReplyTo, Subject: m.Subject, Text: m.Text, Tag: m.Tag})
	if slices.Contains(m.To, "bounce@parity.example") {
		return "", errors.New("mailgun: 400 made up <refusal>")
	}
	return "<made-up@parity.example>", nil
}

// backOfficeCase is what is known about one booking.
type backOfficeCase struct {
	itinerary string
	lines     []int64
	// open are the attempts that an operator can settle.
	attempts, open   []int64
	disputes, pushes []int64
	requests         []string
	isClient         bool
}

func TestParityBackOffice(t *testing.T) {
	d, clean := newOperatorDesk(t)
	defer clean()
	d.exec(d.script("suppliers.sql"))
	d.exec(d.script("../back_office/setup.sql"))
	d.rows = d.script("../back_office/rows.sql")
	d.before = d.read()

	log, kept := slog.New(slog.DiscardHandler), &keptWishes{}
	repo, bookings := d.shop.Repo, booking.NewParityService(&config.Config{}, d.shop.Repo, d.shop.Search)
	bookings.SetFXTable(fx.NewTable(map[string]float64{"USD": 1, "EUR": 0.92, "SAR": 3.75, "AED": 3.6725, "TRY": 41.2}))
	bookings.SetChangeRequestMailer(kept, []string{"ops@parity.example", " OPS@parity.example"})
	d.server.shopSvc, d.server.roomSettler = bookings, bookings
	d.server.boSvc = backoffice.New(repo, bookings, log)
	booker := retail.NewBooker(retail.NewSearcher(bookings, content.New(repo), repo, log), bookings, repo, log)
	booker.SetNotifier(d.notifier)
	d.server.retailCancel = retail.NewPlatformCancel(booker)

	c := &chance{t: t, r: rand.New(rand.NewSource(167)), oneIn: 9}
	r, pick := c.r, c.pick
	list := func(values ...any) []any { return values }
	text := func(v string) string { return "'" + strings.ReplaceAll(v, "'", "''") + "'" }
	document := func(v any) string {
		raw, err := json.Marshal(v)
		if err != nil {
			t.Fatal(err)
		}
		return text(string(raw))
	}
	cents := func(v float64) float64 { return math.Round(v*100) / 100 }
	amount := func(most int) float64 { return float64(1+r.Intn(most*100)) / 100 }

	isWrong := false
	wrong := func(oneIn int) bool {
		if isWrong || r.Intn(oneIn) > 0 {
			return false
		}
		isWrong = true
		return true
	}
	some := func(good []any, bad ...any) any {
		if len(bad) > 0 && wrong(c.oneIn) {
			return bad[r.Intn(len(bad))]
		}
		return good[r.Intn(len(good))]
	}
	body := func(fields map[string]any) []byte {
		if wrong(50) {
			return []byte(pick("", "[]", "{", `"text"`, `{"note":7,"hcn":7,"notes":7,"cost":"7"}`))
		}
		raw, err := json.Marshal(fields)
		if err != nil {
			t.Fatal(err)
		}
		return raw
	}

	caller := func() map[string]string {
		if wrong(18) {
			return d.somebody(pick("", "parity-gone", "parity-viewer", "parity-bare", "token nobody", "token expired", "token searches", "token reads"), 0)
		}
		switch r.Intn(12) {
		case 0:
			return d.somebody("parity-other", 0)
		case 1:
			return d.somebody("parity-owner", []int64{9000004, 9000001}[r.Intn(2)])
		case 2, 3:
			return d.somebody("token writes", 0)
		}
		return d.somebody("parity-operator", 0)
	}
	reader := func() map[string]string {
		if r.Intn(4) == 0 {
			return d.somebody("token reads", 0)
		}
		return caller()
	}

	chains := map[int64][]struct {
		agency   int64
		currency string
		rate     float64
	}{9000001: {{9000001, "USD", 1}}, 9000002: {{9000001, "USD", 1}, {9000002, "TRY", 41.2}}, 9000010: {{9000010, "SAR", 3.75}}}
	users := map[int64]int64{9000001: 9000001, 9000002: 9000005, 9000010: 9000004}
	suppliers := map[int64]string{9000001: "parity_rapid", 9000002: "parity_juniper", 9000005: "parity_booked", 9000006: "parity_others"}

	// made gives a booking with everything that can wait for an operator, and the SQL that writes it.
	made := func(at int) (*backOfficeCase, []string) {
		var sql []string
		first := int64(9000000 + at*10)
		b := &backOfficeCase{itinerary: fmt.Sprintf("PARITY-IT-%d", at)}
		id := text(fmt.Sprintf("PARITY-BO-%d", at))
		client, agency := "NULL", int64(0)
		switch r.Intn(8) {
		case 0, 1:
			client = text(pick("parity-one-limit", "parity-own-limit"))
		case 2:
			client = text("parity-others")
		case 3, 4, 5:
			agency = []int64{9000001, 9000002, 9000002, 9000010}[r.Intn(4)]
			client = text(fmt.Sprintf("retail:agency:%d", agency))
		}
		b.isClient = strings.HasPrefix(client, "'parity")
		// The portal's own bookings have no client, and what hangs on them has an empty one.
		owner := strings.Replace(client, "NULL", "''", 1)
		status := pick("CONFIRMED", "CONFIRMED", "CONFIRMED", "CONFIRMED", "PENDING", "PENDING", "CANCELLED", "BOOKING", "FAILED")
		count := []int{1, 2, 2, 3, 0}[r.Intn(5)]
		// What became of each room when somebody cancelled it.
		attempts := map[int]string{}
		if count > 0 && (status == "CONFIRMED" || status == "PENDING") {
			for room := range count {
				if r.Intn(3) > 0 {
					attempts[room] = pick("unknown", "unknown", "stale", "stale", "claimed", "cancelled", "released")
				}
			}
			// The last room is never gone while the booking stands.
			gone := 0
			for _, was := range attempts {
				if was == "cancelled" {
					gone++
				}
			}
			if gone == count {
				attempts[0] = "unknown"
			}
		}
		total, rooms, mine := 0.0, []any{}, []any{}
		values := []string{}
		currency := pick("USD", "USD", "SAR", "EUR")
		// Rooms of one request share its claim, and there is one request at a time.
		claim := fmt.Sprintf("00000000-0000-4000-8000-%012d", at)
		age := map[string]string{"unknown": "2 hours", "stale": "20 minutes", "claimed": "2 minutes", "cancelled": "3 days", "released": "2 days"}
		waits := pick("unknown", "unknown", "stale", "stale", "claimed")
		for room := range count {
			price := amount(500)
			total += price
			their := map[string]any{"room_index": room, "room_id": fmt.Sprint("r", room), "room_name": pick("Deluxe & Co", "Çift kişilik"), "adults": 2, "total_amount": price, "refundable": true}
			switch r.Intn(5) {
			case 0:
				their["refundable"], their["refundability"] = false, "non_refundable"
			case 1, 2:
				window := map[string]any{"start": pick("2020-01-01T00:00:00Z", "2090-01-01T00:00:00Z")}
				if r.Intn(2) == 0 {
					window["percent"] = 10 + r.Intn(100)
				} else {
					window["amount"], window["currency"] = amount(200), pick("USD", "SAR")
				}
				their["cancel_penalties"] = []any{window}
			}
			our := map[string]any{"room_index": room, "room_name": their["room_name"], "board_type": "BB", "adults": 2, "net_total": cents(price * 1.1), "sale_total": cents(price * 1.2)}
			if was := attempts[room]; was != "" {
				if was == "unknown" || was == "stale" || was == "claimed" {
					was = waits
				}
				back, figures := cents(price*float64(r.Intn(5))/4), "NULL, NULL, NULL, NULL"
				if was != "stale" && was != "claimed" {
					figures = fmt.Sprintf("%.2f, %.2f, %.2f, '%s'", price, back, price-back, currency)
				}
				supplier := "NULL, NULL, NULL"
				if r.Intn(3) == 0 {
					supplier = fmt.Sprintf("%.2f, %.2f, '%s'", amount(90), amount(20), pick("USD", "EUR"))
				}
				key, settled := claim, "NULL, NULL, NULL"
				if was == "cancelled" || was == "released" {
					key = strings.Replace(claim, "-8000-", fmt.Sprintf("-900%d-", room), 1)
					if r.Intn(2) == 0 {
						settled = "'2026-12-01T10:00:00Z', 'setup', 'on the <phone>'"
					}
				}
				if was == "cancelled" {
					their["status"], their["cancelled_at"], their["refund_amount"], their["penalty_amount"] = "CANCELLED", "2026-11-05T09:08:07Z", back, cents(price-back)
				}
				if agency > 0 && was != "released" && r.Intn(3) > 0 {
					our["status"], our["review_requested_at"] = "cancel_review", "2026-11-05T09:08:07Z"
				}
				state := map[string]string{"stale": "claimed"}[was]
				if state == "" {
					state = was
				}
				b.attempts = append(b.attempts, first+int64(room))
				if was == "unknown" || was == "stale" {
					b.open = append(b.open, first+int64(room))
				}
				values = append(values, fmt.Sprintf("(%d, %s, %s, %%d, %d, '%s', '%s', '%s', 'jane <1>', %s, %s, %s, %s, now() - interval '%s', now() - interval '%s', %s)", first+int64(room), id, text(b.itinerary), room, state, key,
					pick("v1", "portal", "retail", ""), pick("NULL", "'sick & tired'"), figures, supplier, pick("NULL", "'timeout'"), age[was], age[was], settled))
			}
			rooms, mine = append(rooms, their), append(mine, our)
		}
		if count == 0 {
			total = amount(900)
		}
		theirRooms, ourRooms := "NULL", "NULL"
		if count > 0 {
			theirRooms, ourRooms = document(rooms), document(mine)
		}
		unknown := "NULL, NULL, NULL, NULL"
		if status == "BOOKING" && r.Intn(3) > 0 {
			unknown = "'confirming', '2026-12-01T10:00:00Z', '2026-12-01T11:00:00Z', 'LOOK-1'"
		}
		main := []int64{9000001, 9000001, 9000002, 9000005, 9000006}[r.Intn(5)]
		sql = append(sql, fmt.Sprintf(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, client_reference, property_id, property_name, room_id, room_name, checkin_date, checkout_date, occupancy, room_count, status,
			total_amount, currency, refundable, customer_first_name, customer_last_name, customer_email, special_instructions, hcn, sale_sar, sale_to_sar_rate, sale_usd, sale_to_usd_rate, sale_eur, sale_to_eur_rate, rooms,
			supplier_id, supplier_code, supplier_check, create_unknown_at, supplier_check_next_at, supplier_lookup_key, created_at, updated_at)
			VALUES (%s, %s, %s, %s, 'made-up', 'Hotel <A> & Çınar', 'r0', 'Deluxe', '2027-06-01', '2027-06-04', 2, %d, '%s', %.2f, '%s', true, 'Jane', 'Doe', 'jane@guest.example', %s, %s, 100, 3.75, 26.67, 1, 24.5, 0.92, %s,
			%d, '%s', %s, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z')`,
			id, text(b.itinerary), client, pick("NULL", text(fmt.Sprint("ref ", at))), max(count, 1), status, total, currency, pick("NULL", "'late <arrival>'"), pick("NULL", "NULL", "'H-1'", "' '"), theirRooms, main, suppliers[main], unknown))

		// The line that stands, and what was there before it or beside it.
		lineStatus, isActive := status, status != "CANCELLED"
		line := func(n int, supplier int64, status string, isActive bool, before string) {
			b.lines = append(b.lines, first+int64(n))
			held := "NULL, NULL"
			if n == 0 && slices.Contains([]string{"unknown", "stale", "claimed"}, waits) && strings.Contains(strings.Join(values, ""), claim) {
				held = fmt.Sprintf("'%s', now() - interval '%s'", claim, age[waits])
			}
			gone := "NULL, NULL, NULL"
			if status == "CANCELLED" && r.Intn(2) == 0 {
				gone = fmt.Sprintf("%.2f, 'USD', '2026-11-05T09:08:07Z'", amount(80))
			}
			sql = append(sql, fmt.Sprintf(`INSERT INTO own_portal.booking_lines (id, booking_id, line_number, supplier_id, supplier_code, supplier_ref_id, status, is_active, rebook_type, rebooked_from_line_id, rebook_reason, room_id, room_name, rate_plan_id, board_type, room_count, hcn,
				cancellation_claim_id, cancellation_claimed_at, supplier_refund, supplier_refund_currency, cancelled_at, cost, cost_currency, cost_sar, cost_to_sar_rate, cost_usd, cost_to_usd_rate, cost_eur, cost_to_eur_rate, created_at, updated_at)
				OVERRIDING SYSTEM VALUE VALUES (%d, %s, %d, %d, '%s', %s, '%s', %t, %s, 'r0', 'Deluxe', 'rate-1', 'BB', %d, %s, %s, %s, 80, 'USD', 300, 3.75, 80, 1, 73.6, 0.92, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z')`,
				first+int64(n), id, n+1, supplier, suppliers[supplier], pick("NULL", fmt.Sprintf("'SUP %d-%d'", at, n)), status, isActive, before, 1, pick("NULL", "'LINE <1>'"), held, gone))
		}
		line(0, main, lineStatus, isActive, "'initial', NULL, NULL")
		if r.Intn(3) == 0 {
			line(1, []int64{9000005, 9000002}[r.Intn(2)], "CANCELLED", false, "'initial', NULL, NULL")
		}
		if r.Intn(4) == 0 && status == "CONFIRMED" {
			line(2, 9000005, pick("CONFIRMED", "PENDING"), true, fmt.Sprintf("'manual', %d, 'cheaper'", first))
		}
		if len(values) > 0 {
			sql = append(sql, `INSERT INTO own_portal.booking_room_cancellations (id, booking_id, itinerary_id, line_id, room_index, status, claim_id, channel, requested_by, reason, sale_amount, partner_refund, partner_penalty, currency,
				supplier_refund, supplier_penalty, supplier_currency, error_message, created_at, updated_at, settled_at, settled_by, settle_note) OVERRIDING SYSTEM VALUE VALUES `+strings.ReplaceAll(strings.Join(values, ", "), "%d", fmt.Sprint(first)))
		}

		if agency > 0 {
			booked := int64(9200000 + at)
			net := cents(total * 1.1)
			var chain []any
			var charges []string
			for _, level := range chains[agency] {
				credit := cents(net * level.rate)
				chain = append(chain, map[string]any{"agency_id": level.agency, "percent": 4, "net_total": net, "credit_currency": level.currency, "credit_amount": credit})
				charges = append(charges, fmt.Sprintf("(%d, %d, 'booking', %.2f, '%s', 'Hotel <A> 2027-06-01', 'setup', '2026-09-01T08:00:00Z')", level.agency, booked, credit, level.currency))
			}
			known := map[string]string{"CONFIRMED": "confirmed", "PENDING": "on_request", "CANCELLED": pick("confirmed", "confirmed", "cancelled"), "BOOKING": "pending", "FAILED": "failed"}[status]
			review := "NULL"
			if strings.Contains(ourRooms, "cancel_review") {
				known, review = "cancel_review", "'supplier cancellation outcome unknown'"
			}
			sql = append(sql, fmt.Sprintf(`INSERT INTO own_portal.retail_bookings (id, itinerary_id, agency_id, user_id, status, property_id, hotel_name, room_name, checkin, checkout, nights, adults, guest_first_name, guest_last_name, guest_email,
				currency, net_total, sale_total, chain, supplier_total, supplier_currency, refundability, supplier_deadline, agency_deadline, buffer_hours, payment_method, rooms, review_reason, created_at, updated_at)
				OVERRIDING SYSTEM VALUE VALUES (%d, %s, %d, %d, '%s', 'made-up', 'Hotel <A>', 'Deluxe', '2027-06-01', '2027-06-04', 3, 2, 'Jane', 'Doe', 'jane@guest.example',
				'%s', %.2f, %.2f, %s, %.2f, '%s', 'refundable', '2027-05-20T10:00:00Z', '2027-05-19T10:00:00Z', 24, 'credit', %s, %s, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z')`,
				booked, text(b.itinerary), agency, users[agency], known, pick("USD", "SAR"), net, cents(total*1.2), document(chain), total, currency, ourRooms, review),
				`INSERT INTO own_portal.retail_ledger (agency_id, booking_id, kind, amount, currency, note, created_by, created_at) VALUES `+strings.Join(charges, ", "))
			if r.Intn(2) == 0 {
				sql = append(sql, fmt.Sprintf(`INSERT INTO own_portal.retail_operator_actions (action, agency_id, retail_booking_id, itinerary_id, operator, organization_id, room_indexes, created_at) VALUES
					('book', %d, %d, %s, 'parity-operator', 9000004, NULL, '2026-09-01T08:00:00Z'), ('cancel_rooms', %d, %d, %s, 'portal:<someone>', 9000004, '{0,2}', '2026-09-03T08:00:00Z')`, agency, booked, text(b.itinerary), agency, booked, text(b.itinerary)))
			}
		}

		if r.Intn(2) == 0 {
			b.disputes = append(b.disputes, first)
			settled := pick("'open', NULL, NULL, NULL", "'open', NULL, NULL, NULL", "'resolved', 'refunded <us>', '2026-12-02T10:00:00Z', 'setup'")
			sql = append(sql, fmt.Sprintf(`INSERT INTO own_portal.price_disputes (id, itinerary_id, booking_id, booking_line_id, supplier_code, supplier_ref_id, expected_amount, booked_amount, currency, status, notes, resolved_at, resolved_by, created_at, sf_state, sf_case_number)
				OVERRIDING SYSTEM VALUE VALUES (%d, %s, %s, %s, '%s', %s, 80, %.2f, 'USD', %s, '2026-10-%02dT10:00:00Z', 'case_open', %s)`,
				first, text(b.itinerary), id, pick("NULL", fmt.Sprint(first)), suppliers[main], pick("NULL", "'SUP 1'"), 80+amount(50), settled, 1+at%28, pick("NULL", "'00001234'")))
		}
		for n := range r.Intn(3) {
			request := fmt.Sprintf("PARITY-CR-%d-%d", at, n)
			b.requests = append(b.requests, request)
			kind := pick("'guest_name', 'Ayşe', 'Kaya <2>', NULL, NULL", "'guest_name', 'Ayşe', 'Kaya', NULL, 'As in the passport'", "'special_request', NULL, NULL, 'A cot & a <view>', NULL", "'other', NULL, NULL, NULL, 'Is there parking?'")
			state := pick("'in_progress', NULL, NULL, NULL", "'in_progress', NULL, NULL, NULL", "'in_progress', NULL, NULL, NULL", "'finalized', 'done', 'setup', '2026-12-02T10:00:00Z'", "'rejected', NULL, 'setup', '2026-12-02T10:00:00Z'")
			channel := pick("'email', 'pending', '{}', NULL, NULL", "'email', 'sent', '{supplier@parity.example}', '<1@parity.example>', NULL", "'email', 'failed', '{}', NULL, 'no <recipient>'", "'supplier_api', NULL, '{}', NULL, NULL")
			sql = append(sql, fmt.Sprintf(`INSERT INTO own_portal.booking_change_requests (change_request_id, client_id, itinerary_id, booking_id, request_type, guest_first_name, guest_last_name, special_request, message, status, resolution_note, resolved_by, resolved_at,
				channel, email_status, email_recipients, email_message_id, email_error, room_index, supplier_code, supplier_error, created_at, updated_at)
				VALUES ('%s', %s, %s, %s, %s, %s, %s, %s, '%s', %s, '2026-10-%02dT10:00:0%dZ', '2026-10-28T10:00:00Z')`,
				request, owner, text(b.itinerary), id, kind, state, channel, pick("NULL", "NULL", "0", "1"), suppliers[main], pick("NULL", "'refused <it>'"), 1+at%28, n))
		}
		if r.Intn(3) == 0 {
			state := pick("in_progress", "completed", "new_booked_old_cancel_unknown", "failed", "awaiting_new_confirmation")
			more := pick("NULL, NULL, NULL, NULL, NULL", "'PARITY-NEW', 120.5, 'USD', 10, 5.25")
			sql = append(sql, fmt.Sprintf(`INSERT INTO own_portal.booking_changes (change_id, client_id, kind, status, old_itinerary_id, old_total, old_currency, new_itinerary_id, new_total, new_currency, refund_amount, penalty_amount, error_message, created_at, updated_at)
				VALUES ('PARITY-CH-%d', %s, '%s', '%s', %s, %.2f, '%s', %s, %s, '2026-10-%02dT10:00:00Z', '2026-10-28T10:00:00Z')`,
				at, owner, pick("rebook", "amend"), state, text(b.itinerary), total, currency, more, pick("NULL", "'timeout <1>'"), 1+at%28))
		}
		if b.isClient {
			for n := range 1 + r.Intn(3) {
				b.pushes = append(b.pushes, first+int64(n))
				state := pick("'delivered', 1, '2026-10-01T10:00:00.123456Z', 200, NULL, '2026-10-01T10:00:00.123456Z'", "'failed', 8, '2026-10-01T10:00:00Z', 500, 'HTTP 500 <x>', NULL", "'pending', 0, NULL, NULL, NULL, NULL")
				sql = append(sql, fmt.Sprintf(`INSERT INTO own_portal.partner_webhook_deliveries (id, event_id, client_id, event_type, itinerary_id, booking_id, payload, status, attempts, last_attempt_at, last_status_code, last_error, delivered_at, next_attempt_at, created_at)
					OVERRIDING SYSTEM VALUE VALUES (%d, 'evt_made_up_%d_%d', %s, '%s', %s, %s, '{"a": 1}', %s, '2026-10-01T10:00:00Z', '2026-10-01T09:59:%02d.5Z')`,
					first+int64(n), at, n, client, pick("booking.confirmed", "booking.cancelled"), text(b.itinerary), id, state, at%60))
			}
		}
		// What is written from here on gets the same numbers from both services, whatever they have wasted before.
		for _, table := range []string{"booking_lines", "partner_webhook_deliveries", "retail_operator_actions", "retail_ledger"} {
			sql = append(sql, fmt.Sprintf("SELECT setval(pg_get_serial_sequence('own_portal.%s', 'id'), %d)", table, 9500000+at*100))
		}
		return b, sql
	}

	const office = "/internal/v1/backoffice"
	var cases []*backOfficeCase
	var pending []string
	one := func(ids []int64) string {
		if len(ids) == 0 || wrong(25) {
			isWrong = true
			return pick("0", "-1", "x", "8999999", "99999999999999999999")
		}
		return fmt.Sprint(ids[r.Intn(len(ids))])
	}
	page := func(status string, statuses ...string) string {
		asked := "?" + status + some(list(statuses[0], statuses[r.Intn(len(statuses))], statuses[r.Intn(len(statuses))]), "gone").(string)
		return asked + pick("&limit=3", "&limit=2&offset=1", "&limit=5&offset=-2", "&limit=4&offset=x", "&limit=1&offset=7")
	}
	for n := 0; n < 2600; n++ {
		isWrong = false
		if n%13 == 0 {
			next, sql := made(n / 13)
			cases, pending = append(cases, next), sql
		}
		b := cases[len(cases)-1]
		if len(cases) > 3 && r.Intn(8) == 0 {
			b = cases[len(cases)-1-r.Intn(3)]
		}
		itinerary := b.itinerary
		if wrong(40) {
			itinerary = pick("PARITY-NOBODY", "PARITY-IT-0%2F1")
		}
		booking := office + "/bookings/" + itinerary
		who, request, sent := caller(), "", []byte(nil)
		k := r.Intn(34)
		// Mostly something that is there.
		for r.Intn(20) > 0 && (k >= 21 && k < 26 && len(b.open) == 0 || k >= 28 && k < 30 && len(b.requests) == 0 || k >= 30 && k < 32 && len(b.disputes) == 0 || k >= 32 && len(b.pushes) == 0) {
			k = r.Intn(34)
		}
		switch {
		case k < 3:
			who, request = reader(), "GET "+booking
		case k == 3:
			who, request = reader(), "GET "+booking+"/room-cancellations"
		case k == 4:
			who, request = reader(), "GET "+office+"/room-cancellations"+page("status=", "attention", "", "claimed", "cancelled", "unknown", "released", "%20attention%20")
		case k == 5:
			who, request = reader(), "GET "+office+"/booking-changes"+page("status=", "", "in_progress", "completed", "new_booked_old_cancel_unknown", "failed", "awaiting_new_confirmation")
		case k == 6:
			who, request = reader(), "GET "+office+"/change-requests"+page("status=", "in_progress", "", "finalized", "rejected")
		case k == 7:
			who, request = reader(), "GET "+office+"/price-disputes"+page("status=", "open", "", "resolved", "rejected")
		case k == 8:
			who, request = reader(), "GET "+office+"/webhook-deliveries"+page("status=", "", "pending", "delivered", "failed")+pick("", "&event_type=booking.confirmed", "&itinerary_id="+b.itinerary)
		case k < 11:
			request, sent = "PUT "+booking+"/hcn", body(map[string]any{"hcn": some(list("HC-1", " Ünal <2> ", "", "HC-3"))})
		case k < 13:
			request = "PUT " + booking + "/confirm"
		case k < 16:
			from := one(b.lines)
			fields := map[string]any{"supplier_code": some(list("parity_rapid", " PARITY_Juniper ", "parity_others", ""), "nobody"), "room_id": pick("", "r9"), "room_name": pick("", "Süit <1>"), "rate_plan_id": pick("", "rate-9"),
				"board_type": pick("", "HB"), "cost": some(list(75, 12.345, 9000), 0, -1), "cost_currency": some(list("USD", "SAR", "EUR", "", "TRY"), "XXX"), "rebook_reason": pick("", "cheaper & better")}
			var number int64
			if _, err := fmt.Sscan(from, &number); err != nil {
				number = 0
			}
			fields["from_line_id"] = number
			request, sent = "POST "+booking+"/rebook", body(fields)
		case k < 18:
			fields := map[string]any{"supplier_code": some(list("parity_rapid", "parity_booked", ""), "nobody"), "room_id": pick("", "r9"), "room_name": pick("", "Süit <1>"), "board_type": pick("", "HB"),
				"room_count": some(list(0, 1, 3, -2)), "cost": some(list(75, 12.345), 0, -1), "cost_currency": some(list("USD", "SAR", ""), "XXX")}
			// Go looks for the booking before it reads what is wrong with the line.
			if itinerary != b.itinerary {
				fields["cost"], fields["supplier_code"], fields["cost_currency"] = 75, "", ""
			}
			request, sent = "POST "+booking+"/lines", body(fields)
		case k < 20:
			request = "DELETE " + booking + "/lines/" + one(b.lines)
		case k == 20:
			request, sent = "PUT "+office+"/bookings/"+b.itinerary+"/lines/"+one(b.lines)+"/hcn", body(map[string]any{"hcn": pick("LINE-2", "Ü <3>", "")})
		case k < 26:
			fields := map[string]any{"outcome": some(list("cancelled", "cancelled", "not_cancelled"), "", "gone"), "note": some(list(" told by <phone> ", "e-mail of today"), "", " ", strings.Repeat("x", 2001))}
			if fields["outcome"] == "cancelled" && r.Intn(2) == 0 {
				fields["supplier_refund"], fields["supplier_penalty"], fields["supplier_currency"] = some(list(10.5, 0, nil), -1), some(list(3.25, nil)), some(list("USD", "EUR", " usd "), "EURO")
			}
			attempts := b.open
			if len(attempts) == 0 || r.Intn(6) == 0 {
				attempts = b.attempts
			}
			request, sent = "POST "+booking+"/room-cancellations/"+one(attempts)+"/settle", body(fields)
		case k < 28:
			request = "POST " + booking + "/retail-settlement"
		case k < 30:
			id := "PARITY-CR-NOBODY"
			if len(b.requests) > 0 && !wrong(20) {
				id = b.requests[r.Intn(len(b.requests))]
			}
			if r.Intn(2) == 0 {
				request = "POST " + office + "/change-requests/" + id + "/resend"
			} else {
				request, sent = "POST "+office+"/change-requests/"+id+"/resolve", body(map[string]any{"status": some(list("finalized", "finalized", " rejected "), "in_progress", ""), "note": some(list("", " The hotel <agreed> "), strings.Repeat("x", 2001))})
			}
		case k < 32:
			request, sent = "POST "+office+"/price-disputes/"+one(b.disputes)+"/resolve", body(map[string]any{"status": some(list("resolved", " rejected "), "open", ""), "notes": some(list("", " refunded & closed "), strings.Repeat("x", 2001))})
		default:
			request = "POST " + office + "/webhook-deliveries/" + one(b.pushes) + "/redeliver"
		}
		kept.wishes = nil
		d.send(who, request, sent, pending...)
		d.steps[len(d.steps)-1].Wishes = kept.wishes
		pending = nil
	}
	d.write(filepath.Join(d.dir(), "../back_office/bookings.jsonl.gz"))
}
