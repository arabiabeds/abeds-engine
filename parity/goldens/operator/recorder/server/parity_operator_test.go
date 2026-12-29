package server

// Operators of three organizations, and programs with tokens, look after the agencies. Every request goes through the
// whole server, and what it changes in the tables is written down with its answer.

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"log/slog"
	"math/rand"
	"mime/multipart"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/jackc/pgx/v5/pgxpool"

	"abeds/internal/avail"
	"abeds/internal/booking"
	"abeds/internal/config"
	"abeds/internal/db"
	"abeds/internal/fx"
	"abeds/internal/retail"
	"abeds/internal/search"
)

type operatorStep struct {
	Before  []string          `json:"before,omitempty"`
	Headers map[string]string `json:"headers,omitempty"`
	Request string            `json:"request"`
	Body    []byte            `json:"body,omitempty"`
	Status  int               `json:"status"`
	Answer  string            `json:"answer,omitempty"`
	File    []byte            `json:"file,omitempty"`
	// Only those that a page or a program reads.
	Answered map[string]string `json:"answered,omitempty"`
	// The rows that are not what they were before the request. An empty text stands for a row that is gone.
	Rows    map[string]string `json:"rows,omitempty"`
	Letters []parityLetter    `json:"letters,omitempty"`
	// Wishes are the e-mails to suppliers.
	Wishes []parityWish `json:"wishes,omitempty"`
}

var notMadeUp = regexp.MustCompile(`"(?:id|agency_id|booking_id|client_id|user_id|organization_id)":\d{1,6}[,}]`)

var theirItinerary = regexp.MustCompile(`"itinerary_id":"([^"]+)"`)

var operatorKeys = []string{"parity-one-limit", "parity-own-limit", "parity-others", "parity-free-1", "parity-free-2", "parity-free-3"}

type operatorDesk struct {
	t       *testing.T
	pool    *pgxpool.Pool
	shop    *search.ParityShop
	server  *Server
	handler http.Handler
	rows    string
	before  map[string]string
	letters func() []parityLetter
	// notifier writes the e-mails to agencies.
	notifier *retail.Notifier
	steps    []*operatorStep
}

func (d *operatorDesk) exec(sql string) {
	d.t.Helper()
	if _, err := d.pool.Exec(context.Background(), sql); err != nil {
		d.t.Fatalf("%v: %s", err, sql)
	}
}

func (d *operatorDesk) dir() string { return os.Getenv("OPERATOR_GOLDEN_DIR") }

// script is one of the files beside the recordings.
func (d *operatorDesk) script(name string) string {
	d.t.Helper()
	raw, err := os.ReadFile(filepath.Join(d.dir(), name))
	if err != nil {
		d.t.Fatal(err)
	}
	return string(raw)
}

func (d *operatorDesk) read() map[string]string {
	d.t.Helper()
	rows, err := d.pool.Query(context.Background(), d.rows)
	if err != nil {
		d.t.Fatal(err)
	}
	defer rows.Close()
	all := map[string]string{}
	for rows.Next() {
		var row, content string
		if err := rows.Scan(&row, &content); err != nil {
			d.t.Fatal(err)
		}
		all[row] = content
	}
	if rows.Err() != nil {
		d.t.Fatal(rows.Err())
	}
	return all
}

// somebody are the headers of a user, or of a program with the token of that name.
func (d *operatorDesk) somebody(name string, organization int64) map[string]string {
	if token, ok := strings.CutPrefix(name, "token "); ok {
		return map[string]string{"Authorization": "Bearer abeds_int_made-up-" + token}
	}
	if name == "" {
		return map[string]string{}
	}
	session := d.server.authn.IssueSessionWithOrganization(name, time.Date(2099, 1, 1, 0, 0, 0, 0, time.UTC), organization)
	return map[string]string{"Cookie": "abeds_session=" + session}
}

func (d *operatorDesk) send(headers map[string]string, request string, body []byte, before ...string) string {
	d.t.Helper()
	for _, sql := range before {
		d.exec(sql)
	}
	if len(before) > 0 {
		d.before = d.read()
	}
	if headers["Accept"] == "" {
		headers["Accept"] = "application/json"
	}
	if headers["Content-Type"] == "" && len(body) > 0 {
		headers["Content-Type"] = "application/json"
	}
	step := &operatorStep{Before: before, Headers: headers, Request: request, Body: body, Answered: map[string]string{}}
	d.steps = append(d.steps, step)
	method, target, _ := strings.Cut(request, " ")
	q := httptest.NewRequest(method, target, bytes.NewReader(body))
	for name, value := range headers {
		q.Header.Set(name, value)
	}
	// Every request comes from an address of its own, or the wrong passwords would add up.
	if address := headers["X-Forwarded-For"]; address != "" {
		q.Header.Del("X-Forwarded-For")
		q.RemoteAddr = address + ":4000"
	}
	w := httptest.NewRecorder()
	d.handler.ServeHTTP(w, q)
	step.Status = w.Code
	// The clone has bookings of real guests. A list that shows one of them must not be written down.
	if (strings.Contains(target, "/retail/") || strings.Contains(target, "/clients") || strings.Contains(target, "/supplier")) && notMadeUp.Match(w.Body.Bytes()) {
		d.t.Fatalf("the answer to %s has rows that are not made up", request)
	}
	if strings.Contains(target, "/backoffice/") {
		for _, found := range theirItinerary.FindAllStringSubmatch(w.Body.String(), -1) {
			if !strings.HasPrefix(found[1], "PARITY-") {
				d.t.Fatalf("the answer to %s has bookings that are not made up", request)
			}
		}
	}
	for _, name := range []string{"Content-Type", "Content-Disposition", "Location", "Retry-After", "Set-Cookie"} {
		if value := strings.Join(w.Header().Values(name), "\n"); value != "" {
			step.Answered[name] = value
		}
	}
	if step.Answered["Content-Disposition"] != "" {
		step.File = w.Body.Bytes()
	} else {
		step.Answer = w.Body.String()
	}
	step.Letters = d.letters()
	after := d.read()
	step.Rows = map[string]string{}
	for row, content := range after {
		if before, ok := d.before[row]; !ok || before != content {
			step.Rows[row] = content
		}
	}
	for row := range d.before {
		if _, ok := after[row]; !ok {
			step.Rows[row] = ""
		}
	}
	d.before = after
	return step.Answer
}

func (d *operatorDesk) write(path string) {
	out, err := os.Create(path)
	if err != nil {
		d.t.Fatal(err)
	}
	zip, _ := gzip.NewWriterLevel(out, gzip.BestCompression)
	encoder := json.NewEncoder(zip)
	encoder.SetEscapeHTML(false)
	statuses, letters := map[string]int{}, 0
	for _, step := range d.steps {
		if err := encoder.Encode(step); err != nil {
			d.t.Fatal(err)
		}
		letters += len(step.Letters)
		request, _, _ := strings.Cut(step.Request, "?")
		statuses[fmt.Sprint(regexp.MustCompile(`\d{6,}|PARITY-[A-Z]+-[\d-]+`).ReplaceAllString(request, "N"), " ", step.Status)]++
	}
	if err := zip.Close(); err != nil {
		d.t.Fatal(err)
	}
	if err := out.Close(); err != nil {
		d.t.Fatal(err)
	}
	d.t.Logf("%d steps, %d letters", len(d.steps), letters)
	names := []string{}
	for name := range statuses {
		names = append(names, name)
	}
	slices.Sort(names)
	for _, name := range names {
		d.t.Logf("%6d %s", statuses[name], name)
	}
}

// chance makes requests up.
type chance struct {
	t *testing.T
	r *rand.Rand
	// How often something is wrong: once in so many.
	oneIn int
}

func (c *chance) pick(from ...string) string { return from[c.r.Intn(len(from))] }

// some is mostly something good, or nothing would ever be written.
func (c *chance) some(good []any, bad ...any) any {
	if len(bad) > 0 && c.r.Intn(c.oneIn) == 0 {
		return bad[c.r.Intn(len(bad))]
	}
	return good[c.r.Intn(len(good))]
}

// body leaves some fields out, seldom also those that are needed.
func (c *chance) body(fields map[string]any, needed ...string) []byte {
	for name := range fields {
		if !slices.Contains(needed, name) && c.r.Intn(3) == 0 || c.r.Intn(40) == 0 {
			delete(fields, name)
		}
	}
	if c.r.Intn(60) == 0 {
		return []byte(c.pick("", "  \n", "null", "[]", "{", `"text"`, `{"name":7}`))
	}
	raw, err := json.Marshal(fields)
	if err != nil {
		c.t.Fatal(err)
	}
	return raw
}

func newOperatorDesk(t *testing.T) (*operatorDesk, func()) {
	dir, dsn := os.Getenv("OPERATOR_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("OPERATOR_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	if !strings.Contains(dsn, "@127.0.0.1:5435/abeds_catalogue") {
		t.Fatal("this runs on the clone in the test container and nowhere else")
	}
	shop := search.NewParityShop(t, dsn)
	repo := shop.Repo
	d := &operatorDesk{t: t, pool: repo.PoolForTest(), shop: shop}
	clean := func() {
		d.exec(d.script("../retail_bookings/clean.sql"))
		d.exec(d.script("clean.sql"))
	}
	clean()
	d.exec(d.script("../retail_cancel/agencies.sql"))
	d.exec(d.script("../retail_cases/setup.sql"))
	d.exec(d.script("setup.sql"))
	d.rows = d.script("rows.sql")
	cfg := &config.Config{SessionSecret: "synthetic-session-secret", SFInstanceURL: "https://salesforce.parity.example/",
		SFClientID: "client", SFUsername: "abeds@parity.example", SFClientSecret: "secret", SFPassword: "password"}
	// The keys that a client can be given.
	keys := []config.APIClient{}
	for _, key := range operatorKeys {
		keys = append(keys, config.APIClient{Key: key, Secret: "secret of " + key, Mode: "live", OrganizationID: 9000004})
	}
	cfg.SetPartnerKeys(keys)
	d.server = New(cfg, repo, slog.New(slog.DiscardHandler), nil, nil, nil)
	notifier, letters := keptNotifier(t, d.pool, repo)
	d.server.retailSvc.SetNotifier(notifier)
	d.letters, d.notifier = letters, notifier
	d.handler = d.server.HandlerForTest()
	d.before = d.read()
	return d, clean
}

func TestParityOperatorRetail(t *testing.T) {
	d, clean := newOperatorDesk(t)
	defer clean()
	c := &chance{t: t, r: rand.New(rand.NewSource(163)), oneIn: 12}
	r, pick, some, body := c.r, c.pick, c.some, c.body
	list := func(values ...any) []any { return values }
	caller := func() map[string]string {
		switch r.Intn(24) {
		case 0:
			return d.somebody(pick("", "parity-gone", "parity-nobody", "token nobody", "token expired", "token revoked"), 0)
		case 1:
			return d.somebody(pick("parity-viewer", "Parity-Dev", "parity-bare", "token reads", "token searches", "token bare"), 0)
		case 2, 3:
			return d.somebody(pick("parity-other", "token other"), 0)
		case 4:
			return d.somebody("parity-owner", []int64{9000004, 9000004, 9000001, 9000003, 8999999}[r.Intn(5)])
		case 5, 6, 7:
			return d.somebody("token writes", 0)
		}
		return d.somebody("parity-operator", 0)
	}
	agencies, users, count := []int64{9000001, 9000001, 9000002, 9000003, 9000010, 9000010, 9000020}, []int64{9000001, 9000002, 9000004, 9000020}, 0
	id := func(from []int64) string {
		if r.Intn(40) == 0 {
			return pick("0", "-1", "x", "8999999", "99999999999999999999")
		}
		return fmt.Sprint(from[r.Intn(len(from))])
	}
	email := func() any {
		count++
		return some(list(fmt.Sprintf("made-up-%d@parity.example", count), fmt.Sprintf(" Made-Up-%d@Parity.example ", count)),
			"user1@parity.example", "nobody", "", "a@b@c", strings.Repeat("a", 250)+"@b.example")
	}
	user := func() map[string]any {
		return map[string]any{"email": email(), "full_name": some(list("Jane Doe", " Ayşe <Y> ", "Jörg & Co"), "", strings.Repeat("ö", 101)),
			"password": some(list("made-up-password", "ten letter"), "short", strings.Repeat("p", 129), ""),
			"role":     some(list("admin", "sales_agent", "operations", "accounting", "viewer"), "owner", ""),
			"language": some(list("en", "tr", ""), "de")}
	}
	admin := func() map[string]any {
		user := user()
		user["role"] = some(list("admin"), "viewer")
		return user
	}
	page := func() string {
		return pick("", "", "?limit=2", "?limit=3&offset=1", "?limit=x&offset=-2", "?limit=500", "?offset=2")
	}
	for at := 0; at < 1800; at++ {
		who := caller()
		switch r.Intn(26) {
		case 0:
			d.send(who, "GET /internal/v1/retail/agencies", nil)
		case 1, 2, 3:
			count++
			c.oneIn = 40
			agency := map[string]any{"name": some(list(fmt.Sprintf("Made up %d", count), fmt.Sprintf(" Çiğdem <%d> & Co ", count)), "", "other root", strings.Repeat("a", 201)),
				"default_language": some(list("en", "tr"), "de", " "), "default_currency": some(list("USD", "eur", " TRY "), "EURO"),
				"card_commission_mode": some(list("deduct_at_payment", "invoice_refund"), "never"),
				"commission_percent":   some(list(0, 5, 7.25, nil), 100.5, -1, "5"), "contact_email": some(list("", "agency@parity.example"), "nobody"),
				"contact_phone": some(list("", " +90 (212) 000 00 00 ")), "country_code": some(list("AE", "tr", " SA "), "", "UAE", "Ü"),
				"credit_limit": some(list(0, 1000, 2500.75), -1), "credit_currency": some(list("USD", "sar"), "$"), "admin": some(list(admin()), nil, map[string]any{})}
			if r.Intn(30) == 0 {
				agency["parent_id"] = 9000001
			}
			c.oneIn = 12
			answer := d.send(who, "POST /internal/v1/retail/agencies", body(agency, "name", "country_code", "admin"))
			var created struct {
				Agency struct{ ID int64 }
				Admin  struct{ ID int64 }
			}
			if json.Unmarshal([]byte(answer), &created); created.Agency.ID > 0 {
				agencies, users = append(agencies, created.Agency.ID), append(users, created.Admin.ID)
			}
		case 4:
			d.send(who, "GET /internal/v1/retail/agencies/"+id(agencies), nil)
		case 5, 6, 7:
			change := map[string]any{"name": some(list(fmt.Sprintf("Renamed %d", at), " Root <A> & Co "), "", "Other Root"), "default_language": some(list("en", "tr"), "de"),
				"default_currency": some(list("USD", "eur"), "EURO", ""), "commission_percent": some(list(0, 5.5, nil), 101), "contact_email": some(list("", "bounce@parity.example", "new@parity.example"), "nobody"),
				"contact_phone": some(list("", "1")), "country_code": some(list("AE", "tr"), "", " ", "UAE"), "credit_limit": some(list(0, 1000, 99.999), -1),
				"credit_currency": some(list("USD", "sar"), "$"), "status": some(list("active", "suspended"), "gone", ""), "card_commission_mode": some(list("deduct_at_payment", "invoice_refund"), "never")}
			for name := range change {
				if r.Intn(3) > 0 {
					delete(change, name)
				}
			}
			d.send(who, "PUT /internal/v1/retail/agencies/"+id(agencies), body(change))
		case 8:
			d.send(who, "GET /internal/v1/retail/agencies/"+id(agencies)+"/users", nil)
		case 9, 10:
			answer := d.send(who, "POST /internal/v1/retail/agencies/"+id(agencies)+"/users", body(user(), "email", "full_name", "password", "role"))
			var created struct{ ID int64 }
			if json.Unmarshal([]byte(answer), &created); created.ID > 0 {
				users = append(users, created.ID)
			}
		case 11, 12:
			change := user()
			delete(change, "email")
			change["status"] = some(list("active", "disabled"), "gone", "")
			d.send(who, "PUT /internal/v1/retail/users/"+id(users), body(change))
		case 13:
			d.send(who, "GET /internal/v1/retail/agencies/"+id(agencies)+"/ledger"+page(), nil)
		case 14, 15, 16:
			payment := map[string]any{"amount": some(list(10, 0.01, 1234.567, 99.995), 0, -5, 2e12, "10"), "note": some(list("", " wire <7> & more ", "ödeme"), strings.Repeat("ö", 251))}
			d.send(who, "POST /internal/v1/retail/agencies/"+id(agencies)+"/payments", body(payment, "amount"))
		case 17:
			d.send(who, "GET /internal/v1/retail/disputes"+pick("", "?status=open", "?status=resolved", "?status=nothing", "?limit=1&offset=1"), nil)
		case 18:
			before := []string{}
			if r.Intn(3) == 0 {
				before = append(before, fmt.Sprintf(`INSERT INTO own_portal.retail_settings (key, value) VALUES ('%s', '%s') ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value`,
					pick("default_markup_percent", "cancel_buffer_hours", "proforma_vat_percent", "search_stage_timeouts_ms"), pick("", "x", "12", "5000,9000", "9000,5000", "7.5")))
			}
			d.send(who, "GET /internal/v1/retail/settings", nil, before...)
		case 19, 20:
			change := map[string]any{"default_markup_percent": some(list(0, 7, 12.25, 100), -1, 100.1, "7"), "cancel_buffer_hours": some(list(0, 24, 336), -1, 337, 2.5),
				"proforma_vat_percent": some(list(0, 5, 18.5), 101), "search_stage_timeouts_ms": some(list(list(5000), list(5000, 9000, 20000)), list(), list(999), list(9000, 5000), list(5000, 5000), list(1000, 2000, 3000, 4000, 5000, 6000), list(30001), "5000")}
			d.send(who, "PUT /internal/v1/retail/settings", body(change))
		case 21:
			q := pick("", "?filter=all", "?filter=all&q=made-up-1", "?filter=all&q=%20root%20", "?q=doe", "?filter=due&q=nothing", "?filter=all&limit=3&offset=2", "?limit=1&offset=1", "?filter=all&limit=900", "?filter=all&q=%C3%87%C4%B1nar")
			d.send(who, "GET /internal/v1/retail/invoices"+q, nil)
		case 22, 23, 24:
			raw := &bytes.Buffer{}
			form := multipart.NewWriter(raw)
			// The same form is the same bytes for both.
			form.SetBoundary("made-up-boundary")
			fields := map[string]any{"invoice_number": some(list(fmt.Sprintf("INV-%d", at), " 2026/7 <A> ", "ÖZ 7"), "", "7\t8", strings.Repeat("7", 65)),
				"invoice_date": some(list("2026-05-04", "2025-12-31"), "", "04.05.2026", "2026-02-30"), "amount": some(list("120.456", "1", "99999.5"), "", "x", "0", "-3", "1e11"),
				"currency": some(list("USD", "eur", " try "), "", "EURO")}
			for _, name := range []string{"invoice_number", "invoice_date", "amount", "currency"} {
				if r.Intn(40) > 0 {
					form.WriteField(name, fields[name].(string))
				}
			}
			if r.Intn(25) > 0 {
				file, _ := form.CreateFormFile("file", pick("May 4.pdf", "fatura-ş.PDF", "..", "invoice", strings.Repeat("a", 121)+".pdf"))
				fmt.Fprint(file, some(list(fmt.Sprintf("%%PDF-1.7 made up %d", at)), "", "<html>", "%PDF"))
			}
			form.Close()
			who["Content-Type"] = form.FormDataContentType()
			if r.Intn(40) == 0 {
				who["Content-Type"] = "application/json"
			}
			d.send(who, "POST /internal/v1/retail/bookings/"+bookingFor(r, id)+"/invoice", raw.Bytes())
		case 25:
			method := pick("GET", "GET", "DELETE")
			d.send(who, method+" /internal/v1/retail/bookings/"+bookingFor(r, id)+"/invoice"+pick("", "?download=1"), nil)
		}
	}
	// Without a choice, a platform owner works in the first organization, which has none of these.
	for _, target := range []string{"/agencies/9000001", "/agencies/9000001/users", "/bookings/9000101/invoice", "/settings"} {
		d.send(d.somebody("parity-owner", 0), "GET /internal/v1/retail"+target, nil)
	}
	d.signIn(r)
	d.write(filepath.Join(os.Getenv("OPERATOR_GOLDEN_DIR"), "retail.jsonl.gz"))
}

// bookingFor is mostly a booking that a supplier has accepted, and the same few, so that some have an invoice.
func bookingFor(r *rand.Rand, id func([]int64) string) string {
	return id([]int64{9000101, 9000101, 9000102, 9000103, 9000103, 9000106, 9000108, 9000110, 9000104, 9000105, 9000120})
}

// signIn is the session of the portal: in, out, who somebody is, and the organization that a platform owner works in.
func (d *operatorDesk) signIn(r *rand.Rand) {
	pick := func(from ...string) string { return from[r.Intn(len(from))] }
	names := []string{"parity-operator", " PARITY-viewer ", "parity-other", "parity-owner", "parity-dev", "parity-gone", "parity-nobody", ""}
	next := []string{"", "?next=/", "?next=/admin/clients%3Fa%3D1", "?next=//else.example", `?next=/%5Celse.example`, "?next=/dev/keys", "?next=https://else.example/"}
	for at := 0; at < 160; at++ {
		headers := map[string]string{"X-Forwarded-For": fmt.Sprintf("10.2.%d.%d", at/250, at%250), "Content-Type": pick("application/json", "application/x-www-form-urlencoded")}
		if r.Intn(2) == 0 {
			headers["Accept"] = "text/html,application/xhtml+xml"
		}
		name, password := pick(names...), pick("made-up-password", "made-up-password", "made-up-password", "wrong", "")
		body := fmt.Sprintf(`{"username":%q,"password":%q}`, name, password)
		if headers["Content-Type"] != "application/json" {
			body = strings.ReplaceAll(fmt.Sprintf("username=%s&password=%s&more=1", name, password), " ", "+")
		} else if r.Intn(12) == 0 {
			body = pick("", "{", "[]", `{"username":7}`, `{"username":"`+strings.Repeat("a", 9000)+`"}`)
		}
		d.send(headers, "POST /portal/login"+pick(next...), []byte(body))
	}
	// Somebody tries until the door stays shut, whatever they say then.
	for at := 0; at < 13; at++ {
		password := "wrong"
		if at > 10 {
			password = "made-up-password"
		}
		d.send(map[string]string{"X-Forwarded-For": "10.3.0.1"}, "POST /portal/login", []byte(`{"username":"parity-operator","password":"`+password+`"}`))
	}
	people := []string{"parity-operator", "parity-viewer", "parity-other", "parity-bare", "parity-owner", "Parity-Dev", "parity-gone", "parity-nobody", "", "token writes"}
	for _, who := range people {
		for _, organization := range []int64{0, 1, 9000001, 9000002, 9000003, 9000004, 8999999} {
			d.send(d.somebody(who, organization), "GET /portal/me", nil)
			d.send(d.somebody(who, organization), "GET /internal/v1/organizations", nil)
			d.send(d.somebody(who, organization), "DELETE /internal/v1/organization-context", nil)
			for _, body := range []string{`{"organization_id":1}`, `{"organization_id":9000001}`, `{"organization_id":9000002}`, `{"organization_id":8999999}`, `{"organization_id":0}`, `{"organization_id":"1"}`, `{}`, ""} {
				if who == "parity-owner" || organization == 0 && body == `{"organization_id":1}` {
					d.send(d.somebody(who, organization), "POST /internal/v1/organization-context", []byte(body))
				}
			}
		}
		d.send(d.somebody(who, 0), "POST /portal/logout", nil)
		html := d.somebody(who, 0)
		html["Accept"] = "text/html"
		d.send(html, "POST /portal/logout", nil)
	}
	d.send(map[string]string{"Cookie": "abeds_session=made.up.1.x"}, "GET /portal/me", nil)
	d.send(d.somebody("parity-operator", 0), "GET /internal/v1/nothing", nil)
	d.send(d.somebody("parity-operator", 0), "PATCH /internal/v1/retail/settings", []byte("{}"))
}

// Clients of the partner API are opened, changed, paid for, linked to agencies and suspended with them.
func TestParityOperatorClients(t *testing.T) {
	d, clean := newOperatorDesk(t)
	defer clean()
	c := &chance{t: t, r: rand.New(rand.NewSource(164)), oneIn: 14}
	r, pick, some, body := c.r, c.pick, c.some, c.body
	list := func(values ...any) []any { return values }
	caller := func() map[string]string {
		switch r.Intn(26) {
		case 0:
			return d.somebody(pick("", "parity-gone", "token nobody", "token expired", "token revoked"), 0)
		case 1, 2:
			return d.somebody(pick("parity-viewer", "Parity-Dev", "parity-bare", "token reads", "token searches", "token bare"), 0)
		case 3:
			return d.somebody(pick("parity-other", "token other"), 0)
		case 4:
			return d.somebody("parity-owner", []int64{9000004, 9000001, 9000003, 8999999}[r.Intn(4)])
		case 5, 6, 7:
			return d.somebody("token writes", 0)
		}
		return d.somebody("parity-operator", 0)
	}
	clients := []int64{9000001, 9000001, 9000001, 9000002, 9000002, 9000004, 9000005, 9000006, 9000003}
	agencies := []int64{9000001, 9000001, 9000030, 9000030, 9000031, 9000031, 9000032, 9000002, 9000010, 9000020}
	id := func(from []int64) string {
		if r.Intn(50) == 0 {
			return pick("0", "-1", "x", "8999999", "99999999999999999999")
		}
		return fmt.Sprint(from[r.Intn(len(from))])
	}
	// Most of the agencies can be linked, or there would be few links.
	agency := func() any {
		good := []int64{9000001, 9000030, 9000031}
		if r.Intn(4) == 0 {
			good = agencies
		}
		return some([]any{good[r.Intn(len(good))]}, 0, -3, nil, "9000001", 8999999)
	}
	source := func() string { return some(list("client", "client", "retail_ledger"), "", "Client", "both").(string) }
	form := func(at int) map[string]any {
		return map[string]any{"name": some(list(fmt.Sprintf("Client %d", at), fmt.Sprintf("  Ünal <%d> & Co ", at)), "", " ", "alone", "Client with its own"),
			"api_key":          some(list(nil, "", "parity-free-1", " parity-free-2 ", "parity-free-3"), "parity-one-limit", "nobody"),
			"credit_limit_usd": some(list(nil, 0, 1000, 2500.555, 99.995), "10"), "status": some(list("active", "suspended", " Suspended ", ""), "gone"),
			"notes": some(list("", " kept as it is <1> ", nil)), "country_code": some(list("AE", " tr ", "SA"), "", nil, "UAE")}
	}
	for at := 0; at < 2500; at++ {
		who := caller()
		client := "/internal/v1/clients/" + id(clients)
		switch r.Intn(24) {
		case 0:
			d.send(who, "GET /internal/v1/clients", nil)
		case 1:
			answer := d.send(who, "POST /internal/v1/clients", body(form(at), "name", "country_code"))
			var created struct{ ID int64 }
			if json.Unmarshal([]byte(answer), &created); created.ID > 0 {
				clients = append(clients, created.ID)
			}
		case 2, 3:
			d.send(who, "GET "+client, nil)
		case 4, 5, 6, 7:
			change := form(at)
			// Most changes are about whether the client may buy.
			if r.Intn(2) == 0 {
				change = map[string]any{"status": pick("active", "suspended"), "credit_limit_usd": some(list(500, 5000, nil))}
			}
			d.send(who, "PUT "+client, body(change, "status"))
		case 8:
			d.send(who, "GET "+client+"/payments", nil)
		case 9, 10:
			payment := map[string]any{"amount_usd": some(list(10, 0.01, 1234.567, 99.995), 0, -5, "10"), "reference": some(list("", " TR-7 <1> ")),
				"note": some(list("", "ödeme")), "channel": some(list(nil, "api", "website"), "", "both")}
			d.send(who, "POST "+client+"/payments", body(payment, "amount_usd"))
		case 11:
			d.send(who, "GET "+client+"/retail-link/candidates", nil)
		case 12, 13, 14:
			target := client + "/retail-link/preview?credit_source=" + source()
			if r.Intn(3) > 0 {
				target += "&agency_id=" + fmt.Sprint(agencies[r.Intn(len(agencies))])
			} else if r.Intn(20) == 0 {
				// Which of two mistakes is told first does not matter, so there is only this one.
				who, target = d.somebody("parity-operator", 0), "/internal/v1/clients/9000001/retail-link/preview?credit_source=client&agency_id="+pick("0", "-1", "x")
			}
			d.send(who, "GET "+target, nil)
		case 15, 16, 17:
			d.send(who, "PUT "+client+"/retail-link", body(map[string]any{"agency_id": agency(), "credit_source": source()}, "agency_id", "credit_source"))
		case 18:
			d.send(who, "DELETE "+client+"/retail-link", nil)
		case 19:
			d.send(who, "GET "+client+"/retail-link/history"+pick("", "", "?limit=2", "?limit=500", "?limit=0", "?limit=501", "?limit=x"), nil)
		case 20:
			// Somebody decides about the agency itself, and the client's return no longer brings it back.
			d.send(who, "PUT /internal/v1/retail/agencies/"+id(agencies), []byte(`{"status":"`+pick("active", "suspended")+`"}`))
		case 21:
			d.send(who, "POST /internal/v1/retail/agencies/"+id(agencies)+"/payments", []byte(`{"amount":`+pick("5", "120.5")+`}`))
		case 22:
			d.send(who, "GET /internal/v1/organization-settings", nil)
		case 23:
			currency := some(list("USD", " eur ", "Try", "SAR"), "", "XXX", "EURO", 7)
			d.send(who, "PUT /internal/v1/organization-settings", body(map[string]any{"default_currency": currency}, "default_currency"))
		}
	}
	d.write(filepath.Join(os.Getenv("OPERATOR_GOLDEN_DIR"), "clients.jsonl.gz"))
}

// The suppliers of the made-up organizations are looked after: who they are, how they are reached, their further logins,
// and who may be served by them.
//
// The connections are built as in the service, but only those of the made-up organizations: nobody can open the
// credentials of the others here. Building one sends nothing.
func TestParityOperatorSuppliers(t *testing.T) {
	d, clean := newOperatorDesk(t)
	defer clean()
	t.Setenv("SUPPLIER_CREDENTIALS_KEY", base64.StdEncoding.EncodeToString(bytes.Repeat([]byte{7}, 32)))
	d.exec(d.script("suppliers.sql"))
	d.before = d.read()
	repo := db.NewRepository(d.pool)
	reg := avail.NewRegistry(avail.Config{})
	registerSupplierDrivers(reg, &config.Config{}, repo, nil)
	all := runtimeProfileLoader(repo)
	d.server.runtimeConfig = avail.NewRuntimeConfigStore(avail.ProfileLoaderFunc(func(ctx context.Context, tx any) ([]avail.ProfileRecord, error) {
		profiles, err := all(ctx, tx)
		return slices.DeleteFunc(profiles, func(p avail.ProfileRecord) bool { return p.OrganizationID < 9000000 }), err
	}), reg, nil)
	d.server.shopSvc = booking.NewParityService(&config.Config{}, d.shop.Repo, d.shop.Search)
	d.server.shopSvc.SetFXTable(fx.NewTable(map[string]float64{"USD": 1, "EUR": 0.92, "SAR": 3.75, "AED": 3.6725, "TRY": 41.2}))
	if !d.server.StartSupplierAccess() {
		t.Fatal("the access rules are not loaded")
	}

	c := &chance{t: t, r: rand.New(rand.NewSource(165)), oneIn: 14}
	r, pick, some, body := c.r, c.pick, c.some, c.body
	list := func(values ...any) []any { return values }
	const rapid, juniper, iol, none, booked, others, second = 9000001, 9000002, 9000003, 9000004, 9000005, 9000006, 9000007
	operator := d.somebody("parity-operator", 0)
	address := "https://supplier.parity.example/api"
	key := func(name string) map[string]any { return map[string]any{"api_key": name, "shared_secret": "made-up"} }
	login := func(name string) map[string]any {
		return map[string]any{"email": name, "password": "made-up", "customer_id": "7"}
	}
	// What the rest works with.
	put := func(supplier, adapter int64, fields map[string]any) {
		raw, _ := json.Marshal(fields)
		d.send(operator, fmt.Sprintf("PUT /internal/v1/suppliers/%d/profiles/%d", supplier, adapter), raw)
	}
	put(rapid, 1, map[string]any{"secret": key("rapid"), "configuration": map[string]any{"rate_plan_count": "20"}})
	put(juniper, 2, map[string]any{"secret": login("main"), "endpoint": address})
	put(second, 2, map[string]any{"secret": login("second"), "endpoint": address, "enabled": false})
	put(second, 1, map[string]any{"enabled": false})
	put(iol, 9, map[string]any{"secret": map[string]any{"code": "A1", "password": "made-up"}})

	caller := func() map[string]string {
		switch r.Intn(26) {
		case 0:
			return d.somebody(pick("", "parity-gone", "token nobody", "token expired", "token revoked"), 0)
		case 1:
			return d.somebody(pick("parity-viewer", "Parity-Dev", "parity-bare", "token searches", "token bare"), 0)
		case 2:
			return d.somebody("token reads", 0)
		case 3:
			return d.somebody("parity-other", 0)
		case 4:
			return d.somebody("parity-owner", []int64{9000004, 9000001, 8999999}[r.Intn(3)])
		case 5, 6, 7:
			return d.somebody("token writes", 0)
		}
		return operator
	}
	created, accounts := []int64{}, map[int64][]int64{}
	// A supplier that becomes active with a profile that lacks its credentials makes every later request about profiles and
	// accounts fail, so those with a profile keep their status.
	reached := map[int64]bool{}
	// Mostly one of those that are always there.
	supplier := func(from ...int64) int64 {
		if len(created) > 0 && r.Intn(5) == 0 {
			return created[r.Intn(len(created))]
		}
		return from[r.Intn(len(from))]
	}
	at := func(id int64) string {
		if r.Intn(60) == 0 {
			return pick("0", "-1", "x", "8999999", "99999999999999999999")
		}
		return fmt.Sprint(id)
	}
	form := func(at int) map[string]any {
		return map[string]any{"name": some(list(fmt.Sprintf("Parity supplier %d", at), fmt.Sprintf("  Ünal <%d> & Co ", at)), "", " ", "parity RAPID", strings.Repeat("x", 201)),
			"code":     some(list("", fmt.Sprintf("parity_s%d", at), fmt.Sprintf(" parity_s%d ", at)), "parity_rapid", "Upper", "x", "9lives", "with-dash"),
			"priority": some(list(nil, 1, 100, 1000), 0, 1001, -5, "7", 1.5)}
	}
	terms := func() map[string]any {
		return map[string]any{"payment_type": some(list("bank_transfer", " postpaid ", "virtual_card"), "", "cash"),
			"payment_period": some(list("daily", "monthly", "custom"), "yearly"), "invoice_period": some(list("weekly", "biweekly"), "custom", ""),
			"currency": some(list("USD", "USD", " EUR ", "SAR"), "usd", "EURO", ""), "credit_limit": some(list(nil, 0, 5000, 1234.567), -1, "10"),
			"custom_period_explanation": some(list(" ten days after the stay ", "every <2nd> Friday"), "", " "), "internal_note": some(list(nil, "", " ask first & twice "))}
	}
	profile := func(adapter int64) map[string]any {
		fields := map[string]any{"enabled": r.Intn(3) > 0, "endpoint": some(list(nil, "", address, " "+address+"/2 "))}
		switch adapter {
		case 1:
			fields["secret"] = some(list(key("rapid"), key("Räpid <2>")), map[string]any{}, "text", []any{1})
			fields["configuration"] = some(list(map[string]any{}, map[string]any{"rate_plan_count": 250, "contact_email": "desk@hotel.example"}, map[string]any{"rate_plan_count": " 7 ", "b": []int{1, 2}, "a": "<ü>"}),
				map[string]any{"rate_plan_count": 0}, map[string]any{"rate_plan_count": "251"}, map[string]any{"rate_plan_count": 2.5}, map[string]any{"contact_email": "Desk <desk@hotel.example>"},
				map[string]any{"contact_email": "desk@hotel"}, []any{}, "text")
		case 2, 3:
			fields["secret"] = some(list(login("main"), login("main-2")), map[string]any{"email": "", "password": ""}, "text")
			fields["configuration"] = some(list(map[string]any{}, map[string]any{"note": "kept <as> it is"}), []any{})
		case 9:
			fields["secret"] = some(list(map[string]any{"user": "A2", "password": "made-up"}), map[string]any{"user": "", "password": ""})
		default:
			fields["secret"] = some(list(map[string]any{"token": "made-up"}), map[string]any{"token": " "})
		}
		switch r.Intn(6) {
		case 0, 1:
			delete(fields, "secret")
		case 2:
			delete(fields, "secret")
			fields["remove_secret"] = true
			fields["enabled"] = r.Intn(3) == 0
		case 3:
			fields["remove_secret"] = r.Intn(4) == 0
			fields["secret_key_version"] = []int{0, 1, 3}[r.Intn(3)]
		}
		return fields
	}
	codes := func() any {
		all := []string{"parity_rapid", "parity_juniper", "parity_booked", " PARITY_Rapid ", "parity_second", "parity_iol"}
		r.Shuffle(len(all), func(i, j int) { all[i], all[j] = all[j], all[i] })
		return some(list(all[:r.Intn(4)], all[:r.Intn(4)], all[:2]), nil, "parity_rapid", []any{1}, []string{" "}, []string{"parity_others"}, []string{strings.Repeat("x", 65)}, strings.Split(strings.Repeat("x,", 50)+"x", ","))
	}
	choice := func(supplier int64) any {
		of := accounts[supplier]
		if len(of) == 0 || r.Intn(4) == 0 {
			return some(list(nil), 1, 0)
		}
		return of[r.Intn(len(of))]
	}
	holder := func() string {
		if r.Intn(2) == 0 {
			return "/internal/v1/clients/" + at([]int64{9000001, 9000001, 9000002, 9000002, 9000004, 9000005, 9000003}[r.Intn(7)])
		}
		return "/internal/v1/retail/agencies/" + at([]int64{9000001, 9000001, 9000002, 9000002, 9000010, 9000030, 9000020}[r.Intn(7)])
	}
	const suppliers = "/internal/v1/suppliers"
	for n := 0; n < 3000; n++ {
		who := caller()
		switch r.Intn(28) {
		case 0:
			d.send(who, "GET "+pick("/internal/v1/adapters", suppliers), nil)
		case 1:
			answer := d.send(who, "POST "+suppliers, body(form(n), "name"))
			var made struct{ ID int64 }
			if json.Unmarshal([]byte(answer), &made); made.ID > 0 {
				created = append(created, made.ID)
			}
		case 2:
			id := supplier(rapid, booked, none)
			change := form(n)
			if id != rapid && !reached[id] {
				change["status"] = some(list("active", "inactive", " Inactive ", ""), "gone")
			} else {
				delete(change, "code")
			}
			d.send(who, "PUT "+suppliers+"/"+at(id), body(change))
		case 3:
			flags := map[string]any{"hotel_messaging": some(list(true, false), "yes"), "guest_editing": r.Intn(2) == 0, "partial_cancellation": true}
			if r.Intn(8) == 0 {
				flags["guest_editting"], flags["a <b>"] = true, false
			}
			d.send(who, "PUT "+suppliers+"/"+at(supplier(rapid, juniper, iol))+"/capabilities", body(flags))
		case 4:
			id := supplier(booked, juniper, others)
			if len(created) > 0 && r.Intn(2) == 0 {
				id = created[r.Intn(len(created))]
			}
			d.send(who, "DELETE "+suppliers+"/"+at(id), nil)
		case 5, 6:
			d.send(who, "PUT "+suppliers+"/"+at(supplier(rapid, booked, none, others))+"/commercial-terms", body(terms(), "payment_type", "payment_period", "invoice_period", "currency", "custom_period_explanation"))
		case 7, 8:
			d.send(who, "GET "+suppliers+"/"+at(supplier(rapid, juniper, booked, others)), nil)
		case 9, 10, 11:
			adapter := []int64{1, 2, 3, 4, 9}[r.Intn(5)]
			id := supplier(rapid, juniper, iol, second, booked)
			if id == juniper || id == second {
				adapter = 2
			}
			reached[id] = true
			d.send(who, "PUT "+suppliers+"/"+at(id)+"/profiles/"+some(list(fmt.Sprint(adapter)), "8", "0", "x").(string), body(profile(adapter), "secret", "enabled"))
		case 12:
			d.send(who, "GET "+suppliers+"/"+at(supplier(rapid, juniper, iol, others))+"/profiles", nil)
		case 13:
			d.send(who, "GET "+suppliers+"/"+at(supplier(rapid, juniper, iol, second))+pick("/credentials", "/credentials", "/profiles/1/credentials", "/profiles/2/credentials", "/profiles/x/credentials"), nil)
		case 14, 15:
			id := supplier(juniper, juniper, juniper, second, rapid, others)
			fields := map[string]any{"code": some(list(fmt.Sprintf("acc-%d", n), fmt.Sprintf(" ACC_%d ", n)), "", "with space", "acc-taken"), "name": some(list("Account", " Ünal & Co "), "", strings.Repeat("x", 201)),
				"secret":  some(list(login(fmt.Sprint("own-", n)), map[string]any{"username": fmt.Sprint("own-", n)}), nil, map[string]any{"password": "made-up"}, map[string]any{" ": "x"}, map[string]any{"email": 7}, "text"),
				"enabled": r.Intn(4) > 0, "adapter_id": some(list(nil, 2, 0), 1, 3)}
			answer := d.send(who, "POST "+suppliers+"/"+at(id)+"/accounts", body(fields, "code", "name", "secret"))
			var made struct {
				ID       int64
				Supplier int64 `json:"supplier_id"`
			}
			if json.Unmarshal([]byte(answer), &made); made.ID > 0 {
				accounts[made.Supplier] = append(accounts[made.Supplier], made.ID)
			}
		case 16, 17:
			id := []int64{juniper, juniper, second}[r.Intn(3)]
			account := int64(8999999)
			if of := accounts[id]; len(of) > 0 {
				account = of[r.Intn(len(of))]
			}
			if r.Intn(20) == 0 {
				id = rapid
			}
			fields := map[string]any{"name": some(list("Renamed", " Ünal "), "", " "), "enabled": some(list(true, false, nil)),
				"secret": some(list(nil, nil, login(fmt.Sprint("new-", n))), "", map[string]any{"password": ""})}
			d.send(who, "PUT "+suppliers+"/"+at(id)+"/accounts/"+at(account), body(fields, "name"))
		case 18:
			d.send(who, "GET "+suppliers+"/"+at(supplier(juniper, second, rapid, others))+"/accounts", nil)
		case 19:
			d.send(who, "GET /internal/v1/supplier-accounts", nil)
		case 20, 21:
			d.send(who, "GET "+holder()+"/supplier-access", nil)
		case 22, 23, 24, 25, 26:
			fields := map[string]any{"restricted": true, "supplier_codes": codes()}
			if r.Intn(3) == 0 {
				fields["restricted"], fields["supplier_codes"] = some(list(false), nil, "yes"), some(list(nil, []string{}), []string{"parity_rapid"})
			}
			if r.Intn(3) > 0 {
				chosen := map[string]any{"parity_juniper": choice(juniper)}
				if r.Intn(2) == 0 {
					chosen[" Parity_Second "] = choice(second)
				}
				if r.Intn(20) == 0 {
					chosen["parity_others"] = nil
				}
				fields["supplier_accounts"] = chosen
			}
			d.send(who, "PUT "+holder()+"/supplier-access", body(fields, "restricted", "supplier_codes", "supplier_accounts"))
		case 27:
			d.send(who, "GET "+holder()+"/supplier-access/history"+pick("", "", "?limit=2", "?limit=0", "?limit=x"), nil)
		}
	}
	d.write(filepath.Join(os.Getenv("OPERATOR_GOLDEN_DIR"), "suppliers.jsonl.gz"))
}
