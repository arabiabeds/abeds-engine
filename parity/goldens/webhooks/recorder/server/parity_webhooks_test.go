package server

// Webhooks over HTTP and gRPC: a client's subscription and the log of its deliveries, the journal of what
// suppliers told us, and the notices that clients make up. Nothing leaves this machine: names are looked up
// in a made-up name service, and a test delivery only goes to addresses that are refused.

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
	"abeds/internal/partnerhooks"
)

type webhookStep struct {
	// Before is SQL that runs before the request.
	Before []string `json:"before,omitempty"`
	// Key is an API key, or portal:operator and portal:viewer.
	Key     string `json:"key"`
	Target  string `json:"target"`
	Request string `json:"request,omitempty"`

	Status  int            `json:"status"`
	Body    string         `json:"body"`
	Message string         `json:"message,omitempty"`
	Session map[string]any `json:"session,omitempty"`
	// Rows is what is in the tables after a request that can write.
	Rows json.RawMessage `json:"rows,omitempty"`
}

func TestParityWebhooks(t *testing.T) {
	dir, dsn := os.Getenv("WEBHOOKS_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("WEBHOOKS_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	ctx, r := context.Background(), rand.New(rand.NewSource(67))
	server := newParityServer(t, dsn)
	must, pool := server.must, server.pool
	hooks := partnerhooks.NewService(server.shop.Repo, nil)
	hooks.ParityResolver(partnerhooks.ParityNames{
		"hooks.example.com": {"93.184.216.34"}, "six.example.com": {"2606:4700::1111"}, "inside.example.com": {"10.0.0.5"},
		"mixed.example.com": {"93.184.216.34", "192.168.0.9"}, "none.example.com": {}, "localhost": {"127.0.0.1", "::1"},
	})
	server.server.hookSvc = hooks
	exec := func(sql string) {
		if _, err := pool.Exec(ctx, sql); err != nil {
			t.Fatalf("%v: %s", err, sql)
		}
	}
	file := func(name string) string {
		raw, err := os.ReadFile(filepath.Join(dir, name))
		must(err)
		return string(raw)
	}
	clean, rows := file("clean.sql"), file("rows.sql")
	exec(clean)
	defer exec(clean)
	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	text := func(v string) string { return "'" + strings.ReplaceAll(v, "'", "''") + "'" }
	body := func(v any) string {
		raw, err := json.Marshal(v)
		must(err)
		return string(raw)
	}

	now := time.Now().UTC().Format(time.RFC3339)
	var steps []*webhookStep
	var waiting []string
	before := func(sql string) {
		waiting = append(waiting, sql)
		exec(sql)
	}
	// Every story begins with empty tables.
	story := func() {
		waiting = append(waiting, "clean")
		exec(clean)
	}
	step := func(key, target, request string) *webhookStep {
		step := &webhookStep{Before: waiting, Key: key, Target: target, Request: request}
		waiting = nil
		steps = append(steps, step)
		return step
	}
	http := func(key, method, target, request string) *webhookStep {
		step := step(key, method+" "+target, request)
		code, answer, headers := server.send(method, target, key, request, "")
		step.Status, step.Body, step.Session = code, answer, server.session(headers.Get("X-Abeds-Session"))
		if method != "GET" {
			must(pool.QueryRow(ctx, rows).Scan(&step.Rows))
		}
		return step
	}
	own := "/client/v1/webhooks/"
	subscribe := func(key, address string, events ...string) {
		request := map[string]any{"url": address}
		if events != nil {
			request["events"] = events
		}
		http(key, "PUT", own+"subscription", body(request))
	}
	// A test only sends where that is refused.
	blocked := func(key string) {
		before(fmt.Sprintf("UPDATE own_portal.partner_webhook_subscriptions SET url = '%s' WHERE client_id = '%s'",
			pick("https://127.0.0.1:9/x", "https://[::1]:9/x", "https://10.0.0.1/", "https://[::ffff:192.168.0.1]/", "https://169.254.169.254/latest"), key))
	}
	kinds := []string{"booking.created", "booking.confirmed", "booking.hcn_updated", "booking.cancelled", "booking.updated", "booking.change_request.updated", "booking.rooms_cancelled"}
	keys := []string{"key-free", "key-some", "key-test"}
	callers := append([]string{"portal:operator", "portal:viewer"}, keys...)

	// What a URL may be. Each is a new subscription.
	urls := []string{"https://hooks.example.com/abeds", "https://hooks.example.com", "https://hooks.example.com:8443/a/b?c=d&e=f", "HTTPS://HOOKS.example.com/A", " https://six.example.com/x ",
		"https://8.8.8.8/hook", "https://[2606:4700::1111]/hook", "https://hooks.example.com/#", "https://hooks.example.com/ç?ü=1", "https://hooks.example.com/a%20b",
		"", "  ", "http://hooks.example.com/", "ftp://hooks.example.com/", "hooks.example.com/abeds", "/abeds", "https:", "https://", "https:///abeds", "https://user:secret@hooks.example.com/", "https://user@hooks.example.com/",
		"https://hooks.example.com/#part", "https://hooks.example.com:port/", "https:hooks.example.com/abeds", "https://hooks.example.com/?a=%zz", "https://hooks example.com/", "https://hooks.example.com/\nx", "https://hooks.example.com/%zz",
		"https://inside.example.com/", "https://mixed.example.com/", "https://none.example.com/", "https://unknown.example.com/", "https://localhost/", "https://127.0.0.1/", "https://10.1.2.3:8080/", "https://[::1]/", "https://[::ffff:10.0.0.1]/",
		"https://169.254.169.254/latest/meta-data/", "https://0.0.0.0/", "https://100.64.0.1/", "https://[fd00::1]/", "https://[64:ff9b::a00:1]/", "https://[::1", "https://hooks.example.com/" + strings.Repeat("a", 2022), "https://hooks.example.com/" + strings.Repeat("a", 2023)}
	for _, address := range urls {
		story()
		subscribe(pick(keys...), address)
	}
	filters := [][]string{{}, {""}, {"booking.created"}, {" booking.created ", "booking.cancelled", "booking.created"}, kinds, {"ping"}, {"booking.unknown"}, {"booking.created", "Booking.Created"}}
	for _, filter := range filters {
		story()
		subscribe(pick(keys...), "https://hooks.example.com/abeds", filter...)
	}
	story()
	for _, request := range []string{"", " ", "{", "[]", "null", "{}", `{"url":5}`, `{"url":"https://hooks.example.com/","events":null}`, `{"url":"https://hooks.example.com/","events":"booking.created"}`, `{"url":"https://hooks.example.com/","more":1}`, `{"url":"https://hooks.example.com/"} x`} {
		http("key-free", "PUT", own+"subscription", request)
	}

	// Several clients one after the other, with the log of older deliveries.
	for range 40 {
		story()
		for _, key := range keys {
			for n := range r.Intn(5) {
				status := pick("pending", "delivered", "failed")
				more := pick("NULL, NULL, NULL, NULL", "'2026-10-01T08:00:00Z', 500, 'HTTP 500', NULL", "'2026-10-02T08:00:00.5Z', NULL, 'no response within 10s', NULL", "'2026-10-02T08:00:00Z', 204, NULL, '2026-10-02T08:00:01Z'")
				before(fmt.Sprintf(`INSERT INTO own_portal.partner_webhook_deliveries (event_id, client_id, event_type, itinerary_id, booking_id, payload, status, attempts, next_attempt_at, last_attempt_at, last_status_code, last_error, delivered_at, redelivery_of, created_at)
					VALUES ('evt_old%d', '%s', '%s', %s, %s, '%s', '%s', %d, '2026-10-0%dT09:00:00Z', %s, %s, '2026-10-01T07:%02d:00Z')`, n, key, pick(append(kinds, "ping")...), pick("'10888000001'", "'10888000002'", "NULL"), pick("'ABD-1'", "NULL"),
					pick(`{"event_id": "evt_old", "data": {"b": 1.50, "a": "<x> & é"}}`, `{}`), status, r.Intn(8), 1+r.Intn(5), more, pick("NULL", "17"), r.Intn(60)))
			}
		}
		for _, key := range keys {
			if r.Intn(3) > 0 {
				subscribe(key, "https://hooks.example.com/abeds")
			}
		}
		for range 14 {
			key := pick(keys...)
			if r.Intn(9) == 0 {
				key = pick(callers...)
			}
			switch r.Intn(9) {
			case 0, 1:
				subscribe(key, pick("https://hooks.example.com/abeds", "https://six.example.com/new"), [][]string{nil, {"booking.created"}, {"booking.updated", "booking.cancelled"}}[r.Intn(3)]...)
			case 2:
				http(key, "GET", own+"subscription", "")
			case 3:
				if r.Intn(2) == 0 {
					http(key, "DELETE", own+"subscription", "")
				} else {
					http(key, "GET", own+"subscription", "")
				}
			case 4:
				http(key, "POST", own+"subscription/rotate-secret", pick("", "{}", "x"))
			case 5:
				if !strings.HasPrefix(key, "portal:") {
					blocked(key)
				}
				http(key, "POST", own+"subscription/test", "")
			case 6, 7:
				query := url.Values{}
				for name, values := range map[string][]string{"status": {"pending", "delivered", "failed", " failed ", "FAILED", "lost", ""}, "event_type": {"booking.created", "ping", "x"}, "itinerary_id": {"10888000001", " 10888000002 ", "1"},
					"limit": {"1", "2", "250", "251", "0", "-1", "x", " 3 "}, "offset": {"0", "1", "-1", "9", "x"}} {
					if r.Intn(4) == 0 {
						query.Set(name, pick(values...))
					}
				}
				http(key, "GET", own+"deliveries?"+query.Encode(), "")
			case 8:
				http(key, "POST", own+"deliveries/"+pick("5000", "5001", "5002", "5003", "5004", "5005", "5006", "9999", "0", "-1", "x", "5000%20", "+5001", "99999999999999999999")+"/redeliver", "")
			}
		}
	}

	// The notices that clients make up, each about a booking of its own.
	paths := []string{"/client/v1/webhooks/", "/api/v1/webhooks/"}
	events := []string{"itinerary.supplier.confirm", "itinerary.booking.status_change", "itinerary.property.message", "itinerary.agent.confirm", "itinerary.change", "itinerary.cancel", "itinerary.checkin.instructions"}
	for at := range 420 {
		story()
		itinerary, client := fmt.Sprintf("10888%06d", 7919*at%1000000), pick("key-free", "key-free", "key-some", "")
		owner := "NULL"
		if client != "" {
			owner = text(client)
		}
		booking := fmt.Sprintf("ABD-BKG-PARITY%04d", at)
		before(fmt.Sprintf(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, property_id, property_name, checkin_date, checkout_date, status, total_amount, hcn,
			customer_first_name, customer_last_name, customer_email, supplier_code, created_at, updated_at)
			VALUES ('%s', '%s', %s, 'made-up', 'Hotel <A> & Söhne', '2027-02-01', '2027-02-03', '%s', 100, %s, 'Jane', 'Doe', 'jane@guest.example', %s, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z')`, booking, itinerary, owner,
			pick("CONFIRMED", "CONFIRMED", "PENDING", "PENDING", "CANCELLED", "BOOKING", "FAILED"), pick("NULL", "NULL", "'OLD-1'", "''", "'NEW-1'"),
			pick("'expedia'", "'expedia'", "'expedia'", "'expedia'", "'expedia'", "' Expedia '", "'juniper'", "'iol'", "NULL")))
		for line := range r.Intn(3) {
			before(fmt.Sprintf(`INSERT INTO own_portal.booking_lines (booking_id, line_number, supplier_id, supplier_code, supplier_ref_id, status, is_active, cost, cost_currency, cost_sar, cost_to_sar_rate, cost_usd, cost_to_usd_rate, cost_eur, cost_to_eur_rate, created_at, updated_at)
				SELECT '%s', %d, id, code, 'REF-%d', '%s', %s, 80, 'USD', 300, 3.75, 80, 1, 73.6, 0.92, '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z' FROM own_portal.suppliers WHERE code = 'expedia'`, booking, line+1, line, pick("PENDING", "PENDING", "CONFIRMED", "CANCELLED"), pick("TRUE", "TRUE", "FALSE")))
		}
		for _, key := range keys[:2] {
			if r.Intn(4) > 0 {
				before(fmt.Sprintf(`INSERT INTO own_portal.partner_webhook_subscriptions (client_id, url, events, secret_ciphertext, secret_nonce, secret_rotated_at, created_at, updated_at)
					VALUES ('%s', 'https://hooks.example.com/', %s, '\x00', '\x00', '2026-09-01T08:00:00Z', '2026-09-01T08:00:00Z', '2026-09-01T08:00:00Z')`, key, pick("NULL", "NULL", "'{booking.confirmed,booking.cancelled}'", "'{booking.hcn_updated}'")))
			}
		}
		key := client
		if key == "" || r.Intn(6) == 0 {
			key = pick(callers...)
		}
		m := map[string]any{"event_type": pick(events...), "itinerary_id": itinerary}
		switch r.Intn(20) {
		case 0:
			m["event_type"] = pick("", "  ", "itinerary.unknown", " itinerary.cancel ", "ITINERARY.CANCEL")
		case 1:
			delete(m, "event_type")
		case 2:
			m["itinerary_id"] = pick("", " ", "unknown", "TEST-10123456789", " "+itinerary+" ")
		}
		for name, values := range map[string][]string{"status": {"CANCELLED", "cancelled", " Confirmed ", "PENDING", "LOST", ""}, "property_hcn": {"NEW-1", " NEW-1 ", "", "  ", "<H> 7/8", strings.Repeat("ş", 255)},
			"sender_name": {"Reception", " Özlem ", "", strings.Repeat("ş", 128)}, "message_text": {"Your <room> is ready & warm", "  ok ", "", "Satır\niki"}, "endpoint": {"prod", " TEST ", "live", ""}} {
			if r.Intn(2) == 0 {
				m[name] = pick(values...)
				if name == "endpoint" && m[name] == "live" && r.Intn(3) > 0 {
					m[name] = "prod"
				}
			}
		}
		request := body(m)
		if r.Intn(40) == 0 {
			request = pick("", " ", "{", "[]", "null", "{}", `{"event_type":5}`)
		}
		http(key, "POST", paths[r.Intn(2)]+"simulate", request)
	}

	// The journal.
	story()
	for n := range 60 {
		if n < 12 {
			before(fmt.Sprintf(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, property_id, checkin_date, checkout_date, status, total_amount, customer_first_name, customer_last_name, customer_email)
				VALUES ('ABD-BKG-PARITY%04d', '10888%06d', %s, 'made-up', '2027-02-01', '2027-02-03', '%s', 100, 'Jane', 'Doe', 'jane@guest.example')`, n, n, pick("'key-free'", "'key-some'", "'key-test'", "NULL"), pick("CONFIRMED", "BOOKING", "FAILED")))
		}
		itinerary := fmt.Sprintf("'10888%06d'", r.Intn(14))
		if r.Intn(8) == 0 {
			itinerary = pick("NULL", "''", "'unknown'")
		}
		before(fmt.Sprintf(`INSERT INTO own_portal.push_notifications (notification_id, itinerary_id, event_type, endpoint, status, property_hcn, raw_payload, headers, created_at)
			VALUES ('parity_%02d', %s, '%s', %s, %s, %s, %s, %s, '2026-10-0%dT08:30:00.75Z')`, n, itinerary, pick(events[:3]...), pick("'prod'", "'test'", "'TEST'", "NULL"), pick("'PROCESSED'", "'REJECTED'", "'RECEIVED'", "NULL"), pick("'HCN-1'", "''", "NULL"),
			pick(`'{"b": 1.50, "a": {"é": "<x> & y", "list": [1, 2.0, null]}}'`, `'{"_invalid_body": "{\"x\": \n"}'`, `'[]'`, `'"text"'`, `'null'`, `'{"big": 12345678901234567890, "e": 1e3}'`),
			pick(`'{"X-Ean-Signature": ["a, b"], "Content-Type": ["application/json"], "X-Twice": ["1", "2"]}'`, `'{}'`, `'null'`, "NULL"), 1+r.Intn(3)))
	}
	journal := func(key string) {
		filter := map[string]string{}
		for name, values := range map[string][]string{"event_type": {"itinerary.supplier.confirm", "x"}, "itinerary_id": {"10888000001", "10888000002", "10888000003", "unknown", " 10888000004 "}, "endpoint": {"prod", "test", "Prod", "live"},
			"status": {"processed", "REJECTED", "lost"}} {
			if r.Intn(4) == 0 {
				filter[name] = pick(values...)
			}
		}
		numbers := []int{0, 0, 0, 1, 2, 5, 250, 251, -1, 10000, 10001}
		limit, offset := numbers[r.Intn(len(numbers))], numbers[r.Intn(len(numbers))]
		if strings.HasPrefix(key, "portal:") || r.Intn(2) == 0 {
			query := url.Values{}
			for name, value := range filter {
				query.Set(name, value)
			}
			if limit != 0 {
				query.Set("limit", fmt.Sprint(limit))
			}
			if offset != 0 {
				query.Set("offset", fmt.Sprint(offset))
			}
			http(key, "GET", paths[r.Intn(2)]+"notifications?"+query.Encode(), "")
			return
		}
		request := &pb.ListNotificationsRequest{EventType: filter["event_type"], ItineraryId: filter["itinerary_id"], Endpoint: filter["endpoint"], Status: filter["status"], Limit: int32(limit), Offset: int32(offset)}
		step, id := step(key, "ListNotifications", server.wire(request)), ""
		step.Status, step.Message, step.Body, id = server.call(key, func(ctx context.Context, options ...grpc.CallOption) (proto.Message, error) {
			return server.webhooks.ListNotifications(ctx, request, options...)
		})
		step.Session = server.session(id)
	}
	for range 260 {
		journal(pick(callers...))
	}

	out, err := os.Create(filepath.Join(dir, "webhooks.jsonl.gz"))
	must(err)
	defer out.Close()
	zipped := gzip.NewWriter(out)
	encoder := json.NewEncoder(zipped)
	encoder.SetEscapeHTML(false)
	must(encoder.Encode(map[string]string{"now": now}))
	codes := map[string]int{}
	for _, step := range steps {
		path, _, _ := strings.Cut(step.Target, "?")
		codes[fmt.Sprint(path[:min(len(path), 46)], " ", step.Status)]++
		must(encoder.Encode(step))
	}
	must(zipped.Close())
	t.Logf("%d steps: %v", len(steps), codes)
}
