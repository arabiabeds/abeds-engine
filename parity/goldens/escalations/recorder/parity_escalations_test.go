package incidents_test

// How incidents at suppliers and price disputes become Cases, told to a made-up Salesforce that fails now and then. It
// runs in rounds, as the reconciler does.

import (
	"compress/gzip"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"math/rand"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"

	kitsf "github.com/arabiabeds/go-kit/salesforce"
	"github.com/jackc/pgx/v5/pgxpool"

	"abeds/internal/db"
	"abeds/internal/incidents"
	"abeds/internal/pricedisputes"
)

type escalationRound struct {
	Before    []string              `json:"before"`
	Exchanges []*escalationExchange `json:"exchanges"`
	Rows      json.RawMessage       `json:"rows"`
}

type escalationExchange struct {
	Request string          `json:"request"`
	Body    json.RawMessage `json:"body,omitempty"`
	Status  int             `json:"status"`
	Answer  json.RawMessage `json:"answer"`
}

// escalationSalesforce remembers the Cases and disputes it was given.
type escalationSalesforce struct {
	r         *rand.Rand
	exchanges []*escalationExchange
	order     []string
	subjects  map[string]string
	disputes  map[string]string
	bookings  map[string]string
	made      int
}

var (
	escalationToken = regexp.MustCompile(`LIKE '%(.*)%'`)
	escalationCase  = regexp.MustCompile(`'(500[^']*)'`)
)

func (s *escalationSalesforce) id(prefix string) string {
	s.made++
	return fmt.Sprintf("%s%012d", prefix, s.made)
}

func (s *escalationSalesforce) find(query string) []map[string]any {
	records := []map[string]any{}
	switch {
	case strings.Contains(query, "FROM RecordType"):
		records = append(records, map[string]any{"Id": "012MADEUP000001"})
	case strings.Contains(query, "FROM Group"):
		records = append(records, map[string]any{"Id": "00GMADEUP000001"})
	case strings.Contains(query, "FROM Booking__c"):
		// Once it is there it stays.
		if s.bookings[query] == "" && s.r.Intn(4) == 0 {
			s.bookings[query] = s.id("a0B")
		}
		if id := s.bookings[query]; id != "" {
			records = append(records, map[string]any{"Id": id})
		}
	case strings.Contains(query, "FROM Dispute__c"):
		if id := s.disputes[escalationCase.FindStringSubmatch(query)[1]]; id != "" {
			records = append(records, map[string]any{"Id": id})
		}
	case strings.Contains(query, "LIKE"):
		token := escalationToken.FindStringSubmatch(query)[1]
		for _, id := range s.order {
			if strings.Contains(s.subjects[id], token) {
				records = append(records, map[string]any{"Id": id, "CaseNumber": "0" + id[7:]})
				break
			}
		}
	default:
		id := escalationCase.FindStringSubmatch(query)[1]
		records = append(records, map[string]any{"CaseNumber": "0" + id[7:]})
	}
	return records
}

// make adds what was asked for and answers its id.
func (s *escalationSalesforce) make(path string, fields map[string]any) string {
	if strings.HasSuffix(path, "/Dispute__c") {
		id := s.id("a0D")
		s.disputes[fields["Case__c"].(string)] = id
		return id
	}
	id := s.id("500")
	s.order, s.subjects[id] = append(s.order, id), fields["Subject"].(string)
	return id
}

func (s *escalationSalesforce) ServeHTTP(w http.ResponseWriter, q *http.Request) {
	answer := func(status int, value any) {
		raw, _ := json.Marshal(value)
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(status)
		_, _ = w.Write(raw)
		if q.URL.Path != "/services/oauth2/token" {
			last := s.exchanges[len(s.exchanges)-1]
			last.Status, last.Answer = status, raw
		}
	}
	if q.URL.Path == "/services/oauth2/token" {
		answer(200, map[string]any{"access_token": "made up"})
		return
	}
	body, _ := io.ReadAll(q.Body)
	exchange := &escalationExchange{Request: q.Method + " " + q.URL.Path, Body: body}
	query := q.URL.Query().Get("q")
	if query != "" {
		exchange.Request, exchange.Body = "QUERY "+query, nil
	}
	s.exchanges = append(s.exchanges, exchange)
	fields := map[string]any{}
	_ = json.Unmarshal(body, &fields)
	fails := s.r.Intn(10) == 0 && !strings.Contains(query, "FROM RecordType") && !strings.Contains(query, "FROM Group")
	switch {
	case fails && query == "" && s.r.Intn(2) == 0:
		// It was made, and nobody hears of it.
		s.make(q.URL.Path, fields)
		answer(503, map[string]any{"message": "made up"})
	case fails:
		answer(400+100*s.r.Intn(2), []any{map[string]any{"errorCode": "MADE_UP", "message": "made up"}})
	case query != "":
		answer(200, map[string]any{"done": true, "records": s.find(query)})
	default:
		answer(201, map[string]any{"id": s.make(q.URL.Path, fields), "success": true, "errors": []any{}})
	}
}

func TestParityEscalations(t *testing.T) {
	dir, dsn := os.Getenv("ESCALATIONS_GOLDEN_DIR"), os.Getenv("ESCALATIONS_DSN")
	if dir == "" || dsn == "" {
		t.Skip("ESCALATIONS_GOLDEN_DIR or ESCALATIONS_DSN is not set")
	}
	if !strings.HasSuffix(dsn, "@127.0.0.1:5435/abeds_recording") {
		t.Fatal("this runs on a database of its own in the test container and nowhere else")
	}
	pool, err := pgxpool.New(context.Background(), dsn)
	if err != nil {
		t.Fatal(err)
	}
	defer pool.Close()
	repository := db.NewRepository(pool)
	exec := func(sql string) {
		t.Helper()
		if _, err := pool.Exec(context.Background(), sql); err != nil {
			t.Fatalf("%v: %s", err, sql)
		}
	}
	script := func(name string) string {
		raw, err := os.ReadFile(filepath.Join(dir, name))
		if err != nil {
			t.Fatal(err)
		}
		return string(raw)
	}
	exec(script("setup.sql"))
	rows := script("rows.sql")

	r := rand.New(rand.NewSource(173))
	salesforce := &escalationSalesforce{r: r, subjects: map[string]string{}, disputes: map[string]string{}, bookings: map[string]string{}}
	web := httptest.NewServer(salesforce)
	defer web.Close()
	log := slog.New(slog.DiscardHandler)
	client := kitsf.New(kitsf.Config{InstanceURL: web.URL, LoginURL: web.URL + "/services/oauth2/token", ClientID: "client", ClientSecret: "secret", Username: "abeds@parity.example", Password: "password", Logger: log})
	reported := incidents.NewSyncer(repository, incidents.NewSFCases(client, "Parity_Incidents"), log)
	disputed := pricedisputes.NewSyncer(repository, pricedisputes.NewSFClient(client, "Parity_Prices"), log)

	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	quoted := func(text string) string { return "'" + strings.ReplaceAll(text, "'", "''") + "'" }
	or := func(text string) string {
		if r.Intn(4) == 0 {
			return pick("NULL", "''")
		}
		return text
	}
	rounds := []*escalationRound{}
	made := 0
	for n := range 60 {
		round := &escalationRound{}
		do := func(format string, args ...any) {
			sql := fmt.Sprintf(format, args...)
			exec(sql)
			round.Before = append(round.Before, sql)
		}
		// Who waits after a failure waits no longer, half of them each time.
		do(`UPDATE own_portal.supplier_booking_incidents SET sf_next_attempt_at = now() - interval '1 minute' WHERE sf_case_id IS NULL AND booking_id LIKE 'made-up-%%' AND right(booking_id, 1)::int %% 2 = %d`, n%2)
		do(`UPDATE own_portal.price_disputes SET sf_next_attempt_at = now() - interval '1 minute' WHERE sf_state IN ('pending', 'case_open') AND booking_id LIKE 'made-up-%%' AND id %% 2 = %d`, n%2)
		if made > 0 {
			// Three days go by for one of them.
			do(`UPDATE own_portal.price_disputes SET created_at = now() - interval '%d hours' WHERE id = %d`, 71+2*r.Intn(2), 9000001+r.Intn(made))
		}
		for range r.Intn(5) {
			if n >= 45 {
				break
			}
			made++
			id := fmt.Sprintf("made-up-%04d", made)
			itinerary := fmt.Sprintf("9%010d", made)
			supplier := []string{"9000001, 'parity_one'", "9000002, 'parity_two'", "NULL, 'parity_gone'", "NULL, ''"}[r.Intn(4)]
			first, last := pick("Ada", "Çağrı", "O'Neil", ""), pick("Lovelace", "Işık", "\\back", "")
			hotel := pick("Hotel One", "Otel \"Çınar\" <geri>", "", strings.Repeat("Long ", 30))
			total := pick("420", "0", "99.995", "1234567.8912")
			do(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, property_id, property_name, checkin_date, checkout_date, status, total_amount, currency, customer_first_name, customer_last_name, customer_email, supplier_id, supplier_code)
				SELECT '%s', '%s', 'parity-one-limit', '%s', %s, DATE '2027-01-10' + %d, DATE '2027-01-12' + %d, 'CONFIRMED', %s, '%s', %s, %s, 'made-up@guest.example', %s`,
				id, itinerary, pick("exp:1", "", "9000001"), quoted(hotel), made, made, total, pick("USD", "SAR"), quoted(first), quoted(last), supplier)
			code := supplier[strings.Index(supplier, ", ")+2:]
			reference := or(quoted(pick("7123456", "11B2DB", "it's", strings.Repeat("R", 200))) + fmt.Sprintf(" || '%d'", made))
			if r.Intn(2) == 0 {
				do(`INSERT INTO own_portal.supplier_booking_incidents (booking_id, itinerary_id, client_id, kind, supplier_code, supplier_ref_id, supplier_lookup_key, idempotency_key, supplier_status, hold_id, guest_name, property_id, property_name, checkin_date, checkout_date, total_amount, currency, failure_reason)
					VALUES ('%s', '%s', %s, '%s', %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s)`,
					id, itinerary, pick("'parity-one-limit'", "''"), pick("exists_at_supplier", "outcome_unknown", "change_old_not_cancelled"), code, reference,
					or("'stored-key'"), or("'6b1f0c2e-8d4a-4f1b-9c3e-2a7d5e6f8b90'"), or("'booked'"), pick("NULL", "42"), or(quoted(" "+first+" "+last)), or("'exp:1'"), or(quoted(hotel)),
					pick("NULL", "DATE '2027-01-10'"), pick("NULL", "DATE '2027-01-12'"), pick("NULL", total), or("'USD'"), or("'supplier: result ambiguous: <read> timeout & more'"))
			}
			if r.Intn(3) > 0 {
				expected := 1 + float64(r.Intn(400_000))/1000
				do(`INSERT INTO own_portal.price_disputes (id, itinerary_id, booking_id, supplier_code, supplier_ref_id, expected_amount, booked_amount, currency)
					VALUES (%d, '%s', '%s', %s, %s, %.4f, %.4f, '%s')`,
					9000000+made, itinerary, id, code, reference, expected, expected+float64(1+r.Intn(50_000))/10_000, pick("USD", "eur", "SAR"))
			}
		}
		salesforce.exchanges = []*escalationExchange{}
		reported.Run(context.Background())
		disputed.Run(context.Background())
		round.Exchanges = salesforce.exchanges
		var found string
		if err := pool.QueryRow(context.Background(), rows).Scan(&found); err != nil {
			t.Fatal(err)
		}
		round.Rows = json.RawMessage(found)
		rounds = append(rounds, round)
	}

	out, err := os.Create(filepath.Join(dir, "rounds.jsonl.gz"))
	if err != nil {
		t.Fatal(err)
	}
	zip, _ := gzip.NewWriterLevel(out, gzip.BestCompression)
	encoder := json.NewEncoder(zip)
	encoder.SetEscapeHTML(false)
	exchanges, failed := 0, 0
	for _, round := range rounds {
		if err := encoder.Encode(round); err != nil {
			t.Fatal(err)
		}
		exchanges += len(round.Exchanges)
		for _, exchange := range round.Exchanges {
			if exchange.Status >= 400 {
				failed++
			}
		}
	}
	if err := zip.Close(); err != nil {
		t.Fatal(err)
	}
	if err := out.Close(); err != nil {
		t.Fatal(err)
	}
	states := map[string]int{}
	found, err := pool.Query(context.Background(), `SELECT 'incident ' || (sf_case_id IS NOT NULL)::text, count(*) FROM own_portal.supplier_booking_incidents WHERE booking_id LIKE 'made-up-%' GROUP BY 1 UNION ALL SELECT 'dispute ' || sf_state, count(*) FROM own_portal.price_disputes WHERE booking_id LIKE 'made-up-%' GROUP BY 1`)
	if err != nil {
		t.Fatal(err)
	}
	for found.Next() {
		var state string
		var count int
		if err := found.Scan(&state, &count); err != nil {
			t.Fatal(err)
		}
		states[state] = count
	}
	t.Logf("%d rounds, %d exchanges, %d of them failed, %d bookings, %v", len(rounds), exchanges, failed, made, states)
}
