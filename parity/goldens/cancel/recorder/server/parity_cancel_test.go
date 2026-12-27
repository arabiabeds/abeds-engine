package server

// Cancelling bookings and asking what that would cost, over HTTP and gRPC. The bookings are made up and
// written straight into the tables, and what happens at their supplier is written in their own state: see
// internal/search/parity_made_up_cancel.go.

import (
	"compress/gzip"
	"context"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"math/rand"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"testing"
	"time"

	"google.golang.org/grpc"
	"google.golang.org/protobuf/proto"

	"abeds/internal/avail"
	pb "abeds/internal/grpcapi/abedspb"
	"abeds/internal/search"
)

// cancelCase is one booking and what is done to it.
type cancelCase struct {
	// Now is when it was recorded.
	Now       string `json:"now"`
	Itinerary string `json:"itinerary"`
	// Setup is the SQL that writes the booking. A booking in test mode is made by the first steps instead.
	Setup []string      `json:"setup,omitempty"`
	Steps []*cancelStep `json:"steps"`
}

type cancelStep struct {
	// Before is SQL that runs first.
	Before []string `json:"before,omitempty"`
	Key    string   `json:"key"`
	// Target is a method and a path, or the name of a gRPC method, whose messages are in hexadecimal.
	Target  string `json:"target"`
	Request string `json:"request,omitempty"`

	Status  int              `json:"status"`
	Body    string           `json:"body"`
	Message string           `json:"message,omitempty"`
	Session map[string]any   `json:"session,omitempty"`
	Asked   []map[string]any `json:"asked,omitempty"`
	Rows    json.RawMessage  `json:"rows,omitempty"`
}

func TestParityCancel(t *testing.T) {
	dir, dsn := os.Getenv("CANCEL_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("CANCEL_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	ctx, r := context.Background(), rand.New(rand.NewSource(61))
	server := newParityServer(t, dsn)
	must, pool := server.must, server.pool
	exec := func(sql string) {
		if _, err := pool.Exec(ctx, sql); err != nil {
			t.Fatalf("%v: %s", err, sql)
		}
	}
	script := func(name string) string {
		raw, err := os.ReadFile(filepath.Join(dir, name))
		must(err)
		return string(raw)
	}
	clean, rowsSQL := script("clean.sql"), script("rows.sql")
	exec(clean)
	defer exec(clean)

	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	text := func(v string) string { return "'" + strings.ReplaceAll(v, "'", "''") + "'" }
	amount := func(most int) *float64 {
		v := float64(r.Intn(most*100)) / 100
		return &v
	}
	some := func(rooms int) []int {
		var list []int
		for at := range rooms {
			if r.Intn(2) == 0 {
				list = append(list, at)
			}
		}
		return list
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
		if r.Intn(5) == 0 {
			f.Refund, f.Penalty = amount(1), amount(1)
			*f.Refund, *f.Penalty = 0, 0
		}
		return f
	}
	failures := []string{"unavailable", "offer_unavailable", "offer_changed", "rejected", "ambiguous", "pending", "not_supported", "partial_not_allowed"}
	quoted := func() *search.ParityFigures {
		f := figures()
		f.Deadline = pick("", "", "2090-03-04T05:06:07Z", "2090-01-02T03:04:05+03:00")
		if r.Intn(7) == 0 {
			f = search.ParityFigures{Error: pick(failures...)}
		}
		return &f
	}
	// The easier a state, the more of its answers are clean.
	sealed := func(rooms int, easy bool) string {
		var state search.ParityCancels
		f := figures()
		state.Cancel, state.Quote = &f, quoted()
		clean := &search.ParityRooms{}
		for range rooms {
			clean.Figures, state.RoomsQuote = append(clean.Figures, figures()), append(state.RoomsQuote, *quoted())
		}
		state.Rooms = clean
		if !easy {
			switch r.Intn(8) {
			case 0, 1, 2:
				state.Cancel = &search.ParityFigures{Error: pick(failures...)}
			case 3:
				state.Cancel.Refused = true
			}
			if r.Intn(12) == 0 {
				state.Cancel, state.Quote, state.RoomsQuote = nil, nil, nil
			}
			switch r.Intn(16) {
			case 0, 1, 2, 3:
				state.Rooms = &search.ParityRooms{Error: pick(failures...)}
			case 4, 5, 6:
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
			case 7:
				state.Rooms = &search.ParityRooms{Error: "incomplete", Cancelled: some(rooms), Live: some(rooms), Unknown: some(rooms + 1), Unexpected: some(rooms)}
			case 8:
				clean.Refused = true
			case 9:
				clean.Live = some(rooms)
			case 10:
				clean.Missing = some(rooms)
			case 11:
				clean.Extra = some(rooms + 1)
			}
		}
		clean.AllGone = r.Intn(8) == 0
		if r.Intn(6) == 0 {
			clean.Already = some(rooms)
		}
		raw, err := json.Marshal(state)
		must(err)
		hidden, err := avail.ParitySeal(string(raw))
		must(err)
		return `'\x` + hex.EncodeToString(hidden) + "'"
	}

	past, future := []string{"2020-01-01T00:00:00Z", "2024-02-29T12:00:00+03:00"}, []string{"2090-01-01T00:00:00Z", "2091-05-06T07:08:09+03:00"}
	room := func(at int, total float64) map[string]any {
		room := map[string]any{"room_index": at, "room_id": "r" + strconv.Itoa(at), "room_name": pick("Deluxe & Co", "Çift kişilik", ""), "adults": 1 + r.Intn(3), "total_amount": total, "refundable": true}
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
		switch r.Intn(8) {
		case 0:
			room["refundable"], room["refundability"] = false, pick("", "non_refundable")
		case 1:
			room["cancel_deadline"] = pick(past...)
		case 2:
			room["cancel_deadline"], room["refundability"] = pick(future...), "refundable"
		case 3, 4:
			room["cancel_penalties"] = []any{window(pick(past...)), window(pick(future...))}
			room["cancel_deadline"] = pick(future...)
		case 5:
			room["refundable"], room["refundability"] = false, "partially_refundable"
			room["cancel_penalties"] = []any{window(pick(past...))}
		case 6:
			room["cancel_penalties"] = []any{window(pick(future...))}
		}
		return room
	}

	var cases []*cancelCase
	var c *cancelCase
	begin := func(itinerary string) {
		c = &cancelCase{Now: time.Now().UTC().Format(time.RFC3339), Itinerary: itinerary}
		cases = append(cases, c)
	}
	setup := func(sql string) {
		c.Setup = append(c.Setup, sql)
		exec(sql)
	}
	run := func(step *cancelStep, send func() string) {
		c.Steps = append(c.Steps, step)
		for _, sql := range step.Before {
			exec(sql)
		}
		search.ParityAsked.List = nil
		step.Session = server.session(send())
		step.Asked = search.ParityAsked.List
		var rows string
		must(pool.QueryRow(ctx, rowsSQL, c.Itinerary).Scan(&rows))
		step.Rows = json.RawMessage(rows)
	}
	http := func(key, target, body string, before ...string) *cancelStep {
		step := &cancelStep{Before: before, Key: key, Target: target, Request: body}
		run(step, func() string {
			method, path, _ := strings.Cut(target, " ")
			code, answer, headers := server.send(method, path, key, body, "")
			step.Status, step.Body = code, answer
			return headers.Get("X-Abeds-Session")
		})
		return step
	}
	call := func(key, method string, request proto.Message, answer func(context.Context, ...grpc.CallOption) (proto.Message, error), before ...string) {
		step := &cancelStep{Before: before, Key: key, Target: method, Request: server.wire(request)}
		run(step, func() (id string) {
			step.Status, step.Message, step.Body, id = server.call(key, answer)
			return id
		})
	}

	paths := []string{"/client/v1/bookings", "/api/v1/bookings", "/api/v1/expedia/bookings"}
	// query writes the rooms in one of the ways that mean the same.
	query := func(rooms []int) url.Values {
		values := url.Values{}
		texts := make([]string, len(rooms))
		for i, room := range rooms {
			texts[i] = pick("", "", " ") + strconv.Itoa(room)
		}
		if len(texts) > 1 && r.Intn(3) == 0 {
			values["room_indexes"] = []string{texts[0], pick("", " "), strings.Join(texts[1:], ",")}
		} else if len(texts) > 0 {
			values.Set("room_indexes", strings.Join(texts, ","))
		}
		return values
	}
	target := func(method, itinerary, rest string, values url.Values) string {
		target := method + " " + pick(paths...) + "/" + url.PathEscape(itinerary) + rest
		if len(values) > 0 {
			target += "?" + values.Encode()
		}
		return target
	}
	narrow := func(rooms []int) []int32 {
		var list []int32
		for _, room := range rooms {
			list = append(list, int32(room))
		}
		return list
	}
	isGRPC := func(key string) bool { return !strings.HasPrefix(key, "portal:") && r.Intn(3) == 0 }
	cancel := func(key string, rooms []int, before ...string) {
		reason := pick("", "", "Plans <changed> & \"moved\"", " çok geç ", "  ")
		if isGRPC(key) {
			request := &pb.CancelBookingRequest{ItineraryId: c.Itinerary, Reason: reason, RoomIndexes: narrow(rooms)}
			call(key, "Cancel", request, func(ctx context.Context, options ...grpc.CallOption) (proto.Message, error) {
				return server.client.Cancel(ctx, request, options...)
			}, before...)
			return
		}
		values := query(rooms)
		if reason != "" {
			values.Set("reason", reason)
		}
		http(key, target("DELETE", c.Itinerary, "", values), "", before...)
	}
	penalties := func(key string, rooms []int, before ...string) {
		if isGRPC(key) {
			request := &pb.GetCancelPenaltiesRequest{ItineraryId: c.Itinerary, RoomIndexes: narrow(rooms)}
			call(key, "GetCancelPenalties", request, func(ctx context.Context, options ...grpc.CallOption) (proto.Message, error) {
				return server.client.GetCancelPenalties(ctx, request, options...)
			}, before...)
			return
		}
		http(key, target("GET", c.Itinerary, "/cancel-penalties", query(rooms)), "", before...)
	}
	// named are rooms as a client names them.
	named := func(rooms int) []int {
		var list []int
		switch k := r.Intn(12); {
		case k < 3 || rooms == 0:
			return nil
		case k == 3:
			for at := range rooms {
				list = append(list, at)
			}
		case k == 4:
			list = []int{pick2(r, rooms, -1, 0, 99)}
		case k == 5:
			at := r.Intn(rooms)
			list = []int{at, at}
		case k < 8:
			list = some(rooms)
		default:
			list = []int{r.Intn(rooms)}
		}
		r.Shuffle(len(list), func(i, j int) { list[i], list[j] = list[j], list[i] })
		return list
	}

	for at := range 900 {
		begin(fmt.Sprintf("10778%06d", 7919*at%1000000))
		id := text(fmt.Sprintf("ABD-BKG-PARITY%04d", at))
		client := pick("key-free", "key-free", "key-some", "key-some", "", "retail:agency:777")
		status := "CONFIRMED"
		if r.Intn(7) == 0 {
			status = pick("CANCELLED", "PENDING", "HELD", "BOOKING", "FAILED")
		}
		rooms := []int{1, 1, 2, 2, 2, 3, 3, 4, 0}[r.Intn(9)]
		isPriced, isTouched := r.Intn(5) > 0, rooms > 1 && r.Intn(6) == 0
		total := 0.0
		var list []any
		var taken []string
		for index := range rooms {
			price := *amount(500)
			room := room(index, price)
			total += price
			if !isPriced {
				room["total_amount"] = 0
			}
			if isTouched && r.Intn(2) == 0 || status == "CANCELLED" && r.Intn(2) == 0 {
				kept := float64(r.Intn(int(price*100)+1)) / 100
				room["status"], room["cancelled_at"], room["refund_amount"], room["penalty_amount"] = "CANCELLED", "2026-11-05T09:08:07Z", float64(int((price-kept)*100+0.5))/100, kept
				taken = append(taken, fmt.Sprintf("(%d, 'cancelled')", index))
			} else if isTouched && r.Intn(4) == 0 {
				taken = append(taken, fmt.Sprintf("(%d, '%s')", index, pick("claimed", "unknown", "released", "cancelled")))
			}
			list = append(list, room)
		}
		switch {
		case rooms == 0 || r.Intn(12) == 0:
			total = *amount(900)
		case r.Intn(6) == 0:
			total *= 1.0333
		}
		document := "NULL"
		if rooms > 0 {
			raw, err := json.Marshal(list)
			must(err)
			document = text(string(raw))
		}
		clientID, stored := "NULL", "NULL, NULL"
		if client != "" {
			clientID = text(client)
		}
		if status == "CANCELLED" && r.Intn(2) == 0 {
			stored = "12.34, 56.78"
		}
		setup(fmt.Sprintf(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, property_id, property_name, room_id, room_name, checkin_date, checkout_date, occupancy, room_count, status,
			total_amount, currency, refundable, customer_first_name, customer_last_name, customer_email, sale_sar, sale_to_sar_rate, sale_usd, sale_to_usd_rate, sale_eur, sale_to_eur_rate, rooms, cancel_refund_amount, cancel_penalty_amount, created_at, updated_at)
			VALUES (%s, '%s', %s, 'made-up', 'Hotel <A>', 'r0', 'Deluxe', '2027-06-01', '%s', 2, %d, '%s', %.2f, '%s', %t, 'Jane', 'Doe', 'jane@guest.example', 100, 3.75, 26.67, 1, 24.5, 0.92, %s, %s, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z')`,
			id, c.Itinerary, clientID, pick("2027-06-02", "2027-06-04", "2027-06-08"), max(rooms, 1), status, total, pick("USD", "USD", "SAR", "EUR"), r.Intn(5) > 0, document, stored))

		lines := []int{1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 3, 0}[r.Intn(12)]
		supplier := pick("expedia", "expedia", "iol", "iol", "iol", "iol", "hyperguest", "juniper", "juniper_uat")
		for line := range lines {
			account := "NULL"
			switch {
			case supplier == "iol" && r.Intn(3) == 0:
				account = pick("7", "8")
			case supplier == "expedia" && r.Intn(3) == 0:
				account = pick("4", "5", "6")
			}
			state, reference, lineStatus, more := sealed(rooms, r.Intn(3) == 0), text(fmt.Sprintf("SUP %d-%d", at, line)), status, "true, NULL, NULL"
			switch r.Intn(40) {
			case 0:
				state = pick("NULL", `'\x0102'`)
			case 1:
				reference = pick("NULL", "''")
			case 2:
				lineStatus = pick("CANCELLED", "PENDING", "FAILED")
			case 3:
				more = "false, NULL, NULL"
			case 4:
				more = "true, '00000000-0000-4000-8000-000000000000', now()"
			}
			if lineStatus == "HELD" {
				lineStatus = "PENDING"
			}
			if status == "CANCELLED" && r.Intn(4) > 0 {
				more = "false, NULL, NULL"
			}
			setup(fmt.Sprintf(`INSERT INTO own_portal.booking_lines (booking_id, line_number, supplier_id, supplier_code, supplier_ref_id, status, supplier_account_id, supplier_reference_context, supplier_reference_context_key_version,
				is_active, cancellation_claim_id, cancellation_claimed_at, cost, cost_currency, cost_sar, cost_to_sar_rate, cost_usd, cost_to_usd_rate, cost_eur, cost_to_eur_rate, created_at, updated_at)
				SELECT %s, %d, id, code, %s, '%s', %s, %s, 1, %s, 80, 'USD', 300, 3.75, 80, 1, 73.6, 0.92, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z' FROM own_portal.suppliers WHERE code = '%s'`,
				id, line+1, reference, lineStatus, account, state, more, supplier))
			if r.Intn(2) == 0 {
				supplier = pick("expedia", "iol", "juniper")
			}
		}
		if len(taken) > 0 && lines > 0 {
			setup(fmt.Sprintf(`INSERT INTO own_portal.booking_room_cancellations (booking_id, itinerary_id, line_id, room_index, status, claim_id, sale_amount, partner_refund, partner_penalty, currency, created_at, updated_at)
				SELECT booking_id, '%s', id, room, was, '00000000-0000-4000-8000-00000000000' || room, 10, 9, 1, 'USD', '2026-11-05T09:08:07Z', '2026-11-05T09:08:07Z'
				FROM (SELECT * FROM own_portal.booking_lines WHERE booking_id = %s ORDER BY id LIMIT 1) l, (VALUES %s) taken (room, was)`, c.Itinerary, id, strings.Join(taken, ", ")))
		}
		if r.Intn(12) == 0 {
			old, new := c.Itinerary, "10999999999"
			if r.Intn(2) == 0 {
				old, new = new, old
			}
			owner := clientID
			if owner == "NULL" || r.Intn(4) == 0 {
				owner = "'key-another'"
			}
			setup(fmt.Sprintf(`INSERT INTO own_portal.booking_changes (change_id, client_id, status, old_itinerary_id, new_itinerary_id) VALUES ('PARITY-%d', %s, '%s', '%s', '%s')`,
				at, owner, pick("in_progress", "completed", "new_booked_old_cancel_unknown", "failed", "awaiting_new_confirmation", "awaiting_new_confirmation"), old, new))
		}
		if r.Intn(2) == 0 {
			setup(fmt.Sprintf(`INSERT INTO own_portal.partner_webhook_subscriptions (client_id, url, events, test_mode, secret_ciphertext, secret_nonce)
				VALUES ('%s', 'https://partner.example/hook', %s, false, '\x00', '\x00')`, pick("key-free", "key-some"), pick("NULL", "NULL", "ARRAY['booking.cancelled']", "ARRAY['booking.rooms_cancelled']")))
		}

		owner := client
		if !strings.HasPrefix(client, "key-") {
			owner = "portal:operator"
		}
		for range 1 + r.Intn(5) {
			key := owner
			switch r.Intn(14) {
			case 0:
				key = "portal:operator"
			case 1:
				key = pick("key-free", "key-some", "portal:viewer")
			}
			var before []string
			switch r.Intn(8) {
			case 0, 1:
				before = append(before, fmt.Sprintf("UPDATE own_portal.booking_lines SET supplier_reference_context = %s WHERE booking_id = %s", sealed(rooms, true), id))
			case 2:
				before = append(before, fmt.Sprintf("UPDATE own_portal.booking_room_cancellations SET status = 'released' WHERE status = 'unknown' AND booking_id = %s", id),
					fmt.Sprintf("UPDATE own_portal.booking_lines SET cancellation_claim_id = NULL, cancellation_claimed_at = NULL WHERE booking_id = %s", id))
			}
			if r.Intn(3) == 0 {
				penalties(key, named(rooms), before...)
			} else {
				cancel(key, named(rooms), before...)
			}
		}
		exec(clean)
	}

	// What names no rooms, and no booking.
	begin("10778999999")
	for _, rooms := range []string{"room_indexes=x", "room_indexes=1,,2", "room_indexes=1;2", "room_indexes=", "room_indexes=%20", "room_indexes=,", "room_indexes=0&room_indexes=y", "room_indexes=%2B1", "room_indexes=1.0", "room_indexes=99999999999999999999",
		"room_indexes=0%C2%A0", "room_indexes=%22", "room_indexes=1%0A", "Room_indexes=x", "reason=x"} {
		for _, key := range []string{"key-free", "key-test"} {
			http(key, "DELETE /client/v1/bookings/"+c.Itinerary+"?"+rooms, "")
			http(key, "GET /client/v1/bookings/"+c.Itinerary+"/cancel-penalties?"+rooms, "")
		}
	}
	for _, itinerary := range []string{"", "unknown", "TEST-", "TEST-abc é", "test-10123456789", " 10777000000"} {
		begin(itinerary)
		for _, key := range []string{"key-free", "key-test", "portal:operator"} {
			if itinerary == "" && key == "portal:operator" {
				continue
			}
			for range 3 {
				if itinerary != "" {
					cancel(key, named(2))
					penalties(key, named(2))
					continue
				}
				remove, ask := &pb.CancelBookingRequest{RoomIndexes: narrow(named(2))}, &pb.GetCancelPenaltiesRequest{}
				call(key, "Cancel", remove, func(ctx context.Context, options ...grpc.CallOption) (proto.Message, error) {
					return server.client.Cancel(ctx, remove, options...)
				})
				call(key, "GetCancelPenalties", ask, func(ctx context.Context, options ...grpc.CallOption) (proto.Message, error) {
					return server.client.GetCancelPenalties(ctx, ask, options...)
				})
			}
		}
	}
	for range 30 {
		begin(fmt.Sprintf("TEST-10%09d", r.Intn(1000000000)))
		cancel("key-test", named(1))
		penalties("key-test", named(1))
	}

	// Bookings in test mode, which are remembered. The ids in their requests are new each time.
	for i, request := range slices.Clip(server.shop.Requests[150:]) {
		if i%2 == 0 {
			continue
		}
		request["limit"], request["offset"], request["show_best_rate_only"] = 3, 0, false
		delete(request, "occupancy")
		delete(request, "rooms")
		delete(request, "children_ages")
		request["occupancies"] = []any{map[string]any{"adults": 2}, map[string]any{"adults": 1, "children_ages": []int{3}}, map[string]any{"adults": 1}}[:2+r.Intn(2)]
		path := "/client/v1/search/by-location"
		if _, ok := request["property_ids"]; ok {
			path = "/client/v1/search/by-property"
		}
		raw, err := json.Marshal(request)
		must(err)
		_, answer, _ := server.send("POST", path, "key-test", string(raw), "")
		seen := map[string]bool{}
		for _, id := range parityID.FindAllString(answer, -1) {
			offer, err := search.ParityOffers.ResolveLiveOffer(ctx, "key-test", id)
			if err != nil || len(offer.Identity.RoomIndexes) > 0 || seen[id] || len(seen) == 3 {
				continue
			}
			seen[id] = true
			begin("TEST")
			searched := &cancelStep{Key: "key-test", Target: "POST " + path, Request: string(raw), Status: 200}
			_, answer, _ := server.send("POST", "/client/v1/bookings/quote", "key-test", `{"rate_id":"`+id+`"}`, "")
			var hold struct {
				Token string `json:"prebook_token"`
			}
			must(json.Unmarshal([]byte(answer), &hold))
			if hold.Token == "" {
				cases = cases[:len(cases)-1]
				continue
			}
			guest := `"guest":{"first_name":"Jane","last_name":"Doe","email":"jane@guest.example"}}`
			code, answer, _ := server.send("POST", "/client/v1/bookings", "key-test", `{"prebook_token":"`+hold.Token+`",`+guest, "")
			itinerary := regexp.MustCompile(`TEST-10\d{9}`).FindString(answer)
			if code >= 300 || itinerary == "" {
				cases = cases[:len(cases)-1]
				continue
			}
			c.Steps = append(c.Steps, searched, &cancelStep{Key: "key-test", Target: "POST /client/v1/bookings/quote", Request: namedOffers(`{"rate_id":"` + id + `"}`), Status: 200},
				&cancelStep{Key: "key-test", Target: "POST /client/v1/bookings", Request: `{"prebook_token":"<token>",` + guest, Status: code})
			c.Itinerary = itinerary
			for range 2 + r.Intn(4) {
				if r.Intn(3) == 0 {
					penalties("key-test", named(offer.Identity.PartySize()))
				} else {
					cancel("key-test", named(offer.Identity.PartySize()))
				}
			}
		}
	}

	file, err := os.Create(filepath.Join(dir, "cancels.jsonl.gz"))
	must(err)
	defer file.Close()
	zip, _ := gzip.NewWriterLevel(file, gzip.BestCompression)
	defer zip.Close()
	out := json.NewEncoder(zip)
	out.SetEscapeHTML(false)
	counts, steps := map[string]int{}, 0
	message := regexp.MustCompile(`"message":"((?:[^"\\]|\\.)*)"`)
	for _, c := range cases {
		for _, step := range c.Steps {
			steps++
			said := step.Message
			if found := message.FindStringSubmatch(step.Body); found != nil {
				said = found[1]
			}
			said = regexp.MustCompile(`[0-9.]*[0-9]`).ReplaceAllString(said, "#")
			method, _, _ := strings.Cut(step.Target, " ")
			counts[fmt.Sprintf("%-18s %3d %.130s", method, step.Status, said)]++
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
	t.Logf("%d cases, %d steps", len(cases), steps)
}

// namedOffers is named with a name that a variable of the test does not hide.
func namedOffers(text string) string { return named(text) }
