package server

// Creates over HTTP and gRPC: what the partner is told, what the supplier is asked, and every row that is
// left. Ids and moments are recorded as they were; the reader masks them on both sides.

import (
	"compress/gzip"
	"context"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"math/rand"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"testing"
	"time"

	"google.golang.org/grpc"
	"google.golang.org/grpc/metadata"
	"google.golang.org/grpc/status"
	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/proto"

	"abeds/internal/avail"
	"abeds/internal/commerce"
	"abeds/internal/grpcapi"
	pb "abeds/internal/grpcapi/abedspb"
	"abeds/internal/sandboxrates"
	"abeds/internal/search"
)

// createCase is a search and the bookings of what it found, by one key that has no other booking.
type createCase struct {
	Key    string        `json:"key"`
	Target string        `json:"target,omitempty"`
	Search string        `json:"search,omitempty"`
	Steps  []*createStep `json:"steps"`
	// Sessions are those of the steps, as they are at the end.
	Sessions []map[string]any `json:"sessions"`
}

// createStep is a quote or a create. The token of the nth quote is written as <token n>.
type createStep struct {
	// Before is SQL that runs first.
	Before  []string `json:"before,omitempty"`
	Target  string   `json:"target"`
	Request string   `json:"request"`

	Status  int               `json:"status"`
	Headers map[string]string `json:"headers,omitempty"`
	// Session is the place of the step's session in Sessions.
	Session int    `json:"session"`
	Body    string `json:"body"`
	// Names has those of the offers in a message, which is recorded in hexadecimal.
	Names   map[string]string `json:"names,omitempty"`
	Message string            `json:"message,omitempty"`
	Asked   []map[string]any  `json:"asked,omitempty"`
	// Rows and References are what a create left in the tables.
	Rows       json.RawMessage `json:"rows,omitempty"`
	References []string        `json:"references,omitempty"`
}

func TestParityCreate(t *testing.T) {
	dir, dsn := os.Getenv("CREATE_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("CREATE_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	ctx, r := context.Background(), rand.New(rand.NewSource(31))
	server := newParityServer(t, dsn)
	must, pool := server.must, server.pool
	script := func(name string) string {
		text, err := os.ReadFile(filepath.Join(dir, name))
		must(err)
		return string(text)
	}
	rowsSQL, cleanSQL := script("rows.sql"), script("clean.sql")
	clean := func() {
		_, err := pool.Exec(ctx, cleanSQL)
		must(err)
	}
	clean()
	defer clean()

	var c *createCase
	var cases []*createCase
	var sessions, tokens []string
	var steps []int
	// place is that of the session of an answer. It waits until the log has the answer too: a request that
	// comes earlier gets the number of the step before it.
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
				raw, _ := json.Marshal(c.Steps)
				t.Fatalf("step %d of session %s does not end: %v: %s", steps[at], id, err, raw)
			}
			time.Sleep(time.Millisecond)
		}
		return at
	}
	insert := func(text string) string {
		for i, token := range tokens {
			text = strings.ReplaceAll(text, fmt.Sprintf("<token %d>", i), token)
		}
		return text
	}
	remove := func(text string) string {
		for i, token := range tokens {
			text = strings.ReplaceAll(text, token, fmt.Sprintf("<token %d>", i))
		}
		return named(text)
	}
	run := func(target, request string, before ...string) *createStep {
		step := &createStep{Before: before, Target: target, Request: named(request)}
		c.Steps = append(c.Steps, step)
		for _, sql := range before {
			_, err := pool.Exec(ctx, insert(sql))
			must(err)
		}
		return step
	}
	kept := func(step *createStep) {
		var raw, contexts string
		must(pool.QueryRow(ctx, rowsSQL, c.Key).Scan(&raw, &contexts))
		step.Rows = json.RawMessage(remove(raw))
		for _, context := range strings.FieldsFunc(contexts, func(r rune) bool { return r == ',' }) {
			sealed, err := hex.DecodeString(context)
			must(err)
			state, err := avail.ParityOpen(sealed)
			must(err)
			step.References = append(step.References, state)
		}
	}
	// quote returns the place of its token, or -1.
	quote := func(request map[string]any, before ...string) int {
		raw, err := json.Marshal(request)
		must(err)
		step := run("/client/v1/bookings/quote", string(raw), before...)
		code, answer, headers := server.post(step.Target, c.Key, string(raw), "")
		step.Status, step.Session = code, place(headers.Get("X-Abeds-Session"))
		var got struct {
			Token string `json:"prebook_token"`
		}
		must(json.Unmarshal([]byte(answer), &got))
		if got.Token == "" {
			return -1
		}
		tokens = append(tokens, got.Token)
		return len(tokens) - 1
	}
	create := func(fields map[string]any, before ...string) *createStep {
		raw, err := json.Marshal(fields)
		must(err)
		text := strings.NewReplacer(`\u003c`, "<", `\u003e`, ">").Replace(string(raw))
		targets := []string{"/client/v1/bookings", "/client/v1/bookings", "/api/v1/bookings", "/api/v1/expedia/booking", "grpc", "grpc"}
		step := run(targets[r.Intn(len(targets))], text, before...)
		request := &pb.CreateBookingRequest{}
		if step.Target == "grpc" && (protojson.UnmarshalOptions{}).Unmarshal([]byte(insert(text)), request) != nil {
			step.Target = "/client/v1/bookings"
		}
		search.ParityAsked.List = nil
		if step.Target == "grpc" {
			var headers metadata.MD
			out := metadata.AppendToOutgoingContext(ctx, "authorization", grpcapi.AuthorizationHeader(c.Key, "secret of "+c.Key, time.Now().Unix()))
			answer, err := server.client.Create(out, request, grpc.Header(&headers))
			step.Status, step.Message = int(status.Code(err)), remove(status.Convert(err).Message())
			step.Headers = map[string]string{"idempotent-replay": strings.Join(headers.Get("idempotent-replay"), ",")}
			step.Session = place(strings.Join(headers.Get("x-abeds-session"), ","))
			if err == nil {
				wire, err := proto.MarshalOptions{Deterministic: true}.Marshal(answer)
				must(err)
				step.Body, step.Names = hex.EncodeToString(wire), map[string]string{}
				for _, id := range parityID.FindAllString(protojson.Format(answer), -1) {
					if name := named(id); name != id {
						step.Names[id] = name
					}
				}
			}
		} else {
			code, answer, headers := server.post(step.Target, c.Key, insert(text), "")
			step.Status, step.Body, step.Session = code, remove(answer), place(headers.Get("X-Abeds-Session"))
			step.Headers = map[string]string{"idempotent-replay": headers.Get("Idempotent-Replay"), "retry-after": headers.Get("Retry-After")}
		}
		step.Asked = search.ParityAsked.List
		kept(step)
		return step
	}
	begin := func(key string) {
		c = &createCase{Key: key}
		cases = append(cases, c)
		sessions, steps, tokens = nil, nil, nil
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
				if entry.Kind == "note" && (entry.Step > 1 || at > 0) {
					notes = append(notes, map[string]any{"step": entry.Step, "name": entry.Name, "status": entry.Status, "meta": entry.Meta})
				}
			}
			c.Sessions = append(c.Sessions, map[string]any{"kind": session.Kind, "status": session.Status, "itinerary_id": session.ItineraryID,
				"supplier_codes": session.SupplierCodes, "steps": session.Steps, "links": linked, "notes": notes})
		}
		clean()
	}

	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	guest := func() map[string]any {
		g := map[string]any{"first_name": pick("Jane", " Ömer ", "Mary Ann", "Jean-Luc"), "last_name": pick("Doe", "O'Neil", "Yılmaz", " van der Berg "),
			"email": pick("jane@guest.example", " jane@guest.example ", "a.b+c@mail.guest.example")}
		if r.Intn(3) > 0 {
			g["phone"] = pick("+90 212 555 01 02", "5550102", " +966 (55) 555-0102 ")
		}
		if r.Intn(3) == 0 {
			g["address"] = map[string]any{"line1": pick("1 <Main> St", " Side St 2 "), "city": pick("Riyadh", ""), "state_province": pick("", "NY"), "postal_code": pick("", "34000"), "country_code": pick("SA", "sa", "TR", "")}
		}
		if r.Intn(3) == 0 {
			g["title"], g["birth_date"] = pick("Mr", "mrs", " Ms ", ""), pick("1990-02-28", " 1980-12-31 ", "")
		}
		return g
	}
	badGuest := func() map[string]any {
		g := guest()
		name := pick("first_name", "last_name", "email", "phone", "title", "birth_date", "country_code")
		switch name {
		case "country_code":
			g["address"] = map[string]any{"line1": "1 Main St", "city": "Riyadh", "country_code": pick("SAU", "1", "S A", "ÖÖ")}
		case "first_name", "last_name":
			g[name] = pick("", " ", "J0hn", "J@ne", strings.Repeat("Ab", 40), "A\nB", "X", "علي", "-", "Test")
		case "email":
			g[name] = pick("", " ", "jane", "jane@", "@guest.example", "jane@guest", "ja ne@guest.example", strings.Repeat("a", 260)+"@guest.example", "Jane <jane@guest.example>")
		case "phone":
			g[name] = pick("abc", strings.Repeat("5", 70), "12", "+", "555 x1")
		case "title":
			g[name] = pick("Mister", "X", strings.Repeat("M", 40), "M\tr")
		case "birth_date":
			g[name] = pick("31.12.1990", "2990-01-01", "1800-01-01", "1990-02-30", "1990-2-3")
		}
		return g
	}
	roomGuests := func(rooms int, good bool) []any {
		var list []any
		for i := range rooms {
			if r.Intn(4) == 0 {
				continue
			}
			var guests []any
			for range 1 + r.Intn(2) {
				one := map[string]any{"first_name": pick("Ali", "Ayşe", " Can "), "last_name": pick("Kaya", "Demir")}
				if r.Intn(2) == 0 {
					one["title"] = pick("Mr", "Mrs", "")
				}
				if r.Intn(3) == 0 {
					one["birth_date"] = pick("2020-03-04", "1970-01-01")
				}
				guests = append(guests, one)
			}
			list = append(list, map[string]any{"room_index": i, "guests": guests})
		}
		if good || len(list) == 0 {
			return list
		}
		room := list[r.Intn(len(list))].(map[string]any)
		someone := room["guests"].([]any)[0].(map[string]any)
		switch r.Intn(8) {
		case 0:
			room["room_index"] = pick2(r, -1, rooms, 99)
		case 1:
			list = append(list, room)
		case 2:
			room["guests"] = []any{}
		case 3:
			someone["first_name"] = pick("", " ", "J0hn")
		case 4:
			someone["last_name"] = pick("", " ", strings.Repeat("Ab", 40))
		case 5:
			someone["birth_date"] = "4.3.2020"
		case 6:
			for range 9 {
				room["guests"] = append(room["guests"].([]any), someone)
			}
		case 7:
			someone["title"] = "Mister"
		}
		return list
	}
	token := func(n int) string { return fmt.Sprintf("<token %d>", n) }
	hashed := func(n int) string { return fmt.Sprintf("sha256(convert_to('<token %d>', 'UTF8'))", n) }
	reference := 0
	newReference := func() string {
		reference++
		return fmt.Sprintf("REF/%d é", reference)
	}
	body := func(n, rooms int) map[string]any {
		fields := map[string]any{pick("prebook_token", "hold_token"): token(n), "guest": guest()}
		switch r.Intn(8) {
		case 0:
			fields["prebook_token"], fields["hold_token"] = token(n), token(n)
		case 1:
			fields["prebook_token"], fields["hold_token"] = token(n), ""
		}
		if r.Intn(4) == 0 {
			fields["special_instructions"] = pick("Late <arrival> & quiet", " High floor\nplease ", "çok sessiz")
		}
		if r.Intn(4) == 0 {
			fields["rooms"] = roomGuests(rooms, true)
		}
		if r.Intn(4) == 0 {
			fields["client_reference"] = newReference()
		}
		if r.Intn(6) == 0 {
			fields["property_id"], fields["room_id"], fields["rate_id"], fields["checkin"], fields["checkout"], fields["occupancy"], fields["currency"] = "other", "other", "other", "x", "y", 77, "?"
		}
		return fields
	}
	again := func(fields map[string]any) map[string]any {
		copied := map[string]any{}
		for name, value := range fields {
			copied[name] = value
		}
		return copied
	}
	// chain books one quoted offer in one of the ways a partner may do it.
	chain := func(offer func() map[string]any, rooms int) {
		n := quote(offer())
		if n < 0 {
			return
		}
		key := "'" + c.Key + "'"
		var before []string
		fields := body(n, rooms)
		way := r.Intn(26)
		switch way {
		case 0, 1:
			fields["guest"] = badGuest()
		case 2:
			fields["rooms"] = roomGuests(rooms, false)
		case 3:
			fields["prebook_token"], fields["hold_token"] = token(n), "another"
		case 4:
			delete(fields, "hold_token")
			fields["prebook_token"] = pick("", " ", "unknown", strings.Repeat("0", 64))
			fields["property_id"], fields["room_id"], fields["rate_id"], fields["checkin"], fields["checkout"], fields["occupancy"] = "other", "other", "other", "x", "y", 77
		case 5:
			before = append(before, "UPDATE own_portal.live_offer_holds SET expires_at = now() - interval '1 second' WHERE token_hash = "+hashed(n))
		case 6:
			before = append(before, "UPDATE own_portal.live_offer_holds SET claimed_at = now() - interval '"+pick("1 second", "9 minutes", "20 minutes")+"' WHERE token_hash = "+hashed(n))
		case 7:
			before = append(before, "UPDATE own_portal.live_offer_holds SET checkin_date = '"+pick("2020-01-01", "2024-02-29")+"' WHERE token_hash = "+hashed(n))
		case 8, 9:
			before = append(before, "UPDATE own_portal.clients SET credit_limit_usd = "+pick("0", "10", "300", "1000", "100000")+" WHERE api_key = "+key)
		case 10:
			before = append(before, "UPDATE own_portal.clients SET status = 'suspended', credit_limit_usd = "+pick("NULL", "100000")+" WHERE api_key = "+key)
		case 11:
			before = append(before, "UPDATE own_portal.clients SET credit_limit_usd = 5000 WHERE api_key = "+key,
				"INSERT INTO own_portal.client_credit_reservations (client_id, amount_usd, expires_at) SELECT id, "+pick("4999", "4000", "100")+", now() + interval '"+pick("1 hour", "-1 hour")+"' FROM own_portal.clients WHERE api_key = "+key)
		case 12:
			fields["client_reference"] = pick(strings.Repeat("r", 64), strings.Repeat("r", 65), "a\tb", " spaced ", " ", strings.Repeat("ş", 64), "\u200b", "a\u00a0b")
		case 13:
			before = append(before, "UPDATE own_portal.live_offer_holds SET client_id = 'key-another' WHERE token_hash = "+hashed(n))
		}
		if r.Intn(3) == 0 {
			events := pick("NULL", "NULL", "ARRAY['booking.created']", "ARRAY['booking.cancelled']", "ARRAY[]::text[]")
			before = append(before, fmt.Sprintf(`INSERT INTO own_portal.partner_webhook_subscriptions (client_id, url, events, test_mode, secret_ciphertext, secret_nonce)
				VALUES (%s, 'https://partner.example/hook', %s, %s, '\x00', '\x00')`, key, events, pick("false", "true")))
		}
		create(fields, before...)
		for range r.Intn(3) {
			retry := again(fields)
			var before []string
			switch r.Intn(6) {
			case 0:
				retry["client_reference"] = newReference()
			case 1:
				delete(retry, "client_reference")
			case 2:
				retry["guest"] = guest()
			case 3:
				// Time passes, for an attempt that is looked up and for one that is not.
				ago := pick("4 seconds", "50 seconds", "100 seconds", "3 minutes", "15 minutes")
				before = append(before, "UPDATE own_portal.bookings SET create_unknown_at = create_unknown_at - interval '"+ago+"', supplier_check_next_at = supplier_check_next_at - interval '"+ago+"' WHERE client_id = "+key,
					"UPDATE own_portal.live_offer_holds SET claimed_at = claimed_at - interval '"+ago+"' WHERE client_id = "+key)
			}
			create(retry, before...)
		}
		// The same reference for another quote: a lost answer, or a partner that counts wrong.
		if r.Intn(3) == 0 {
			if fields["client_reference"] == nil {
				fields["client_reference"] = newReference()
			}
			for range 1 + r.Intn(2) {
				if n := quote(offer()); n >= 0 {
					another := body(n, rooms)
					another["client_reference"] = fields["client_reference"]
					create(another)
				}
			}
		}
	}

	requests := slices.Clip(server.shop.Requests[150:])
	places := len(requests)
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
	for i, request := range requests {
		key := []string{"key-free", "key-some", "key-test"}[[]int{0, 0, 0, 0, 1, 1, 1, 1, 2}[i%9]]
		request["limit"], request["offset"] = 1+r.Intn(4), 0
		request["show_best_rate_only"] = false
		if i%3 == 0 || i >= places {
			delete(request, "occupancy")
			delete(request, "rooms")
			delete(request, "children_ages")
			request["occupancies"] = []any{map[string]any{"adults": 2}, map[string]any{"adults": 1 + r.Intn(3), "children_ages": []int{3, 9}}, map[string]any{"adults": 1}}[:2+r.Intn(2)]
		}
		raw, err := json.Marshal(request)
		must(err)
		target := "/client/v1/search/by-location"
		if _, ok := request["property_ids"]; ok {
			target = "/client/v1/search/by-property"
		}
		// Every chain has a search of its own, so that its session has nothing of another.
		for range 3 {
			begin(key)
			c.Target, c.Search = target, string(raw)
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
			chain(func() map[string]any {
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
			}, max(o.Identity.PartySize(), 1))
			end()
		}
	}

	// Test rates, booked with the token of their quote or by what they are.
	rows, err = pool.Query(ctx, `SELECT p.property_id, r.room_id, p.star_rating::float8 FROM own_portal.properties p JOIN own_portal.rooms r USING (property_id) ORDER BY md5(p.property_id || r.room_id) LIMIT 60`)
	must(err)
	type room struct {
		property, room string
		star           *float64
	}
	var offered []room
	for rows.Next() {
		var p room
		must(rows.Scan(&p.property, &p.room, &p.star))
		offered = append(offered, p)
	}
	must(rows.Err())
	for i, p := range offered {
		in := time.Date(2027, 6, 1+r.Intn(20), 0, 0, 0, 0, time.UTC)
		out := in.AddDate(0, 0, 1+r.Intn(5))
		for _, plan := range sandboxrates.PlansForRoom(p.property, p.room, "", sandboxrates.StarRating(p.property, p.star), in, out, "USD") {
			begin("key-test")
			if i%9 == 8 {
				c.Key = "key-free"
			}
			stay := func() map[string]any {
				return map[string]any{"property_id": p.property, "room_id": p.room, "rate_id": plan.RatePlanCode, "checkin": in.Format("2006-01-02"),
					"checkout": out.Format("2006-01-02"), "occupancy": 1 + r.Intn(3), "currency": pick("", "USD", "eur", "TRY", "XYZ")}
			}
			if r.Intn(2) == 0 {
				chain(stay, 1)
			} else {
				for range 1 + r.Intn(3) {
					fields := stay()
					fields["guest"] = guest()
					switch r.Intn(8) {
					case 0:
						fields["guest"] = badGuest()
					case 1:
						name := pick("property_id", "room_id", "rate_id", "checkin", "checkout", "occupancy")
						fields[name] = map[string]any{"property_id": "nobody", "room_id": "another", "rate_id": "rate_other", "checkin": "2020-05-31", "checkout": "2027-07-30", "occupancy": -1}[name]
					case 2:
						fields["guest"] = badGuest()
						fields["rate_id"] = "rate_other"
					case 3:
						fields["client_reference"] = pick("one", "a\tb", " ")
					case 4:
						fields["prebook_token"] = pick("TEST-HOLD-0123", "unknown")
					case 5:
						fields["rooms"] = roomGuests(1, false)
					case 6:
						fields["special_instructions"] = "Late <arrival>"
					}
					create(fields)
				}
			}
			end()
		}
	}

	// What is wrong before anything is looked at.
	for _, key := range []string{"key-free", "key-test"} {
		begin(key)
		for _, text := range []string{"", " ", "null", "[]", "{", "{}", `"text"`, `{"prebook_token":7}`, `{"guest":"x"}`, `{"guest":null}`, `{"rooms":{}}`, `{"rooms":[{"room_index":"0"}]}`,
			`{"rooms":null,"guest":{"first_name":"Jane","last_name":"Doe","email":"jane@guest.example"}}`, `{"prebook_token":"x"}`, `{"client_reference":5}`} {
			if key == "key-test" && text == `{"prebook_token":"x"}` {
				continue // Go misses the dates first, and we the property.
			}
			step := run("/client/v1/bookings", text)
			code, answer, headers := server.post(step.Target, key, text, "")
			step.Status, step.Body, step.Session = code, answer, place(headers.Get("X-Abeds-Session"))
			kept(step)
		}
		end()
	}

	file, err := os.Create(filepath.Join(dir, "creates.jsonl.gz"))
	must(err)
	defer file.Close()
	zip, _ := gzip.NewWriterLevel(file, gzip.BestCompression)
	defer zip.Close()
	out := json.NewEncoder(zip)
	out.SetEscapeHTML(false)
	counts := map[string]int{}
	message := regexp.MustCompile(`"message":"([^"]*)"`)
	booked := regexp.MustCompile(`"status": "([A-Z]+)"`)
	for _, c := range cases {
		for _, step := range c.Steps {
			if step.Target == "/client/v1/bookings/quote" {
				continue
			}
			text := step.Message
			if found := message.FindStringSubmatch(step.Body); found != nil {
				text = found[1]
			}
			text = regexp.MustCompile(`<[^>]*>|[0-9A-F]*[0-9]+[0-9A-F]*`).ReplaceAllString(text, "#")
			counts[fmt.Sprintf("%d %.110s", step.Status, text)]++
			for _, found := range booked.FindAllStringSubmatch(string(step.Rows), 1) {
				counts["stored "+found[1]]++
			}
		}
		must(out.Encode(c))
	}
	names := []string{}
	for text := range counts {
		names = append(names, text)
	}
	slices.Sort(names)
	for _, text := range names {
		t.Logf("%5d  %s", counts[text], text)
	}
	t.Logf("%d cases", len(cases))
}
