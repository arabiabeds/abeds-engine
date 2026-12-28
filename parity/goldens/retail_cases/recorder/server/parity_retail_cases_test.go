package server

// How disputes and support tickets become Cases, told to a made-up Salesforce that fails now and then. It runs in rounds,
// as the worker does.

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
	"time"

	kitsf "github.com/arabiabeds/go-kit/salesforce"

	"abeds/internal/retail"
)

type caseRound struct {
	Before    []string        `json:"before"`
	Exchanges []*caseExchange `json:"exchanges"`
	Rows      json.RawMessage `json:"rows"`
}

type caseExchange struct {
	Request string          `json:"request"`
	Body    json.RawMessage `json:"body,omitempty"`
	Status  int             `json:"status"`
	Answer  json.RawMessage `json:"answer"`
}

// madeUpSalesforce remembers the Cases it was given and lets our staff work on them.
type madeUpSalesforce struct {
	r         *rand.Rand
	exchanges []*caseExchange
	// Cases by their id: the subject, the status and what our staff wrote.
	order    []string
	subjects map[string]string
	statuses map[string]string
	comments map[string][]map[string]any
	made     int
}

var (
	likeToken = regexp.MustCompile(`LIKE '%(.*)%'`)
	quotedID  = regexp.MustCompile(`'(500[^']*)'`)
)

func (s *madeUpSalesforce) id(prefix string) string {
	s.made++
	return fmt.Sprintf("%s%012d", prefix, s.made)
}

func (s *madeUpSalesforce) find(query string) []map[string]any {
	records := []map[string]any{}
	switch {
	case strings.Contains(query, "FROM RecordType"):
		records = append(records, map[string]any{"Id": "012MADEUP000001"})
	case strings.Contains(query, "FROM Booking__c"):
		if s.r.Intn(2) == 0 {
			records = append(records, map[string]any{"Id": s.id("a0B")})
		}
	case strings.Contains(query, "FROM CaseComment"):
		for _, id := range quotedID.FindAllStringSubmatch(query, -1) {
			records = append(records, s.comments[id[1]]...)
		}
	case strings.Contains(query, "LIKE"):
		token := likeToken.FindStringSubmatch(query)[1]
		for _, id := range s.order {
			if strings.Contains(s.subjects[id], token) {
				records = append(records, map[string]any{"Id": id, "CaseNumber": "0" + id[7:]})
				break
			}
		}
	case strings.Contains(query, "SELECT CaseNumber"):
		id := quotedID.FindStringSubmatch(query)[1]
		records = append(records, map[string]any{"CaseNumber": "0" + id[7:]})
	default:
		for _, id := range quotedID.FindAllStringSubmatch(query, -1) {
			if status, ok := s.statuses[id[1]]; ok {
				closed := status == "Closed" || status == "Cancelled" || status == "Merged" || status == "Done and gone"
				records = append(records, map[string]any{"Id": id[1], "Status": status, "IsClosed": closed})
			}
		}
	}
	return records
}

func (s *madeUpSalesforce) ServeHTTP(w http.ResponseWriter, q *http.Request) {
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
	exchange := &caseExchange{Request: q.Method + " " + q.URL.Path, Body: body}
	query := q.URL.Query().Get("q")
	if query != "" {
		exchange.Request, exchange.Body = "QUERY "+query, nil
	}
	s.exchanges = append(s.exchanges, exchange)
	fields := map[string]any{}
	_ = json.Unmarshal(body, &fields)
	text := func(name string) string { text, _ := fields[name].(string); return text }
	fails := s.r.Intn(12) == 0 && !strings.Contains(query, "FROM RecordType")
	switch {
	case fails && s.r.Intn(3) == 0 && strings.HasSuffix(q.URL.Path, "/Case"):
		// It was made, and nobody hears of it.
		id := s.id("500")
		s.order, s.subjects[id], s.statuses[id] = append(s.order, id), text("Subject"), "New"
		answer(503, map[string]any{"message": "made up"})
	case fails:
		answer(400+100*s.r.Intn(2), []any{map[string]any{"errorCode": "MADE_UP", "message": "made up"}})
	case query != "":
		answer(200, map[string]any{"done": true, "records": s.find(query)})
	case strings.HasSuffix(q.URL.Path, "/Case"):
		id := s.id("500")
		s.order, s.subjects[id], s.statuses[id] = append(s.order, id), text("Subject"), "New"
		answer(201, map[string]any{"id": id, "success": true, "errors": []any{}})
	case strings.HasSuffix(q.URL.Path, "/CaseComment"):
		answer(201, map[string]any{"id": s.id("00a"), "success": true, "errors": []any{}})
	default:
		answer(201, map[string]any{"id": s.id("068"), "success": true, "errors": []any{}})
	}
}

// work is what our staff does between two rounds.
func (s *madeUpSalesforce) work() {
	words := []string{"New", "Assigned", "Assigned", "Pending Internal", "Pending Supplier", "Pending Customer", "Waiting Agent Action", "Re-Open", "To be Re-opened", "Closed", "Rebooked", "Automated", "Cancelled", "Expired", "Merged", "Escalated", "Done and gone"}
	for _, id := range s.order {
		if _, ok := s.statuses[id]; !ok {
			continue
		}
		if s.r.Intn(6) == 0 {
			s.statuses[id] = words[s.r.Intn(len(words))]
		}
		if s.r.Intn(8) == 0 {
			at := time.Date(2026, 2, 3, 4, 5, s.made%60, 0, time.UTC).Format("2006-01-02T15:04:05.000-0700")
			s.comments[id] = append(s.comments[id], map[string]any{"Id": s.id("00a"), "ParentId": id, "CommentBody": fmt.Sprintf("Our staff <says> çok güzel %d", s.made), "CreatedDate": at})
		}
		if s.r.Intn(80) == 0 {
			delete(s.statuses, id)
		}
	}
}

func TestParityRetailCases(t *testing.T) {
	salesforce := &madeUpSalesforce{subjects: map[string]string{}, statuses: map[string]string{}, comments: map[string][]map[string]any{}}
	web := httptest.NewServer(salesforce)
	defer web.Close()
	var disputes *retail.DisputeSyncer
	var tickets *retail.SupportSyncer
	var read func(sql string) string
	desk, r, clean := newCaseDesk(t, func(_ *retail.Handler, server *parityServer) {
		log := slog.New(slog.DiscardHandler)
		client := kitsf.New(kitsf.Config{InstanceURL: web.URL, LoginURL: web.URL + "/services/oauth2/token", ClientID: "client", ClientSecret: "secret", Username: "abeds@parity.example", Password: "password", Logger: log})
		disputes = retail.NewDisputeSyncer(server.shop.Repo, retail.NewSFCases(client, "00GDISPUTES", ""), log)
		tickets = retail.NewSupportSyncer(server.shop.Repo, retail.NewSFCases(client, "", ""), log)
		read = func(sql string) (text string) {
			if err := server.pool.QueryRow(context.Background(), sql).Scan(&text); err != nil {
				t.Fatal(err)
			}
			return text
		}
	})
	defer clean()
	rows, err := os.ReadFile(filepath.Join(os.Getenv("RETAIL_CASES_GOLDEN_DIR"), "rows.sql"))
	if err != nil {
		t.Fatal(err)
	}
	salesforce.r = r
	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	rounds := []*caseRound{}
	made := [2]int64{9000000, 9000000}
	const long = "Otel \"Çınar\" bizi <geri> çevirdi & başka otele yolladı.\n"
	for n := range 60 {
		round := &caseRound{}
		do := func(format string, args ...any) {
			sql := fmt.Sprintf(format, args...)
			desk.exec(sql)
			round.Before = append(round.Before, sql)
		}
		at := fmt.Sprintf("TIMESTAMPTZ '2026-01-01' + interval '%d minutes'", n)
		// Who waits after a failure waits no longer.
		do(`UPDATE own_portal.retail_disputes SET sf_next_attempt_at = %s WHERE sf_case_id IS NULL AND agency_id >= 9000000 AND id %% 2 = %d`, at, n%2)
		do(`UPDATE own_portal.retail_support_tickets SET sf_next_attempt_at = %s WHERE sf_case_id IS NULL AND agency_id >= 9000000 AND id %% 2 = %d`, at, n%2)
		if n < 45 {
			for range r.Intn(4) {
				made[0]++
				booking := 9000101 + r.Intn(12)
				amount := pick("NULL", "12.30", "1000000", "0.05")
				do(`INSERT INTO own_portal.retail_disputes (id, booking_id, agency_id, user_id, category, complaint_source, description, requested_resolution, requested_amount, currency, sf_next_attempt_at, updated_at)
					SELECT %d, b.id, b.agency_id, b.user_id, '%s', '%s', repeat('%s', %d), '%s', %s, b.currency, %s, %s FROM own_portal.retail_bookings b WHERE b.id = %d`,
					made[0], pick("not_as_booked", "overbooking_walk", "wrong_price", "cancellation_noshow_charge", "other"), pick("hotel", "agency_customer"), long, 1+r.Intn(80), pick("", "Paranın yarısı"), amount, at, at, booking)
			}
			for range r.Intn(4) {
				made[1]++
				who := 9000001 + r.Intn(7)
				booking := pick("NULL", fmt.Sprint(9000101+r.Intn(12)))
				do(`INSERT INTO own_portal.retail_support_tickets (id, agency_id, user_id, booking_id, subject, message, transcript, sf_next_attempt_at, updated_at)
					SELECT %d, u.agency_id, u.id, %s, repeat('%s', %d), repeat('%s', %d), repeat('%s', %d), %s, %s FROM own_portal.retail_users u WHERE u.id = %d`,
					made[1], booking, pick("Fatura ", "O''Neil "), 1+r.Intn(25), long, 1+r.Intn(80), "[2026-01-01 10:00] Agent: ğ\n", []int{0, 3, 700}[r.Intn(3)], at, at, who)
			}
		}
		for i := range 2 {
			table, owner := "retail_dispute_messages", "dispute_id"
			parent := "retail_disputes"
			if i == 1 {
				table, owner, parent = "retail_support_ticket_messages", "ticket_id", "retail_support_tickets"
			}
			for range r.Intn(5) {
				if made[i] == 9000000 {
					continue
				}
				id := 9000001 + r.Int63n(made[i]-9000000)
				do(`INSERT INTO own_portal.%s (%s, user_id, author, body) SELECT id, user_id, 'Jane Doe', '%s %d' FROM own_portal.%s WHERE id = %d`, table, owner, pick("More <about> it.", "Biraz daha bilgi:\n"), n, parent, id)
			}
		}
		if made[0] > 9000000 {
			for range r.Intn(3) {
				id := 9000001 + r.Int63n(made[0]-9000000)
				do(`INSERT INTO own_portal.retail_dispute_attachments (dispute_id, filename, content_type, size_bytes, data) VALUES (%d, '%s', 'application/pdf', 8, '%%PDF-1.%d'::bytea)`, id, pick("bill.pdf", "fiş.2.pdf", "evidence.pdf"), n%10)
			}
		}
		salesforce.exchanges = nil
		salesforce.work()
		disputes.Run(context.Background())
		tickets.Run(context.Background())
		round.Exchanges = salesforce.exchanges
		round.Rows = json.RawMessage(read(string(rows)))
		rounds = append(rounds, round)
	}

	out, err := os.Create(filepath.Join(os.Getenv("RETAIL_CASES_GOLDEN_DIR"), "cases.jsonl.gz"))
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
	t.Logf("%d rounds, %d exchanges, %d of them failed, %d disputes, %d tickets", len(rounds), exchanges, failed, made[0]-9000000, made[1]-9000000)
}
