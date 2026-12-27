package sqlitestore_test

// What the Go service's session log keeps, for the Rust service to compare with.
//
//	SESSIONLOG_GOLDEN_DIR=... go test ./internal/sessionlog/sqlitestore -run TestParityRecord
//	SESSIONLOG_GOLDEN_DIR=... SESSIONLOG_RUST_DIR=... go test ./internal/sessionlog/sqlitestore -run TestParityReadsRust

import (
	"bytes"
	"compress/flate"
	"compress/gzip"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"math/rand/v2"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
	"testing"
	"time"

	"abeds/internal/sessionlog"
	"abeds/internal/sessionlog/sqlitestore"
)

type m = map[string]any

var key = bytes.Repeat([]byte{7}, 32)

func goldenDir(t *testing.T) string {
	dir := os.Getenv("SESSIONLOG_GOLDEN_DIR")
	if dir == "" {
		t.Skip("SESSIONLOG_GOLDEN_DIR not set")
	}
	return dir
}

func save(t *testing.T, name string, v any) {
	t.Helper()
	var b bytes.Buffer
	w, _ := gzip.NewWriterLevel(&b, gzip.BestCompression)
	if err := json.NewEncoder(w).Encode(v); err != nil {
		t.Fatal(err)
	}
	_ = w.Close()
	if err := os.WriteFile(filepath.Join(goldenDir(t), name), b.Bytes(), 0o644); err != nil {
		t.Fatal(err)
	}
}

func must[T any](v T, err error) T {
	if err != nil {
		panic(err)
	}
	return v
}

func open(dir string, now func() time.Time) *sqlitestore.Store {
	return must(sqlitestore.Open(sqlitestore.Config{Dir: dir, Key: key, RetentionDays: 30, Now: now}))
}

// ---- redaction ----

var fragments = []string{
	`"password"`, `"Password" : `, `"PASSWORD":"p\"q"`, `"user_password_hash":"x"`, `"secret":"a b"`, `"my secret key":"v"`,
	`"token":"t1"`, `"TokenNumber":"keep-1"`, `"tokennumber" : "keep-2"`, `"ContractTokenId":"keep-3"`, `"MyTokenNumberX":"cut"`,
	`"signature":""`, `"apiKey":"k"`, `"api_key":"k"`, `"api-key":"k"`, `"Authorization":"Bearer x"`, `"credentials":{"a":"b"}`,
	`"hmac":"\\"`, `"token":"line` + "\n" + `break"`, `"token":"back\` + "\n" + `slash"`, `"token":null`, `"token":12`,
	`"number":"4111111111111111"`, `"card_number" : "5500000000000004"`, `"cardNumber":"123"`, `"pan":"340000000000009"`, `"number":"12345"`,
	`"cvv":"123"`, `"CVV2":"1"`, `"cvc":"x"`, `"security_code":"999"`, `"securityCode":""`,
	`"Profile":{"Code":"AG1"`, `"profile" : { "Password":"s","Code" : "AG2"`, `"PROFILE":{"Code":"stay"`, `"Profile":{"x":{}},"Code":"stay"`, `"Code":"H1"`,
	`<Password>s</Password>`, `<ns:Token a="1">s</ns:Token>`, `<secret/>`, `<Secret>`, `</Secret>`, `<api_key x>k</api_key>`, `<apikeys>k</apikeys>`,
	`<Login Password="s" User="u"/>`, `password = "s"`, `xpassword="stay"`, `_token="stay"`, `é token="é"`, `Password='s'`, `<a.b-c:password>s</a.b-c:password>`,
	"\"to\u212Aen\":\"kelvin\"", "\"pa\u017F\u017Fword\":\"long s\"", "<to\u212Aen>k</to\u212Aen>", "\"ünï\":\"çöğ\"", "\"token\":\"\xff\xfe\"", "\"\xfftoken\":\"x\"", "\xff", "\xc3",
	"\"token\"\v:\"vt\"", "\"token\"\u00a0:\"nbsp\"", "\"token\"\f\r\n\t :\"ws\"", "{", "}", "[", "]", ",", ":", `"`, " ", "\n", "<", ">", "&lt;", "hello", `\`, `"a":1`,
}

var contentTypes = []string{"application/json", "application/json; charset=utf-8", "Text/XML", "application/soap+xml", "text/html", "", "application/octet-stream"}

func TestParityRecordRedaction(t *testing.T) {
	goldenDir(t)
	rng := rand.New(rand.NewPCG(1, 2))
	var bodies []m
	add := func(body []byte, contentType string) {
		out := sessionlog.RedactBody(bytes.Clone(body), contentType)
		bodies = append(bodies, m{"type": contentType, "body": body, "out": out})
	}
	for _, f := range fragments {
		for _, contentType := range contentTypes {
			add([]byte(f), contentType)
			add([]byte("{"+f+"}"), contentType)
			add([]byte("<"+f+">"), contentType)
		}
	}
	for range 12000 {
		var b []byte
		if rng.IntN(2) == 0 {
			b = append(b, []string{"{", "[", "<", "  {", " \n<"}[rng.IntN(5)]...)
		}
		for range 2 + rng.IntN(9) {
			b = append(b, fragments[rng.IntN(len(fragments))]...)
			if rng.IntN(3) == 0 {
				b = append(b, ',')
			}
		}
		add(b, contentTypes[rng.IntN(len(contentTypes))])
	}

	var urls []m
	pieces := []string{"a=1", "Token=x", "token", "x%20y=1+2", "%zz=1", "a;b=1", "=v", "a=b=c", "api-key=1", "api-key=2", "%74oken=enc", "%C3%BC=%C5%9F",
		"q=a%26b", "a=2", "", "secret=%", "sig=1", "signature=a%2Fb", "z=~.-_*!()'", "A=%7e", "hmac=%0a"}
	for range 3000 {
		var parts []string
		for range rng.IntN(6) {
			parts = append(parts, pieces[rng.IntN(len(pieces))])
		}
		raw := "https://api.example.test/v3/itineraries/12%2F3"
		if len(parts) > 0 {
			raw += "?" + strings.Join(parts, "&")
		}
		if rng.IntN(5) == 0 {
			raw += "#part"
		}
		urls = append(urls, m{"url": raw, "out": sessionlog.RedactURL(must(url.Parse(raw)))})
	}

	var headers []m
	names := []string{"Content-Type", "Authorization", "Cookie", "Set-Cookie", "Proxy-Authorization", "X-Api-Key", "Api-Key", "X-Token-Id", "X-Request-Id", "Accept", "Hmac-Sig", "X-Ünicode"}
	for range 200 {
		h := http.Header{}
		sent := [][2]string{}
		for range rng.IntN(6) {
			name, value := names[rng.IntN(len(names)-1)], []string{"a", "b, c", "", "çay", "<&>"}[rng.IntN(5)]
			h.Add(name, value)
			sent = append(sent, [2]string{strings.ToLower(name), value})
		}
		headers = append(headers, m{"headers": sent, "out": sessionlog.RedactHeaders(h)})
	}
	save(t, "redaction.json.gz", m{"bodies": bodies, "urls": urls, "headers": headers})
}

// ---- one scenario, written by both services ----

type answer struct {
	status  int
	headers map[string]string
	body    []byte
	err     error
}

func (a answer) RoundTrip(*http.Request) (*http.Response, error) {
	if a.err != nil {
		return nil, a.err
	}
	h := http.Header{}
	for k, v := range a.headers {
		h.Set(k, v)
	}
	return &http.Response{StatusCode: a.status, Header: h, Body: io.NopCloser(bytes.NewReader(a.body))}, nil
}

func call(ctx context.Context, supplier, account, method, target string, headers map[string]string, body string, a answer) {
	req := must(http.NewRequestWithContext(ctx, method, target, strings.NewReader(body)))
	for k, v := range headers {
		req.Header.Set(k, v)
	}
	_, _ = (&sessionlog.Transport{Base: a, Supplier: supplier, Account: account}).RoundTrip(req)
}

func gzipped(text string) []byte {
	var b bytes.Buffer
	w := gzip.NewWriter(&b)
	_, _ = w.Write([]byte(text))
	_ = w.Close()
	return b.Bytes()
}

func deflated(text string) []byte {
	var b bytes.Buffer
	w, _ := flate.NewWriter(&b, 5)
	_, _ = w.Write([]byte(text))
	_ = w.Close()
	return b.Bytes()
}

func play(s *sqlitestore.Store, clock func() time.Time) (first string) {
	ctx := context.Background()
	begin := func(sess sessionlog.Session, opts ...sessionlog.Option) (*sessionlog.Recorder, context.Context) {
		return sessionlog.Begin(ctx, s, sess, append(opts, sessionlog.WithMaxBodyBytes(2000), sessionlog.WithClock(clock))...)
	}
	xml, js := map[string]string{"Content-Type": "text/xml"}, map[string]string{"Content-Type": "application/json"}
	partner := sessionlog.Session{Kind: sessionlog.KindShopping, Principal: "key1", ClientID: "key1", OrganizationID: 3}

	// A search that asks two suppliers.
	rec, rctx := begin(partner)
	first = rec.ID()
	request := []byte(`{"destination":"Dubai","secret":"no"}`)
	rec.Record(sessionlog.Entry{Kind: sessionlog.EntryClientRequest, Name: "POST /client/v1/search", ContentType: "application/json", Size: len(request),
		Body: sessionlog.RedactBody(request, "application/json"), Meta: m{"method": "POST", "path": "/client/v1/search"}})
	call(rctx, "juniper", "", "POST", "https://xml.example.test/ws?wsdl", map[string]string{"Content-Type": "text/xml", "SOAPAction": `"http://www.example.test/HotelAvail"`},
		`<Avail><Login Password="p" Email="e"/></Avail>`, answer{status: 200, headers: map[string]string{"Content-Type": "text/xml", "Content-Encoding": "gzip"}, body: gzipped("<Hotel/>" + strings.Repeat("<Room/>", 400))})
	call(rctx, "hyperguest", "second", "GET", "https://hg.example.test/2.0/?token=t&nights=2", nil, "", answer{status: 200, headers: map[string]string{"Content-Type": "application/json", "Content-Encoding": "deflate"}, body: deflated(`{"results":[]}`)})
	call(rctx, "hyperguest", "second", "GET", "https://hg.example.test/2.0/?nights=2", nil, "", answer{status: 502, headers: map[string]string{"Content-Encoding": "gzip"}, body: []byte("not compressed")})
	call(rctx, "expedia", "", "GET", "https://rapid.example.test/v3/x", nil, "", answer{status: 200, headers: map[string]string{"Content-Encoding": "gzip"}, body: []byte("\x1f\x8b\x08\x00\x00\x00\x00\x00\x00\xffKTH")})
	rec.Summarize(m{"destination": "Dubai", "nights": 2, "price": 1234.5, "text": "<&>"})
	rec.Record(sessionlog.Entry{Kind: sessionlog.EntryClientResponse, Name: "POST /client/v1/search", Status: 200, ContentType: "application/json", Size: 3000,
		Body: bytes.Repeat([]byte("x"), 3000)})
	rec.Finish(200, nil)
	rec.Finish(500, nil)
	_ = s.Sync(ctx)

	// Its booking, which names the search through its offer.
	rec, rctx = begin(partner, sessionlog.Deferred())
	rec.Record(sessionlog.Entry{Kind: sessionlog.EntryClientRequest, Name: "POST /client/v1/bookings"})
	rec.Resolve(ctx, first)
	rec.Resolve(ctx, "ses_20200101_00000000000000000000000000000000")
	call(rctx, "expedia", "", "POST", "https://rapid.example.test/v3/itineraries?token=t", js, `{"password":"p"}`, answer{err: errors.New("connection reset")})
	rec.SetKind(sessionlog.KindBooking)
	rec.Link("IT-1", "created")
	rec.Link("IT-2", "created")
	rec.Link("", "created")
	rec.Summarize(m{"nights": 3, "itinerary": "IT-1"})
	rec.Finish(500, nil)
	_ = s.Sync(ctx)

	// Somebody else names that session, and gets their own.
	rec, rctx = begin(sessionlog.Session{Kind: sessionlog.KindCancellation, Principal: "portal:op"}, sessionlog.Deferred())
	if !rec.Resolve(ctx, first) {
		rec.Note("session_header_refused", m{"header": first})
	}
	call(rctx, "juniper", "", "POST", "https://xml.example.test/ws", xml, `<Cancel OnlyCancellationFees="true"/>`, answer{status: 200, body: []byte("<ok/>")})
	call(rctx, "hyperguest", "", "POST", "https://hg.example.test/cancel", js, `{"simulation":true}`, answer{status: 200, headers: js, body: []byte(`{}`)})
	call(rctx, "iol", "", "POST", "https://iol.example.test/cancel", js, `{"subResNo":"2","Profile":{"Code":"A"}}`, answer{status: 200, headers: js, body: []byte(`{}`)})
	call(rctx, "iol", "", "POST", "https://iol.example.test/cancel", js, `{"subResNo":""}`, answer{status: 200, headers: js, body: []byte(`{}`)})
	call(rctx, "iol", "", "POST", "https://iol.example.test/cancel", js, `{"a":1,"subResNo":"`, answer{status: 200, headers: js, body: []byte(`{}`)})
	rec.Link("IT-1", "touched")
	rec.ID() // as the response writer does; without it Finish stores step 0
	rec.Finish(404, nil)
	_ = s.Sync(ctx)

	// Follow-up work without a request.
	rec, _, _ = sessionlog.Resume(ctx, s, first)
	rec.Note("follow_up", m{"done": true})
	rec.Link("IT-1", "touched")
	rec.Finish(0, nil)
	_ = s.Sync(ctx)
	return first
}

func plain(v any) m {
	var out m
	if err := json.Unmarshal(must(json.Marshal(v)), &out); err != nil {
		panic(err)
	}
	return out
}

var dayPattern = regexp.MustCompile(`\d{4}-\d{2}-\d{2}`)

// dump answers everything the store holds, the oldest session first, without what differs from run
// to run.
func dump(s *sqlitestore.Store) []m {
	ctx := context.Background()
	sessions, _, err := s.ListSessions(ctx, sqlitestore.Filter{Limit: 500})
	if err != nil {
		panic(err)
	}
	names := map[string]string{}
	name := func(prefix, id string) string {
		if _, ok := names[id]; !ok {
			names[id] = fmt.Sprintf("%s%d", prefix, len(names))
		}
		return names[id]
	}
	sort.Slice(sessions, func(i, j int) bool { return sessions[i].StartedAt.Before(sessions[j].StartedAt) })
	var out []m
	for _, session := range sessions {
		name("s", session.ID)
	}
	for _, session := range sessions {
		header := plain(session)
		for _, k := range []string{"started_at", "last_at", "bytes"} {
			delete(header, k)
		}
		header["id"] = name("s", session.ID)
		header["file"] = dayPattern.ReplaceAllString(session.File, "DAY")
		_, entries, err := s.GetSession(ctx, session.ID)
		if err != nil {
			panic(err)
		}
		var lines []m
		for _, e := range entries {
			line := plain(e)
			delete(line, "at")
			delete(line, "duration_ms")
			line["session_id"] = name("s", e.SessionID)
			if meta, ok := line["meta"].(m); ok {
				if id, ok := meta["exchange"].(string); ok {
					meta["exchange"] = name("e", id)
				}
				if id, ok := meta["header"].(string); ok {
					meta["header"] = name("s", id)
				}
			}
			line["body"] = string(must(s.EntryBody(ctx, session.ID, e.Seq)).Body)
			lines = append(lines, line)
		}
		var links []m
		for _, l := range must(s.Links(ctx, session.ID)) {
			links = append(links, m{"itinerary_id": l.ItineraryID, "relation": l.Relation})
		}
		out = append(out, m{"session": header, "entries": lines, "links": links})
	}
	return out
}

func TestParityRecordWriter(t *testing.T) {
	goldenDir(t)
	s := open(t.TempDir(), nil)
	play(s, time.Now)
	save(t, "writer.json.gz", dump(s))
	_ = s.Close(context.Background())
}

func TestParityReadsRust(t *testing.T) {
	dir := os.Getenv("SESSIONLOG_RUST_DIR")
	if dir == "" {
		t.Skip("SESSIONLOG_RUST_DIR not set")
	}
	r := must(gzip.NewReader(must(os.Open(filepath.Join(goldenDir(t), "writer.json.gz")))))
	var want any
	if err := json.NewDecoder(r).Decode(&want); err != nil {
		t.Fatal(err)
	}
	s := open(dir, nil)
	defer s.Close(context.Background())
	var got any
	if err := json.Unmarshal(must(json.Marshal(dump(s))), &got); err != nil {
		t.Fatal(err)
	}
	g, w := string(must(json.MarshalIndent(got, "", " "))), string(must(json.MarshalIndent(want, "", " ")))
	if g != w {
		t.Fatalf("read from the Rust service's files:\n%s\nwant:\n%s", g, w)
	}

	// And the Go service goes on where the Rust one stopped.
	ctx := context.Background()
	sessions, _, _ := s.ListSessions(ctx, sqlitestore.Filter{ItineraryID: "IT-2"})
	before := must(s.EntryBody(ctx, sessions[0].ID, 1))
	rec, _, ok := sessionlog.Resume(ctx, s, sessions[0].ID)
	if !ok || before == nil {
		t.Fatal("the session cannot be continued")
	}
	rec.Note("from_go", nil)
	rec.Finish(200, nil)
	_ = s.Sync(ctx)
	session, entries, _ := s.GetSession(ctx, sessions[0].ID)
	last := entries[len(entries)-1]
	if last.Name != "from_go" || last.Seq != len(entries) || last.Step != sessions[0].Steps+1 || session.Steps != last.Step {
		t.Fatalf("continued as %+v", last)
	}
}

// ---- a directory the Go service wrote, with a deleted day ----

func TestParityRecordStore(t *testing.T) {
	goldenDir(t)
	dir := t.TempDir()
	now := time.Date(2026, 10, 20, 22, 59, 58, 123_400_000, time.UTC)
	clock := func() time.Time { now = now.Add(time.Second + 1_000*time.Nanosecond); return now }
	s := open(dir, clock)
	var firsts []string
	for _, day := range []int{0, 30, 11} {
		now = now.AddDate(0, 0, day)
		firsts = append(firsts, play(s, clock))
	}
	ctx := context.Background()
	if report := must(s.Maintain(ctx, now)); report.DaysDeleted != 1 {
		t.Fatalf("%+v", report)
	}

	sessions, _, err := s.ListSessions(ctx, sqlitestore.Filter{Limit: 500})
	if err != nil {
		t.Fatal(err)
	}
	var read []m
	for _, session := range sessions {
		_, entries, err := s.GetSession(ctx, session.ID)
		if err != nil {
			t.Fatal(err)
		}
		bodies := [][]byte{}
		for _, e := range entries {
			bodies = append(bodies, append([]byte{}, must(s.EntryBody(ctx, session.ID, e.Seq)).Body...))
		}
		read = append(read, m{"session": session, "entries": entries, "bodies": bodies, "links": must(s.Links(ctx, session.ID))})
	}

	from := time.Date(2026, 11, 19, 0, 0, 0, 0, time.UTC)
	var lists []m
	for _, f := range []sqlitestore.Filter{
		{}, {Limit: 2}, {Limit: 2, Offset: 3}, {ItineraryID: "IT-1"}, {ItineraryID: "IT-2"}, {ItineraryID: "none"}, {Kind: "booking"}, {Status: "error"},
		{Principal: "portal:op"}, {ClientID: "key1"}, {From: from}, {To: from}, {From: from, To: from.AddDate(0, 0, 2)}, {Query: "dubai"}, {Query: "IT-1"},
		{Query: "%"}, {Query: "_2026"}, {Query: " key1 "}, {Query: firsts[1][10:20]}, {Kind: "booking", Query: "dub", Status: "ok", Principal: "key1"},
	} {
		page, total, err := s.ListSessions(ctx, f)
		if err != nil {
			t.Fatal(err)
		}
		ids := []string{}
		for _, session := range page {
			ids = append(ids, session.ID)
		}
		filter := m{"itinerary_id": f.ItineraryID, "kind": f.Kind, "status": f.Status, "principal": f.Principal, "client_id": f.ClientID, "text": f.Query, "limit": f.Limit, "offset": f.Offset}
		if !f.From.IsZero() {
			filter["from"] = f.From
		}
		if !f.To.IsZero() {
			filter["to"] = f.To
		}
		lists = append(lists, m{"filter": filter, "ids": ids, "total": total})
	}
	if err := s.Close(ctx); err != nil {
		t.Fatal(err)
	}

	s = open(dir, clock)
	stats := must(s.Stats(ctx))
	_ = s.Close(ctx)
	files := m{}
	_ = filepath.WalkDir(dir, func(path string, d fs.DirEntry, _ error) error {
		if !d.IsDir() && strings.HasSuffix(path, ".sqlite") {
			files[must(filepath.Rel(dir, path))] = must(os.ReadFile(path))
		}
		return nil
	})
	save(t, "store.json.gz", m{"files": files, "sessions": read, "lists": lists, "stats": stats, "now": now})
}
