package server

// The reports and the files of made-up agencies. The bookings are written straight into the tables. A workbook is
// recorded as the cells of its sheet, because no two writers make the same file.

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/json"
	"fmt"
	"log/slog"
	"math/rand"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"abeds/internal/content"
	"abeds/internal/retail"
	"abeds/internal/xlsx"
)

type reportStep struct {
	User        int64  `json:"user"`
	Request     string `json:"request"`
	Status      int    `json:"status"`
	Type        string `json:"type"`
	Disposition string `json:"disposition,omitempty"`
	Answer      string `json:"answer,omitempty"`
	// Cells are those of a workbook.
	Cells [][]string `json:"cells,omitempty"`
}

func TestParityRetailReports(t *testing.T) {
	dir, dsn := os.Getenv("RETAIL_REPORTS_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("RETAIL_REPORTS_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	ctx, r := context.Background(), rand.New(rand.NewSource(127))
	server := newParityServer(t, dsn)
	must := server.must
	exec := func(sql string) {
		t.Helper()
		if _, err := server.pool.Exec(ctx, sql); err != nil {
			t.Fatalf("%v: %s", err, sql)
		}
	}
	script := func(name string) string {
		raw, err := os.ReadFile(filepath.Join(dir, name))
		must(err)
		return string(raw)
	}
	clean := script("../retail_bookings/clean.sql")
	exec(clean)
	defer exec(clean)
	exec(script("../retail_cancel/agencies.sql"))

	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	text := func(v string) string { return "'" + strings.ReplaceAll(v, "'", "''") + "'" }
	amount := func(most int) float64 { return float64(r.Intn(most*100)) / 100 }
	var setup []string
	write := func(format string, args ...any) {
		sql := fmt.Sprintf(format, args...)
		exec(sql)
		setup = append(setup, sql)
	}

	chains := map[int64][]int64{9000001: {9000001}, 9000002: {9000001, 9000002}, 9000003: {9000001, 9000002, 9000003}, 9000010: {9000010}}
	users := map[int64][]int64{9000001: {9000001, 9000006}, 9000002: {9000002, 9000005}, 9000003: {9000003, 9000007}, 9000010: {9000004}}
	names := []string{"Jane", "=HYPERLINK(\"x\")", "+90 555", "-", "@Ömer", "Mary, Ann", "Say \"hi\"", " Lee", "-12.5", "O'Neil", "two\nlines"}
	// Agency 9000010 has no booking in dollars, and one of the others stays without any in a period.
	for at := range 420 {
		id, agency := 9300000+at, []int64{9000001, 9000001, 9000002, 9000002, 9000003, 9000010}[r.Intn(6)]
		itinerary := text(fmt.Sprintf("20779%06d", 7919*at%1000000))
		status := pick("confirmed", "confirmed", "confirmed", "confirmed", "on_request", "cancelled", "cancelled", "pending", "failed", "cancelling", "cancel_review")
		made := time.Date(2026, 11, 1, 0, 0, 0, 0, time.UTC).Add(time.Duration(r.Intn(60*24*60)) * time.Minute)
		if r.Intn(6) == 0 {
			// Several within one day, and at its edges.
			made = time.Date(2026, 12, 1, 23*r.Intn(2), 59*r.Intn(2), 59*r.Intn(2), 999999000*r.Intn(2), time.UTC)
		}
		nights := 1 + r.Intn(9)
		checkin := time.Date(2027, 5, 25+r.Intn(40), 0, 0, 0, 0, time.UTC)
		net := amount(3000)
		var chain []any
		for n, level := range chains[agency] {
			chain = append(chain, map[string]any{"agency_id": level, "percent": 4, "net_total": float64(int(net*100)-n*137) / 100, "credit_currency": "USD", "credit_amount": net})
		}
		raw, err := json.Marshal(chain)
		must(err)
		refund, cancelled := "NULL", "NULL"
		if status == "cancelled" || r.Intn(12) == 0 {
			refund = fmt.Sprintf("%.2f", amount(900))
		}
		if status == "cancelled" && r.Intn(8) > 0 {
			cancelled = text(made.Add(50 * time.Hour).Format(time.RFC3339))
		}
		if status == "failed" || status == "pending" {
			itinerary = pick(itinerary, "NULL")
		}
		currency := pick("USD", "EUR", "SAR")
		if agency == 9000010 {
			currency = pick("EUR", "SAR")
		}
		write(`INSERT INTO own_portal.retail_bookings (id, itinerary_id, agency_id, user_id, status, property_id, hotel_name, room_name, board_type, checkin, checkout, nights, adults, guest_first_name, guest_last_name, guest_email,
			currency, net_total, sale_total, chain, supplier_total, supplier_currency, refundability, payment_method, agency_refund, cancelled_at, cancelled_by, created_at)
			OVERRIDING SYSTEM VALUE VALUES (%d, %s, %d, %d, '%s', 'made-up', %s, %s, '%s', '%s', '%s', %d, 2, %s, %s, 'jane@guest.example', '%s', %.2f, %.2f, %s, 90, 'USD', 'refundable', '%s', %s, %s, 'setup', '%s')`,
			id, itinerary, agency, users[agency][r.Intn(len(users[agency]))], status, text(pick("Hotel <A>", "Çırağan & Co", "=1+1 Hotel")), text(pick("Deluxe, sea view", "Çift kişilik", "")), pick("RO", "BB", ""),
			checkin.Format(time.DateOnly), checkin.AddDate(0, 0, nights).Format(time.DateOnly), nights, text(pick(names...)), text(pick("Doe", "Yılmaz", "")), currency, net, amount(4000), text(string(raw)),
			pick("credit", "credit", "card"), refund, cancelled, made.Format(time.RFC3339Nano))
		if itinerary != "NULL" && r.Intn(3) > 0 {
			owner := agency
			if r.Intn(12) == 0 {
				owner = 9000010
			}
			hcn := pick("'HCN-'||1", "'=2+2'", "''", "NULL", "'A, B'")
			write(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, client_reference, property_id, checkin_date, checkout_date, status, total_amount, customer_first_name, customer_last_name, customer_email, hcn)
				VALUES ('ABD-BKG-REPORT%04d', %s, 'retail:agency:%d', 'retail-%d', 'made-up', '2027-06-01', '2027-06-03', 'CONFIRMED', 90, 'Jane', 'Doe', '', %s)`, at, itinerary, owner, id, hcn)
		}
		if r.Intn(15) == 0 {
			write(`INSERT INTO own_portal.retail_operator_actions (action, agency_id, retail_booking_id, operator, organization_id) VALUES ('%s', %d, %d, 'operator', 1)`, pick("book", "book", "cancel"), agency, id)
		}
		if r.Intn(2) == 0 {
			// No two of an agency are of the same moment.
			write(`INSERT INTO own_portal.retail_ledger (agency_id, booking_id, kind, amount, currency, note, created_by, created_at) VALUES (%d, %s, '%s', %.2f, '%s', %s, %s, '%s')`,
				agency, pick(fmt.Sprint(id), "NULL"), pick("booking", "cancel_refund", "adjustment", "card_payment"), amount(500)-200, map[int64]string{9000001: "USD", 9000002: "TRY", 9000003: "EUR", 9000010: "SAR"}[agency],
				text(pick("Hotel <A> 2027-06-01", "", "=cmd()", "-5", "a, \"b\"", "çok geç")), text(pick("setup", "retail:user1@parity.example", "portal:operator")),
				made.Add(time.Duration(at)*time.Microsecond).Format(time.RFC3339Nano))
		}
	}
	// The root shares its limit with a client.
	write(`INSERT INTO own_portal.clients (id, organization_id, name, api_key, status, credit_limit_usd) OVERRIDING SYSTEM VALUE VALUES (9000001, 1, 'Made up', 'parity-reports', 'active', 5000)`)
	link := `INSERT INTO own_portal.client_retail_links (client_id, agency_id, credit_source) VALUES (9000001, 9000001, 'client')`

	log := slog.New(slog.DiscardHandler)
	sessions := retail.NewSessions([]byte("synthetic-session-secret"), false)
	searcher := retail.NewSearcher(server.bookings, content.New(server.shop.Repo), server.shop.Repo, log)
	booker := retail.NewBooker(searcher, server.bookings, server.shop.Repo, log)
	booker.SetAPIBookings(server.bookings, parityKeyIsLive)
	handler := retail.NewHandler(retail.NewService(server.shop.Repo, log), searcher, booker, sessions, log)

	file, err := os.Create(filepath.Join(dir, "reports.jsonl.gz"))
	must(err)
	defer file.Close()
	packed, _ := gzip.NewWriterLevel(file, gzip.BestCompression)
	defer packed.Close()
	lines, counts := json.NewEncoder(packed), map[string]int{}
	lines.SetEscapeHTML(false)
	must(lines.Encode(setup))
	send := func(user int64, target string) {
		step := &reportStep{User: user, Request: target}
		q := httptest.NewRequest("GET", target, nil)
		q.Header.Set("Cookie", retail.SessionCookieName+"="+sessions.Issue(user, time.Now().Add(time.Hour)))
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, q)
		step.Status, step.Type, step.Disposition = w.Code, w.Header().Get("Content-Type"), w.Header().Get("Content-Disposition")
		if strings.Contains(step.Type, "spreadsheet") {
			body := w.Body.Bytes()
			cells, err := xlsx.ReadSheet(bytes.NewReader(body), int64(len(body)), 1)
			must(err)
			step.Cells = cells
		} else {
			step.Answer = w.Body.String()
		}
		must(lines.Encode(step))
		counts[fmt.Sprintf("%d %s %s", step.Status, strings.Split(target, "?")[0], step.Type)]++
	}
	days := []string{"", "", "2026-11-15", "2026-12-01", "2026-12-01", "2026-12-20", "2027-06-01", "2027-06-10", "2027-07-01"}
	query := func(fields ...string) string {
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
	for range 1200 {
		user := int64(9000001 + r.Intn(7))
		from, to := pick(days...), pick(days...)
		if r.Intn(25) == 0 {
			from = pick("2026-13-01", "2026-1-1", "x", "2026-02-30")
		} else if r.Intn(25) == 0 {
			to = pick("20261201", "2026-12-01T00:00:00Z", "01.12.2026")
		}
		agency := pick("", "", "", "9000001", "9000002", "9000003", "9000010", "0", "-1", "99999999")
		status := pick("", "", "", "confirmed", "cancelled", "failed", "nothing")
		format, lang := pick("", "csv", "csv", "xlsx", "xlsx"), pick("", "en", "tr", "de")
		if r.Intn(25) == 0 {
			format = pick("pdf", "CSV")
		}
		by := pick("", "", "checkin", "created")
		switch r.Intn(5) {
		case 0, 1:
			send(user, "/retail/v1/reports/summary"+query("from", from, "to", to, "by", by, "agency_id", agency, "status", status))
		case 2:
			send(user, "/retail/v1/reports/bookings"+query("from", from, "to", to, "by", by, "agency_id", agency, "status", status, "format", format, "lang", lang))
		case 3:
			send(user, "/retail/v1/bookings/export"+query("from", from, "to", to, "q", pick("", "", "doe", "%C3%A7", "20779"), "agency_id", agency, "status", status, "format", format, "lang", lang, "sort", pick("", "", "", "checkin_asc", "x"), "limit", pick("", "", "3")))
		case 4:
			send(user, "/retail/v1/agencies/"+pick("9000001", "9000002", "9000003", "9000003", "9000010", "0", "x")+"/ledger/export"+query("format", format, "lang", lang))
		}
	}
	exec(link)
	must(lines.Encode([]string{link}))
	send(9000001, "/retail/v1/reports/summary")
	send(9000005, "/retail/v1/reports/summary")
	exec(`UPDATE own_portal.clients SET credit_limit_usd = NULL WHERE id = 9000001`)
	must(lines.Encode([]string{`UPDATE own_portal.clients SET credit_limit_usd = NULL WHERE id = 9000001`}))
	send(9000006, "/retail/v1/reports/summary")
	for what, count := range counts {
		t.Logf("%5d %s", count, what)
	}
}
