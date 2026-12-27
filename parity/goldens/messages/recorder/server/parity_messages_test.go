package server

// The conversation about a booking over HTTP and gRPC. The bookings and the older messages are made up and
// written straight into the tables.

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

// messagesStart is the first line: when the rest was recorded, and the SQL that writes the bookings.
type messagesStart struct {
	Now   string   `json:"now"`
	Setup []string `json:"setup"`
}

type messagesStep struct {
	// Key is an API key, or portal:operator and portal:viewer.
	Key     string `json:"key"`
	Target  string `json:"target"`
	Request string `json:"request,omitempty"`

	Status  int    `json:"status"`
	Body    string `json:"body"`
	Message string `json:"message,omitempty"`
	// Session is what the log has of a request that is logged.
	Session map[string]any `json:"session,omitempty"`
	// Rows are the messages of the made-up bookings that a sent one added.
	Rows json.RawMessage `json:"rows,omitempty"`
}

func TestParityMessages(t *testing.T) {
	dir, dsn := os.Getenv("MESSAGES_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("MESSAGES_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	ctx, r := context.Background(), rand.New(rand.NewSource(53))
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

	start := messagesStart{Now: time.Now().UTC().Format(time.RFC3339)}
	setup := func(sql string) {
		start.Setup = append(start.Setup, sql)
		exec(sql)
	}
	// Few properties are asked for messages: only the bookings of one supplier can have any.
	type made struct{ itinerary, client string }
	var all []made
	long := strings.Repeat("Grand Hotel ", 11)
	for at := range 48 {
		b := made{itinerary: fmt.Sprintf("10888%06d", 7919*at), client: pick("key-free", "key-free", "key-some", "key-test", "retail:agency:777", "")}
		client := "NULL"
		if b.client != "" {
			client = text(b.client)
		}
		supplier := pick("'expedia'", "'expedia'", "'expedia'", "'expedia'", "' Expedia '", "'iol'", "'juniper'", "'unknown-co'", "''", "NULL")
		setup(fmt.Sprintf(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, property_id, property_name, checkin_date, checkout_date, status, total_amount,
			customer_first_name, customer_last_name, customer_email, supplier_code)
			VALUES ('ABD-BKG-PARITY%04d', '%s', %s, 'made-up', %s, '2027-02-01', '2027-02-03', '%s', 100, %s, %s, 'jane@guest.example', %s)`, at, b.itinerary, client,
			pick("'Hotel <A> & Söhne'", "'Otel Çınar'", "NULL", "''", text(strings.TrimSpace(long))), pick("CONFIRMED", "CONFIRMED", "PENDING", "CANCELLED", "BOOKING", "FAILED"),
			pick("'Jane'", "'Ömer Can'", "' Ann '", "''"), pick("'Doe'", "'O''Neil'", "''"), supplier))
		for n := range r.Intn(4) {
			setup(fmt.Sprintf(`INSERT INTO own_portal.property_messages (message_id, itinerary_id, sender_type, sender_name, message_text, category, created_at)
				VALUES ('msg_parity_%d_%d', '%s', '%s', %s, %s, %s, '2026-10-%02dT08:30:00.75Z')`, at, 9-n, b.itinerary, pick("GUEST", "PROPERTY", "SYSTEM"), text(pick("Jane Doe", "Front <Desk>", "")),
				text(pick("Late arrival & cot", "Tabii, <sorun> değil\nBekliyoruz", "")), pick("'CHECKIN'", "'GENERAL'", "NULL"), 1+r.Intn(2)))
		}
		all = append(all, b)
	}

	var steps []*messagesStep
	http := func(key, method, target, body string) *messagesStep {
		step := &messagesStep{Key: key, Target: method + " " + target, Request: body}
		code, answer, headers := server.send(method, target, key, body, "")
		step.Status, step.Body, step.Session = code, answer, server.session(headers.Get("X-Abeds-Session"))
		steps = append(steps, step)
		return step
	}
	call := func(key, method string, request proto.Message, run func(context.Context, ...grpc.CallOption) (proto.Message, error)) *messagesStep {
		step := &messagesStep{Key: key, Target: method, Request: server.wire(request)}
		var id string
		step.Status, step.Message, step.Body, id = server.call(key, run)
		step.Session = server.session(id)
		steps = append(steps, step)
		return step
	}
	list := func(key, itinerary string, limit, offset int32) {
		request := &pb.ListMessagesRequest{ItineraryId: itinerary, Limit: limit, Offset: offset}
		call(key, "ListMessages", request, func(ctx context.Context, options ...grpc.CallOption) (proto.Message, error) {
			return server.messages.ListMessages(ctx, request, options...)
		})
	}
	paths := []string{"/client/v1/bookings", "/api/v1/bookings", "/api/v1/expedia/bookings"}
	path := func(itinerary string) string {
		return paths[r.Intn(3)] + "/" + url.PathEscape(itinerary) + "/messages"
	}
	callers := []string{"key-free", "key-some", "key-test", "portal:operator", "portal:viewer"}
	owner := func(b made) string {
		if strings.HasPrefix(b.client, "key-") {
			return b.client
		}
		return pick("portal:operator", "portal:viewer")
	}
	odd := []string{"unknown", "TEST-", "TEST-10123456789", "TEST-abc é", "test-10123456789", " 10888000000", "10888000000 "}

	send := func(key, itinerary string) {
		m := map[string]any{"message_text": pick("We arrive at 23:00", "We arrive at 23:00", "Geç geliyoruz, <oda> & \"manzara\"", "  a cot please\n", "ok")}
		if r.Intn(2) == 0 {
			m["category"] = pick("CHECKIN", "checkin", " Room_Request ", "TRANSFER", "SPECIAL_REQUEST", "GENERAL", "", " ")
		}
		if r.Intn(2) == 0 {
			m["sender_name"] = pick("Mary", "Mary Ann Smith", " Özlem Kaya ", "", "  ", "a  b", strings.Repeat("ş", 128))
		}
		if strings.HasPrefix(key, "portal:") || r.Intn(3) == 0 {
			m["sender_type"] = pick("GUEST", "guest", " Guest ", "PROPERTY", "system", "")
		}
		switch r.Intn(14) {
		case 0:
			m["message_text"] = pick("", "  ", "\n", strings.Repeat("ü", 2001))
		case 1:
			m["message_text"] = strings.Repeat("ü", 2000)
		case 2:
			m["category"] = pick("OTHER", "general!", "CHECK IN")
		case 3:
			m["sender_type"] = pick("HOTEL", "guests", "PROPERTY", "SYSTEM")
		}
		var step *messagesStep
		field := func(name string) string { v, _ := m[name].(string); return v }
		if !strings.HasPrefix(key, "portal:") && r.Intn(3) == 0 {
			request := &pb.SendMessageRequest{ItineraryId: itinerary, MessageText: field("message_text"), Category: field("category"), SenderType: field("sender_type"), SenderName: field("sender_name")}
			step = call(key, "SendMessage", request, func(ctx context.Context, options ...grpc.CallOption) (proto.Message, error) {
				return server.messages.SendMessage(ctx, request, options...)
			})
		} else {
			raw, err := json.Marshal(m)
			must(err)
			body := string(raw)
			if r.Intn(25) == 0 {
				body = pick("", " ", "{", "[]", `{"message_text":5}`, "null", `{"message_text":"a"} x`)
			}
			step = http(key, "POST", path(itinerary), body)
		}
		must(pool.QueryRow(ctx, `SELECT jsonb_agg(to_jsonb(m) - 'message_id' ORDER BY created_at, sender_type)::text::jsonb
			FROM own_portal.property_messages m WHERE message_id NOT LIKE 'msg_parity_%'`).Scan(&step.Rows))
		exec("DELETE FROM own_portal.property_messages WHERE message_id NOT LIKE 'msg_parity_%' AND itinerary_id LIKE '10888%'")
	}

	for _, b := range all {
		for _, key := range []string{owner(b), pick(callers...)} {
			http(key, "GET", path(b.itinerary), "")
			if !strings.HasPrefix(key, "portal:") {
				list(key, b.itinerary, int32(r.Intn(5)-1), int32(r.Intn(5)-1))
			}
		}
	}
	for _, itinerary := range odd {
		for _, key := range callers {
			http(key, "GET", path(itinerary), "")
			send(key, itinerary)
		}
		list("key-test", itinerary, int32(r.Intn(4)), int32(r.Intn(4)))
	}
	list("key-free", "", 0, 0)
	send("key-free", "")
	for range 420 {
		b := all[r.Intn(len(all))]
		key := owner(b)
		if r.Intn(8) == 0 {
			key = pick(callers...)
		}
		send(key, b.itinerary)
	}
	for range 30 {
		send("key-test", fmt.Sprintf("TEST-10%09d", r.Intn(1000000000)))
	}

	out, err := os.Create(filepath.Join(dir, "messages.jsonl.gz"))
	must(err)
	defer out.Close()
	zipped := gzip.NewWriter(out)
	encoder := json.NewEncoder(zipped)
	encoder.SetEscapeHTML(false)
	must(encoder.Encode(start))
	for _, step := range steps {
		must(encoder.Encode(step))
	}
	must(zipped.Close())
	t.Logf("%d steps", len(steps))
}
