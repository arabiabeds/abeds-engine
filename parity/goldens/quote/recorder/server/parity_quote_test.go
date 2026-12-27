package server

// Quotes over HTTP and gRPC. Every row it writes belongs to one of the synthetic keys and is deleted at
// the end.

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"math"
	"math/rand"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"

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

// quoteCase is a search and the quotes of what it found. An id of an offer is written as <the
// supplier's rate id>, with +n for another bed.
type quoteCase struct {
	Key    string       `json:"key"`
	Target string       `json:"target,omitempty"`
	Search string       `json:"search,omitempty"`
	Quotes []*quoteStep `json:"quotes"`
}

type quoteStep struct {
	Target  string `json:"target"`
	Key     string `json:"key"`
	Request string `json:"request"`

	Status int `json:"status"`
	// Continues says whether the quote is a step of the session of its search.
	Continues bool             `json:"continues"`
	Body      string           `json:"body"`
	Asked     []map[string]any `json:"asked,omitempty"`
	Hold      map[string]any   `json:"hold,omitempty"`
	Attempts  []map[string]any `json:"attempts,omitempty"`
	GRPC      *quoteCall       `json:"grpc,omitempty"`
}

type quoteCall struct {
	Code    int    `json:"code"`
	Message string `json:"message"`
	// Answer is the message in hexadecimal.
	Answer string `json:"answer,omitempty"`
}

var (
	parityID     = regexp.MustCompile(`\b[0-9a-f]{32}\b`)
	parityToken  = regexp.MustCompile(`"([0-9a-f]{64})"`)
	parityTest   = regexp.MustCompile(`"TEST-HOLD-([0-9A-F]+)"`)
	parityExpiry = regexp.MustCompile(`"expires_at":"([^"]*)"`)
	parityLeft   = regexp.MustCompile(`"expires_in_sec":(\d+)`)
)

// named writes the ids of offers as the supplier's rate ids.
func named(text string) string {
	return parityID.ReplaceAllStringFunc(text, func(id string) string {
		if name, ok := search.ParityNames.Load(id); ok {
			return "<" + name.(string) + ">"
		}
		return id
	})
}

func minutesLeft(at time.Time) string {
	return fmt.Sprintf("in %d minutes", int(math.Round(time.Until(at).Minutes())))
}

func TestParityQuote(t *testing.T) {
	dir, dsn := os.Getenv("QUOTE_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("QUOTE_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	ctx, r := context.Background(), rand.New(rand.NewSource(29))
	server := newParityServer(t, dsn)
	shop, client, pool, must := server.shop, server.client, server.pool, server.must
	post := func(target, key, body, session string) (int, string, string) {
		code, answer, headers := server.post(target, key, body, session)
		return code, answer, headers.Get("X-Abeds-Session")
	}
	clean := func() {
		_, err := pool.Exec(ctx, `DELETE FROM own_portal.commerce_attempts WHERE hold_id IN (SELECT id FROM own_portal.live_offer_holds WHERE client_id = ANY($1))`, server.keys)
		must(err)
		_, err = pool.Exec(ctx, `DELETE FROM own_portal.live_offer_holds WHERE client_id = ANY($1)`, server.keys)
		must(err)
	}
	clean()
	defer clean()

	// foreign is a rate of another search, perhaps of another key. It is named with its owner.
	var foreign, foreignName string
	named := func(text string) string {
		if foreign != "" {
			text = strings.ReplaceAll(text, foreign, foreignName)
		}
		return named(text)
	}

	// kept is what the quote with this token left in the tables.
	kept := func(step *quoteStep, token, session string) {
		var raw, attempts, context []byte
		var expires time.Time
		var id int64
		must(pool.QueryRow(ctx, `SELECT h.id, to_jsonb(h) - ARRAY['id', 'token_hash', 'created_at', 'expires_at', 'supplier_context'], h.supplier_context, h.expires_at,
				(SELECT jsonb_agg(to_jsonb(a) - ARRAY['id', 'hold_id', 'created_at']) FROM own_portal.commerce_attempts a WHERE a.hold_id = h.id)
			FROM own_portal.live_offer_holds h WHERE h.token_hash = sha256(convert_to($1, 'UTF8'))`, token).Scan(&id, &raw, &context, &expires, &attempts))
		text := named(string(raw))
		must(json.Unmarshal([]byte(text), &step.Hold))
		must(json.Unmarshal(bytes.ReplaceAll(attempts, []byte(token), []byte("<token>")), &step.Attempts))
		state, err := avail.ParityOpen(context)
		must(err)
		step.Hold["supplier_context"] = state
		step.Hold["expires_at"] = minutesLeft(expires)
		if step.Hold["session_id"] == session {
			step.Hold["session_id"] = "<session>"
		}
	}

	send := func(c *quoteCase, searched, target, key, body string) {
		step := &quoteStep{Target: target, Key: key, Request: named(body)}
		c.Quotes = append(c.Quotes, step)
		search.ParityAsked.List = nil
		code, answer, session := post(target, key, body, "")
		step.Status, step.Continues, step.Asked = code, session != "" && session == searched, search.ParityAsked.List
		if token := parityToken.FindStringSubmatch(answer); token != nil {
			kept(step, token[1], session)
		}
		answer = parityToken.ReplaceAllString(answer, `"<token>"`)
		answer = parityTest.ReplaceAllStringFunc(answer, func(token string) string { return fmt.Sprintf(`"TEST-HOLD-<%d>"`, len(token)-len(`"TEST-HOLD-"`)) })
		answer = parityExpiry.ReplaceAllStringFunc(answer, func(text string) string {
			at, err := time.Parse(time.RFC3339, parityExpiry.FindStringSubmatch(text)[1])
			must(err)
			return `"expires_at":"` + minutesLeft(at) + `"`
		})
		answer = parityLeft.ReplaceAllStringFunc(answer, func(text string) string {
			var left int
			_, err := fmt.Sscanf(text, `"expires_in_sec":%d`, &left)
			must(err)
			return fmt.Sprintf(`"expires_in_sec":%d`, (left+59)/60*60)
		})
		step.Body = named(string(withoutTimings([]byte(answer))))

		// The same over gRPC, when the message can hold it.
		request := &pb.QuoteRequest{}
		if r.Intn(4) != 0 || (protojson.UnmarshalOptions{}).Unmarshal([]byte(body), request) != nil {
			return
		}
		out := metadata.AppendToOutgoingContext(ctx, "authorization", grpcapi.AuthorizationHeader(key, "secret of "+key, time.Now().Unix()))
		quote, err := client.Quote(out, request)
		step.GRPC = &quoteCall{Code: int(status.Code(err)), Message: named(status.Convert(err).Message())}
		if err != nil {
			return
		}
		at, err := time.Parse(time.RFC3339, quote.ExpiresAt)
		must(err)
		if quote.PrebookToken != quote.HoldToken {
			t.Fatal("a quote has two tokens")
		}
		quote.HoldToken, quote.PrebookToken, quote.ExecutionTimeMs = "<token>", "<token>", 0
		quote.ExpiresAt, quote.ExpiresInSec = minutesLeft(at), (quote.ExpiresInSec+59)/60*60
		quote.RateId = named(quote.RateId)
		for _, room := range quote.Rooms {
			room.RateId = named(room.RateId)
		}
		wire, err := proto.MarshalOptions{Deterministic: true}.Marshal(quote)
		must(err)
		step.GRPC.Answer = hex.EncodeToString(wire)
	}

	targets := []string{"/client/v1/bookings/quote", "/client/v1/bookings/quote", "/client/v1/bookings/prebook", "/api/v1/bookings/quote", "/api/v1/bookings/prebook", "/api/v1/expedia/hold"}
	target := func() string { return targets[r.Intn(len(targets))] }
	written := func(fields map[string]any) string {
		raw, err := json.Marshal(fields)
		must(err)
		return string(raw)
	}
	currencies := []string{"", "", "USD", "EUR", " try ", "sar", "GBP", "KWD", "XYZ"}

	var cases []*quoteCase
	type found struct {
		id string
		commerce.LiveOffer
	}
	// The rates of an earlier search for several rooms, by key.
	earlier := map[string][]string{}
	// Hotels of the suppliers that price rooms one by one, next to those of every kind.
	requests := shop.Requests[:300]
	rows, err := pool.Query(ctx, `SELECT array_agg(hotel_id) FROM (SELECT m.hotel_id, s.code, row_number() OVER (PARTITION BY s.code ORDER BY md5(m.hotel_id)) AS place
		FROM own_portal.hotel_members m JOIN own_portal.properties p USING (property_id) JOIN own_portal.suppliers s ON s.id = p.supplier_id WHERE s.code IN ('hyperguest', 'iol')) h
		WHERE place <= 120 GROUP BY place % 60 ORDER BY place % 60`)
	must(err)
	for rows.Next() {
		var hotels []string
		must(rows.Scan(&hotels))
		// The same hotels twice, so that rates of two searches differ in nothing but the stay.
		for range 2 {
			in := time.Date(2027, 6, 1+r.Intn(20), 0, 0, 0, 0, time.UTC)
			requests = append(requests, map[string]any{"property_ids": hotels, "checkin": in.Format("2006-01-02"), "checkout": in.AddDate(0, 0, 1+r.Intn(4)).Format("2006-01-02")})
		}
	}
	must(rows.Err())
	for i, request := range requests {
		key := []string{"key-free", "key-some", "key-test"}[[]int{0, 0, 1, 1, 2}[i/2%5]]
		request["limit"], request["offset"] = 1+r.Intn(4), 0
		request["show_best_rate_only"] = false
		if i%3 == 0 || i >= 300 {
			delete(request, "occupancy")
			delete(request, "rooms")
			delete(request, "children_ages")
			request["occupancies"] = []any{map[string]any{"adults": 2}, map[string]any{"adults": 1 + r.Intn(3), "children_ages": []int{3, 9}}, map[string]any{"adults": 1}}[:2+r.Intn(2)]
		}
		c := &quoteCase{Key: key, Target: "/client/v1/search/by-location", Search: written(request)}
		if _, ok := request["property_ids"]; ok {
			c.Target = "/client/v1/search/by-property"
		}
		_, answer, session := post(c.Target, key, c.Search, "")
		// A session is found once it is written, which follows the answer.
		time.Sleep(30 * time.Millisecond)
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
			continue
		}
		cases = append(cases, c)
		one := func() found { return offers[r.Intn(len(offers))] }
		quote := func(fields map[string]any) {
			if currency := currencies[r.Intn(len(currencies))]; currency != "" {
				fields["currency"] = currency
			}
			send(c, session, target(), key, written(fields))
		}
		stay := func(o found) map[string]any {
			property := o.CanonicalHotelID
			if r.Intn(2) == 0 {
				property = o.Identity.PropertyID
			}
			return map[string]any{"property_id": property, "room_id": o.Identity.RoomID, "checkin": o.Identity.Checkin, "checkout": o.Identity.Checkout, "occupancy": o.Identity.Occupancy}
		}
		wrong := func(fields map[string]any) {
			name := []string{"property_id", "room_id", "checkin", "checkout", "occupancy"}[r.Intn(5)]
			fields[name] = map[string]any{"property_id": "H0", "room_id": "another", "checkin": "2027-05-31", "checkout": "2027-07-30", "occupancy": 7}[name]
		}

		for range 3 {
			quote(map[string]any{"rate_id": one().id})
		}
		o := one()
		fields := stay(o)
		fields["rate_id"] = o.id
		quote(fields)
		wrong(fields)
		quote(fields)
		// The older form names our id apart from the supplier's own rate id.
		o = one()
		fields = stay(o)
		fields["offer_id"], fields["rate_id"] = o.id, o.Identity.RateID
		quote(fields)
		if r.Intn(2) == 0 {
			wrong(fields)
		} else {
			fields["rate_id"] = "another"
		}
		quote(fields)
		switch r.Intn(6) {
		case 0:
			quote(map[string]any{"rate_id": o.id, "offer_id": o.id})
		case 1:
			quote(map[string]any{"rate_id": o.id, "offer_id": one().id})
		case 2:
			quote(map[string]any{"rate_ids": []string{o.id}})
		case 3:
			quote(map[string]any{"rate_ids": []string{" " + o.id}})
		case 4:
			quote(map[string]any{"rate_ids": []string{o.id}, "rate_id": o.id})
		case 5:
			quote(map[string]any{"rate_id": " " + o.id + " "})
		}
		if foreign != "" {
			quote(map[string]any{"rate_id": foreign})
		}
		if r.Intn(3) == 0 {
			quote(map[string]any{"rate_ids": []string{one().id, one().id}})
		}

		// One rate for each room of a supplier that prices them one by one.
		rooms := o.Identity.PartySize()
		if rooms > 1 {
			byHotel := map[string][][]found{}
			var order []string
			for _, o := range offers {
				if len(o.Identity.RoomIndexes) == 0 {
					continue
				}
				hotel := o.SupplierCode + " " + o.Identity.PropertyID
				if byHotel[hotel] == nil {
					byHotel[hotel] = make([][]found, rooms)
					order = append(order, hotel)
				}
				at := o.Identity.RoomIndexes[0]
				byHotel[hotel][at] = append(byHotel[hotel][at], o)
			}
			var others []string
			for _, hotel := range order {
				for range 3 {
					var ids []string
					for _, choice := range byHotel[hotel] {
						if len(choice) > 0 {
							ids = append(ids, choice[r.Intn(len(choice))].id)
						}
					}
					if r.Intn(2) == 0 {
						r.Shuffle(len(ids), func(i, j int) { ids[i], ids[j] = ids[j], ids[i] })
					}
					fields := map[string]any{"rate_ids": ids}
					if r.Intn(4) == 0 {
						fields["occupancy"] = 2
					}
					quote(fields)
					if len(others) > 0 && r.Intn(3) == 0 {
						quote(map[string]any{"rate_ids": append([]string{others[0]}, ids[1:]...)})
					}
					if r.Intn(4) == 0 {
						quote(map[string]any{"rate_ids": append(ids, one().id)})
					}
					if old := earlier[key]; len(old) == rooms && r.Intn(3) == 0 {
						quote(map[string]any{"rate_ids": append([]string{old[0]}, ids[min(1, len(ids)):]...)})
					}
					others = ids
				}
			}
			if len(others) == rooms {
				earlier[key] = others
			}
		}
		if key != "key-test" {
			foreign = one().id
			name, _ := search.ParityNames.Load(foreign)
			foreignName = "<" + key + "/" + name.(string) + ">"
		}
	}

	// Rates that exist without a search.
	c := &quoteCase{Key: "key-test"}
	cases = append(cases, c)
	made := func(sql string) {
		rows, err := pool.Query(ctx, sql)
		must(err)
		defer rows.Close()
		for rows.Next() {
			var id, property, room string
			var star *float64
			var places int
			must(rows.Scan(&id, &property, &room, &star, &places))
			in := time.Date(2027, 6, 1+r.Intn(20), 0, 0, 0, 0, time.UTC)
			out := in.AddDate(0, 0, 1+r.Intn(5))
			if room == "" {
				room, _, _, _, _ = sandboxrates.SyntheticRoom(property)
			}
			for _, plan := range sandboxrates.PlansForRoom(property, room, "", sandboxrates.StarRating(property, star), in, out, "USD") {
				fields := map[string]any{"property_id": id, "room_id": room, "rate_id": plan.RatePlanCode, "checkin": in.Format("2006-01-02"),
					"checkout": out.Format("2006-01-02"), "occupancy": 1 + r.Intn(places+2), "currency": currencies[r.Intn(len(currencies))]}
				if r.Intn(6) == 0 {
					name := []string{"property_id", "room_id", "rate_id", "checkin", "checkout", "occupancy"}[r.Intn(6)]
					fields[name] = map[string]any{"property_id": "nobody", "room_id": "another", "rate_id": "rate_other", "checkin": "2027-05-31", "checkout": "2027-07-30", "occupancy": -1}[name]
				}
				key := "key-test"
				if r.Intn(8) == 0 {
					key = "key-free"
				}
				send(c, "", target(), key, written(fields))
			}
		}
		must(rows.Err())
	}
	made(`SELECT p.property_id, p.property_id, r.room_id, p.star_rating::float8, 3 FROM own_portal.properties p JOIN own_portal.rooms r USING (property_id) ORDER BY md5(p.property_id || r.room_id) LIMIT 60`)
	made(`SELECT p.property_id, p.property_id, '', p.star_rating::float8, 2 FROM own_portal.properties p WHERE NOT EXISTS (SELECT FROM own_portal.rooms r WHERE r.property_id = p.property_id) ORDER BY md5(p.property_id) LIMIT 25`)
	made(`SELECT p.property_id, p.property_id, 'room-' || p.property_id, p.star_rating::float8, 2 FROM own_portal.properties p JOIN own_portal.rooms r USING (property_id) ORDER BY md5(p.property_id) LIMIT 5`)
	hotels, err := pool.Query(ctx, `SELECT hotel_id FROM own_portal.hotels ORDER BY md5(hotel_id || '5') LIMIT 30`)
	must(err)
	var ids []string
	for hotels.Next() {
		var id string
		must(hotels.Scan(&id))
		ids = append(ids, id)
	}
	must(hotels.Err())
	for _, id := range ids {
		member, err := shop.Repo.MemberPropertyForHotel(ctx, id)
		must(err)
		made(fmt.Sprintf(`SELECT '%s', p.property_id, coalesce((SELECT min(room_id) FROM own_portal.rooms r WHERE r.property_id = p.property_id), ''), p.star_rating::float8, 2
			FROM own_portal.properties p WHERE p.property_id = '%s'`, id, member))
	}

	// What is wrong before any offer is looked at.
	c = &quoteCase{Key: "key-free"}
	cases = append(cases, c)
	nobody, handles := strings.Repeat("0", 32), []string{}
	for i := range 9 {
		handles = append(handles, fmt.Sprintf("%032d", i))
	}
	complete := map[string]any{"property_id": "p", "room_id": "r", "rate_id": "rate_x", "checkin": "2027-06-01", "checkout": "2027-06-03", "occupancy": 2}
	bodies := []string{"", " ", "null", "[]", "{", "{}", `"text"`, `{"rate_id":7}`, `{"rate_ids":"x"}`, `{"occupancy":"2"}`, `{"rate_id":"x"}`, `{"rate_id":" "}`, `{"rate_ids":[]}`, `{"rate_ids":[""]}`,
		`{"rate_ids":["x","y"]}`, `{"rate_id":"` + nobody + `"}`, `{"rate_ids":["` + nobody + `"]}`, `{"rate_ids":["` + nobody + `","` + nobody + `"]}`,
		`{"rate_id":"` + strings.ToUpper("a"+nobody[1:]) + `"}`, written(map[string]any{"rate_ids": handles}), written(map[string]any{"rate_ids": handles[:8]}),
		`{"offer_id":"` + nobody + `"}`, `{"offer_id":"x","rate_id":"` + nobody + `"}`, `{"offer_id":" ","rate_id":"` + nobody + `"}`}
	for _, name := range []string{"property_id", "room_id", "rate_id", "checkin", "checkout", "occupancy"} {
		for _, value := range []any{nil, "", " ", "2027-6-1", "2020-01-01", "2027-06-01", "2027-07-02", "2027-07-01"} {
			fields := map[string]any{"offer_id": nobody}
			for name, value := range complete {
				fields[name] = value
			}
			fields[name] = value
			if name == "occupancy" && value != nil {
				fields[name] = -1
			}
			bodies = append(bodies, written(fields))
		}
	}
	for _, currency := range []string{"usd", "USDT", " ", "xxx"} {
		complete["currency"] = currency
		bodies = append(bodies, written(complete))
	}
	for _, body := range bodies {
		send(c, "", target(), "key-free", body)
		send(c, "", target(), "key-test", body)
	}

	file, err := os.Create(filepath.Join(dir, "quotes.jsonl.gz"))
	must(err)
	defer file.Close()
	zip, _ := gzip.NewWriterLevel(file, gzip.BestCompression)
	defer zip.Close()
	out := json.NewEncoder(zip)
	out.SetEscapeHTML(false)
	statuses := map[string]int{}
	message := regexp.MustCompile(`"message":"([^"]*)"`)
	for _, c := range cases {
		for _, step := range c.Quotes {
			text := ""
			if found := message.FindStringSubmatch(step.Body); found != nil {
				text = regexp.MustCompile(`<[^>]*>|[0-9]+`).ReplaceAllString(found[1], "#")
			}
			statuses[fmt.Sprintf("%d %s", step.Status, text)]++
		}
		must(out.Encode(c))
	}
	for text, count := range statuses {
		t.Logf("%5d  %s", count, text)
	}
}
