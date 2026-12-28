package server

// Bookings of made-up API clients in the hands of the agencies that are linked to them: read, listed, summed up, given
// back, and followed by a wish to the hotel. The bookings are written straight into the tables. What becomes of one that
// is changed to another stay is recorded by parity_retail_bookings_test.go, which knows how to search and to quote.

import (
	"compress/gzip"
	"context"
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

	"abeds/internal/content"
	"abeds/internal/retail"
	"abeds/internal/search"
)

func TestParityRetailAPI_change(t *testing.T) {
	parityPost = keepLetters
	recordRetailBookings(t, "retail_api", 137, 900)
}

func TestParityRetailAPI_bookings(t *testing.T) {
	goldens, dsn := os.Getenv("RETAIL_API_GOLDENS"), os.Getenv("CATALOGUE_DSN")
	if goldens == "" || dsn == "" {
		t.Skip("RETAIL_API_GOLDENS or CATALOGUE_DSN is not set")
	}
	dir := filepath.Join(goldens, "retail_api")
	ctx, r := context.Background(), rand.New(rand.NewSource(131))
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
	clean, rowsSQL := script("clean.sql")+script("../retail_bookings/clean.sql"), script("rows.sql")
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
	booker.SetAPIBookings(server.bookings, parityKeyIsLive)
	handler := retail.NewHandler(retail.NewService(server.shop.Repo, log), searcher, booker, sessions, log)
	handler.SetSessionLogger(server.server.retailSessionLogger)

	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	text := func(v string) string { return "'" + strings.ReplaceAll(v, "'", "''") + "'" }
	document := func(v any) string {
		raw, err := json.Marshal(v)
		must(err)
		return text(string(raw))
	}
	cents := func(v float64) float64 { return math.Round(v*100) / 100 }
	amount := func(most int) float64 { return float64(r.Intn(most*100)) / 100 }
	// The moments around now are far enough from it for the minutes that a recording takes.
	now := time.Now().UTC().Truncate(time.Second)
	in := func(hours int) string { return now.Add(time.Duration(hours) * time.Hour).Format(time.RFC3339) }
	moments := []string{"2020-01-01T00:00:00Z", in(-5), in(12), in(40), "2090-01-01T00:00:00Z", "2027-05-20T10:00:00+03:00"}

	var cases []*retailCancelCase
	var c *retailCancelCase
	setup := func(sql string) {
		c.Setup = append(c.Setup, sql)
		exec(sql)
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
	// restore runs before the next request.
	var restore []string
	run := func(step *retailCancelStep, do func()) {
		step.Before, restore = append(restore, step.Before...), nil
		c.Steps = append(c.Steps, step)
		for _, sql := range step.Before {
			exec(sql)
		}
		search.ParityAsked.List = nil
		do()
		step.Asked = search.ParityAsked.List
		var rows string
		must(pool.QueryRow(ctx, rowsSQL, c.Booking).Scan(&rows))
		step.Rows = json.RawMessage(rows)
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
	operate := func(request, body string) {
		step := &retailCancelStep{Request: request, Body: body}
		run(step, func() {
			method, target, _ := strings.Cut(request, " ")
			step.Status, step.Answer, _ = server.send(method, target, "portal:operator", body, "")
		})
	}

	names := []string{"Jane", "=HYPERLINK(\"x\")", "Mary, Ann", "Ömer", "O'Neil"}
	room := func(at int, total float64, isGone bool) map[string]any {
		room := map[string]any{"room_index": at, "room_id": "r" + strconv.Itoa(at), "room_name": pick("Deluxe & Co", "Çift kişilik", ""), "adults": 1 + r.Intn(3), "total_amount": total, "refundable": true}
		if board := pick("RO", "BB", ""); board != "" {
			room["board_type"] = board
		}
		if r.Intn(3) == 0 {
			room["children_ages"] = []int{r.Intn(17), 4}[:1+r.Intn(2)]
		}
		if r.Intn(2) == 0 {
			room["guests"] = []any{map[string]any{"title": "Mr", "first_name": pick(names...), "last_name": "Doe"}, map[string]any{"first_name": "Çınar", "last_name": "<Yılmaz>", "age": 7}}[:1+r.Intn(2)]
		}
		if r.Intn(4) == 0 {
			room["cancellation_policy"] = "Free until <noon> & then the first night"
		}
		window := func(start string) map[string]any {
			if r.Intn(2) == 0 {
				return map[string]any{"start": start, "percent": 10 + r.Intn(90)}
			}
			return map[string]any{"start": start, "end": "2091-01-01T00:00:00Z", "amount": amount(300), "currency": pick("USD", "SAR")}
		}
		switch r.Intn(8) {
		case 0:
			room["refundable"], room["refundability"] = false, "non_refundable"
		case 1:
			room["refundable"] = false
		case 2:
			room["refundability"], room["cancel_deadline"] = "refundable", pick(moments...)
		case 3, 4:
			room["cancel_penalties"] = []any{window(pick(moments[2:4]...)), window(moments[4])}
			room["cancel_deadline"] = pick(moments...)
		case 5:
			room["refundable"], room["refundability"] = false, "partially_refundable"
			room["cancel_penalties"] = []any{window(pick(moments[:2]...))}
		case 6:
			room["cancel_deadline"] = pick("soon", "", "", "")
		}
		if isGone {
			back := cents(total * float64(r.Intn(5)) / 4)
			room["status"], room["cancelled_at"], room["refund_amount"], room["penalty_amount"] = "CANCELLED", "2026-11-05T09:08:07Z", back, cents(total-back)
		}
		return room
	}
	taxes := func() []any {
		var lines []any
		for range r.Intn(4) {
			line := map[string]any{"kind": pick("tax", "fee"), "name": pick("sales_tax", "resort_fee", "city_tax", "a made-up city tax"), "amount": amount(90), "currency": pick("USD", "USD", "SAR", ""), "included": r.Intn(2) == 0}
			if line["included"] == false && r.Intn(2) == 0 {
				line["local_amount"], line["local_currency"] = amount(400), pick("AED", "TRY")
			}
			lines = append(lines, line)
		}
		return lines
	}

	// named are rooms as somebody names them.
	named := func(rooms int) []int {
		switch k := r.Intn(8); {
		case k < 3 || rooms == 0:
			return nil
		case k == 3:
			return []int{pick2(r, rooms, -1, 0, 99)}
		case k == 4:
			at := r.Intn(rooms)
			return []int{at, at}
		}
		list := r.Perm(rooms)
		return list[:1+r.Intn(rooms)]
	}
	query := func(rooms []int) string {
		texts := make([]string, len(rooms))
		for i, room := range rooms {
			texts[i] = strconv.Itoa(room)
		}
		if len(texts) == 0 {
			return ""
		}
		return "?room_indexes=" + strings.Join(texts, ",")
	}
	wish := func() string {
		fields := map[string]any{"type": "other", "message": pick("Please add a cot", " line one\r\nline two ", "")}
		switch r.Intn(3) {
		case 0:
			fields = map[string]any{"type": "guest_name", "guest": map[string]any{"first_name": pick("Ayşe", " Mary Ann ", "J0hn"), "last_name": "Kaya"}}
		case 1:
			fields = map[string]any{"type": "special_request", "special_request": pick("Late <arrival> & quiet", " High floor\nplease ", "")}
		}
		if r.Intn(2) == 0 {
			fields["room_index"] = pick2(r, 0, 0, 0, 1, 7)
		}
		raw, err := json.Marshal(fields)
		must(err)
		return string(raw)
	}

	// Somebody of every role, and what makes a client one that nobody can see the bookings of.
	people := []int64{9000001, 9000001, 9000001, 9000001, 9000001, 9000001, 9000001, 9000008, 9000008, 9000009, 9000010, 9000006, 9000005, 9000003, 9000004}
	closed := func() (string, string) {
		client := `UPDATE own_portal.clients SET status = 'active', api_key = 'key-free' WHERE name = 'Free'`
		link := `UPDATE own_portal.client_retail_links SET agency_suspended_by_client = false, agency_id = 9000001 WHERE client_id < 9000000 AND agency_id >= 9000000`
		switch r.Intn(5) {
		case 0:
			return `UPDATE own_portal.clients SET status = 'suspended' WHERE name = 'Free'`, client
		case 1:
			return `UPDATE own_portal.clients SET api_key = NULL WHERE name = 'Free'`, client
		case 2:
			return `UPDATE own_portal.clients SET api_key = 'key-gone' WHERE name = 'Free'`, client
		case 3:
			return `UPDATE own_portal.client_retail_links SET agency_suspended_by_client = true WHERE agency_id = 9000001`, link
		}
		return `UPDATE own_portal.client_retail_links SET agency_id = 9000002 WHERE agency_id = 9000001`, link
	}
	days := []string{"", "", "", "2026-11-15", "2026-12-01", "2027-05-28", "2027-06-01", "2027-06-10"}
	params := func(fields ...string) string {
		var asked []string
		for at := 0; at < len(fields); at += 2 {
			if fields[at+1] != "" {
				asked = append(asked, fields[at]+"="+fields[at+1])
			}
		}
		if asked == nil {
			return ""
		}
		return "?" + strings.Join(asked, "&")
	}
	// look reads what is about all bookings.
	look := func(times int) {
		for range times {
			user := people[r.Intn(len(people))]
			var before []string
			if r.Intn(6) == 0 {
				one, back := closed()
				before = []string{one}
				defer func() { restore = append(restore, back) }()
			}
			from, to := pick(days...), pick(days...)
			if r.Intn(20) == 0 {
				from, to = pick("2026-13-01", "2026-1-1", "x"), ""
			} else if r.Intn(20) == 0 {
				from, to = "", pick("20261201", "01.12.2026")
			}
			status := pick("", "", "", "confirmed", "on_request", "cancelled", "failed", "CONFIRMED")
			switch r.Intn(7) {
			case 0, 1:
				send(user, "GET /retail/v1/api-bookings"+params("status", status, "from", from, "to", to, "itinerary_id", pick("", "", "", "", "10880007919", "1088"), "client_reference", pick("", "", "", "", "REF-7", "REF-9", "REF-12", "ref"),
					"email", pick("", "", "", "", "jane@guest.example", "JANE@guest.example"), "sort", pick("", "", "created_desc", "created_asc", "checkin_asc", "price"), "limit", pick("", "3", "5", "201", "0", "-1", "x"), "offset", pick("", "", "", "2", "-1")), "", before...)
			case 2:
				send(user, "GET /retail/v1/api-bookings/summary"+params("from", from, "to", to, "by", pick("", "", "checkin", "created")), "", before...)
			case 3:
				send(user, "GET /retail/v1/me", "", before...)
			case 4, 5:
				send(user, "GET /retail/v1/reports/summary"+params("from", from, "to", to, "by", pick("", "checkin"), "agency_id", pick("", "", "", "9000001", "9000002", "0"), "status", status), "", before...)
			case 6:
				send(user, "GET /retail/v1/reports/bookings"+params("from", from, "to", to, "by", pick("", "checkin"), "agency_id", pick("", "", "", "9000001", "9000002", "0"), "status", status, "format", pick("", "csv"), "lang", pick("", "en", "tr")), "", before...)
			}
			if len(before) > 0 {
				return
			}
		}
	}

	const total = 1000
	for at := range total {
		booking := int64(10880000000 + 7919*at%1000000)
		c = &retailCancelCase{Booking: booking}
		cases = append(cases, c)
		if at == 0 {
			setup(`INSERT INTO own_portal.retail_users (id, agency_id, email, full_name, password_hash, role, status, created_by) OVERRIDING SYSTEM VALUE
				VALUES (9000008, 9000001, 'user8@parity.example', 'Jane Doe 8', 'pbkdf2-sha256$1$AA$AA', 'operations', 'active', 'setup'), (9000009, 9000001, 'user9@parity.example', 'Jane Doe 9', 'pbkdf2-sha256$1$AA$AA', 'sales_agent', 'active', 'setup'),
				(9000010, 9000001, 'user10@parity.example', 'Jane Doe 10', 'pbkdf2-sha256$1$AA$AA', 'viewer', 'active', 'setup')`)
			for _, sql := range parityAPILinks {
				setup(sql)
			}
			// The agency has bookings of its own too, which come first in its reports.
			setup(`INSERT INTO own_portal.retail_bookings (id, itinerary_id, agency_id, user_id, status, property_id, hotel_name, room_name, board_type, checkin, checkout, nights, adults, guest_first_name, guest_last_name, guest_email,
				currency, net_total, sale_total, chain, supplier_total, supplier_currency, refundability, payment_method, created_at)
				OVERRIDING SYSTEM VALUE SELECT 9200000 + n, 'OWN' || n, 9000001, 9000001, CASE WHEN n = 2 THEN 'cancelled' WHEN n = 3 THEN 'failed' ELSE 'confirmed' END, 'made-up', 'Own <Hotel>', 'Deluxe', 'BB', '2027-06-01', '2027-06-04', 3, 2, 'Jane', 'Doe', 'jane@guest.example',
				'USD', 100 + n, 120 + n, jsonb_build_array(jsonb_build_object('agency_id', 9000001, 'percent', 4, 'net_total', 100 + n, 'credit_currency', 'USD', 'credit_amount', 100 + n)), 90, 'USD', 'refundable', 'credit', '2026-12-01T08:00:00Z'::timestamptz + n * interval '1 hour' FROM generate_series(1, 5) n`)
		}
		client := pick("key-free", "key-free", "key-free", "key-free", "key-free", "key-free", "key-free", "key-free", "key-free", "key-free", "key-free", "key-free", "key-test", "key-test", "key-some")
		rooms := []int{1, 1, 1, 2, 2, 3, 0}[r.Intn(7)]
		status := pick("CONFIRMED", "CONFIRMED", "CONFIRMED", "CONFIRMED", "CONFIRMED", "CONFIRMED", "PENDING", "PENDING", "CANCELLED", "FAILED", "BOOKING")
		price, gone := 0.0, 0
		var theirs []any
		for index := range rooms {
			one := amount(700)
			isGone := status == "CANCELLED" || rooms > 1 && gone < rooms-1 && status == "CONFIRMED" && r.Intn(5) == 0
			if isGone {
				gone++
			}
			price += one
			theirs = append(theirs, room(index, one, isGone))
		}
		if rooms == 0 {
			price = amount(900)
		}
		terms := map[string]any{}
		if lines := taxes(); lines != nil {
			terms["tax_lines"] = lines
		}
		if r.Intn(3) == 0 {
			terms["remarks"] = []string{pick("<p>Check-in from <b>15:00</b>.</p>", "   "), "Passport needed."}[:1+r.Intn(2)]
		}
		// Some stays are over, one ends today, and some are the next ones.
		checkin := time.Date(2027, 5, 25+r.Intn(40), 0, 0, 0, 0, time.UTC)
		nights := 1 + r.Intn(6)
		switch r.Intn(8) {
		case 0:
			checkin = now.AddDate(0, 0, -nights-r.Intn(3))
		case 1:
			checkin = now.AddDate(0, 0, -1+r.Intn(4))
		}
		made := time.Date(2026, 11, 1+r.Intn(50), r.Intn(24), at%60, at/60, 0, time.UTC)
		id := text(fmt.Sprintf("ABD-BKG-RETAIL%04d", at))
		theirRooms := "NULL"
		if rooms > 0 {
			theirRooms = document(theirs)
		}
		setup(fmt.Sprintf(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, client_reference, property_id, property_name, room_id, room_name, checkin_date, checkout_date, occupancy, room_count, status,
			total_amount, currency, refundable, customer_first_name, customer_last_name, customer_email, customer_phone, special_instructions, hcn, sale_sar, sale_to_sar_rate, sale_usd, sale_to_usd_rate, sale_eur, sale_to_eur_rate, rooms, rate_terms, supplier_code, created_at, updated_at)
			VALUES (%s, '%d', '%s', %s, 'made-up', %s, 'r0', %s, '%s', '%s', %d, %d, '%s', %.2f, '%s', %t, %s, %s, 'jane@guest.example', %s, %s, %s, 100, 3.75, 26.67, 1, 24.5, 0.92, %s, %s, %s, '%s', '%s')`,
			id, booking, client, pick("NULL", fmt.Sprintf("'REF-%d'", at), fmt.Sprintf("'REF-%d'", at)), text(pick("Hotel <A>", "Çırağan & Co", "=1+1 Hotel")), text(pick("Deluxe, sea view", "Çift kişilik")), checkin.Format(time.DateOnly), checkin.AddDate(0, 0, nights).Format(time.DateOnly),
			1+r.Intn(3), max(rooms, r.Intn(2)), status, price, pick("USD", "USD", "SAR", "EUR"), r.Intn(4) > 0, text(pick(names...)), text(pick("Doe", "Yılmaz")), pick("NULL", "'+90 212 555 01 02'"), pick("NULL", "'High floor'"), pick("NULL", "''", "' HCN-77 '"),
			theirRooms, document(terms), "'iol'", made.Format(time.RFC3339), made.Add(time.Hour).Format(time.RFC3339)))
		line := map[bool]string{true: "false, '2026-11-05T09:08:07Z'", false: "true, NULL"}[status == "CANCELLED"]
		setup(fmt.Sprintf(`INSERT INTO own_portal.booking_lines (booking_id, line_number, supplier_id, supplier_code, supplier_ref_id, status, supplier_reference_context, supplier_reference_context_key_version,
			is_active, cancelled_at, cost, cost_currency, cost_sar, cost_to_sar_rate, cost_usd, cost_to_usd_rate, cost_eur, cost_to_eur_rate, created_at, updated_at)
			SELECT %s, 1, id, code, 'SUP %d', '%s', %s, 1, %s, 80, 'USD', 300, 3.75, 80, 1, 73.6, 0.92, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z' FROM own_portal.suppliers WHERE code = 'iol'`,
			id, at, status, parityCancelState(t, r, rooms, price), line))
		if r.Intn(20) == 0 {
			setup(fmt.Sprintf(`INSERT INTO own_portal.booking_changes (change_id, client_id, status, old_itinerary_id, new_itinerary_id, created_at, completed_at) VALUES ('PARITY-%d', '%s', '%s', %s, '2026-11-05T09:08:07Z', '2026-11-05T10:00:00Z')`,
				at, client, pick("completed", "failed", "new_booked_old_cancel_unknown"), pick(fmt.Sprintf("'%d', '%d'", booking, 10999000000+at), fmt.Sprintf("'%d', '%d'", 10999000000+at, booking))))
		}

		one := fmt.Sprintf("/retail/v1/api-bookings/%d", booking)
		for range 2 + r.Intn(4) {
			user := people[r.Intn(len(people))]
			if client == "key-test" && r.Intn(4) > 0 {
				user = 9000004
			}
			var before []string
			back := ""
			if r.Intn(20) == 0 {
				before = make([]string, 1)
				before[0], back = closed()
			}
			switch k := r.Intn(20); {
			case k < 6:
				send(user, "GET "+one, "", before...)
			case k < 9:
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
			case k < 15:
				send(user, "POST "+one+"/change-requests", wish(), before...)
			case k == 15:
				send(user, "GET "+one+"/change-requests", "", before...)
			case k == 16:
				// The quote is not there, so the booking stays as it is.
				send(user, "POST "+one+"/change", pick(`{"quote_id":"rq_unknown"}`, `{"quote_id":" "}`, `{}`, `{"quote_id":" rq_unknown ","special_requests":"x"}`), before...)
			case k == 17:
				operate(fmt.Sprintf("DELETE /api/v1/bookings/%d%s", booking, query(named(rooms))), "")
			case k == 18:
				operate(fmt.Sprintf("GET /api/v1/bookings/%d", booking), "")
			default:
				send(user, "GET "+one+"/voucher"+pick("?price=1", "?price=1&lang=tr"), "", before...)
			}
			if back != "" {
				restore = append(restore, back)
			}
		}
		if at%4 == 0 {
			look(5)
		}
	}

	c = &retailCancelCase{Booking: 10880000000}
	cases = append(cases, c)
	for _, target := range []string{"0", "x", "%20", "10880000000%20", "10880%09", strings.Repeat("9", 64), strings.Repeat("9", 65), "10999999999", "OWN1"} {
		for _, rest := range []string{"", "/cancellation", "/voucher", "/change-requests"} {
			send(9000001, "GET /retail/v1/api-bookings/"+target+rest, "")
		}
		for _, rest := range []string{"/cancel", "/change", "/change-requests"} {
			send(9000001, "POST /retail/v1/api-bookings/"+target+rest, "{}")
		}
	}
	first := "/retail/v1/api-bookings/10880000000"
	restore = append(restore, `UPDATE own_portal.bookings SET client_id = 'key-free', status = 'CONFIRMED' WHERE itinerary_id = '10880000000'`)
	for _, rooms := range []string{"x", "1,,2", "", ",", "0&room_indexes=y", "1.0"} {
		send(9000001, "GET "+first+"/cancellation?room_indexes="+rooms, "")
	}
	for _, body := range []string{"", "{", `{"rooms":[1]}`, `{"room_indexes":["1"]}`, `[]`, `{"type":1}`} {
		for _, rest := range []string{"/cancel", "/change", "/change-requests"} {
			send(9000001, "POST "+first+rest, body)
			send(9000010, "POST "+first+rest, body)
		}
	}

	file, err := os.Create(filepath.Join(dir, "bookings.jsonl.gz"))
	must(err)
	defer file.Close()
	packed, _ := gzip.NewWriterLevel(file, gzip.BestCompression)
	defer packed.Close()
	out := json.NewEncoder(packed)
	out.SetEscapeHTML(false)
	counts, steps := map[string]int{}, 0
	said := regexp.MustCompile(`"(?:message|status)":"((?:[^"\\]|\\.)*)"`)
	for _, c := range cases {
		must(out.Encode(c))
		for _, step := range c.Steps {
			steps++
			what, _, _ := strings.Cut(regexp.MustCompile(`\d{2,}`).ReplaceAllString(step.Request, "#"), "?")
			words := ""
			if found := said.FindStringSubmatch(step.Answer); found != nil && !strings.HasSuffix(what, "api-bookings") {
				words = regexp.MustCompile(`[0-9.]*[0-9]`).ReplaceAllString(found[1], "#")
			}
			counts[fmt.Sprintf("%-50s %3d %.120s", what, step.Status, words)]++
		}
	}
	list := []string{}
	for name := range counts {
		list = append(list, name)
	}
	slices.Sort(list)
	for _, name := range list {
		t.Logf("%5d  %s", counts[name], name)
	}
	t.Logf("%d cases, %d steps", len(cases), steps)
}
