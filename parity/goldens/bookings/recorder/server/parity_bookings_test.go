package server

// Reading, listing and correcting bookings over HTTP and gRPC. The bookings are made up and written straight
// into the tables, so that every form a row can have is there.

import (
	"compress/gzip"
	"context"
	"encoding/json"
	"fmt"
	"math/rand"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"google.golang.org/grpc"
	"google.golang.org/protobuf/proto"

	pb "abeds/internal/grpcapi/abedspb"
)

// bookingsStart is the first line: when the rest was recorded, and the SQL that writes the bookings.
type bookingsStart struct {
	Now   string   `json:"now"`
	Setup []string `json:"setup"`
}

type bookingsStep struct {
	// Key is an API key, or portal:operator and portal:viewer.
	Key     string `json:"key"`
	Target  string `json:"target"`
	Request string `json:"request,omitempty"`

	Status  int    `json:"status"`
	Body    string `json:"body"`
	Message string `json:"message,omitempty"`
	// Session is what the log has of a request that is logged.
	Session map[string]any `json:"session,omitempty"`
	// Row is the booking after a change, and Events what its client is sent.
	Row    json.RawMessage `json:"row,omitempty"`
	Events json.RawMessage `json:"events,omitempty"`
}

func TestParityBookings(t *testing.T) {
	dir, dsn := os.Getenv("BOOKINGS_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("BOOKINGS_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	ctx, r := context.Background(), rand.New(rand.NewSource(47))
	server := newParityServer(t, dsn)
	must, pool := server.must, server.pool
	exec := func(sql string) {
		if _, err := pool.Exec(ctx, sql); err != nil {
			t.Fatalf("%v: %s", err, sql)
		}
	}
	raw, err := os.ReadFile(filepath.Join(dir, "clean.sql"))
	must(err)
	clean := string(raw)
	exec(clean)
	defer exec(clean)

	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	text := func(v string) string { return "'" + strings.ReplaceAll(v, "'", "''") + "'" }
	document := func(v any) string {
		raw, err := json.Marshal(v)
		must(err)
		return text(string(raw)) + "::jsonb"
	}
	maybe := func(sql string) string {
		if r.Intn(5) == 0 {
			return "NULL"
		}
		return sql
	}
	taxLines := func() []any {
		var lines []any
		for range r.Intn(4) {
			line := map[string]any{"kind": pick("tax", "fee"), "name": pick("city_tax", "tax_and_service_fee", "Resort <fee>"), "amount": float64(r.Intn(20000)) / 100,
				"currency": pick("USD", "SAR", "EUR", "sar", ""), "included": r.Intn(2) == 0}
			if r.Intn(2) == 0 {
				line["type"], line["category"], line["description"] = pick("city_tax", "taxes_and_fees"), pick("tax", "fee"), pick("", "Paid at the hotel")
			}
			if r.Intn(3) == 0 {
				line["local_amount"], line["local_currency"] = float64(r.Intn(9000))/100, pick("AED", "TRY")
			}
			lines = append(lines, line)
		}
		return lines
	}
	rooms := func(cancelled bool) []any {
		var list []any
		for at := range 1 + r.Intn(3) {
			room := map[string]any{"room_index": at, "adults": 1 + r.Intn(3)}
			if r.Intn(6) > 0 {
				room["room_id"], room["room_name"], room["rate_id"], room["rate_plan_id"] = "r"+pick("1", "2"), pick("", "Deluxe & Co", "Çift kişilik"), pick("", "0123456789abcdef0123456789abcdef"), pick("", "supplier-code-7")
				room["total_amount"], room["nightly_amount"], room["refundable"] = float64(r.Intn(90000))/100, float64(r.Intn(90000))/300, r.Intn(2) == 0
				room["board_type"], room["bed_type"], room["refundability"] = pick("", "room_only", "breakfast"), pick("", "1 King Bed"), pick("", "refundable", "partially_refundable")
			}
			if r.Intn(3) == 0 {
				room["children_ages"], room["guests"] = []int{0, 7}, []any{map[string]any{"first_name": "Ali", "last_name": "Kaya"}, map[string]any{"first_name": "Ayşe", "last_name": "Kaya", "title": "Mrs", "birth_date": "1990-01-02"}}
			}
			if r.Intn(3) == 0 {
				room["cancellation_policy"], room["cancel_deadline"], room["remarks"] = "Free cancellation until <then>.", "2027-01-05T12:00:00Z", []string{"No smoking", "a & b"}
				room["cancel_penalties"] = []any{map[string]any{"start": "2027-01-05T12:00:00Z", "end": "", "amount": 12.5, "currency": "USD"}, map[string]any{"start": "2027-01-06T12:00:00Z", "percent": 50, "nights": 1}}
				if lines := taxLines(); lines != nil {
					room["tax_lines"] = lines
				}
			}
			if cancelled && r.Intn(2) == 0 {
				room["status"], room["cancelled_at"] = "CANCELLED", "2026-11-05T09:08:07Z"
				if r.Intn(4) > 0 {
					room["refund_amount"], room["penalty_amount"] = float64(r.Intn(30000))/100, float64(r.Intn(30000))/100
				}
			}
			list = append(list, room)
		}
		return list
	}
	terms := func() map[string]any {
		terms := map[string]any{}
		if lines := taxLines(); lines != nil {
			terms["tax_lines"] = lines
		}
		if r.Intn(2) == 0 {
			terms["remarks"] = []string{"Room only", "Pool <closed>\nuntil May"}
		}
		if r.Intn(3) == 0 {
			terms["terms_links"] = []any{map[string]any{"type": "general", "label": "Terms", "url": "https://supplier.example/terms?a=1&b=2"}}
		}
		return terms
	}

	// The bookings.
	type made struct{ itinerary, client, status, property, email, reference string }
	var all []made
	start := bookingsStart{Now: time.Now().UTC().Format(time.RFC3339)}
	setup := func(sql string) {
		start.Setup = append(start.Setup, sql)
		exec(sql)
	}
	base := time.Date(2026, 9, 1, 8, 0, 0, 0, time.UTC)
	for at := range 160 {
		b := made{itinerary: fmt.Sprintf("10777%06d", 7919*at%1000000), property: "made-up-" + pick("a", "b", "c"), email: pick("guest.one@guest.example", "Guest.Two@guest.example", "x@guest.example")}
		client, reference := "NULL", "NULL"
		switch k := r.Intn(10); {
		case k < 5:
			b.client = "key-free"
		case k < 7:
			b.client = "key-some"
		case k < 8:
			b.client = "key-test"
		case k < 9:
			b.client = "retail:agency:777"
		}
		if b.client != "" {
			client = text(b.client)
			if r.Intn(3) == 0 {
				b.reference = fmt.Sprintf("REF %d ü", at)
				reference = text(b.reference)
			}
		}
		b.status = pick("CONFIRMED", "CONFIRMED", "CONFIRMED", "CANCELLED", "PENDING", "HELD", "BOOKING", "FAILED")
		supplier := pick("expedia", "expedia", "expedia", "Expedia", "iol", "juniper", "juniper_uat", "unknown-co", "")
		supplierID, code := "NULL", text(supplier)
		if supplier == "" {
			code = pick("NULL", "''")
		} else if r.Intn(4) > 0 {
			supplierID = "(SELECT id FROM own_portal.suppliers WHERE code = lower(" + code + "))"
		}
		kept, stated := maybe(document(rooms(r.Intn(3) == 0))), maybe(document(terms()))
		if r.Intn(12) == 0 {
			kept, stated = pick("'null'::jsonb", "'[]'::jsonb", "'{}'::jsonb"), pick("'null'::jsonb", "'[]'::jsonb", "'{}'::jsonb")
		}
		checkin := time.Date(2027, time.Month(1+r.Intn(4)), 1+r.Intn(28), 0, 0, 0, 0, time.UTC)
		setup(fmt.Sprintf(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, client_reference, property_id, property_name, room_id, room_name, rate_plan_id,
			checkin_date, checkout_date, occupancy, room_count, status, total_amount, currency, refundable, customer_first_name, customer_last_name, customer_email, customer_phone,
			special_instructions, hcn, sale_sar, sale_to_sar_rate, sale_usd, sale_to_usd_rate, sale_eur, sale_to_eur_rate, supplier_id, supplier_code, request_session_id, rooms, rate_terms, created_at, updated_at)
			VALUES ('ABD-BKG-PARITY%04d', '%s', %s, %s, '%s', %s, %s, %s, %s, '%s', '%s', %d, %s, '%s', %d.%02d, '%s', %t, %s, %s, '%s', %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, '%s', '%s')`,
			at, b.itinerary, client, reference, b.property, maybe(text("Hotel <A> & Söhne")), maybe("'r1'"), maybe("'Deluxe Room'"), maybe("'supplier-code-7'"),
			checkin.Format("2006-01-02"), checkin.AddDate(0, 0, 1+r.Intn(20)).Format("2006-01-02"), 1+r.Intn(6), maybe(fmt.Sprint(1+r.Intn(3))), b.status, r.Intn(9000), r.Intn(100), pick("USD", "SAR", "EUR", "AED"), r.Intn(2) == 0,
			text(pick("Jane", "Ömer", "Test", " Ann ")), text(pick("Doe", "O'Neil", "Test")), b.email, maybe("'+90 212 555 01 02'"),
			maybe(text(pick("", "Late arrival, <please> & thanks"))), maybe(text(pick("", "HCN-77 <1>"))), maybe("1234.56"), maybe("3.75"), maybe("329.2160"), maybe("0.26666667"), maybe("302.8787"), maybe("0.24533333"),
			supplierID, code, maybe("'ses_made_up'"), kept, stated,
			base.Add(time.Duration(r.Intn(40))*time.Hour).Format(time.RFC3339), base.Add(time.Duration(100+r.Intn(4000))*time.Second*61).Format(time.RFC3339Nano)))
		all = append(all, b)
	}
	of := func(owns func(made) bool) []made {
		var some []made
		for _, b := range all {
			if owns(b) {
				some = append(some, b)
			}
		}
		return some
	}
	for at := range 60 {
		old, new := all[r.Intn(len(all))], text(all[r.Intn(len(all))].itinerary)
		owner := pick(old.client, old.client, "key-another")
		if r.Intn(8) == 0 {
			new = pick("NULL", "''")
		}
		start.Setup = append(start.Setup, fmt.Sprintf(`INSERT INTO own_portal.booking_changes (change_id, client_id, status, old_itinerary_id, new_itinerary_id, created_at)
			VALUES ('PARITY-%d', %s, '%s', '%s', %s, '%s') ON CONFLICT DO NOTHING`, at, text(owner), pick("in_progress", "completed", "completed", "new_booked_old_cancel_unknown", "failed", "awaiting_new_confirmation"),
			old.itinerary, new, base.Add(time.Duration(r.Intn(3))*time.Hour).Format(time.RFC3339)))
		exec(start.Setup[len(start.Setup)-1])
	}
	for key, events := range map[string]string{"key-free": "NULL", "key-some": "ARRAY['booking.created']"} {
		setup(fmt.Sprintf(`INSERT INTO own_portal.partner_webhook_subscriptions (client_id, url, events, test_mode, secret_ciphertext, secret_nonce)
			VALUES ('%s', 'https://partner.example/hook', %s, false, '\x00', '\x00')`, key, events))
	}

	var steps []*bookingsStep
	http := func(key, method, target, body string) {
		step := &bookingsStep{Key: key, Target: method + " " + target, Request: body}
		code, answer, headers := server.send(method, target, key, body, "")
		step.Status, step.Body, step.Session = code, answer, server.session(headers.Get("X-Abeds-Session"))
		steps = append(steps, step)
	}
	call := func(key, method string, request proto.Message, run func(context.Context, ...grpc.CallOption) (proto.Message, error)) {
		step := &bookingsStep{Key: key, Target: method, Request: server.wire(request)}
		var id string
		step.Status, step.Message, step.Body, id = server.call(key, run)
		step.Session = server.session(id)
		steps = append(steps, step)
	}
	list := func(key string, request *pb.ListBookingsRequest) {
		call(key, "List", request, func(ctx context.Context, options ...grpc.CallOption) (proto.Message, error) {
			return server.client.List(ctx, request, options...)
		})
	}
	get := func(key, itinerary string) {
		request := &pb.GetBookingRequest{ItineraryId: itinerary}
		call(key, "Get", request, func(ctx context.Context, options ...grpc.CallOption) (proto.Message, error) {
			return server.client.Get(ctx, request, options...)
		})
	}
	notices := func(key, itinerary string) {
		request := &pb.GetBookingNotificationsRequest{ItineraryId: itinerary}
		call(key, "GetNotifications", request, func(ctx context.Context, options ...grpc.CallOption) (proto.Message, error) {
			return server.client.GetNotifications(ctx, request, options...)
		})
	}

	clients := []string{"key-free", "key-some", "key-test"}
	operators := []string{"portal:operator", "portal:viewer"}
	paths := []string{"/client/v1/bookings", "/api/v1/bookings", "/api/v1/expedia/bookings"}
	// Not "quote" and "%2F": for both the services say in different words that there is nothing.
	odd := []string{"unknown", "TEST-", "TEST-10123456789", "TEST-abc é", "test-10123456789", " 10777000000", "10777000000 "}

	// Lists. Those of the portal name a property that only the made-up bookings have.
	for range 260 {
		key := pick(append(clients, "key-free", "key-free", operators[0], operators[1])...)
		some := all[r.Intn(len(all))]
		fields := map[string]string{}
		if strings.HasPrefix(key, "portal:") {
			fields["property_id"] = some.property
		}
		for range r.Intn(4) {
			switch r.Intn(11) {
			case 0:
				fields["status"] = pick("CONFIRMED", "confirmed", "Pending", "CANCELLED", "BOOKING", "FAILED", "other")
			case 1:
				fields["property_id"] = some.property
			case 2:
				fields["itinerary_id"] = some.itinerary
			case 3:
				fields["email"] = strings.ToUpper(some.email)
			case 4:
				fields["checkin_from"] = pick("2027-02-01", "2027-03-15", "2027/02/01", "20270201")
			case 5:
				fields["checkin_to"] = pick("2027-02-28", "2027-01-31", "March 5, 2027")
			case 6:
				fields["client_reference"] = pick(some.reference, "nothing")
			case 7:
				fields["sort"] = pick("created_asc", "checkin_asc", "created_desc", "other")
			case 8:
				fields["limit"] = pick("1", "7", "0", "-3", "1000", "250", "x")
			case 9:
				fields["offset"] = pick("1", "5", "-2", "10000", "10001", "500", "x")
			case 10:
				fields["client_id"] = "key-some"
			}
		}
		if r.Intn(3) == 0 && !strings.HasPrefix(key, "portal:") {
			number := func(name string) int32 {
				var n int32
				fmt.Sscan(fields[name], &n)
				return n
			}
			list(key, &pb.ListBookingsRequest{Status: fields["status"], PropertyId: fields["property_id"], ItineraryId: fields["itinerary_id"], Email: fields["email"], CheckinFrom: fields["checkin_from"],
				CheckinTo: fields["checkin_to"], Limit: number("limit"), Offset: number("offset"), Sort: fields["sort"], ClientReference: fields["client_reference"]})
			continue
		}
		query := url.Values{}
		for name, value := range fields {
			query.Set(name, pick(value, value, " "+value+" "))
		}
		target := paths[r.Intn(3)]
		if len(query) > 0 {
			target += "?" + query.Encode()
		}
		http(key, "GET", target, "")
	}

	// Every booking as its owner, an operator and somebody else read it.
	owners := func(b made) string {
		if b.client == "" || strings.HasPrefix(b.client, "retail:") {
			return pick(operators...)
		}
		return b.client
	}
	for _, b := range all {
		for _, key := range []string{owners(b), pick(append(clients, operators...)...)} {
			if r.Intn(3) == 0 && !strings.HasPrefix(key, "portal:") {
				get(key, b.itinerary)
			} else {
				http(key, "GET", paths[r.Intn(3)]+"/"+b.itinerary, "")
			}
			if r.Intn(3) == 0 && !strings.HasPrefix(key, "portal:") {
				notices(key, b.itinerary)
			} else {
				http(key, "GET", paths[r.Intn(3)]+"/"+b.itinerary+"/notifications", "")
			}
		}
	}
	for _, itinerary := range odd {
		for _, key := range append(clients, operators...) {
			http(key, "GET", paths[r.Intn(3)]+"/"+url.PathEscape(itinerary), "")
			http(key, "GET", paths[r.Intn(3)]+"/"+url.PathEscape(itinerary)+"/notifications", "")
		}
	}
	for range 40 {
		itinerary := fmt.Sprintf("TEST-10%09d", r.Intn(1000000000))
		http("key-test", "GET", paths[r.Intn(3)]+"/"+itinerary, "")
		get("key-test", itinerary)
		notices("key-test", itinerary)
	}
	get("key-free", "")
	notices("key-free", "")

	// Corrections, each with the row it leaves and what the client is sent.
	correct := func(key, itinerary string) {
		guest, fields := map[string]any{}, map[string]any{}
		value := func(texts ...string) any {
			if r.Intn(6) == 0 {
				return nil
			}
			return pick(texts...)
		}
		if r.Intn(4) > 0 {
			guest["first_name"] = value("Mary", " Özlem ", "", " ", "J0hn <b>")
		}
		if r.Intn(4) > 0 {
			guest["last_name"] = value("Smith", "Yılmaz", "", "\t")
		}
		if r.Intn(2) == 0 {
			guest["email"] = value("new@guest.example", " new@guest.example ", "", "no address", "@", " ")
		}
		if r.Intn(2) == 0 {
			guest["phone"] = value("+1 555 0100", "", " ", "call me")
		}
		if r.Intn(30) == 0 {
			guest["first_name"] = strings.Repeat("Ab", 100)
		}
		if r.Intn(5) > 0 {
			fields["guest"] = guest
		} else if r.Intn(2) == 0 {
			fields["guest"] = nil
		}
		if r.Intn(2) == 0 {
			fields["special_instructions"] = value("Quiet <room> & \"view\"", "", "  ", "satır\nbaşı")
		}
		if r.Intn(6) == 0 {
			fields["status"], fields["total_amount"] = "CANCELLED", 1
		}
		if !strings.HasPrefix(key, "portal:") && r.Intn(3) == 0 {
			request := &pb.UpdateBookingRequest{ItineraryId: itinerary}
			pointer := func(from map[string]any, name string) *string {
				if text, ok := from[name].(string); ok {
					return &text
				}
				return nil
			}
			if fields["guest"] != nil {
				request.Guest = &pb.GuestPatch{FirstName: pointer(guest, "first_name"), LastName: pointer(guest, "last_name"), Email: pointer(guest, "email"), Phone: pointer(guest, "phone")}
			}
			request.SpecialInstructions = pointer(fields, "special_instructions")
			call(key, "Update", request, func(ctx context.Context, options ...grpc.CallOption) (proto.Message, error) {
				return server.client.Update(ctx, request, options...)
			})
		} else {
			raw, err := json.Marshal(fields)
			must(err)
			body := string(raw)
			if r.Intn(25) == 0 {
				body = pick("", " ", "{", "[]", `{"guest":[]}`, `{"guest":{"phone":5}}`, `null`, `{"guest":{}} x`)
			}
			http(key, "PUT", paths[r.Intn(3)]+"/"+url.PathEscape(itinerary), body)
		}
		step := steps[len(steps)-1]
		var row, events *string
		must(pool.QueryRow(ctx, `SELECT (SELECT (to_jsonb(b) - 'updated_at' || jsonb_build_object('is_touched', updated_at > now() - interval '1 minute'))::text FROM own_portal.bookings b WHERE itinerary_id = $1),
			(SELECT jsonb_agg(to_jsonb(e) - ARRAY['id', 'created_at', 'next_attempt_at', 'event_id'] #- '{payload,event_id}' #- '{payload,created_at}' ORDER BY id)::text FROM own_portal.partner_webhook_deliveries e WHERE client_id LIKE 'key-%')`, itinerary).Scan(&row, &events))
		if row != nil {
			step.Row = json.RawMessage(*row)
		}
		if events != nil {
			step.Events = json.RawMessage(*events)
		}
		exec("DELETE FROM own_portal.partner_webhook_deliveries WHERE client_id LIKE 'key-%'")
		exec("UPDATE own_portal.bookings SET updated_at = created_at WHERE itinerary_id = " + text(itinerary))
	}
	portal := of(func(b made) bool { return b.client == "" })
	for range 420 {
		b := all[r.Intn(len(all))]
		if r.Intn(5) == 0 {
			b = portal[r.Intn(len(portal))]
		}
		correct(pick(owners(b), owners(b), owners(b), "portal:operator", pick(append(clients, operators...)...)), b.itinerary)
	}
	for _, itinerary := range odd {
		for _, key := range append(clients, operators...) {
			correct(key, itinerary)
		}
	}
	for range 40 {
		correct("key-test", fmt.Sprintf("TEST-10%09d", r.Intn(1000000000)))
	}
	correct("key-free", "")

	file, err := os.Create(filepath.Join(dir, "bookings.jsonl.gz"))
	must(err)
	zip, err := gzip.NewWriterLevel(file, gzip.BestCompression)
	must(err)
	lines := json.NewEncoder(zip)
	lines.SetEscapeHTML(false)
	must(lines.Encode(start))
	counts := map[string]int{}
	for _, step := range steps {
		must(lines.Encode(step))
		method, _, _ := strings.Cut(step.Target, " ")
		counts[fmt.Sprintf("%s %d", method, step.Status)]++
	}
	must(zip.Close())
	must(file.Close())
	t.Logf("%d steps: %v", len(steps), counts)
}
