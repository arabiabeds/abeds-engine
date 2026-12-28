package server

// Operators search for themselves, as a client and as an agency, and book what they find for the agency. Everybody they
// act for is made up, and so are the suppliers behind them.
//
// At most one thing is wrong with a request, because the two services need not look at its mistakes in the same order.

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"log/slog"
	"maps"
	"math/rand"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"testing"
	"time"

	"abeds/internal/avail"
	"abeds/internal/booking"
	"abeds/internal/commerce"
	"abeds/internal/config"
	"abeds/internal/content"
	"abeds/internal/fx"
	"abeds/internal/retail"
	"abeds/internal/search"
	"abeds/internal/sessionlog/sqlitestore"
	"abeds/internal/taxlabel"
)

// actAsCase is what one operator does after the other with the same search.
type actAsCase struct {
	Steps []*actAsStep `json:"steps"`
	// Sessions are those of the steps, as they are at the end.
	Sessions []map[string]any `json:"sessions,omitempty"`
}

// actAsStep is a request. The nth search for an agency, quote and kept search of the case are written as <search n>,
// <quote n> and <run n>, and an offer as the rate id of its supplier.
type actAsStep struct {
	Before  []string          `json:"before,omitempty"`
	Headers map[string]string `json:"headers"`
	Request string            `json:"request"`
	Body    string            `json:"body,omitempty"`
	Status  int               `json:"status"`
	Answer  string            `json:"answer"`
	// Session is the place of the step's session in Sessions, or -1.
	Session int              `json:"session"`
	Asked   []map[string]any `json:"asked,omitempty"`
	// Booking is the one whose rows are recorded.
	Booking int64           `json:"booking,omitempty"`
	Rows    json.RawMessage `json:"rows,omitempty"`
	Actions json.RawMessage `json:"actions,omitempty"`
	Letters []parityLetter  `json:"letters,omitempty"`
}

var (
	actAsSearchID = regexp.MustCompile(`"retail_search_id":"(rs_[0-9a-f]+)"`)
	actAsRunID    = regexp.MustCompile(`"search_run":\{"id":"([^"]+)"`)
)

type actAsFound struct {
	Properties []struct {
		ID    string `json:"property_id"`
		Rooms []struct {
			Rates []actAsRate `json:"rates"`
		} `json:"rooms"`
	} `json:"properties"`
	ActAs struct {
		Rates  map[string]any `json:"rates"`
		Search string         `json:"retail_search_id"`
	} `json:"act_as"`
}

type actAsRate struct {
	Offer    string `json:"offer_id"`
	Supplier string `json:"supplier_code"`
	Property string `json:"property_id"`
	Rooms    []int  `json:"room_indexes"`
	Beds     []struct {
		Rate string `json:"rate_id"`
	} `json:"bed_options"`
}

func TestParityActAs(t *testing.T) {
	t.Setenv("SUPPLIER_CREDENTIALS_KEY", base64.StdEncoding.EncodeToString(bytes.Repeat([]byte{7}, 32)))
	must := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	must(taxlabel.Replace(taxlabel.Table{Types: map[string]taxlabel.Type{"city_tax": {Category: "tax", EN: "City tax", TR: "Şehir vergisi"}},
		Suppliers: map[string]taxlabel.Supplier{"juniper": {Names: map[string]string{"Şehir vergisi": "city_tax"}}}}))
	defer taxlabel.Reset()
	search.ParityOffers = avail.NewSearchOfferRegistry(0, 10_000_000)
	d, clean := newOperatorDesk(t)
	defer clean()
	d.exec(d.script("../act_as/setup.sql"))
	rowsSQL, actionsSQL := d.script("../retail_bookings/rows.sql"), d.script("../act_as/actions.sql")
	// Only now: which suppliers somebody has is read at the start.
	d.shop = search.NewParityShop(t, os.Getenv("CATALOGUE_DSN"))

	ctx, log := context.Background(), slog.New(slog.DiscardHandler)
	repo, server := d.shop.Repo, d.server
	bookings := booking.NewParityService(server.cfg, repo, d.shop.Search)
	bookings.SetFXTable(fx.NewTable(map[string]float64{"USD": 1, "EUR": 0.92, "SAR": 3.75, "AED": 3.6725, "TRY": 41.2}))
	d.shop.Search.WithSupplierPriority(map[string]int{"expedia": 30, "juniper": 20})
	live := commerce.NewService(repo, nil, commerce.OpaqueContextCipher{})
	live.SetOfferResolver(search.ParityOffers)
	live.SetSupplierResolver(d.shop.Runtime)
	bookings.SetCommerceService(live)
	searcher := retail.NewSearcher(bookings, content.New(repo), repo, log)
	booker := retail.NewBooker(searcher, bookings, repo, log)
	booker.SetNotifier(d.notifier)
	server.shopSvc, server.roomSettler, server.actAsStore = bookings, bookings, repo
	server.onBehalfAdopter, server.onBehalfBooker, server.onBehalfOwners = searcher, booker, server.retailSvc
	// Without any partner their API says that it is switched off.
	server.cfg.APIClients = []config.APIClient{server.cfg.Clients()["parity-one-limit"]}
	server.cfg.ImageCDNMode, server.cfg.SessionLogMaxBodyBytes = "off", 4<<20
	store, err := sqlitestore.Open(sqlitestore.Config{Dir: t.TempDir(), Key: bytes.Repeat([]byte{7}, 32), RetentionDays: 30})
	must(err)
	defer store.Close(ctx)
	server.SetSessionStore(store)
	server.httpServer.Handler = server.buildHandler()
	handler := server.HandlerForTest()

	r := rand.New(rand.NewSource(233))
	pick := func(from ...string) string { return from[r.Intn(len(from))] }
	once := func(in int) bool { return r.Intn(in) == 0 }
	marshal := func(value any) string {
		raw, err := json.Marshal(value)
		must(err)
		return strings.NewReplacer(`\u003c`, "<", `\u003e`, ">").Replace(string(raw))
	}

	var c *actAsCase
	var cases []*actAsCase
	var raw string
	var searches, quotes, runs, seen []string
	var counted []int
	begin := func() {
		c = &actAsCase{}
		cases = append(cases, c)
		searches, quotes, runs, seen, counted = nil, nil, nil, nil, nil
	}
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
			must(store.Sync(ctx))
			session, entries, err := store.GetSession(ctx, id)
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
	end := func() {
		for _, id := range seen {
			session, entries, err := store.GetSession(ctx, id)
			must(err)
			links, err := store.Links(ctx, id)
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
				"supplier_codes": session.SupplierCodes, "steps": session.Steps, "links": linked, "notes": notes, "client": session.ClientID,
				"organization": session.OrganizationID, "principal": session.Principal, "summary": session.Summary})
		}
	}
	// known writes what this case has seen by its name.
	known := func(text string) string {
		for kind, ids := range map[string][]string{"search": searches, "quote": quotes, "run": runs} {
			for i, id := range ids {
				text = strings.ReplaceAll(text, id, fmt.Sprintf("<%s %d>", kind, i))
			}
		}
		return named(text)
	}
	last := func() (id int64) {
		must(d.pool.QueryRow(ctx, `SELECT coalesce(max(id), 0) FROM own_portal.retail_bookings WHERE agency_id >= 9000000`).Scan(&id))
		return id
	}
	send := func(headers map[string]string, request, body string, before ...string) *actAsStep {
		for _, sql := range before {
			d.exec(sql)
		}
		step := &actAsStep{Before: before, Headers: map[string]string{}, Request: request, Body: known(body)}
		c.Steps = append(c.Steps, step)
		method, target, _ := strings.Cut(request, " ")
		q := httptest.NewRequest(method, target, strings.NewReader(body))
		headers["Accept"] = "application/json"
		if method != "GET" {
			headers["Content-Type"] = "application/json"
		}
		for name, value := range headers {
			q.Header.Set(name, value)
			step.Headers[name] = known(value)
		}
		was := last()
		search.ParityAsked.List = nil
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, q)
		raw = w.Body.String()
		for ids, pattern := range map[*[]string]*regexp.Regexp{&searches: actAsSearchID, &quotes: retailQuoteID, &runs: actAsRunID} {
			if id := pattern.FindStringSubmatch(raw); id != nil && !slices.Contains(*ids, id[1]) {
				*ids = append(*ids, id[1])
			}
		}
		step.Status, step.Answer = w.Code, known(string(withoutTimings([]byte(raw))))
		step.Letters = d.letters()
		step.Session = place(w.Header().Get("X-Abeds-Session"))
		if strings.Contains(target, "/act-as/") {
			step.Asked = search.ParityAsked.List
		}
		if id := last(); id != was {
			var rows, actions string
			must(d.pool.QueryRow(ctx, rowsSQL, id).Scan(&rows))
			must(d.pool.QueryRow(ctx, actionsSQL, id).Scan(&actions))
			step.Booking, step.Rows, step.Actions = id, json.RawMessage(named(rows)), json.RawMessage(actions)
		}
		return step
	}
	found := func(step *actAsStep) (out actAsFound) {
		if step.Status == 200 {
			must(json.Unmarshal([]byte(raw), &out))
		}
		return out
	}

	// home is where the operators work.
	home := int64(9000004)
	operator := func() map[string]string {
		if once(6) {
			return d.somebody("parity-owner", home)
		}
		return d.somebody("parity-operator", 0)
	}
	outsider := func() map[string]string {
		switch r.Intn(8) {
		case 0:
			return d.somebody("parity-owner", 0)
		case 1:
			return d.somebody("parity-other", 0)
		}
		return d.somebody(pick("", "parity-viewer", "Parity-Dev", "parity-bare", "parity-gone", "token searches", "token writes", "token nobody"), 0)
	}
	everybody := func() map[string]string {
		if once(3) {
			return outsider()
		}
		return operator()
	}
	as := func(headers map[string]string, subject string) map[string]string {
		headers = maps.Clone(headers)
		headers["X-Abeds-Act-As"] = subject
		return headers
	}

	begin()
	for range 220 {
		query := url.Values{}
		if once(2) {
			query.Set("q", pick("", " ", "çınar", "ÇINAR", "Cinar", "client", " root ", "ROOT", "other", "%", "_", `\`, "100%", "free", "suspended", "izmir", "İzmir", "<", "nobody", "a", "unknown"))
		}
		if once(2) {
			query.Set("limit", pick("1", "2", "3", "5", "50", "100", "101", "0", "-1", "x", "", "2.5"))
		}
		request := "GET /internal/v1/act-as/subjects"
		if len(query) > 0 {
			request += "?" + query.Encode()
		}
		step := send(everybody(), request, "")
		if step.Status == 200 && regexp.MustCompile(`"id":\d{1,6}[,}]`).MatchString(step.Answer) {
			t.Fatal("somebody is listed who is not made up")
		}
	}
	end()

	// The suppliers belong to the first organization, whose own clients and agencies nobody may list from now on.
	begin()
	for _, sql := range strings.Split(d.script("../act_as/move.sql"), ";\n") {
		if strings.TrimSpace(sql) != "" {
			d.exec(sql)
			c.Steps = append(c.Steps, &actAsStep{Before: []string{sql}, Session: -1})
		}
	}
	home = 1

	// The operators' own search, on an address of the Internal Control API.
	for _, request := range d.shop.Requests[:240] {
		begin()
		path := "by-location"
		if _, ok := request["property_ids"]; ok != once(12) {
			path = "by-property"
		}
		body := marshal(request)
		if once(25) {
			body = pick("", "{", "[]", "null", `{"checkin":7}`, `{"destination":"Dubai","checkin":"2027-06-09","checkout":"2027-06-01"}`)
		}
		caller := operator()
		if once(2) {
			caller = d.somebody(pick("parity-viewer", "token searches", "token reads", "token nobody", "", "parity-other", "Parity-Dev", "parity-bare"), 0)
		}
		if once(20) {
			// It is for the portal's own search.
			caller = as(caller, "agency:9000001")
		}
		send(caller, "POST /internal/v1/search/"+path, body)
		end()
	}

	subjects := []string{"agency:9000001", "agency:9000002", "agency:9000003", "agency:9000010", "agency:9000031", "agency:9000034", "agency:9000030",
		"client:9000001", "client:9000002", "client:9000011", "client:9000014"}
	nobody := []string{"agency:9000020", "agency:9000032", "agency:9000033", "agency:8999999", "agency:0", "agency:-1", "agency:", "agency", "client:9000003", "client:9000004",
		"client:9000005", "client:9000012", "client:9000013", "client:36", "client:x", "Client:9000001", " client:9000001 ", "client: 9000001", "client :9000001", "user:9000001", ":", "  ", "9000001",
		"agency:99999999999999999999"}
	// setting is for everybody from now on.
	setting := func(key, value string) string {
		return fmt.Sprintf(`INSERT INTO own_portal.retail_settings (key, value) VALUES ('%s', '%s') ON CONFLICT (key) DO UPDATE SET value = excluded.value`, key, value)
	}
	limits := func(agency int64, limit string) string {
		return fmt.Sprintf(`UPDATE own_portal.retail_agencies SET credit_limit = greatest(0, (SELECT coalesce(sum(amount), 0) FROM own_portal.retail_ledger WHERE agency_id = %d) + %s) WHERE id = %d`, agency, limit, agency)
	}
	const enough = `UPDATE own_portal.retail_agencies SET credit_limit = 100000000 WHERE id IN (9000001, 9000002, 9000003, 9000010, 9000031)`

	for at, request := range append(slices.Clone(d.shop.Requests[240:]), d.shop.Requests...) {
		if at == 760 {
			break
		}
		begin()
		who, subject := operator(), subjects[r.Intn(len(subjects))]
		var before []string
		switch at {
		case 150:
			before = append(before, setting("default_markup_percent", "12.5"))
		case 300:
			before = append(before, setting("cancel_buffer_hours", "0"))
		case 400:
			before = append(before, setting("cancel_buffer_hours", "72"))
		}
		if once(9) {
			// Somebody who may not, or somebody who cannot be searched as.
			if once(2) {
				send(as(outsider(), subject), "POST /api/v1/search", marshal(request), before...)
			} else {
				send(as(who, nobody[r.Intn(len(nobody))]), "POST /api/v1/search", marshal(request), before...)
			}
			end()
			continue
		}
		stay := maps.Clone(request)
		if once(12) {
			stay["occupancies"] = []any{map[string]any{"adults": []int{8, 9, 14}[r.Intn(3)]}}
			delete(stay, "rooms")
			delete(stay, "occupancy")
			delete(stay, "children_ages")
		}
		hotels := []string{}
		if ids, ok := stay["property_ids"].([]string); ok {
			hotels = ids
		}
		if len(hotels) == 0 || once(4) {
			delete(stay, "currency")
			if once(2) {
				stay["currency"] = pick("USD", "EUR", "SAR", "TRY", "usd")
			}
			step := send(as(who, subject), "POST /api/v1/search", marshal(stay), before...)
			before = nil
			answer := found(step)
			for _, hotel := range answer.Properties {
				hotels = append(hotels, hotel.ID)
			}
			if len(runs) > 0 && once(3) {
				// The same prices in another order, for the same one or for somebody else.
				again, other := maps.Clone(stay), subject
				again["limit"], again["offset"], again["sort"] = 1+r.Intn(3), r.Intn(3), pick("price_asc", "price_desc", "name_asc")
				if once(4) {
					other = subjects[r.Intn(len(subjects))]
				}
				headers := as(who, other)
				if once(6) {
					headers = maps.Clone(who)
				}
				headers["X-Abeds-Search-Run"] = runs[0]
				send(headers, "POST /api/v1/search", marshal(again))
			}
			if once(10) {
				query := url.Values{"checkin": {fmt.Sprint(stay["checkin"])}, "checkout": {fmt.Sprint(stay["checkout"])}, "limit": {"2"}}
				for _, name := range []string{"destination", "region_id"} {
					if text, ok := stay[name].(string); ok {
						query.Set(name, text)
					}
				}
				send(as(who, subject), "GET /api/v1/search?"+query.Encode(), "")
			}
		}
		if len(hotels) == 0 {
			end()
			continue
		}

		// One hotel, which is what somebody books.
		one := map[string]any{"checkin": stay["checkin"], "checkout": stay["checkout"], "property_ids": hotels[r.Intn(len(hotels)):][:1]}
		for _, name := range []string{"occupancies", "occupancy", "rooms", "children_ages", "nationality"} {
			if value, ok := stay[name]; ok {
				one[name] = value
			}
		}
		if once(3) {
			one["currency"] = pick("USD", "EUR", "SAR", "TRY")
		}
		if once(8) {
			one["show_best_rate_only"] = true
		}
		if once(10) {
			one["filters"] = map[string]any{"refundable_only": true}
		}
		if !once(6) {
			subject = subjects[r.Intn(5)]
		}
		answer := found(send(as(who, subject), "POST /api/v1/search", marshal(one), before...))
		if answer.ActAs.Search == "" {
			if len(answer.Properties) > 0 && once(3) {
				send(who, "POST /internal/v1/act-as/bookings/quote", marshal(map[string]any{"agency_id": 9000001, "search_id": "rs_unknown", "offer_ids": []string{"unknown"}}))
			}
			end()
			continue
		}
		var agency int64
		_, err := fmt.Sscanf(subject, "agency:%d", &agency)
		must(err)
		var all, theirs []actAsRate
		for _, hotel := range answer.Properties {
			for _, room := range hotel.Rooms {
				for _, rate := range room.Rates {
					all = append(all, rate)
					if _, ok := answer.ActAs.Rates[rate.Offer]; ok {
						theirs = append(theirs, rate)
					}
				}
			}
		}
		rooms := 1
		if list, ok := one["occupancies"].([]any); ok {
			rooms = len(list)
		} else if count, ok := one["rooms"].(int); ok {
			rooms = count
		}
		// choose returns the ids of rates that can be booked together, or not quite.
		choose := func() []string {
			rates := theirs
			if len(rates) == 0 || once(15) {
				rates = all
			}
			id := func(rate actAsRate) string {
				if len(rate.Beds) > 0 && once(2) {
					return rate.Beds[r.Intn(len(rate.Beds))].Rate
				}
				return rate.Offer
			}
			first := rates[r.Intn(len(rates))]
			ids := []string{id(first)}
			if len(first.Rooms) > 0 && rooms > 1 {
				ids = nil
				for room := range rooms {
					fits := slices.DeleteFunc(slices.Clone(rates), func(rate actAsRate) bool {
						return len(rate.Rooms) != 1 || rate.Rooms[0] != room || rate.Supplier != first.Supplier || rate.Property != first.Property
					})
					if len(fits) > 0 && !once(20) {
						ids = append(ids, id(fits[r.Intn(len(fits))]))
					}
				}
			}
			if once(25) {
				ids = append(ids, pick("unknown", id(rates[r.Intn(len(rates))])))
			}
			return ids
		}
		guest := func() map[string]any {
			g := map[string]any{"first_name": pick("Jane", " Ömer ", "Mary Ann"), "last_name": pick("Doe", "O'Neil", "Yılmaz"),
				"email": pick("jane@guest.example", " a.b+c@mail.guest.example "), "phone": pick("+90 212 555 01 02", " +966 (55) 555-0102 ", "+1.212.555.0102", "+971501234567")}
			if once(8) {
				g["phone"] = pick("5550102", "", " ", "+0123456789", "+123456", "+1234567", "+123456789012345", "+1234567890123456", "+90 212 abc 01 02", "90 212 555 01 02", "++902125550102", "+٩٠٢١٢٥٥٥٠١٠٢")
			} else if once(15) {
				g[pick("first_name", "last_name", "email")] = pick("", "J0hn", "@")
			}
			return g
		}
		// wrong changes one field of a form.
		wrong := func(form map[string]any, bad map[string][]any) string {
			if once(40) {
				return pick("", "null", "[]", "{", `"text"`, `{"agency_id":"9000001"}`)
			}
			if once(9) {
				names := slices.Sorted(maps.Keys(bad))
				name := names[r.Intn(len(names))]
				form[name] = bad[name][r.Intn(len(bad[name]))]
			}
			return marshal(form)
		}
		agencies := []any{nil, 0, -1, 9000020, 9000032, 9000033, 9000030, 9000034, 9000001, 9000010, 8999999, 2.5}

		bookable := ""
		for tries := 0; bookable == "" && tries < 5; tries++ {
			body := wrong(map[string]any{"agency_id": agency, "search_id": answer.ActAs.Search, "offer_ids": choose()},
				map[string][]any{"agency_id": agencies, "search_id": {nil, "", " ", "rs_unknown", " " + answer.ActAs.Search + " "}, "offer_ids": {nil, []string{}, []string{""}, []string{"unknown"}, "text"}})
			caller := who
			if once(20) {
				caller = everybody()
			}
			var before []string
			switch r.Intn(14) {
			case 0:
				before = []string{limits(agency, pick("0", "10"))}
			case 1:
				before = []string{limits(9000001, "10")}
			}
			was := len(quotes)
			send(maps.Clone(caller), "POST /internal/v1/act-as/bookings/quote", body, before...)
			if len(quotes) > was {
				bookable = quotes[was]
			}
			if before != nil {
				d.exec(enough)
				c.Steps = append(c.Steps, &actAsStep{Before: []string{enough}, Session: -1})
			}
		}
		if bookable == "" {
			end()
			continue
		}
		for tries := 0; tries < 3; tries++ {
			form := map[string]any{"agency_id": agency, "quote_id": bookable, "guest": guest()}
			if once(3) {
				form["special_requests"] = pick("Late <arrival> & quiet", " High floor\nplease ", "çok sessiz", "")
			}
			if once(4) {
				form["payment_method"] = pick("credit", " credit ", "")
			}
			body := wrong(form, map[string][]any{"agency_id": agencies, "quote_id": {nil, "", " ", "rq_unknown", " " + bookable + " "}, "payment_method": {"card", "Credit"},
				"guest": {nil, map[string]any{}, "Jane"}, "special_requests": {strings.Repeat("ç", 501), 7}})
			caller := who
			if once(15) {
				caller = everybody()
			}
			var before []string
			switch r.Intn(10) {
			case 0:
				before = []string{limits(agency, pick("0", "10"))}
			case 1:
				before = []string{limits(9000001, "10")}
			}
			step := send(maps.Clone(caller), "POST /internal/v1/act-as/bookings", body, before...)
			if before != nil {
				d.exec(enough)
				c.Steps = append(c.Steps, &actAsStep{Before: []string{enough}, Session: -1})
			}
			// The quote is used by now.
			if step.Status != 400 && step.Status != 403 && !once(8) {
				break
			}
		}
		end()
	}

	out, err := os.Create(filepath.Join(d.dir(), "../act_as/cases.jsonl.gz"))
	must(err)
	zip, _ := gzip.NewWriterLevel(out, gzip.BestCompression)
	encoder := json.NewEncoder(zip)
	encoder.SetEscapeHTML(false)
	statuses, letters := map[string]int{}, 0
	for _, c := range cases {
		must(encoder.Encode(c))
		for _, step := range c.Steps {
			if step.Request == "" {
				continue
			}
			letters += len(step.Letters)
			request, _, _ := strings.Cut(step.Request, "?")
			what := ""
			if as := step.Headers["X-Abeds-Act-As"]; as != "" {
				what, _, _ = strings.Cut(strings.TrimSpace(as), ":")
			}
			var refusal struct {
				Error struct{ Message string }
			}
			if step.Status != 200 && step.Status != 201 {
				_ = json.Unmarshal([]byte(step.Answer), &refusal)
				if text := []rune(refusal.Error.Message); len(text) > 90 {
					refusal.Error.Message = string(text[:90])
				}
			}
			statuses[fmt.Sprint(request, " ", what, " ", step.Status, " ", refusal.Error.Message)]++
		}
	}
	must(zip.Close())
	must(out.Close())
	t.Logf("%d cases, %d letters", len(cases), letters)
	for _, name := range slices.Sorted(maps.Keys(statuses)) {
		t.Logf("%6d %s", statuses[name], name)
	}
}
