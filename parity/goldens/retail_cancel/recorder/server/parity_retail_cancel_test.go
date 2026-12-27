package server

// Bookings of made-up agencies that are given back: by the agency, by those above it, and by an operator on the portal,
// whole or by room. The bookings are written straight into the tables, and what happens at their supplier is written in
// their own state: see internal/search/parity_made_up_cancel.go.
//
// The same is recorded twice: for bookings on credit, and for some that were paid by card.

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
	"strconv"
	"strings"
	"testing"
	"time"

	"abeds/internal/avail"
	"abeds/internal/content"
	"abeds/internal/payments"
	"abeds/internal/retail"
	"abeds/internal/search"
)

// retailCancelCase is one booking and what is done to it.
type retailCancelCase struct {
	Booking int64               `json:"booking"`
	Setup   []string            `json:"setup"`
	Steps   []*retailCancelStep `json:"steps"`
}

// retailCancelStep is a request of an agent, of an operator when there is no user, or the pass over all bookings that a
// server makes by itself, which has no request.
type retailCancelStep struct {
	// Before is SQL that runs first, and Events are what happens at the card provider.
	Before  []string   `json:"before,omitempty"`
	Events  [][]string `json:"events,omitempty"`
	User    int64      `json:"user,omitempty"`
	Request string     `json:"request,omitempty"`
	Body    string     `json:"body,omitempty"`

	Status  int              `json:"status,omitempty"`
	Answer  string           `json:"answer,omitempty"`
	Session map[string]any   `json:"session,omitempty"`
	Asked   []map[string]any `json:"asked,omitempty"`
	Rows    json.RawMessage  `json:"rows,omitempty"`
	// Cards is what the card provider was asked to do.
	Cards   []string       `json:"cards,omitempty"`
	Letters []parityLetter `json:"letters,omitempty"`
}

func TestParityRetailCancel(t *testing.T) { recordRetailCancels(t, "retail_cancel", 97, 1400) }

func TestParityRetailCardCancel(t *testing.T) { recordRetailCancels(t, "retail_cards", 103, 1400) }

// recordRetailCancels writes cancels.jsonl.gz of one of the two folders.
func recordRetailCancels(t *testing.T, name string, seed int64, bookings int) {
	goldens, dsn := os.Getenv("RETAIL_CANCEL_GOLDENS"), os.Getenv("CATALOGUE_DSN")
	if goldens == "" || dsn == "" {
		t.Skip("RETAIL_CANCEL_GOLDENS or CATALOGUE_DSN is not set")
	}
	// Half of the bookings with e-mails were paid by card, and otherwise all or none of them.
	mails := name == "retail_mail"
	dir, byCard := filepath.Join(goldens, name), name == "retail_cards" || mails
	ctx, r := context.Background(), rand.New(rand.NewSource(seed))
	server := newParityServer(t, dsn)
	must, pool := server.must, server.pool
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
	rowsOf := name
	if mails {
		rowsOf = "retail_cards"
	}
	clean, rowsSQL := script("../retail_bookings/clean.sql"), script("../"+rowsOf+"/rows.sql")
	exec(clean)
	defer exec(clean)
	var buffer string
	must(pool.QueryRow(ctx, `SELECT value FROM own_portal.retail_settings WHERE key = 'cancel_buffer_hours'`).Scan(&buffer))
	defer func() {
		exec(`UPDATE own_portal.retail_settings SET value = '` + buffer + `' WHERE key = 'cancel_buffer_hours'`)
	}()
	exec(script("../retail_cancel/agencies.sql"))

	log := slog.New(slog.DiscardHandler)
	sessions := retail.NewSessions([]byte("synthetic-session-secret"), false)
	searcher := retail.NewSearcher(server.bookings, content.New(server.shop.Repo), server.shop.Repo, log)
	booker := retail.NewBooker(searcher, server.bookings, server.shop.Repo, log)
	handler := retail.NewHandler(retail.NewService(server.shop.Repo, log), searcher, booker, sessions, log)
	handler.SetSessionLogger(server.server.retailSessionLogger)
	var asked []string
	made := 0
	cards := parityCards{payments.NewFake(), &asked, &made, map[string][]string{}}
	if byCard {
		booker.SetGateway(cards)
	}
	letters := func() []parityLetter { return nil }
	if mails {
		letters = parityPost(t, pool, server.shop.Repo, booker)
	}
	server.server.retailCancel = retail.NewPlatformCancel(booker)
	server.server.retailActions = server.shop.Repo

	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	text := func(v string) string { return "'" + strings.ReplaceAll(v, "'", "''") + "'" }
	document := func(v any) string {
		raw, err := json.Marshal(v)
		must(err)
		return text(string(raw))
	}
	cents := func(v float64) float64 { return math.Round(v*100) / 100 }
	amount := func(most int) *float64 {
		v := float64(r.Intn(most*100)) / 100
		return &v
	}

	// What a supplier does.
	figures := func() search.ParityFigures {
		f := search.ParityFigures{Currency: pick("USD", "USD", "SAR", "EUR", "")}
		if r.Intn(5) > 0 {
			f.Refund = amount(400)
		}
		if r.Intn(4) > 0 {
			f.Penalty = amount(100)
		}
		return f
	}
	failures := []string{"unavailable", "offer_changed", "rejected", "ambiguous", "pending", "not_supported", "partial_not_allowed"}
	sealed := func(rooms int, easy bool) string {
		f, quote := figures(), figures()
		clean := &search.ParityRooms{}
		state := search.ParityCancels{Cancel: &f, Quote: &quote, Rooms: clean}
		for range rooms {
			clean.Figures, state.RoomsQuote = append(clean.Figures, figures()), append(state.RoomsQuote, figures())
		}
		if !easy {
			switch r.Intn(6) {
			case 0, 1:
				state.Cancel = &search.ParityFigures{Error: pick(failures...)}
			case 2:
				state.Cancel.Refused = true
			case 3:
				state.Quote = &search.ParityFigures{Error: pick(failures...)}
			}
			switch r.Intn(6) {
			case 0, 1:
				state.Rooms = &search.ParityRooms{Error: pick(failures...)}
			case 2, 3:
				// Every named room is somewhere, as a supplier has to answer.
				state.Rooms = &search.ParityRooms{Error: "incomplete"}
				for at := range rooms {
					switch r.Intn(3) {
					case 0:
						state.Rooms.Cancelled = append(state.Rooms.Cancelled, at)
					case 1:
						state.Rooms.Live = append(state.Rooms.Live, at)
					case 2:
						state.Rooms.Unknown = append(state.Rooms.Unknown, at)
					}
				}
			}
		}
		raw, err := json.Marshal(state)
		must(err)
		hidden, err := avail.ParitySeal(string(raw))
		must(err)
		return `'\x` + hex.EncodeToString(hidden) + "'"
	}

	// The moments around now are far enough from it for the minutes that a recording takes.
	now := time.Now().UTC().Truncate(time.Second)
	in := func(hours int) string { return now.Add(time.Duration(hours) * time.Hour).Format(time.RFC3339) }
	past, soon, later := []string{"2020-01-01T00:00:00Z", in(-5)}, []string{in(12), in(40), in(100)}, []string{"2090-01-01T00:00:00Z", "2027-05-20T10:00:00+03:00"}
	window := func(start string) map[string]any {
		window := map[string]any{"start": start}
		switch r.Intn(4) {
		case 0:
			window["percent"] = 10 + r.Intn(100)
		case 1:
			window["nights"] = 1 + r.Intn(3)
		default:
			window["amount"], window["currency"] = *amount(300), pick("USD", "SAR", "XXX")
		}
		return window
	}
	room := func(at int, total float64) map[string]any {
		room := map[string]any{"room_index": at, "room_id": "r" + strconv.Itoa(at), "room_name": pick("Deluxe & Co", "Çift kişilik"), "adults": 1 + r.Intn(3), "total_amount": total, "refundable": true}
		switch r.Intn(8) {
		case 0:
			room["refundable"], room["refundability"] = false, "non_refundable"
		case 1:
			room["cancel_deadline"] = pick(append(past, soon...)...)
		case 2, 3:
			room["cancel_penalties"] = []any{window(pick(soon...)), window(pick(later...))}
			room["cancel_deadline"] = pick(soon...)
		case 4:
			room["cancel_penalties"] = []any{window(pick(past...)), window(pick(soon...))}
		case 5:
			room["refundable"], room["refundability"] = false, "partially_refundable"
			room["cancel_penalties"] = []any{window(pick(past...))}
		case 6:
			room["cancel_deadline"] = pick(later...)
		}
		return room
	}

	var cases []*retailCancelCase
	var c *retailCancelCase
	setup := func(sql string) {
		c.Setup = append(c.Setup, sql)
		exec(sql)
	}
	var events [][]string
	run := func(step *retailCancelStep, do func()) {
		step.Events, events = events, nil
		c.Steps = append(c.Steps, step)
		for _, sql := range step.Before {
			exec(sql)
		}
		search.ParityAsked.List, asked = nil, nil
		do()
		step.Cards = slices.Clone(asked)
		clear(cards.fails)
		step.Asked = search.ParityAsked.List
		step.Letters = letters()
		var rows string
		must(pool.QueryRow(ctx, rowsSQL, c.Booking).Scan(&rows))
		step.Rows = json.RawMessage(rows)
	}
	ended := func(id string) map[string]any {
		if id == "" {
			return nil
		}
		for tries := 0; ; tries++ {
			must(server.store.Sync(ctx))
			session, entries, err := server.store.GetSession(ctx, id)
			if err == nil && len(entries) > 0 && entries[len(entries)-1].Kind == "client_response" {
				links, err := server.store.Links(ctx, id)
				must(err)
				linked := []string{}
				for _, link := range links {
					linked = append(linked, link.Relation+" "+link.ItineraryID)
				}
				return map[string]any{"kind": session.Kind, "status": session.Status, "itinerary_id": session.ItineraryID, "supplier_codes": session.SupplierCodes,
					"steps": session.Steps, "links": linked, "client": session.ClientID, "summary": session.Summary}
			}
			if tries > 2000 {
				t.Fatalf("session %s does not end: %v", id, err)
			}
			time.Sleep(time.Millisecond)
		}
	}
	send := func(user int64, request, body string, before ...string) {
		step := &retailCancelStep{Before: before, User: user, Request: request, Body: body}
		run(step, func() {
			method, target, _ := strings.Cut(request, " ")
			q := httptest.NewRequest(method, target, strings.NewReader(body))
			q.Header.Set("Content-Type", "application/json")
			q.Header.Set("Cookie", retail.SessionCookieName+"="+sessions.Issue(user, time.Now().Add(time.Hour)))
			w := httptest.NewRecorder()
			handler.ServeHTTP(w, q)
			step.Status, step.Answer = w.Code, w.Body.String()
			step.Session = ended(w.Header().Get("X-Abeds-Session"))
		})
	}
	operate := func(request, body string, before ...string) {
		step := &retailCancelStep{Before: before, Request: request, Body: body}
		run(step, func() {
			method, target, _ := strings.Cut(request, " ")
			step.Status, step.Answer, _ = server.send(method, target, "portal:operator", body, "")
		})
	}
	pass := func(before ...string) {
		run(&retailCancelStep{Before: before}, func() {
			booker.SettlePendingCaptures(ctx)
			booker.SyncSupplierConfirmations(ctx)
			booker.SettleRoomCancelReviews(ctx)
		})
	}
	// named are rooms as somebody names them.
	named := func(rooms int) []int {
		var list []int
		switch k := r.Intn(12); {
		case k < 4 || rooms == 0:
			return nil
		case k == 4:
			for at := range rooms {
				list = append(list, at)
			}
		case k == 5:
			list = []int{pick2(r, rooms, -1, 0, 99)}
		case k == 6:
			at := r.Intn(rooms)
			list = []int{at, at}
		default:
			for at := range rooms {
				if r.Intn(2) == 0 {
					list = append(list, at)
				}
			}
			if list == nil {
				list = []int{r.Intn(rooms)}
			}
		}
		r.Shuffle(len(list), func(i, j int) { list[i], list[j] = list[j], list[i] })
		return list
	}
	query := func(rooms []int) string {
		texts := make([]string, len(rooms))
		for i, room := range rooms {
			texts[i] = strconv.Itoa(room)
		}
		if len(texts) == 0 {
			return ""
		}
		if len(texts) > 1 && r.Intn(3) == 0 {
			return "?room_indexes=" + texts[0] + "&room_indexes=" + strings.Join(texts[1:], ",")
		}
		return "?room_indexes=" + strings.Join(texts, pick(",", ",%20"))
	}

	chains := map[int64][]struct {
		agency   int64
		currency string
		rate     float64
	}{9000001: {{9000001, "USD", 1}}, 9000002: {{9000001, "USD", 1}, {9000002, "TRY", 41.2}}, 9000003: {{9000001, "USD", 1}, {9000002, "TRY", 41.2}, {9000003, "EUR", 0.92}}, 9000010: {{9000010, "SAR", 3.75}}}
	users := map[int64][]int64{9000001: {9000001}, 9000002: {9000005, 9000005, 9000005, 9000001, 9000001, 9000002}, 9000003: {9000003, 9000003, 9000003, 9000005, 9000001}, 9000010: {9000004}}

	for at := range bookings {
		c = &retailCancelCase{Booking: int64(9200000 + at)}
		cases = append(cases, c)
		if mails && at == 0 {
			setup(`UPDATE own_portal.retail_agencies SET contact_email = 'office@parity.example' WHERE id = 9000002`)
			setup(`UPDATE own_portal.retail_agencies SET contact_email = 'bounce@parity.example' WHERE id = 9000010`)
			setup(`UPDATE own_portal.retail_agencies SET default_language = 'tr' WHERE id = 9000003`)
		}
		agency := []int64{9000001, 9000002, 9000002, 9000003, 9000003, 9000003, 9000010}[r.Intn(7)]
		itinerary, id := fmt.Sprintf("10779%06d", 7919*at%1000000), text(fmt.Sprintf("ABD-BKG-RETAIL%04d", at))
		rooms := []int{1, 1, 2, 2, 2, 3, 3, 4, 0}[r.Intn(9)]
		status, platform := "confirmed", "CONFIRMED"
		switch r.Intn(16) {
		case 0:
			status, platform = "on_request", pick("PENDING", "CONFIRMED", "FAILED")
		case 1:
			status = pick("pending", "cancelled", "cancelling", "cancel_review", "failed")
		case 2:
			// An operator has cancelled it, and nobody told the agency.
			platform = "CANCELLED"
		}
		// Which of the rooms were cancelled before, and whether the agency knows of it.
		hasPast, isPriced := rooms > 1 && status == "confirmed" && platform == "CONFIRMED" && r.Intn(4) == 0, r.Intn(8) > 0
		total, net, sale := 0.0, 0.0, 0.0
		var theirs, ours []any
		var taken []string
		markup := 1 + float64(r.Intn(30))/100
		for index := range rooms {
			price := *amount(500)
			total += price
			their := room(index, price)
			mine := map[string]any{"room_index": index, "room_name": their["room_name"], "board_type": pick("RO", "BB"), "adults": their["adults"]}
			roomNet, roomSale := cents(price*markup), cents(price*markup*1.1)
			net, sale = net+roomNet, sale+roomSale
			if isPriced {
				mine["net_total"], mine["sale_total"] = roomNet, roomSale
			} else if r.Intn(2) == 0 {
				their["total_amount"] = 0
			}
			if hasPast && r.Intn(2) == 0 {
				back := cents(price * float64(r.Intn(5)) / 4)
				row := pick("cancelled", "cancelled", "cancelled", "unknown", "claimed", "released")
				if row == "cancelled" {
					their["status"], their["cancelled_at"], their["refund_amount"], their["penalty_amount"] = "CANCELLED", "2026-11-05T09:08:07Z", back, cents(price-back)
				}
				taken = append(taken, fmt.Sprintf("(%d, '%s', %.2f, %.2f)", index, row, back, price-back))
				switch {
				case row == "cancelled" && r.Intn(2) == 0:
					ratio := float64(r.Intn(5)) / 4
					refund := cents(roomNet * ratio)
					mine["status"], mine["cancelled_at"], mine["agency_refund"], mine["agency_penalty"], mine["refund_ratio"] = "cancelled", "2026-11-05T09:08:07Z", refund, cents(roomNet-refund), ratio
				case row != "released" && r.Intn(3) > 0:
					mine["status"], mine["review_requested_at"] = "cancel_review", "2026-11-05T09:08:07Z"
					status = "cancel_review"
				}
			}
			theirs, ours = append(theirs, their), append(ours, mine)
		}
		if rooms == 0 {
			total = *amount(900)
			net, sale = cents(total*markup), cents(total*markup*1.1)
		}
		theirRooms, ourRooms := "NULL", "NULL"
		if rooms > 0 {
			theirRooms, ourRooms = document(theirs), document(ours)
			if r.Intn(15) == 0 {
				ourRooms = "NULL"
			}
		}
		currency, supplier := pick("USD", "USD", "SAR", "EUR"), pick("expedia", "expedia", "iol", "iol", "iol", "hyperguest", "juniper")
		setup(fmt.Sprintf(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, client_reference, property_id, property_name, room_id, room_name, checkin_date, checkout_date, occupancy, room_count, status,
			total_amount, currency, refundable, customer_first_name, customer_last_name, customer_email, sale_sar, sale_to_sar_rate, sale_usd, sale_to_usd_rate, sale_eur, sale_to_eur_rate, rooms, supplier_code, created_at, updated_at)
			VALUES (%s, '%s', 'retail:agency:%d', 'retail-%d', 'made-up', 'Hotel <A>', 'r0', 'Deluxe', '2027-06-01', '2027-06-04', 2, %d, '%s', %.2f, '%s', true, 'Jane', 'Doe', 'jane@guest.example', 100, 3.75, 26.67, 1, 24.5, 0.92, %s, '%s', '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z')`,
			id, itinerary, agency, c.Booking, max(rooms, 1), platform, total, currency, theirRooms, supplier))
		refund := "NULL, NULL"
		if platform == "CANCELLED" && r.Intn(3) > 0 {
			refund = fmt.Sprintf("%.2f, '%s'", *amount(300), pick("USD", "EUR"))
		}
		more := map[bool]string{true: "false, '2026-11-05T09:08:07Z'", false: "true, NULL"}[platform == "CANCELLED"]
		setup(fmt.Sprintf(`INSERT INTO own_portal.booking_lines (booking_id, line_number, supplier_id, supplier_code, supplier_ref_id, status, supplier_reference_context, supplier_reference_context_key_version,
			is_active, cancelled_at, supplier_refund, supplier_refund_currency, cost, cost_currency, cost_sar, cost_to_sar_rate, cost_usd, cost_to_usd_rate, cost_eur, cost_to_eur_rate, created_at, updated_at)
			SELECT %s, 1, id, code, 'SUP %d', '%s', %s, 1, %s, %s, 80, 'USD', 300, 3.75, 80, 1, 73.6, 0.92, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z' FROM own_portal.suppliers WHERE code = '%s'`,
			id, at, platform, sealed(rooms, r.Intn(5) > 1), more, refund, supplier))
		if len(taken) > 0 {
			setup(fmt.Sprintf(`INSERT INTO own_portal.booking_room_cancellations (booking_id, itinerary_id, line_id, room_index, status, claim_id, sale_amount, partner_refund, partner_penalty, currency, supplier_refund, supplier_currency, created_at, updated_at)
				SELECT booking_id, '%s', id, room, was, '00000000-0000-4000-8000-00000000000' || room, 10, back, kept, '%s', %s, 'USD', '2026-11-05T09:08:07Z', '2026-11-05T09:08:07Z'
				FROM own_portal.booking_lines, (VALUES %s) taken (room, was, back, kept) WHERE booking_id = %s ORDER BY room`, itinerary, currency, pick("NULL", "50"), strings.Join(taken, ", "), id))
		}
		// What the cards were charged, 0 for a booking on credit.
		paid, mode := 0.0, "deduct_at_payment"
		// The cards of a pending booking are not charged yet. Those are in the other recording.
		if byCard && status != "pending" && (!mails || r.Intn(2) == 0) {
			if paid = cents(net); r.Intn(3) > 0 {
				paid, mode = cents(sale), "invoice_refund"
			}
		}
		var chain []any
		var charges []string
		levels := chains[agency]
		for n, level := range levels {
			their := cents(net * (1 - float64(len(levels)-1-n)/50))
			credit := cents(their * level.rate)
			chain = append(chain, map[string]any{"agency_id": level.agency, "percent": 4, "net_total": their, "credit_currency": level.currency, "credit_amount": credit})
			charges = append(charges, fmt.Sprintf("(%d, %d, 'booking', %.2f, '%s', 'Hotel <A> 2027-06-01', 'setup', '2026-09-01T08:00:00Z')", level.agency, c.Booking, credit, level.currency))
			if paid > 0 {
				card := cents(paid * level.rate)
				chain[n].(map[string]any)["card_credit"] = card
				charges = append(charges, fmt.Sprintf("(%d, %d, 'card_payment', %.2f, '%s', 'paid by card', 'setup', '2026-09-01T08:00:00Z')", level.agency, c.Booking, -card, level.currency))
			}
		}
		// The agency's deadline lies before the supplier's, by the hours of the buffer or by something else.
		hours := pick("0", "24", "24", "72", "168")
		supplierEnds, agencyEnds := "NULL", "NULL"
		if r.Intn(5) > 0 {
			ends := pick(slices.Concat(past, soon, later)...)
			supplierEnds = text(ends)
			agencyEnds = fmt.Sprintf("'%s'::timestamptz - interval '%s hours'", ends, pick(hours, hours, hours, "24"))
		}
		reviewReason, cancelledAt, cancelledBy, itineraryID := "NULL", "NULL", "NULL", text(itinerary)
		switch status {
		case "cancel_review":
			reviewReason = "'supplier cancellation outcome unknown'"
		case "cancelled":
			cancelledAt, cancelledBy = "'2026-11-05T09:08:07Z'", "'setup'"
		case "pending", "failed":
			itineraryID = pick(itineraryID, "NULL")
		}
		setup(fmt.Sprintf(`INSERT INTO own_portal.retail_bookings (id, itinerary_id, agency_id, user_id, status, property_id, hotel_name, room_name, checkin, checkout, nights, adults, guest_first_name, guest_last_name, guest_email,
			currency, net_total, sale_total, chain, supplier_total, supplier_currency, refundability, supplier_deadline, agency_deadline, buffer_hours, payment_method, rooms, review_reason, cancelled_at, cancelled_by, created_at, updated_at)
			OVERRIDING SYSTEM VALUE VALUES (%d, %s, %d, %d, '%s', 'made-up', 'Hotel <A>', 'Deluxe', '2027-06-01', '2027-06-04', 3, 2, 'Jane', 'Doe', 'jane@guest.example',
			'%s', %.2f, %.2f, %s, %.2f, '%s', '%s', %s, %s, %s, 'credit', %s, %s, %s, %s, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z')`,
			c.Booking, itineraryID, agency, users[agency][0], status, pick("USD", "SAR", "TRY"), net, sale, document(chain), total, currency,
			pick("refundable", "refundable", "refundable", "partially_refundable", "non_refundable"), supplierEnds, agencyEnds, hours, ourRooms, reviewReason, cancelledAt, cancelledBy))
		setup(`INSERT INTO own_portal.retail_ledger (agency_id, booking_id, kind, amount, currency, note, created_by, created_at) VALUES ` + strings.Join(charges, ", "))
		if paid > 0 {
			payment := fmt.Sprintf("ps_%032d", at)
			setup(fmt.Sprintf(`INSERT INTO own_portal.retail_payment_sessions (id, agency_id, user_id, quote_id, booking_id, gateway, status, currency, total)
				SELECT '%s', agency_id, user_id, 'rq_setup', id, 'fake', 'completed', currency, %.2f FROM own_portal.retail_bookings WHERE id = %d`, payment, paid, c.Booking))
			// Most of it is known since the booking. A payment from before that has no amount.
			amount, how := fmt.Sprintf("%.2f", paid), "'"+mode+"'"
			if r.Intn(10) == 0 {
				amount, how = "NULL", "NULL"
			}
			setup(fmt.Sprintf(`UPDATE own_portal.retail_bookings SET payment_method = 'card', payment_session_id = '%s', card_amount = %s, card_commission_mode = %s WHERE id = %d`, payment, amount, how, c.Booking))
			if earned := cents(sale - net); mode == "invoice_refund" && earned > 0 {
				setup(fmt.Sprintf(`INSERT INTO own_portal.retail_commissions_payable (agency_id, booking_id, amount, currency) SELECT agency_id, id, %.2f, currency FROM own_portal.retail_bookings WHERE id = %d`, earned, c.Booking))
			}
			count := []int{1, 1, 2, 2, 3, 4}[r.Intn(6)]
			if paid < float64(count) {
				count = 1
			}
			for seq, left := 1, paid; seq <= count; seq++ {
				share := left
				if seq < count {
					share = cents(0.01 + r.Float64()*(left-0.01*float64(count-seq+1)))
				}
				left = cents(left - share)
				status, captured, refunded := "succeeded", share, 0.0
				switch k := r.Intn(24); {
				case k == 0:
					// The provider has not charged it.
					status, captured = "requires_capture", 0
				case k == 1:
					// It has, and nobody here knows.
					status, captured = "processing", 0
					setup(fmt.Sprintf(`UPDATE own_portal.retail_payment_sessions SET status = 'completing' WHERE id = '%s'`, payment))
				case k < 6 || hasPast && k < 18:
					status, refunded = "refunded", cents(share*r.Float64()/2)
				}
				made++
				ref, minor := fmt.Sprintf("pi_fake_%d", made), int64(math.Round(share*100))
				card := &payments.Authorisation{ID: ref, Status: payments.StatusCaptured, Amount: minor}
				if status == "requires_capture" {
					card.Status = payments.StatusAuthorised
				}
				cards.Auths[ref], cards.Refunds[ref] = card, int64(math.Round(refunded*100))
				events = append(events, []string{"given", ref, string(card.Status), strconv.FormatInt(minor, 10), strconv.FormatInt(cards.Refunds[ref], 10)})
				setup(fmt.Sprintf(`INSERT INTO own_portal.retail_payment_parts (session_id, seq, gateway_ref, amount, currency, status, captured_amount, refunded_amount) SELECT '%s', %d, '%s', %.2f, currency, '%s', %.2f, %.2f FROM own_portal.retail_bookings WHERE id = %d`,
					payment, seq, ref, share, status, captured, refunded, c.Booking))
			}
		}

		for range 1 + r.Intn(5) {
			user := users[agency][r.Intn(len(users[agency]))]
			if r.Intn(20) == 0 {
				user = int64(9000001 + r.Intn(7))
			}
			var before []string
			switch r.Intn(8) {
			case 0, 1:
				before = append(before, fmt.Sprintf("UPDATE own_portal.booking_lines SET supplier_reference_context = %s WHERE booking_id = %s", sealed(rooms, true), id))
			case 2, 3:
				// An operator has found out what became of the rooms nobody knew about.
				settled := pick("status = 'released'", "status = 'cancelled', partner_refund = 7.5, partner_penalty = 2.5", "status = 'cancelled', partner_refund = 0, partner_penalty = 0")
				before = append(before, fmt.Sprintf("UPDATE own_portal.booking_room_cancellations SET %s, updated_at = '2026-11-06T09:08:07Z' WHERE status IN ('unknown', 'claimed') AND booking_id = %s", settled, id),
					fmt.Sprintf("UPDATE own_portal.booking_lines SET cancellation_claim_id = NULL, cancellation_claimed_at = NULL WHERE booking_id = %s", id))
			case 4:
				if status == "on_request" {
					before = append(before, "UPDATE own_portal.bookings SET status = 'CONFIRMED' WHERE status = 'PENDING' AND booking_id = "+id)
				}
			}
			if byCard && r.Intn(8) == 0 {
				fails := []string{"fail", "refund", "broken"}
				if r.Intn(2) == 0 {
					fails = []string{"fail", "refund", "", "broken"}
				}
				cards.fails["refund"] = slices.Clone(fails[2:])
				events = append(events, fails)
			}
			one := fmt.Sprintf("/retail/v1/bookings/%d", c.Booking)
			switch k := r.Intn(20); {
			case k < 5:
				send(user, "GET "+one+"/cancellation"+query(named(rooms)), "", before...)
			case k < 13:
				body := map[string]any{}
				if list := named(rooms); list != nil {
					body["room_indexes"] = list
				}
				if r.Intn(3) == 0 {
					body["reason"] = pick(" çok geç ", "  ", "Plans <changed> & \"moved\"")
				}
				raw, err := json.Marshal(body)
				must(err)
				send(user, "POST "+one+"/cancel", string(raw), before...)
			case k < 16:
				target := "DELETE /api/v1/bookings/" + itinerary + query(named(rooms))
				operate(target, "", before...)
			case k < 17:
				operate("POST /api/v1/webhooks/simulate", fmt.Sprintf(`{"itinerary_id":"%s","event_type":"%s"}`, itinerary, pick("itinerary.cancel", "itinerary.cancel", "itinerary.supplier.confirm")), before...)
			case k < 19:
				pass(before...)
			default:
				send(user, "GET "+one, "", before...)
			}
		}
		// The next passes have nothing to do with it.
		exec(fmt.Sprintf("UPDATE own_portal.retail_bookings SET status = 'cancelled' WHERE id = %d", c.Booking))
	}

	if !byCard {
		c = &retailCancelCase{Booking: 9200000}
		cases = append(cases, c)
		for _, target := range []string{"0", "x", "1", "99999999"} {
			send(9000001, "GET /retail/v1/bookings/"+target+"/cancellation", "")
			send(9000001, "POST /retail/v1/bookings/"+target+"/cancel", "{}")
		}
		for _, rooms := range []string{"x", "1,,2", "", "%20", ",", "0&room_indexes=y", "%2B1", "1.0", "99999999999999999999", "%22"} {
			send(9000001, "GET /retail/v1/bookings/9200000/cancellation?room_indexes="+rooms, "")
		}
		for _, body := range []string{"", "{", `{"rooms":[1]}`, `{"room_indexes":["1"]}`, `{"room_indexes":[1.5]}`, `{"room_indexes":null,"reason":null}`, `[]`} {
			send(9000001, "POST /retail/v1/bookings/9200000/cancel", body)
		}
	}

	file, err := os.Create(filepath.Join(dir, "cancels.jsonl.gz"))
	must(err)
	defer file.Close()
	packed, _ := gzip.NewWriterLevel(file, gzip.BestCompression)
	defer packed.Close()
	out := json.NewEncoder(packed)
	out.SetEscapeHTML(false)
	counts, steps := map[string]int{}, 0
	said := regexp.MustCompile(`"(?:message|retail_settlement|status|partially_cancelled)":(?:"((?:[^"\\]|\\.)*)"|true)`)
	for _, c := range cases {
		must(out.Encode(c))
		for _, step := range c.Steps {
			steps++
			what, _, _ := strings.Cut(regexp.MustCompile(`\d+`).ReplaceAllString(step.Request, "#"), "?")
			words := []string{}
			for _, found := range said.FindAllStringSubmatch(step.Answer, 3) {
				if found[1] == "" {
					found[1] = "partly"
				}
				words = append(words, regexp.MustCompile(`[0-9.]*[0-9]`).ReplaceAllString(found[1], "#"))
			}
			counts[fmt.Sprintf("%-46s %3d %.150s", what, step.Status, strings.Join(words, " / "))]++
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
	t.Logf("%d cases, %d steps", len(cases), steps)
}
