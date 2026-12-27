package retail

// Agencies, their users, credit, ledger and logos over the API of the retail host. The agencies are made up and
// written straight into the tables; after that every request is answered on top of the ones before it.

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"image"
	"image/color"
	"image/jpeg"
	"image/png"
	"log/slog"
	"math/rand"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/jackc/pgx/v5/pgxpool"

	"abeds/internal/auth"
	"abeds/internal/db"
	"abeds/internal/fx"
)

// agenciesStart is the first line: when the rest was recorded, the exchange rates, and the SQL that writes the
// agencies.
type agenciesStart struct {
	Now   string             `json:"now"`
	Rates map[string]float64 `json:"rates"`
	Setup []string           `json:"setup"`
}

type agenciesStep struct {
	// User is whose session the request has, 0 for none.
	User    int64  `json:"user"`
	Request string `json:"request"`
	Body    string `json:"body,omitempty"`
	// ContentType of the request, when it is not JSON.
	ContentType string `json:"content_type,omitempty"`

	Status  int               `json:"status"`
	Answer  string            `json:"answer"`
	Headers map[string]string `json:"headers"`
	// Rows are the rows that are not what they were before. An empty text stands for a row that is gone.
	Rows map[string]string `json:"rows,omitempty"`
	// Reloads is how often the supplier access rules were read again.
	Reloads int `json:"reloads,omitempty"`
}

const agenciesPassword = "synthetic password 1"

func TestParityAgencies(t *testing.T) {
	dir, dsn := os.Getenv("AGENCIES_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("AGENCIES_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	ctx, r := context.Background(), rand.New(rand.NewSource(61))
	must := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	pool, err := pgxpool.New(ctx, dsn)
	must(err)
	defer pool.Close()
	exec := func(sql string) {
		t.Helper()
		if _, err := pool.Exec(ctx, sql); err != nil {
			t.Fatalf("%v: %s", err, sql)
		}
	}
	file := func(name string) string {
		raw, err := os.ReadFile(filepath.Join(dir, name))
		must(err)
		return string(raw)
	}
	clean, rowsSQL := file("clean.sql"), file("rows.sql")
	exec(clean)
	defer exec(clean)
	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }

	start := agenciesStart{Now: time.Now().UTC().Format(time.RFC3339), Rates: map[string]float64{"USD": 1, "EUR": 0.9, "SAR": 3.75, "TRY": 41.3}}
	setup := func(format string, args ...any) {
		sql := fmt.Sprintf(format, args...)
		start.Setup = append(start.Setup, sql)
		exec(sql)
	}
	hash, err := auth.HashPortalPassword(agenciesPassword)
	must(err)

	// A tree four levels deep, one with a suspended agency in the middle, and roots that share their limit with
	// an API client in every way there is.
	type agency struct {
		id, parent                              int64
		name, email, language, currency, status string
		commission, country, creditCurrency     string
		limit                                   float64
	}
	agencies := []agency{
		{9000001, 0, "Çınar Turizm", "'info@cinar.example'", "tr", "TRY", "active", "7.5", "'TR'", "USD", 10000},
		{9000002, 9000001, "Blue <Lagoon> & Co", "NULL", "en", "USD", "active", "4", "NULL", "USD", 4000},
		{9000003, 9000001, "Kapalı Acente", "NULL", "tr", "EUR", "suspended", "0", "'DE'", "EUR", 100},
		{9000004, 9000003, "Below Suspended", "NULL", "en", "EUR", "active", "1.125", "NULL", "EUR", 50},
		{9000005, 9000002, "Third Level", "'third@level.example'", "en", "SAR", "active", "12", "'SA'", "SAR", 3000},
		{9000006, 9000005, "Fourth Level", "NULL", "tr", "SAR", "active", "0", "NULL", "SAR", 0},
		{9000010, 0, "Other Root", "NULL", "en", "EUR", "active", "NULL", "NULL", "EUR", 500.5},
		{9000011, 9000010, "Third Level", "NULL", "en", "EUR", "active", "3", "NULL", "XYZ", 10},
		{9000020, 0, "Linked Limited", "NULL", "en", "USD", "active", "2", "'AE'", "USD", 700},
		{9000021, 9000020, "Under Linked", "NULL", "en", "USD", "active", "2", "NULL", "USD", 70},
		{9000022, 0, "Linked Unlimited", "NULL", "en", "USD", "active", "NULL", "'AE'", "USD", 800},
		{9000023, 0, "Linked Suspended Client", "NULL", "en", "USD", "active", "NULL", "'AE'", "USD", 900},
		{9000024, 0, "Linked Two Limits", "NULL", "en", "USD", "active", "NULL", "'AE'", "USD", 1000},
	}
	parents := map[int64]int64{}
	for _, a := range agencies {
		parent := "NULL"
		if a.parent != 0 {
			parent, parents[a.id] = fmt.Sprint(a.parent), a.parent
		}
		setup(`INSERT INTO own_portal.retail_agencies (id, organization_id, parent_id, name, contact_email, default_language, default_currency, status, commission_percent, country_code, credit_currency, credit_limit, created_by, created_at, updated_at)
			OVERRIDING SYSTEM VALUE VALUES (%d, 1, %s, '%s', %s, '%s', '%s', '%s', %s, %s, '%s', %v, 'setup', '2026-03-01T08:00:00.123456Z', '2026-03-02T09:30:00Z')`,
			a.id, parent, a.name, a.email, a.language, a.currency, a.status, a.commission, a.country, a.creditCurrency, a.limit)
		for up, depth := a.id, 0; up != 0; up, depth = parents[up], depth+1 {
			setup(`INSERT INTO own_portal.retail_agency_closure (ancestor_id, descendant_id, depth) VALUES (%d, %d, %d)`, up, a.id, depth)
		}
	}
	type user struct {
		id, agency int64
		role       string
	}
	var users []user
	person := func(agency int64, role, language, status string) {
		u := user{9000001 + int64(len(users)), agency, role}
		setup(`INSERT INTO own_portal.retail_users (id, agency_id, email, full_name, password_hash, role, language, status, last_login_at, created_by, created_at, updated_at)
			OVERRIDING SYSTEM VALUE VALUES (%d, %d, 'User%d@Parity.example', '%s', '%s', '%s', %s, '%s', %s, 'setup', '2026-03-03T10:00:00.5Z', '2026-03-03T10:00:00.5Z')`,
			u.id, u.agency, u.id, pick("Ayşe Yılmaz", "bob O''Neil", "Zoë <x>"), hash, role, language, status, pick("NULL", "'2026-04-01T12:00:00Z'"))
		users = append(users, u)
	}
	for _, a := range agencies {
		person(a.id, "admin", "NULL", "active")
	}
	for _, role := range Roles {
		person(9000001, string(role), pick("'en'", "'tr'", "NULL"), "active")
		person(9000002, string(role), pick("'en'", "'tr'", "NULL"), "active")
	}
	person(9000001, "admin", "NULL", "disabled")
	person(9000005, "sales_agent", "'tr'", "active")
	person(9000020, "accounting", "NULL", "active")
	person(9000021, "sales_agent", "NULL", "active")

	for at, client := range []struct{ limit, status, source string }{{"1000", "active", "client"}, {"NULL", "active", "client"}, {"500", "suspended", "client"}, {"600", "active", "retail_ledger"}} {
		id := 9000001 + at
		setup(`INSERT INTO own_portal.clients (id, organization_id, name, api_key, credit_limit_usd, status) OVERRIDING SYSTEM VALUE VALUES (%d, 1, 'Parity client %d', 'parity-client-%d', %s, '%s')`, id, id, id, client.limit, client.status)
		setup(`INSERT INTO own_portal.client_payments (client_id, amount_usd, recorded_by) VALUES (%d, 120.25, 'setup')`, id)
		setup(`INSERT INTO own_portal.client_retail_links (client_id, agency_id, credit_source, agency_suspended_by_client, created_by, created_at, updated_at) VALUES (%d, %d, '%s', %v, 'setup', '2026-03-04T10:00:00Z', '2026-03-04T10:00:00Z')`,
			id, []int{9000020, 9000022, 9000023, 9000024}[at], client.source, at == 2)
	}
	currencies := map[int64]string{}
	for _, a := range agencies {
		currencies[a.id] = a.creditCurrency
		if a.id == 9000006 || a.id == 9000003 {
			continue
		}
		for n := range 3 + r.Intn(5) {
			kind, amount := "booking", float64(r.Intn(90000))/100
			switch r.Intn(4) {
			case 0:
				kind, amount = "payment", -amount
			case 1:
				kind, amount = "cancel_refund", -amount/2
			}
			setup(`INSERT INTO own_portal.retail_ledger (id, agency_id, kind, amount, currency, note, created_by, created_at) OVERRIDING SYSTEM VALUE VALUES (%d, %d, '%s', %.2f, '%s', '%s', 'setup', '2026-04-%02dT08:00:00Z')`,
				9000000+100*(a.id-9000000)+int64(n), a.id, kind, amount, a.creditCurrency, pick("", "Ödeme <nakit>"), 1+r.Intn(4))
		}
	}
	for at, agency := range []int64{9000002, 9000005, 9000005, 9000006, 9000010, 9000001} {
		id := 9000001 + at
		setup(`INSERT INTO own_portal.retail_bookings (id, itinerary_id, agency_id, user_id, status, property_id, hotel_name, checkin, checkout, nights, adults, guest_first_name, guest_last_name, guest_email, currency, net_total, sale_total, chain, supplier_total, supplier_currency, refundability, payment_method)
			OVERRIDING SYSTEM VALUE VALUES (%d, 'RTL-PARITY-%d', %d, 9000001, '%s', 'made-up', '%s', '2027-02-0%d', '2027-02-09', 2, 2, 'Jane', 'Doe', 'jane@guest.example', 'USD', 100, 110, '[]', 90, 'USD', 'refundable', 'card')`,
			id, id, agency, pick("confirmed", "cancelled"), pick("Otel Çınar", "Hotel <A> & B"), 1+at)
		setup(`INSERT INTO own_portal.retail_commissions_payable (id, agency_id, booking_id, amount, reversed_amount, currency, created_at) OVERRIDING SYSTEM VALUE VALUES (%d, %d, %d, %.2f, %.2f, '%s', '2026-04-0%dT08:00:00Z')`,
			id, agency, id, 5+float64(r.Intn(5000))/100, []float64{0, 1.1, 5}[r.Intn(3)], pick("USD", "EUR"), 1+at/2)
	}

	service := NewService(db.NewRepository(pool), slog.New(slog.DiscardHandler))
	table := fx.NewTable(start.Rates)
	service.SetConverter(func(amount float64, from, to string) (float64, error) {
		if fx.Normalize(from) == fx.Normalize(to) {
			return amount, nil
		}
		return table.Convert(amount, from, to)
	})
	reloads := 0
	service.SetAgencyCreatedHook(func(context.Context) { reloads++ })
	sessions := NewSessions([]byte("synthetic-session-secret"), false)
	// Only the profile of a user asks it anything here: whether the agency can see the bookings of an API client.
	booker := NewBooker(nil, nil, service.store, slog.New(slog.DiscardHandler))
	booker.SetAPIBookings(struct{ APIBookingReader }{}, func(string) bool { return false })
	handler := NewHandler(service, nil, booker, sessions, slog.New(slog.DiscardHandler))

	rows := func() map[string]string {
		found, all := map[string]string{}, []string{}
		read, err := pool.Query(ctx, rowsSQL)
		must(err)
		defer read.Close()
		for read.Next() {
			var row, content string
			must(read.Scan(&row, &content))
			found[row], all = content, append(all, row)
		}
		must(read.Err())
		return found
	}
	before := rows()

	var steps []*agenciesStep
	sendAs := func(user int64, request, body, contentType string) *agenciesStep {
		step := &agenciesStep{User: user, Request: request, Body: body, ContentType: contentType, Headers: map[string]string{}}
		method, target, _ := strings.Cut(request, " ")
		if contentType == "" {
			contentType = "application/json"
		}
		q := httptest.NewRequest(method, target, strings.NewReader(body))
		q.Header.Set("Content-Type", contentType)
		q.RemoteAddr = fmt.Sprintf("10.1.%d.%d:4000", len(steps)/250, len(steps)%250)
		if user != 0 {
			q.Header.Set("Cookie", SessionCookieName+"="+sessions.Issue(user, time.Now().Add(time.Hour)))
		}
		w := httptest.NewRecorder()
		reloads = 0
		handler.ServeHTTP(w, q)
		step.Status, step.Answer, step.Reloads = w.Code, w.Body.String(), reloads
		for _, name := range []string{"Content-Type", "Cache-Control", "Set-Cookie", "Retry-After", "X-Content-Type-Options"} {
			if v := w.Header().Get(name); v != "" {
				step.Headers[name] = v
			}
		}
		if strings.HasPrefix(step.Headers["Content-Type"], "image/") {
			step.Answer = base64.StdEncoding.EncodeToString(w.Body.Bytes())
		}
		after := rows()
		for row, content := range after {
			if before[row] != content {
				if step.Rows == nil {
					step.Rows = map[string]string{}
				}
				step.Rows[row] = content
			}
		}
		for row := range before {
			if _, ok := after[row]; !ok {
				if step.Rows == nil {
					step.Rows = map[string]string{}
				}
				step.Rows[row] = ""
			}
		}
		before = after
		steps = append(steps, step)
		return step
	}
	send := func(user int64, request string, body any) *agenciesStep {
		switch b := body.(type) {
		case nil:
			return sendAs(user, request, "", "")
		case string:
			return sendAs(user, request, b, "")
		default:
			raw, err := json.Marshal(b)
			must(err)
			return sendAs(user, request, string(raw), "")
		}
	}

	const api = "/retail/v1/"
	everybody := func() int64 { return users[r.Intn(len(users))].id }
	admins := []int64{9000001, 9000001, 9000001, 9000002, 9000002, 9000005, 9000007, 9000009, 9000011}
	admin := func() int64 {
		if r.Intn(6) == 0 {
			return everybody()
		}
		return admins[r.Intn(len(admins))]
	}
	known := []string{}
	for _, a := range agencies {
		known = append(known, fmt.Sprint(a.id))
	}
	agencyOf := map[int64]int64{}
	for _, u := range users {
		agencyOf[u.id] = u.agency
	}
	isBelow := func(above, id int64) bool {
		for ; id != 0; id = parents[id] {
			if id == above {
				return true
			}
		}
		return false
	}
	// Mostly an agency or a user that the caller can reach.
	agencyPath := func(caller int64) string {
		switch r.Intn(12) {
		case 0:
			return pick("0", "-1", "abc", "1", "9999999", "99999999999999999999", "%20", "+9000002")
		case 1, 2:
			return pick(known...)
		}
		for {
			if a := agencies[r.Intn(len(agencies))].id; isBelow(agencyOf[caller], a) {
				return fmt.Sprint(a)
			}
		}
	}
	userPath := func(caller int64) string {
		switch r.Intn(12) {
		case 0:
			return pick("0", "x", "9999999")
		case 1, 2:
			return fmt.Sprint(everybody())
		}
		for {
			if u := everybody(); isBelow(agencyOf[caller], agencyOf[u]) {
				return fmt.Sprint(u)
			}
		}
	}

	// Who is signed in, and who is not.
	for _, u := range users {
		send(u.id, "GET "+api+"me", nil)
	}
	send(0, "GET "+api+"me", nil)
	send(9999999, "GET "+api+"me", nil)
	send(0, "GET "+api+"nothing", nil)
	send(9000001, "POST "+api+"me", "{}")
	send(9000001, "DELETE "+api+"agencies/9000002", "{}")
	send(9000001, "GET /somewhere", nil)
	send(9000001, "GET "+api+"agencies/", nil)
	send(9000001, "GET "+api+"agencies/9000002/", nil)
	for _, contentType := range []string{"text/plain", "application/json; charset=utf-8", "APPLICATION/JSON", "application/x-www-form-urlencoded", "application/json;", " ", "application/jsonx", "application/json; a"} {
		sendAs(9000001, "PUT "+api+"me", `{"full_name":"Ayşe Y."}`, contentType)
	}

	// Signing in and out. The addresses differ, so nobody is throttled.
	login := func(email, password string) {
		send(0, "POST "+api+"auth/login", map[string]any{"email": email, "password": password})
	}
	login("user9000001@parity.example", agenciesPassword)
	login("  USER9000002@parity.EXAMPLE ", agenciesPassword)
	login("user9000001@parity.example", "wrong")
	login("nobody@parity.example", agenciesPassword)
	login("user9000003@parity.example", agenciesPassword)
	login("user9000004@parity.example", agenciesPassword)
	login("user9000024@parity.example", agenciesPassword)
	login("", "")
	for _, body := range []string{"", "{", "[]", "null", `{"email":5}`, `{"email":"a","password":"b","more":1}`, `{"email":"user9000001@parity.example","password":null}`} {
		send(0, "POST "+api+"auth/login", body)
	}
	send(9000001, "POST "+api+"auth/logout", "{}")
	send(0, "POST "+api+"auth/logout", "")

	// One's own profile.
	for range 60 {
		m := map[string]any{}
		if r.Intn(3) > 0 {
			m["full_name"] = pick("Ayşe", " Bob  Lee ", "", "  ", strings.Repeat("a", 200), strings.Repeat("ş", 101), "Zoë <b>")
		}
		if r.Intn(3) > 0 {
			m["language"] = pick("en", "tr", "", "de", "EN")
		}
		if r.Intn(20) == 0 {
			m["role"] = "admin"
		}
		send(everybody(), "PUT "+api+"me", m)
	}
	send(9000001, "PUT "+api+"me", `{"full_name":null,"language":null}`)
	send(9000001, "PUT "+api+"me", `{"FULL_NAME":"Case"}`)
	change := func(user int64, current, next string) {
		send(user, "POST "+api+"me/password", map[string]any{"current_password": current, "new_password": next})
	}
	change(9000007, "wrong", "a new password 1")
	change(9000007, agenciesPassword, "short")
	change(9000007, agenciesPassword, strings.Repeat("ş", 65))
	change(9000007, agenciesPassword, "a new password 1")
	login("user9000007@parity.example", agenciesPassword)
	login("user9000007@parity.example", "a new password 1")

	// Reading.
	for _, u := range users {
		send(u.id, "GET "+api+"agencies", nil)
		send(u.id, "GET "+api+"commissions", nil)
	}
	for range 160 {
		who := admin()
		send(who, "GET "+api+"agencies/"+agencyPath(who)+pick("", "/users", "/credit", "/credit", "/ledger"), nil)
	}
	for _, query := range []string{"?limit=2", "?limit=2&offset=1", "?limit=0", "?limit=-1&offset=-5", "?limit=501", "?limit=x&offset=y", "?offset=100", "?limit=2&limit=3"} {
		send(9000001, "GET "+api+"agencies/9000002/ledger"+query, nil)
		send(9000001, "GET "+api+"commissions"+query, nil)
	}

	// Whoever a random change has shut out is let in again.
	letIn := func() {
		for _, sql := range []string{
			"UPDATE own_portal.retail_agencies SET status = 'active' WHERE id >= 9000000 AND id <> 9000003",
			"UPDATE own_portal.retail_users SET status = 'active', role = 'admin' WHERE id IN (9000001, 9000002, 9000005, 9000007, 9000009, 9000011)",
		} {
			exec(sql)
			steps = append(steps, &agenciesStep{Request: "SQL " + sql})
		}
		before = rows()
	}

	// Writing.
	names := []string{"Yeni Acente", "yeni acente ", "New & Shiny", "Third Level", "", "   ", strings.Repeat("x", 200), strings.Repeat("ü", 101), "A <b>"}
	field := func(m map[string]any, chance int, name string, values ...any) {
		if r.Intn(100) < chance {
			m[name] = values[r.Intn(len(values))]
		}
	}
	newUser := func() map[string]any {
		m := map[string]any{"email": fmt.Sprintf("new%d@parity.example", r.Intn(400)), "full_name": pick("New User", "Yeni Kullanıcı", " x "), "password": "a password of 24 letters", "role": pick("admin", "operations", "accounting", "viewer", "sales_agent")}
		field(m, 10, "email", "User9000001@parity.example", "", "no-at", "a@b", "Bob <bob@parity.example>", "bob@parity.example ", strings.Repeat("a", 250)+"@b.co", "ü@parity.example", "a b@parity.example", "\"a b\"@parity.example", "a@b@c", ".a@b.example", "a..b@b.example", "a@b..example")
		field(m, 6, "full_name", "", "  ", strings.Repeat("ü", 101))
		field(m, 6, "password", "", "short", strings.Repeat("p", 129), strings.Repeat("p", 128))
		field(m, 8, "role", "", "Admin", "owner")
		field(m, 50, "language", "en", "tr", "", nil, "fr")
		field(m, 3, "status", "active")
		return m
	}
	for range 260 {
		m := map[string]any{"name": pick(names...) + pick("", "", fmt.Sprint(r.Intn(100))), "commission_percent": []any{0, 5, 7.25, 1.23456, 100}[r.Intn(5)]}
		field(m, 60, "parent_id", 9000001, 9000002, 9000005, 9000005, 9000006, 9000003, 9000010, 9000020, 1, nil)
		field(m, 6, "commission_percent", -1, 100.5, nil)
		field(m, 5, "commission_percent", "5")
		field(m, 25, "contact_email", "a@b.example", " a@b.example ", "", "nope")
		field(m, 25, "contact_phone", "+90 1", "  ", "")
		field(m, 30, "default_language", "en", "tr", "", "de")
		field(m, 30, "default_currency", "eur", " sar ", "", "EURO", "E1R", "ıab")
		field(m, 25, "country_code", "tr", " AE ", "", "TUR", "ı1", "1A")
		field(m, 20, "card_commission_mode", "deduct_at_payment", "invoice_refund", "", "other")
		field(m, 45, "credit_limit", 0, 10, 45.67, 3999.999, 4000.004, 5000, 1e6, -1)
		field(m, 35, "credit_currency", "usd", "EUR", "SAR", "TRY", "XYZ", "", "US")
		if r.Intn(4) == 0 {
			first := newUser()
			field(first, 70, "role", "admin", "")
			m["admin"] = first
		}
		field(m, 2, "organization_id", 1)
		send(admin(), "POST "+api+"agencies", m)
	}
	for n := range 330 {
		m := map[string]any{}
		if n%40 == 39 {
			letIn()
		}
		field(m, 25, "name", "Renamed", "Third Level", "", " ", " Renamed Twice ", "Çınar Turizm", "Blue <Lagoon> & Co")
		field(m, 15, "contact_email", "x@y.example", "", " ", "nope")
		field(m, 15, "contact_phone", "+1", "", " 2 ")
		field(m, 15, "default_language", "en", "tr", "", "xx")
		field(m, 12, "default_currency", "usd", "EUR", "", "abcd")
		field(m, 20, "commission_percent", 0, 3.3333, 100, 101, -0.5, nil)
		field(m, 12, "country_code", "tr", "", " ", "x", "GB")
		field(m, 10, "card_commission_mode", "deduct_at_payment", "invoice_refund", "")
		field(m, 12, "status", "active", "suspended", "closed")
		field(m, 25, "credit_limit", 0, 25, 3000, 4100, 1e7, -3, 12.345)
		field(m, 15, "credit_currency", "usd", "USD", "EUR", "eur", "SAR", "XYZ", "U")
		who := admin()
		send(who, "PUT "+api+"agencies/"+agencyPath(who), m)
	}
	letIn()
	for range 130 {
		who := admin()
		send(who, "POST "+api+"agencies/"+agencyPath(who)+"/users", newUser())
	}
	for n := range 200 {
		m := map[string]any{}
		if n%25 == 24 {
			letIn()
		}
		field(m, 25, "full_name", "Renamed User", "", " z ")
		field(m, 35, "role", "admin", "operations", "viewer", "sales_agent", "boss", "")
		field(m, 25, "language", "en", "tr", "", "zz", nil)
		field(m, 30, "status", "active", "disabled", "deleted")
		field(m, 3, "email", "new@parity.example")
		who := admin()
		send(who, "PUT "+api+"users/"+userPath(who), m)
	}
	letIn()
	for range 24 {
		who := admin()
		send(who, "POST "+api+"users/"+userPath(who)+"/password", map[string]any{"password": pick("another password 2", "another password 2", "short", "")})
	}
	for range 130 {
		m := map[string]any{"amount": []any{10, 0.005, 12.345, 1e9, 99.999, 0, -5, 1e9 + 1, "5"}[r.Intn(9)]}
		field(m, 60, "note", "Nakit", " havale <1> ", "", strings.Repeat("n", 500), strings.Repeat("ş", 251))
		who := admin()
		send(who, "POST "+api+"agencies/"+agencyPath(who)+"/payments", m)
	}

	// Logos.
	picture := func(width, height int) image.Image {
		img := image.NewNRGBA(image.Rect(0, 0, width, height))
		for x := range width {
			for y := range height {
				img.Set(x, y, color.NRGBA{uint8(x * 7), uint8(y * 5), uint8(x + y), uint8(255 - x%3)})
			}
		}
		return img
	}
	asPNG := func(img image.Image) []byte {
		var out bytes.Buffer
		must(png.Encode(&out, img))
		return out.Bytes()
	}
	asJPEG := func(img image.Image) []byte {
		var out bytes.Buffer
		must(jpeg.Encode(&out, img, nil))
		return out.Bytes()
	}
	palette := image.NewPaletted(image.Rect(0, 0, 40, 20), color.Palette{color.Black, color.White, color.NRGBA{200, 10, 10, 255}})
	palette.SetColorIndex(3, 3, 2)
	deep := image.NewNRGBA64(image.Rect(0, 0, 18, 18))
	deep.Set(2, 2, color.NRGBA64{65535, 300, 40000, 65535})
	small, photo := asPNG(picture(32, 16)), asJPEG(picture(64, 48))
	encode := base64.StdEncoding.EncodeToString
	noisy := make([]byte, MaxLogoBytes+1)
	copy(noisy, "\x89PNG\r\n\x1a\n")
	logos := []string{encode(small), encode(photo), "data:image/png;base64," + encode(small), " " + encode(photo) + "\n", encode(asPNG(palette)), encode(asPNG(deep)), encode(asPNG(image.NewGray(image.Rect(0, 0, 16, 2000)))),
		encode(asPNG(picture(15, 40))), encode(asPNG(picture(40, 15))), encode(asPNG(image.NewGray(image.Rect(0, 0, 2001, 20)))), encode(small[:len(small)-30]), encode(photo[:len(photo)/2]), encode(photo[:60]),
		"", "data:,", "not base64!", encode([]byte("GIF89a")), encode([]byte("\x89PNG\r\n\x1a\n")), encode(noisy), strings.TrimRight(encode(small[:len(small)-1]), "=")}
	for _, logo := range logos {
		send(9000001, "PUT "+api+"agencies/9000002/logo", map[string]any{"data": logo})
		send(9000002, "GET "+api+"agencies/9000002/logo", nil)
	}
	send(9000001, "PUT "+api+"agencies/9000002/logo", `{"data":"`+strings.Repeat("A", 1<<20)+`"}`)
	for range 60 {
		who := admin()
		target := api + "agencies/" + agencyPath(who) + "/logo"
		switch r.Intn(3) {
		case 0:
			send(who, "PUT "+target, map[string]any{"data": pick(encode(small), encode(photo))})
		case 1:
			send(who, "DELETE "+target, pick("", "{}"))
		default:
			send(who, "GET "+target, nil)
		}
	}
	for _, u := range users {
		send(u.id, "GET "+api+"me", nil)
		send(u.id, "GET "+api+"agencies/9000002/credit", nil)
	}

	out, err := os.Create(filepath.Join(dir, "agencies.jsonl.gz"))
	must(err)
	zip := gzip.NewWriter(out)
	lines := json.NewEncoder(zip)
	lines.SetEscapeHTML(false)
	must(lines.Encode(start))
	statuses, written := map[int]int{}, 0
	for _, step := range steps {
		must(lines.Encode(step))
		statuses[step.Status]++
		if len(step.Rows) > 0 {
			written++
		}
	}
	must(zip.Close())
	must(out.Close())
	t.Logf("%d requests, %d of them wrote something, %v", len(steps), written, statuses)
}
