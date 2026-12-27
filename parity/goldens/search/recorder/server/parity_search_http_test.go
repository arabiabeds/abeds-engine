package server

// The partner searches over HTTP: the real router, sign-in and session log on the clone, with the
// made-up suppliers of internal/search/parity_made_up.go behind them. Every key is synthetic.

import (
	"bufio"
	"bytes"
	"compress/gzip"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"math/rand"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"

	"abeds/internal/auth"
	"abeds/internal/booking"
	"abeds/internal/config"
	"abeds/internal/search"
	"abeds/internal/sessionlog"
	"abeds/internal/sessionlog/sqlitestore"
)

type searchCase struct {
	Method  string `json:"method"`
	Target  string `json:"target"`
	Key     string `json:"key"`
	Session string `json:"session,omitempty"`
	Request string `json:"request"`

	Status      int    `json:"status"`
	ContentType string `json:"content_type"`
	Mode        string `json:"mode"`
	// Continues says whether the answer names the session of the request.
	Continues bool `json:"continues"`
	// Body is the answer with its timings set to 0. A stream has Events instead.
	Body   string        `json:"body,omitempty"`
	Events *foldedStream `json:"events,omitempty"`
	Log    *loggedCase   `json:"log,omitempty"`
}

// foldedStream is what a client holds after the last event.
type foldedStream struct {
	Properties []json.RawMessage `json:"properties"`
	// Last is the last event without its changes to the page.
	Last map[string]json.RawMessage `json:"last"`
}

type loggedCase struct {
	Kind    string         `json:"kind"`
	Status  string         `json:"status"`
	Client  string         `json:"client_id"`
	Owner   string         `json:"principal"`
	Steps   int            `json:"steps"`
	Summary map[string]any `json:"summary"`
	Entries []loggedEntry  `json:"entries"`
}

type loggedEntry struct {
	Step        int            `json:"step"`
	Kind        string         `json:"kind"`
	Name        string         `json:"name"`
	Status      int            `json:"status"`
	ContentType string         `json:"content_type"`
	Meta        map[string]any `json:"meta"`
	Body        string         `json:"body"`
}

var parityMillis = regexp.MustCompile(`"([a-z_]+_ms)":\d+`)

func withoutTimings(text []byte) []byte { return parityMillis.ReplaceAll(text, []byte(`"$1":0`)) }

func fold(t *testing.T, raw []byte) *foldedStream {
	hotels, order, folded := map[string]json.RawMessage{}, []string{}, (*foldedStream)(nil)
	for _, frame := range strings.Split(strings.TrimSuffix(string(raw), "\n\n"), "\n\n") {
		head, data, ok := strings.Cut(frame, "\ndata: ")
		if !ok || !strings.HasPrefix(head, "event: revision\nid: ") {
			t.Fatalf("not a revision: %q", frame)
		}
		var event map[string]json.RawMessage
		var parts struct {
			Complete   bool              `json:"complete"`
			Properties []json.RawMessage `json:"properties"`
			Removed    []string          `json:"removed_property_ids"`
			Order      []string          `json:"ordered_property_ids"`
		}
		if json.Unmarshal([]byte(data), &event) != nil || json.Unmarshal([]byte(data), &parts) != nil {
			t.Fatalf("not JSON: %q", data)
		}
		for _, property := range parts.Properties {
			var id struct {
				ID string `json:"property_id"`
			}
			_ = json.Unmarshal(property, &id)
			hotels[id.ID] = property
		}
		for _, id := range parts.Removed {
			delete(hotels, id)
		}
		order = parts.Order
		if parts.Complete {
			for _, name := range []string{"revision", "properties", "removed_property_ids", "ordered_property_ids"} {
				delete(event, name)
			}
			event["summary"] = withoutTimings(event["summary"])
			folded = &foldedStream{Properties: []json.RawMessage{}, Last: event}
		}
	}
	for _, id := range order {
		folded.Properties = append(folded.Properties, hotels[id])
	}
	if len(order) != len(hotels) {
		t.Fatalf("%d hotels are held and %d shown", len(hotels), len(order))
	}
	return folded
}

func TestParitySearchHTTP(t *testing.T) {
	dir, dsn := os.Getenv("SEARCH_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("SEARCH_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	if !strings.Contains(dsn, "@127.0.0.1:5435/abeds_catalogue") {
		t.Fatal("this runs on the clone in the test container and nowhere else")
	}
	ctx, r := context.Background(), rand.New(rand.NewSource(7))
	searches, requests := search.NewParityPipeline(t, dsn)

	all := []string{"content", "geography", "search", "booking", "messaging", "webhooks"}
	cfg := &config.Config{EnabledModules: all, SessionLogMaxBodyBytes: 4 << 20}
	keys := []string{"key-free", "key-free", "key-some", "key-some", "key-unknown", "key-nothing", "key-test"}
	for _, key := range append(keys, "key-content") {
		client := config.APIClient{Key: key, Secret: "secret of " + key, Mode: "live", Modules: all}
		if key == "key-test" {
			client.Mode = "test"
		}
		if key == "key-content" {
			client.Modules = []string{"content"}
		}
		if _, ok := cfg.Clients()[key]; !ok {
			cfg.APIClients = append(cfg.APIClients, client)
			cfg.Clients()[key] = client
		}
	}
	s := New(cfg, nil, nil, nil, nil, booking.NewServiceWithSearch(cfg, searches))
	logs := t.TempDir()
	settings := sqlitestore.Config{Dir: logs, Key: bytes.Repeat([]byte{7}, 32), RetentionDays: 30}
	store, err := sqlitestore.Open(settings)
	if err != nil {
		t.Fatal(err)
	}
	s.SetSessionStore(store)
	s.httpServer.Handler = s.buildHandler()
	srv := httptest.NewServer(s.HandlerForTest())
	defer srv.Close()

	type sent struct{ id, key string }
	var cases []*searchCase
	var sessions []sent
	send := func(c *searchCase, session string) {
		req, err := http.NewRequest(c.Method, srv.URL+c.Target, strings.NewReader(c.Request))
		if err != nil {
			t.Fatal(err)
		}
		req.Header.Set("Authorization", auth.BuildHeader("ABEDS", c.Key, "secret of "+c.Key, time.Now()))
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("User-Agent", "parity")
		req.Header.Set("Accept-Encoding", "identity")
		if session != "" {
			req.Header.Set("X-Abeds-Session", session)
		}
		res, err := http.DefaultClient.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		defer res.Body.Close()
		raw, err := io.ReadAll(bufio.NewReader(res.Body))
		if err != nil {
			t.Fatal(err)
		}
		c.Status, c.ContentType, c.Mode = res.StatusCode, res.Header.Get("Content-Type"), res.Header.Get("X-Abeds-Mode")
		id := res.Header.Get("X-Abeds-Session")
		c.Continues = id != "" && id == session
		if c.ContentType == "text/event-stream" {
			c.Events = fold(t, raw)
		} else {
			c.Body = string(withoutTimings(raw))
		}
		cases, sessions = append(cases, c), append(sessions, sent{id, c.Key})
	}

	post := func(target, key, body string) *searchCase {
		return &searchCase{Method: "POST", Target: target, Key: key, Request: body}
	}
	const byLocation, byProperty, legacy = "/client/v1/search/by-location", "/client/v1/search/by-property", "/api/v1/search"
	for i, request := range requests[:260] {
		key := keys[r.Intn(len(keys))]
		body, err := json.Marshal(request)
		if err != nil {
			t.Fatal(err)
		}
		_, isProperty := request["property_ids"]
		target := byLocation
		// Now and then the wrong one of the two.
		if isProperty != (r.Intn(15) == 0) {
			target = byProperty
		}
		switch i % 5 {
		case 0, 1:
			target += "/stream"
		case 2:
			target = []string{legacy, "/api/v1/expedia/search"}[r.Intn(2)]
		}
		send(post(target, key, string(body)), "")
	}

	location := `{"region_id":"178043","checkin":"2027-06-01","checkout":"2027-06-03","limit":2}`
	mixed := `{"region_id":"178043","property_ids":["nobody"],"checkin":"2027-06-01","checkout":"2027-06-03"}`
	box := `{"bbox":{"south":21,"west":39,"north":22,"east":40},"property_ids":["nobody"],"checkin":"2027-06-01","checkout":"2027-06-03"}`
	for _, target := range []string{byLocation, byProperty, byLocation + "/stream", byProperty + "/stream", legacy} {
		for _, body := range []string{"", " ", "null", "[]", "{", "{}", `{"checkin":"2027-06-01"}`, mixed, box,
			`{"region_id":"178043","checkin":"2020-06-01","checkout":"2020-06-03"}`, `{"checkin":"2027-06-01","checkout":"2027-06-03"}`,
			`{"region_id":"178043","checkin":"2027-06-01","checkout":"2027-06-03","filters":{"suppliers":["iol"]},"limit":3}`} {
			send(post(target, "key-free", body), "")
		}
		send(post(target, "key-content", location), "")
	}
	for _, query := range []url.Values{
		{"region_id": {"178043"}, "checkin": {"2027-06-01"}, "checkout": {"2027-06-03"}, "limit": {"3"}, "currency": {"EUR"}},
		{"destination": {"Dubai"}, "checkin": {"2027-06-01"}, "checkout": {"2027-06-04"}, "occupancy": {"1"}, "limit": {"2"}, "show_best_rate_only": {"true"}},
		{"checkin": {"soon"}},
	} {
		for _, path := range []string{legacy, "/api/v1/expedia/search"} {
			send(&searchCase{Method: "GET", Target: path + "?" + query.Encode(), Key: "key-free"}, "")
		}
	}

	// These say in the log what became of the session they name.
	logged := len(cases)
	for _, c := range []struct{ target, key, session string }{
		{byLocation, "key-free", ""}, {byLocation, "key-free", "last"}, {byLocation + "/stream", "key-free", "last"}, {legacy, "key-free", "last"},
		{byLocation, "key-some", "last"}, {byLocation, "key-free", "nope"}, {byLocation, "key-free", " S-20270101-aaaaaaaaaaaaaaaaaaaaaaaaaa "},
		{byLocation + "/stream", "key-free", ""}, {byProperty + "/stream", "key-free", ""}, {byProperty, "key-free", ""},
	} {
		session := c.session
		if session == "last" {
			session = sessions[len(sessions)-1].id
		}
		next := post(c.target, c.key, location)
		next.Session = c.session
		send(next, session)
	}
	send(&searchCase{Method: "GET", Target: legacy + "?destination=Istanbul&checkin=2027-06-01&checkout=2027-06-03&token=hidden&note=a+b&limit=2", Key: "key-free"}, "")
	one := post(byProperty, "key-free", `{"property_ids":["nobody"],"checkin":"2027-06-01","checkout":"2027-06-03"}`)
	send(one, "")

	srv.Close()
	if err := store.Close(ctx); err != nil {
		t.Fatal(err)
	}
	if store, err = sqlitestore.Open(settings); err != nil {
		t.Fatal(err)
	}
	defer store.Close(ctx)
	port := regexp.MustCompile(`127\.0\.0\.1:\d+`)
	for i := logged; i < len(cases); i++ {
		if i+1 < len(cases) && sessions[i+1].id == sessions[i].id {
			continue
		}
		session, entries, err := store.GetSession(ctx, sessions[i].id)
		if err != nil {
			t.Fatal(err)
		}
		log := &loggedCase{Kind: string(session.Kind), Status: session.Status, Client: session.ClientID, Owner: session.Principal,
			Steps: session.Steps, Summary: session.Summary}
		for _, entry := range entries {
			if strings.HasPrefix(entry.Name, "fanout:") {
				continue
			}
			full, err := store.EntryBody(ctx, sessions[i].id, entry.Seq)
			if err != nil {
				t.Fatal(err)
			}
			meta, _ := json.Marshal(entry.Meta)
			meta = port.ReplaceAll(withoutTimings(meta), []byte("<host>"))
			meta = bytes.ReplaceAll(meta, []byte(sessions[i].id), []byte("<session>"))
			line := loggedEntry{Step: entry.Step, Kind: string(entry.Kind), Name: entry.Name, Status: entry.Status, ContentType: entry.ContentType,
				Body: string(withoutTimings(full.Body))}
			if err := json.Unmarshal(meta, &line.Meta); err != nil {
				t.Fatal(err)
			}
			log.Entries = append(log.Entries, line)
		}
		cases[i].Log = log
	}

	file, err := os.Create(filepath.Join(dir, "http.jsonl.gz"))
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	zip, _ := gzip.NewWriterLevel(file, gzip.BestCompression)
	defer zip.Close()
	out := json.NewEncoder(zip)
	out.SetEscapeHTML(false)
	_ = out.Encode(map[string]any{"today": time.Now().UTC().Format("2006-01-02")})
	statuses := map[string]int{}
	for _, c := range cases {
		statuses[fmt.Sprintf("%d %s", c.Status, c.ContentType)]++
		if err := out.Encode(c); err != nil {
			t.Fatal(err)
		}
	}
	t.Logf("%d cases: %v", len(cases), statuses)
	_ = sessionlog.HeaderName
}
