package server

// Searches of made-up agencies over the API of the retail host: the finished search, the pages of its hotels, and
// what the session log keeps. Ids, keys and times are masked, and a long list of hotels is recorded as fingerprints.

import (
	"compress/gzip"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"log/slog"
	"math/rand"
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

	"abeds/internal/apierr"
	"abeds/internal/auth"
	"abeds/internal/content"
	"abeds/internal/retail"
	"abeds/internal/search"
	"abeds/internal/sessionlog"
)

type retailSearchStep struct {
	// User is who asks. 0 stands for SQL that runs in between.
	User    int64             `json:"user"`
	Request string            `json:"request"`
	Body    string            `json:"body,omitempty"`
	Headers map[string]string `json:"headers,omitempty"`

	Status int    `json:"status"`
	Answer string `json:"answer"`
	// Hotels are the first hotels of a search as they are and the others as "<id> <fingerprint>".
	Hotels []string `json:"hotels,omitempty"`
	// Log is what is kept of the request that started a search.
	Log map[string]any `json:"log,omitempty"`
}

// lastRevision hides the states before the last one: how many there are depends on the clock.
type lastRevision struct{ retail.SearchRunner }

func (l lastRevision) SearchProgressive(ctx context.Context, req *search.Request, emit func(search.Snapshot)) *apierr.Error {
	return l.SearchRunner.SearchProgressive(ctx, req, func(s search.Snapshot) {
		if s.Complete {
			emit(s)
		}
	})
}

var (
	retailSearchID  = regexp.MustCompile(`rs_[0-9a-f]{32}`)
	retailKey       = regexp.MustCompile(`"content_key":"([0-9a-f]{16})"`)
	retailMoving    = regexp.MustCompile(`"(elapsed_ms|revision|revisions)":\d+`)
	retailEventID   = regexp.MustCompile(`(?m)^id: \d+$`)
	retailHotelName = regexp.MustCompile(`"property_id":"([^"]*)"`)
)

func TestParityRetailSearch(t *testing.T) {
	dir, dsn := os.Getenv("RETAIL_SEARCH_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("RETAIL_SEARCH_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	ctx, r := context.Background(), rand.New(rand.NewSource(83))
	pool, err := pgxpool.New(ctx, dsn)
	if err != nil {
		t.Fatal(err)
	}
	defer pool.Close()
	must := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	exec := func(sql string) {
		t.Helper()
		if _, err := pool.Exec(ctx, sql); err != nil {
			t.Fatalf("%v: %s", err, sql)
		}
	}
	cleanSQL, err := os.ReadFile(filepath.Join(dir, "clean.sql"))
	must(err)
	exec(string(cleanSQL))
	defer exec(string(cleanSQL))
	for _, key := range []string{"default_markup_percent", "cancel_buffer_hours", "search_stage_timeouts_ms"} {
		var value string
		must(pool.QueryRow(ctx, `SELECT value FROM own_portal.retail_settings WHERE key = $1`, key).Scan(&value))
		defer func() {
			_, err := pool.Exec(ctx, `UPDATE own_portal.retail_settings SET value = $2 WHERE key = $1`, key, value)
			must(err)
		}()
	}

	var steps []*retailSearchStep
	sql := func(format string, args ...any) {
		text := fmt.Sprintf(format, args...)
		exec(text)
		steps = append(steps, &retailSearchStep{Request: text})
	}
	set := func(key, value string) {
		sql(`UPDATE own_portal.retail_settings SET value = '%s' WHERE key = '%s'`, value, key)
	}
	set("default_markup_percent", "12.5")
	set("cancel_buffer_hours", "24")
	// One stage, so that no supplier is asked twice and the last state has everything there is.
	set("search_stage_timeouts_ms", "8000")

	parents := map[int64]int64{}
	for _, a := range []struct {
		id, parent        int64
		currency, percent string
		name              string
	}{
		{9000001, 0, "USD", "NULL", "Root <A> & Co"}, {9000002, 9000001, "TRY", "4", "Çınar Turizm"}, {9000003, 9000002, "SAR", "0", "Third"},
		{9000010, 0, "EUR", "7.25", "Other Root"},
	} {
		parent := "NULL"
		if a.parent != 0 {
			parent, parents[a.id] = fmt.Sprint(a.parent), a.parent
		}
		sql(`INSERT INTO own_portal.retail_agencies (id, organization_id, parent_id, name, default_language, default_currency, status, commission_percent, credit_currency, credit_limit, created_by)
			OVERRIDING SYSTEM VALUE VALUES (%d, 1, %s, '%s', 'en', '%s', 'active', %s, 'USD', 0, 'setup')`, a.id, parent, a.name, a.currency, a.percent)
		for up, depth := a.id, 0; up != 0; up, depth = parents[up], depth+1 {
			sql(`INSERT INTO own_portal.retail_agency_closure (ancestor_id, descendant_id, depth) VALUES (%d, %d, %d)`, up, a.id, depth)
		}
	}
	// Those below the first root have what it has.
	for agency, suppliers := range map[int64]string{9000001: "expedia,juniper,hyperguest,iol", 9000010: "juniper,iol"} {
		sql(`INSERT INTO own_portal.supplier_access_rules (organization_id, retail_agency_id, supplier_codes, updated_by) VALUES (1, %d, '{%s}', 'setup')`, agency, suppliers)
	}
	hash, err := auth.HashPortalPassword("synthetic password 1")
	must(err)
	for _, u := range []struct {
		id, agency int64
		role       string
	}{{9000001, 9000001, "admin"}, {9000002, 9000002, "sales_agent"}, {9000003, 9000003, "admin"}, {9000004, 9000010, "sales_agent"}, {9000005, 9000002, "admin"}, {9000006, 9000001, "accounting"}} {
		sql(`INSERT INTO own_portal.retail_users (id, agency_id, email, full_name, password_hash, role, status, created_by)
			OVERRIDING SYSTEM VALUE VALUES (%d, %d, 'user%d@parity.example', 'Jane Doe', '%s', '%s', 'active', 'setup')`, u.id, u.agency, u.id, hash, u.role)
	}

	// Only now: which suppliers an agency has is read at the start.
	server := newParityServer(t, dsn)
	log := slog.New(slog.DiscardHandler)
	sessions := retail.NewSessions([]byte("synthetic-session-secret"), false)
	searcher := retail.NewSearcher(lastRevision{server.bookings}, content.New(server.shop.Repo), server.shop.Repo, log)
	handler := retail.NewHandler(retail.NewService(server.shop.Repo, log), searcher, nil, sessions, log)
	handler.SetSessionLogger(server.server.retailSessionLogger)

	var searches []string
	keys := map[string]string{}
	masked := func(text string) string {
		text = retailMoving.ReplaceAllString(named(text), `"$1":0`)
		text = retailEventID.ReplaceAllString(text, "id: 0")
		text = retailKey.ReplaceAllStringFunc(text, func(field string) string {
			key := retailKey.FindStringSubmatch(field)[1]
			if keys[key] == "" {
				keys[key] = fmt.Sprintf("<key %d>", len(keys))
			}
			return `"content_key":"` + keys[key] + `"`
		})
		return retailSearchID.ReplaceAllStringFunc(text, func(id string) string {
			for i, other := range searches {
				if other == id {
					return fmt.Sprintf("<search %d>", i)
				}
			}
			searches = append(searches, id)
			return fmt.Sprintf("<search %d>", len(searches)-1)
		})
	}
	send := func(user int64, request, body string, headers map[string]string) (*retailSearchStep, http.Header, string) {
		step := &retailSearchStep{User: user, Request: request, Body: body, Headers: headers}
		steps = append(steps, step)
		method, target, _ := strings.Cut(request, " ")
		for i, id := range searches {
			target = strings.ReplaceAll(target, fmt.Sprintf("<search%%20%d>", i), id)
		}
		q := httptest.NewRequest(method, target, strings.NewReader(body))
		q.Header.Set("Content-Type", "application/json")
		for name, value := range headers {
			q.Header.Set(name, value)
		}
		q.Header.Set("Cookie", retail.SessionCookieName+"="+sessions.Issue(user, time.Now().Add(time.Hour)))
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, q)
		step.Status = w.Code
		answer := w.Body.String()
		step.Answer = masked(answer)
		return step, w.Header(), answer
	}
	// split takes the hotels out of the answer of a search.
	split := func(step *retailSearchStep, whole int) []string {
		head, list, found := strings.Cut(step.Answer, `"hotels":[`)
		if !found || step.Status != 200 {
			return nil
		}
		var hotels []json.RawMessage
		must(json.Unmarshal([]byte("["+strings.TrimSuffix(strings.TrimSpace(list), "}")), &hotels))
		step.Answer = head
		var ids []string
		for i, hotel := range hotels {
			id := retailHotelName.FindStringSubmatch(string(hotel))[1]
			ids = append(ids, id)
			if i < whole {
				step.Hotels = append(step.Hotels, string(hotel))
				continue
			}
			sum := sha256.Sum256(hotel)
			step.Hotels = append(step.Hotels, id+" "+hex.EncodeToString(sum[:6]))
		}
		return ids
	}
	get := func(user int64, target string) *retailSearchStep {
		step, _, _ := send(user, "GET /retail/v1"+target, "", nil)
		return step
	}

	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	form := func(request map[string]any) map[string]any {
		in := map[string]any{}
		for _, name := range []string{"checkin", "checkout", "occupancies", "destination", "region_id", "bbox", "nationality"} {
			if value, ok := request[name]; ok {
				in[name] = value
			}
		}
		if ids, ok := request["property_ids"].([]string); ok {
			in["property_id"] = ids[0]
			if r.Intn(3) == 0 {
				in["nearby"] = true
			}
		}
		if r.Intn(6) == 0 && in["occupancies"] == nil {
			in["adults"], in["rooms"] = 1+r.Intn(3), 1+r.Intn(3)
		}
		if r.Intn(3) == 0 {
			in["currency"] = pick("USD", "eur", " SAR ", "TRY")
		}
		if r.Intn(3) == 0 {
			in["markup_percent"] = []float64{5, 12.5, 100}[r.Intn(3)]
		}
		if r.Intn(8) == 0 {
			in["board_types"] = [][]string{{"BB"}, {"HB", "FB", "AI"}}[r.Intn(2)]
		}
		if r.Intn(8) == 0 {
			in["refundability"] = [][]string{{"refundable"}, {"non_refundable", "partially_refundable"}}[r.Intn(2)]
		}
		if r.Intn(10) == 0 {
			in["star_min"] = 4
		}
		if r.Intn(2) == 0 {
			in["sort"] = pick("price", "price_desc", "stars", "name", "distance")
		}
		return in
	}
	users := []int64{9000001, 9000002, 9000003, 9000004}
	start := func(user int64, in map[string]any) (*retailSearchStep, []string, string) {
		body, err := json.Marshal(in)
		must(err)
		step, headers, _ := send(user, "POST /retail/v1/searches", string(body), nil)
		if step.Status != 200 {
			return step, nil, ""
		}
		return step, split(step, 2), headers.Get("X-Abeds-Session")
	}

	requests := slices.DeleteFunc(server.shop.Requests, func(request map[string]any) bool { return request["geo"] != nil })
	if len(requests) > 230 {
		requests = requests[:230]
	}
	for i, request := range requests {
		user := users[r.Intn(len(users))]
		switch i {
		case 80:
			set("default_markup_percent", "0")
			set("cancel_buffer_hours", "0")
		case 120:
			set("default_markup_percent", "nonsense")
			set("cancel_buffer_hours", "168")
		case 210:
			// Now a supplier can be asked three times.
			set("search_stage_timeouts_ms", "2000,4000,8000")
		}
		step, hotels, session := start(user, form(request))
		if step.Status != 200 {
			continue
		}
		at := len(searches) - 1
		if i%8 == 0 {
			step.Log = server.retailLog(session, masked)
		}
		if i >= 210 {
			continue
		}
		sid := fmt.Sprintf("<search%%20%d>", at)
		if i%10 == 0 {
			split(get(user, "/searches/"+sid+"?after=99"), 1)
			send(user, "GET /retail/v1/searches/"+sid+"/events", "", map[string]string{"Last-Event-ID": "99"})
			if i%40 == 0 {
				split(get(user, "/searches/"+sid+"/events"), 1)
			}
			get(9000005, "/searches/"+sid)
		}
		if i%3 != 0 || len(hotels) == 0 {
			continue
		}
		hotel := hotels[0]
		if r.Intn(2) == 0 {
			hotel = hotels[r.Intn(len(hotels))]
		}
		get(user, "/hotels/"+hotel+"?sid="+sid)
		get(user, "/hotels/"+hotel+"/rooms?sid="+sid)
		if i%30 == 0 {
			get(user, "/hotels/"+hotel)
			get(9000005, "/hotels/"+hotel+"?sid="+sid)
			get(9000005, "/hotels/"+hotel+"/rooms?sid="+sid)
			get(user, "/hotels/nobody/rooms?sid="+sid)
		}
	}

	stay := map[string]any{"destination": "Riyadh", "checkin": "2027-06-03", "checkout": "2027-06-05"}
	with := func(name string, value any) map[string]any {
		in := map[string]any{}
		for key, value := range stay {
			in[key] = value
		}
		in[name] = value
		return in
	}
	room := func(adults int, ages ...int) map[string]any {
		return map[string]any{"adults": adults, "children_ages": ages}
	}
	for _, in := range []map[string]any{
		{}, with("destination", "  "), with("adults", 9), with("adults", -1), with("rooms", 9), with("rooms", -2), with("occupancies", []any{room(0)}),
		with("occupancies", []any{room(2), room(9)}), with("occupancies", []any{room(2, 1, 2, 3, 4, 5, 6, 7)}), with("occupancies", []any{room(2, 18)}), with("occupancies", []any{room(2, -1)}),
		with("occupancies", []any{room(1), room(1), room(1), room(1), room(1), room(1), room(1), room(1), room(1)}),
		with("currency", "US"), with("currency", "XYZ"), with("currency", "12$"), with("nationality", "TUR"), with("nationality", "t1"), with("markup_percent", 100.5), with("markup_percent", -0.1),
		with("board_types", []string{"BB", "bb"}), with("refundability", []string{"free"}), with("star_min", 5.5), with("star_min", -1), with("sort", "best"), with("checkin", "2020-01-01"),
		with("checkout", "2027-06-02"), with("checkin", "tomorrow"), with("checkout", "2027-09-03"), with("unknown", 1), with("adults", "two"), with("destination", "no such place"),
		with("bbox", map[string]any{"south": 95, "west": 1, "north": 96, "east": 2}), with("bbox", map[string]any{"south": 25, "west": 1, "north": 24, "east": 2}), with("region_id", "no such region"),
	} {
		step, _, _ := start(9000001, in)
		_ = step
	}
	start(9000006, stay)
	for _, target := range []string{"/searches/<search%200>?after=-1", "/searches/<search%200>?after=x", "/searches/rs_unknown", "/searches/rs_unknown/events", "/hotels/nobody", "/hotels/nobody/rooms",
		"/destinations", "/destinations?q=r", "/destinations?q=riy", "/destinations?q=%20Mekke%20", "/destinations?q=hilton", "/destinations?q=100%25", "/destinations?q=istanbul"} {
		get(9000001, target)
	}
	for _, target := range []string{"/destinations?q=riy", "/hotels/nobody", "/hotels/nobody/rooms"} {
		get(9000006, target)
	}

	file, err := os.Create(filepath.Join(dir, "searches.jsonl.gz"))
	must(err)
	defer file.Close()
	packed := gzip.NewWriter(file)
	defer packed.Close()
	lines, count := json.NewEncoder(packed), map[int]int{}
	for _, step := range steps {
		must(lines.Encode(step))
		count[step.Status]++
	}
	t.Logf("%d steps, by status %v, %d searches", len(steps), count, len(searches))
}

// retailLog is the session of a search once the search has ended.
func (p *parityServer) retailLog(id string, masked func(string) string) map[string]any {
	ctx := context.Background()
	for tries := 0; ; tries++ {
		p.must(p.store.Sync(ctx))
		session, entries, err := p.store.GetSession(ctx, id)
		seen := map[string]any{}
		if err == nil {
			for _, entry := range entries {
				if strings.HasPrefix(entry.Name, "fanout:") {
					continue
				}
				meta := entry.Meta
				if entry.Kind == "client_request" || entry.Kind == "client_response" {
					// Headers are not the same on both sides.
					meta = nil
				}
				raw, err := json.Marshal(meta)
				p.must(err)
				seen[string(entry.Kind)+" "+masked(entry.Name)] = masked(string(raw))
			}
		}
		// A search that failed selected nothing.
		note, _ := seen["note retail_search"].(string)
		if len(seen) == 4 || len(seen) == 3 && strings.Contains(note, `"failed":true`) {
			summary, err := json.Marshal(session.Summary)
			p.must(err)
			return map[string]any{"kind": session.Kind, "owner": session.Principal, "client": session.ClientID, "organization": session.OrganizationID,
				"steps": session.Steps, "summary": masked(string(summary)), "entries": seen}
		}
		if tries > 2000 {
			p.t.Fatalf("session %s does not end: %v %v", id, err, seen)
		}
		time.Sleep(time.Millisecond)
	}
}

var _ = sessionlog.HeaderName
