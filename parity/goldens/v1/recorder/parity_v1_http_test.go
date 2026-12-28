package server

// The raw HTTP answers of the real router over fakes, read from a TCP
// connection: status line, header names, order and values, and the body. Every
// value is synthetic.
//
//	V1_GOLDEN_DIR=... go test ./internal/server -run TestParityV1HTTP

import (
	"bufio"
	"bytes"
	"compress/gzip"
	"context"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"regexp"
	"strings"
	"testing"
	"time"
	"unicode/utf8"

	"abeds/internal/auth"
	"abeds/internal/content"
	"abeds/internal/db"
	"abeds/internal/fx"
	"abeds/internal/model"
	"abeds/internal/partnerhooks"
	"abeds/internal/search"
)

// parityContent is a content store with one hotel (P1), one region (R1).
type parityContent struct{}

var parityDocument = json.RawMessage(`{"name": "Grand <Hotel> & Spa", "checkin": {"min_age": 18, "instructions": "<ul><li>Bring ID</li><li>Deposit &amp; card</li></ul>"},
  "checkout": {"instructions": "By noon"}, "images": [{"caption": "Pool", "hero_image": true, "category": 3, "links": {"1000px": {"href": "https://img.example/p1.jpg"}}}],
  "rooms": {"20": {"id": "20", "name": "غرفة", "images": [], "area": {"square_meters": 28.5, "square_feet": 307}}}}`)

func parityFloat(v float64) *float64 { return &v }

func paritySummary(id string) model.PropertySummary {
	return model.PropertySummary{PropertyID: id, Name: "Grand <Hotel> & Spa", CategoryID: "1", CategoryName: "Hotel", Address: "King Fahd Rd", City: "الرياض",
		CountryCode: "SA", Latitude: parityFloat(24.7136), Longitude: parityFloat(46.6753), StarRating: 4.5, CheckinBegin: "3:00 PM"}
}

func (parityContent) GetStats(context.Context, string) (*db.Stats, error) {
	return &db.Stats{TotalProperties: 2300000, TotalRooms: 5, TotalRegions: 7, TotalBookings: 1}, nil
}

func (parityContent) ListPropertySummaries(_ context.Context, f db.PropertyListFilter) ([]model.PropertySummary, int, error) {
	if f.Q == "none" {
		return []model.PropertySummary{}, 0, nil
	}
	return []model.PropertySummary{paritySummary("P1"), {PropertyID: "P2"}}, 2, nil
}

func (parityContent) MemberPropertyForHotel(context.Context, string) (string, error) {
	return "", db.ErrNotFound
}

func (parityContent) GetFullProperty(_ context.Context, id string) (*db.FullProperty, error) {
	if id != "P1" {
		return nil, db.ErrNotFound
	}
	return &db.FullProperty{Summary: paritySummary("P1"), AmenityNames: []string{"Free WiFi"}, AmenityCodes: map[string]string{"2390": "Free WiFi", "24": "Pool"},
		Policies:        map[string]any{"know_before_you_go": "<ul><li>No pets</li></ul>", "limit": 1.50, "nested": map[string]any{"b": "x", "a": 1e21}},
		Fees:            map[string]any{},
		SpokenLanguages: []string{}, Images: []model.Image{{URL: "https://img.example/p1.jpg", Caption: "Pool", Hero: true, Category: "3"}}, RawPayload: parityDocument}, nil
}

func (parityContent) GetPropertyHead(_ context.Context, id string) (*db.PropertyHead, error) {
	if id != "P1" {
		return nil, db.ErrNotFound
	}
	return &db.PropertyHead{PropertyID: id}, nil
}

func (parityContent) GetPropertyRawPayload(_ context.Context, id string) (json.RawMessage, error) {
	if id != "P1" {
		return nil, db.ErrNotFound
	}
	return parityDocument, nil
}

func (parityContent) FetchRoomsForProperties(context.Context, []string, bool) ([]db.RoomRow, error) {
	return []db.RoomRow{{PropertyID: "P1", RoomID: "10", Name: "Deluxe King", BedSummary: "1 King", MaxOccupancy: 3, AmenityNames: []string{"Minibar"}, Tags: []string{"City View"}}}, nil
}

func (parityContent) RoomImages(context.Context, string, []string, int) (map[string][]model.Image, error) {
	return nil, nil
}

func (parityContent) NearbyPlaces(context.Context, float64, float64, string, int) ([]db.NearbyPlace, error) {
	return nil, nil
}

func parityRegion() model.Region {
	return model.Region{RegionID: "R1", Type: "city", Name: "Riyadh", NameFull: "Riyadh, Saudi Arabia", CountryCode: "SA",
		CenterLatitude: parityFloat(24.7), CenterLongitude: parityFloat(46.7), PropertyCount: 12}
}

func (parityContent) ListRegions(context.Context, db.RegionFilter) ([]model.Region, int, error) {
	return []model.Region{parityRegion()}, 1, nil
}

func (parityContent) GetRegion(_ context.Context, id string, inc db.RegionIncludes) (*model.Region, error) {
	if id != "R1" {
		return nil, db.ErrNotFound
	}
	r := parityRegion()
	if inc.Polygon {
		r.Polygon = json.RawMessage(`{"type": "MultiPolygon", "coordinates": [[[[46.6753, 24.7136], [46.70, 24.80]]]]}`)
	}
	if inc.PropertyIDs {
		r.PropertyIDs = []string{"P1"}
	}
	if inc.Ancestors {
		r.Ancestors = json.RawMessage(`[{"id": "178", "type": "country"}]`)
	}
	return &r, nil
}

func (parityContent) Autocomplete(context.Context, string, int) ([]model.AutocompleteItem, error) {
	return []model.AutocompleteItem{{Type: "city", ID: "R1", Label: "Riyadh", Sublabel: "Saudi Arabia", CountryCode: "SA", Latitude: parityFloat(24.7), Longitude: parityFloat(46.7), PropertyCount: 12}}, nil
}

// parityHooks is a push subscription store with one delivery (id 7).
type parityHooks struct{ sub *db.WebhookSubscription }

var parityTime = time.Date(2026, 11, 1, 10, 0, 0, 123456789, time.UTC)

func (h *parityHooks) UpsertWebhookSubscription(_ context.Context, id, url string, events []string, test bool, secret string) (*db.WebhookSubscription, bool, error) {
	created := h.sub == nil
	h.sub = &db.WebhookSubscription{ClientID: id, URL: url, Events: events, TestMode: test, CreatedAt: parityTime, UpdatedAt: parityTime, SecretRotatedAt: parityTime}
	c := *h.sub
	if created {
		c.Secret = secret
	}
	return &c, created, nil
}

func (h *parityHooks) GetWebhookSubscription(context.Context, string) (*db.WebhookSubscription, error) {
	if h.sub == nil {
		return nil, db.ErrNotFound
	}
	c := *h.sub
	return &c, nil
}

func (h *parityHooks) RotateWebhookSecret(_ context.Context, _, secret string) (*db.WebhookSubscription, error) {
	c, err := h.GetWebhookSubscription(context.Background(), "")
	if err == nil {
		c.Secret = secret
	}
	return c, err
}

func (h *parityHooks) DeleteWebhookSubscription(context.Context, string) error {
	if h.sub == nil {
		return db.ErrNotFound
	}
	h.sub = nil
	return nil
}

func (h *parityHooks) CreateWebhookPing(context.Context, string, time.Duration) (*db.WebhookDeliveryJob, error) {
	return nil, db.ErrNotFound
}

func (h *parityHooks) RecordWebhookDeliveryAttempt(context.Context, int64, db.WebhookAttemptResult) error {
	return nil
}

func parityDelivery() *db.WebhookDelivery {
	code := 503
	at := parityTime.Add(time.Minute)
	return &db.WebhookDelivery{ID: 7, EventID: "evt_1", EventType: "booking.created", ItineraryID: "IT-1", BookingID: "BKG-1", Status: "pending", Attempts: 2,
		NextAttemptAt: parityTime.Add(time.Hour), LastAttemptAt: &at, LastStatusCode: &code, LastError: "503 <html>", CreatedAt: parityTime,
		Payload: json.RawMessage(`{"data": {"note": "a & b"}, "event_id": "evt_1"}`)}
}

func (h *parityHooks) GetWebhookDelivery(context.Context, string, int64) (*db.WebhookDelivery, error) {
	return parityDelivery(), nil
}

func (h *parityHooks) ListWebhookDeliveries(context.Context, db.WebhookDeliveryFilter) ([]db.WebhookDelivery, int, error) {
	return []db.WebhookDelivery{*parityDelivery()}, 1, nil
}

func (h *parityHooks) RedeliverWebhookDelivery(_ context.Context, _ string, id int64) (*db.WebhookDelivery, error) {
	if id != 7 {
		return nil, db.ErrNotFound
	}
	return parityDelivery(), nil
}

// ---------------------------------------------------------------------------

type rawExchange struct {
	Name    string `json:"name"`
	Request string `json:"request"`
	// RequestHex replaces Request when it is not UTF-8.
	RequestHex string `json:"request_hex,omitempty"`
	// Head is the status line and the header lines as sent, joined by \n.
	Head string `json:"head"`
	Body string `json:"body"`
	// Coding is "gzip" when Body was compressed, "hex" when it is not UTF-8.
	Coding string `json:"coding,omitempty"`
}

var (
	reHTTPDate    = regexp.MustCompile(`(?m)^Date: .*$`)
	reHTTPSession = regexp.MustCompile(`(?m)^X-Abeds-Session: .*$`)
	reMillis      = regexp.MustCompile(`"([a-z_]+_ms)":\d+`)
	reSecret      = regexp.MustCompile(`whsec_[A-Za-z0-9+/=_-]+`)
	reSkew        = regexp.MustCompile(`(timestamp is |"server_unix_second":|"skew_seconds":)\d+`)
	reDateTime    = regexp.MustCompile(`("(?:issued_at|created_at|expires_at|updated_at)":)"[^"]*"`)
)

func exchange(t *testing.T, addr, name, request string) rawExchange {
	t.Helper()
	in, out := stayDates()
	wire := strings.NewReplacer(
		"{LIVE}", auth.BuildHeader("ABEDS", "live_key", "live_secret", time.Now()),
		"{TEST}", auth.BuildHeader("ABEDS", "test_key", "test_secret", time.Now()),
		"{CONTENT}", auth.BuildHeader("ABEDS", "content_key", "content_secret", time.Now()),
		"{1MiB}", strings.Repeat(" ", 1<<20), "{1MiB+1}", strings.Repeat(" ", 1<<20+1),
		"2099-03-01", in, "2099-03-03", out,
	).Replace(request)
	if head, body, ok := strings.Cut(wire, "\n\n"); ok {
		lines := strings.ReplaceAll(head, "\n", "\r\n")
		if body != "" && !strings.Contains(strings.ToLower(head), "content-length") && !strings.Contains(strings.ToLower(head), "transfer-encoding") {
			lines += fmt.Sprintf("\r\nContent-Length: %d", len(body))
		}
		wire = lines + "\r\n\r\n" + body
	}
	conn, err := net.Dial("tcp", addr)
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	_ = conn.SetDeadline(time.Now().Add(5 * time.Second))
	go func() { _, _ = io.WriteString(conn, wire) }()

	var raw bytes.Buffer
	method, _, _ := strings.Cut(request, " ")
	resp, err := http.ReadResponse(bufio.NewReader(io.TeeReader(conn, &raw)), &http.Request{Method: method})
	if err != nil {
		t.Fatalf("%s: %v (%q)", name, err, raw.String())
	}
	body, _ := io.ReadAll(resp.Body)
	head, _, _ := strings.Cut(raw.String(), "\r\n\r\n")
	head = strings.ReplaceAll(head, "\r\n", "\n")
	head = reHTTPDate.ReplaceAllString(head, "Date: <date>")
	head = reHTTPSession.ReplaceAllString(head, "X-Abeds-Session: <session>")
	x := rawExchange{Name: name, Request: request, Head: head}
	if !utf8.ValidString(request) {
		x.Request, x.RequestHex = "", hex.EncodeToString([]byte(request))
	}
	if resp.Header.Get("Content-Encoding") == "gzip" {
		x.Coding = "gzip"
		zr, err := gzip.NewReader(bytes.NewReader(body))
		if err != nil {
			t.Fatal(err)
		}
		if body, err = io.ReadAll(zr); err != nil {
			t.Fatal(err)
		}
	}
	if !utf8.Valid(body) {
		x.Coding, x.Body = "hex", hex.EncodeToString(body)
		return x
	}
	s := strings.NewReplacer(in, "2099-03-01", out, "2099-03-03").Replace(string(body))
	s = reMillis.ReplaceAllString(s, `"$1":0`)
	s = reDateTime.ReplaceAllString(s, `$1"2026-11-01T10:00:00Z"`)
	s = reSkew.ReplaceAllString(s, "${1}7")
	x.Body = reSecret.ReplaceAllString(s, "whsec_x")
	return x
}

func TestParityV1HTTP(t *testing.T) {
	dir := goldenDir(t)
	exp, jp := expediaJuniper(nil)
	f := newStreamFixture(t, streamCatalogue(), exp, jp)
	f.s.contentSvc = content.NewWithStore(parityContent{})
	f.s.hookSvc = partnerhooks.NewService(&parityHooks{}, nil)
	f.s.shopSvc.SetFXTable(fx.NewTable(map[string]float64{"USD": 1, "SAR": 3.75, "EUR": 0.92, "IRR": 1e6, "BTC": 0.0000009}))
	addr := strings.TrimPrefix(f.srv.URL, "http://")

	const host = "\nHost: api.example"
	const live = host + "\nAuthorization: {LIVE}"
	const test = host + "\nAuthorization: {TEST}"
	get := func(target string) string { return "GET " + target + " HTTP/1.1" + live + "\n\n" }
	send := func(method, target, body string) string {
		return method + " " + target + " HTTP/1.1" + live + "\nContent-Type: application/json\n\n" + body
	}
	body := `{"property_ids":["H1","H2"],"checkin":"2099-03-01","checkout":"2099-03-03","occupancy":2}`
	location := `{"destination":"Dubai","checkin":"2099-03-01","checkout":"2099-03-03","occupancy":2}`

	answers := [][2]string{
		{"health", "GET /client/v1/health HTTP/1.1" + host + "\n\n"},
		{"stats", get("/client/v1/stats")},
		{"fx_rates", get("/client/v1/fx-rates")},
		{"property_list", get("/client/v1/content/properties?limit=2")},
		{"property_list_empty", get("/client/v1/content/properties?q=none")},
		{"property", get("/client/v1/content/properties/P1")},
		{"property_missing", get("/client/v1/content/properties/nope%3Cb%3E")},
		{"room_list", get("/client/v1/content/properties/P1/rooms")},
		{"property_raw", get("/client/v1/content/properties/P1/raw")},
		{"region_list", get("/client/v1/geography/regions")},
		{"region", get("/client/v1/geography/regions/R1?include=polygon,property_ids,ancestors")},
		{"region_plain", get("/client/v1/geography/regions/R1")},
		{"autocomplete", get("/client/v1/geography/autocomplete?q=riy")},
		{"search_by_property", send("POST", "/client/v1/search/by-property", body)},
		{"search_by_location", send("POST", "/client/v1/search/by-location", location)},
		{"legacy_search", send("POST", "/api/v1/search", body)},
		{"legacy_search_get", get("/api/v1/search?destination=Dubai&checkin=2099-03-01&checkout=2099-03-03&occupancy=2")},
		{"search_stream_refused", send("POST", "/client/v1/search/by-property/stream", location)},
		{"test_booking", "GET /client/v1/bookings/TEST-1 HTTP/1.1" + test + "\n\n"},
		{"test_notices", "GET /client/v1/bookings/TEST-1/notifications HTTP/1.1" + test + "\n\n"},
		{"test_messages", "GET /client/v1/bookings/TEST-1/messages HTTP/1.1" + test + "\n\n"},
		{"test_message_sent", "POST /client/v1/bookings/TEST-1/messages HTTP/1.1" + test + "\n\n" + `{"message_text":"late <arrival> & crib","category":"general"}`},
		{"test_changes", "GET /client/v1/bookings/TEST-1/changes HTTP/1.1" + test + "\n\n"},
		{"test_change_requests", "GET /client/v1/bookings/TEST-1/change-requests HTTP/1.1" + test + "\n\n"},
		{"test_cancel_penalties", "GET /client/v1/bookings/TEST-1/cancel-penalties HTTP/1.1" + test + "\n\n"},
		{"test_cancel", "DELETE /client/v1/bookings/TEST-1?reason=x HTTP/1.1" + test + "\n\n"},
		{"webhook_missing", get("/client/v1/webhooks/subscription")},
		{"webhook_put", send("PUT", "/client/v1/webhooks/subscription", `{"url":"https://93.184.216.34/hook","events":["booking.created"]}`)},
		{"webhook_put_again", send("PUT", "/client/v1/webhooks/subscription", `{"url":"https://93.184.216.34/hook"}`)},
		{"webhook_put_bad_event", send("PUT", "/client/v1/webhooks/subscription", `{"url":"https://93.184.216.34/hook","events":["nope"]}`)},
		{"webhook_get", get("/client/v1/webhooks/subscription")},
		{"webhook_rotate", send("POST", "/client/v1/webhooks/subscription/rotate-secret", "")},
		{"webhook_deliveries", get("/client/v1/webhooks/deliveries")},
		{"webhook_deliveries_bad", get("/client/v1/webhooks/deliveries?limit=900")},
		{"webhook_redeliver", send("POST", "/client/v1/webhooks/deliveries/7/redeliver", "")},
		{"webhook_redeliver_missing", send("POST", "/client/v1/webhooks/deliveries/8/redeliver", "")},
		{"webhook_redeliver_not_a_number", send("POST", "/client/v1/webhooks/deliveries/x/redeliver", "")},
		{"webhook_delete", send("DELETE", "/client/v1/webhooks/subscription", "")},
		{"no_credential", "GET /client/v1/stats HTTP/1.1" + host + "\n\n"},
		{"bad_credential", "GET /client/v1/stats HTTP/1.1" + host + "\nAuthorization: Bearer x\n\n"},
		{"wrong_signature", "GET /client/v1/stats HTTP/1.1" + host + "\nAuthorization: ABEDS apikey=live_key,signature=00,timestamp=1\n\n"},
		{"module_not_bought", "GET /client/v1/bookings HTTP/1.1" + host + "\nAuthorization: {CONTENT}\n\n"},
	}

	put := "/client/v1/webhooks/subscription"
	quote := "/client/v1/bookings/quote"
	behaviour := [][2]string{
		{"unknown_path_client", get("/client/v1/nope")},
		{"unknown_path_client_no_credential", "GET /client/v1/nope HTTP/1.1" + host + "\n\n"},
		{"unknown_path_api", get("/api/v1/nope")},
		{"unknown_path_post", send("POST", "/client/v1/nope", "{}")},
		{"unknown_path_echo", get("/client/v1/%3Cb%3E%20%26%22%E2%80%A8")},
		{"client_root", get("/client/v1")},
		{"client_root_slash", get("/client/v1/")},
		{"wrong_method_post_on_get", send("POST", "/client/v1/stats", "{}")},
		{"wrong_method_get_on_post", get("/client/v1/search/by-property")},
		{"get_on_post_route_that_is_also_a_param", "GET " + quote + " HTTP/1.1" + test + "\n\n"},
		{"wrong_method_patch", send("PATCH", "/client/v1/bookings/IT-1", "{}")},
		{"wrong_method_delete_collection", send("DELETE", "/client/v1/bookings", "")},
		{"wrong_method_unknown_verb", get("/client/v1/stats")[:0] + "BREW /client/v1/stats HTTP/1.1" + live + "\n\n"},
		{"trailing_slash", get("/client/v1/stats/")},
		{"trailing_slash_param", get("/client/v1/content/properties/P1/")},
		{"empty_param", get("/client/v1/content/properties//rooms")},
		{"double_slash_start", get("//client/v1/stats?a=1&b=%20")},
		{"double_slash_middle", get("/client//v1/stats")},
		{"double_slash_post", send("POST", "/client/v1//bookings/quote", "{}")},
		{"double_slash_unknown", get("/client//v1/nope")},
		{"dot_segment", get("/client/v1/./stats")},
		{"dot_dot_segment", get("/client/v1/x/../stats")},
		{"encoded_slash", get("/client/v1/content/properties/A%2FB")},
		{"encoded_dot_dot", get("/client/v1/x/%2e%2e/stats")},
		{"encoded_letter", get("/client/v1/st%61ts")},
		{"upper_case_path", get("/client/V1/stats")},
		{"path_bad_escape", get("/client/v1/content/properties/%zz")},
		{"path_bad_utf8", get("/client/v1/content/properties/a%FFb")},
		{"path_nul", get("/client/v1/content/properties/a%00b")},
		{"path_plus", get("/client/v1/content/properties/a+b")},
		{"path_space_escape", get("/client/v1/content/properties/a%20b")},
		{"path_unescaped_utf8", get("/client/v1/content/properties/é")},
		{"absolute_target", "GET http://other.example/client/v1/stats HTTP/1.1" + live + "\n\n"},
		{"query_semicolon", get("/client/v1/content/properties?q=none;x=1")},
		{"query_bad_escape", get("/client/v1/content/properties?q=%zz&limit=3")},
		{"query_repeated", get("/client/v1/content/properties?limit=3&limit=4&offset=x")},
		{"query_unknown", get("/client/v1/content/properties?limit=abc&nope=1&star_min=x")},
		{"query_number_forms", get("/client/v1/content/properties?limit=%2B7&offset=0x10")},
		{"query_offset_over_cap", get("/client/v1/content/properties?offset=99999999")},
		{"head_health", "HEAD /client/v1/health HTTP/1.1" + host + "\n\n"},
		{"head_stats", "HEAD /client/v1/stats HTTP/1.1" + live + "\n\n"},
		{"head_no_credential", "HEAD /client/v1/stats HTTP/1.1" + host + "\n\n"},
		{"head_large", "HEAD /client/v1/content/properties/P1 HTTP/1.1" + live + "\n\n"},
		{"head_on_post_route", "HEAD /client/v1/search/by-property HTTP/1.1" + live + "\n\n"},
		{"head_unknown", "HEAD /client/v1/nope HTTP/1.1" + host + "\n\n"},
		{"options_known", "OPTIONS " + quote + " HTTP/1.1" + host + "\nOrigin: https://x.example\nAccess-Control-Request-Method: POST\n\n"},
		{"options_unknown", "OPTIONS /client/v1/nope HTTP/1.1" + host + "\n\n"},
		{"options_outside", "OPTIONS /health HTTP/1.1" + host + "\n\n"},
		{"body_too_large", send("PUT", put, "{1MiB+1}")},
		{"body_too_large_session", send("POST", quote, "{1MiB+1}")},
		{"body_too_large_search", send("POST", "/client/v1/search/by-property", "{1MiB+1}")},
		{"body_at_limit", send("PUT", put, "{1MiB}")},
		{"body_empty", "PUT " + put + " HTTP/1.1" + live + "\nContent-Length: 0\n\n"},
		{"body_absent", "PUT " + put + " HTTP/1.1" + live + "\n\n"},
		{"body_blank", send("PUT", put, " \n\t ")},
		{"body_empty_search", "POST /client/v1/search/by-property HTTP/1.1" + live + "\nContent-Length: 0\n\n"},
		{"body_null", send("PUT", put, "null")},
		{"body_not_json", send("PUT", put, "url=https://x.example")},
		{"body_cut", send("PUT", put, `{"url":"https://x`)},
		{"body_wrong_type", send("PUT", put, `{"url":5}`)},
		{"body_array", send("PUT", put, `[]`)},
		{"body_trailing", send("PUT", put, `{"url":"x"} {}`)},
		{"body_html_character", send("PUT", put, `<xml/>`)},
		{"body_unknown_field", send("PUT", put, `{"url":"https://93.184.216.34/hook","nope":{"x":1}}`)},
		{"body_duplicate_key", send("PUT", put, `{"url":"ftp://a","url":"https://93.184.216.34/second"}`)},
		{"body_other_case", send("PUT", put, `{"URL":"https://93.184.216.34/upper","EVENTS":["booking.created"]}`)},
		{"body_bad_utf8", send("PUT", put, "{\"url\":\"https://93.184.216.34/hook\",\"events\":[\"a\xffb\"]}")},
		{"body_lone_surrogate", send("PUT", put, `{"url":"https://93.184.216.34/hook","events":["a\ud800b"]}`)},
		{"body_without_content_type", "PUT " + put + " HTTP/1.1" + live + "\n\n" + `{"url":"https://93.184.216.34/hook"}`},
		{"body_form_content_type", "PUT " + put + " HTTP/1.1" + live + "\nContent-Type: application/x-www-form-urlencoded\n\n" + `{"url":"https://93.184.216.34/hook"}`},
		{"body_chunked", "PUT " + put + " HTTP/1.1" + live + "\nTransfer-Encoding: chunked\n\n" + "24\r\n{\"url\":\"https://93.184.216.34/hook\"}\r\n0\r\n\r\n"},
		{"body_on_get", "GET /client/v1/stats HTTP/1.1" + live + "\n\n{"},
		{"body_gzipped_request", "PUT " + put + " HTTP/1.1" + live + "\nContent-Encoding: gzip\n\n" + "\x1f\x8b\x08"},
		{"gzip_small", "GET /client/v1/stats HTTP/1.1" + live + "\nAccept-Encoding: gzip\n\n"},
		{"gzip_large", "GET /client/v1/content/properties/P1 HTTP/1.1" + live + "\nAccept-Encoding: gzip\n\n"},
		{"gzip_large_upper_case", "GET /client/v1/content/properties/P1 HTTP/1.1" + live + "\nAccept-Encoding: br, GZIP\n\n"},
		{"gzip_refused_with_q0", "GET /client/v1/content/properties/P1 HTTP/1.1" + live + "\nAccept-Encoding: gzip;q=0\n\n"},
		{"gzip_star", "GET /client/v1/content/properties/P1 HTTP/1.1" + live + "\nAccept-Encoding: *\n\n"},
		{"gzip_only_br", "GET /client/v1/content/properties/P1 HTTP/1.1" + live + "\nAccept-Encoding: br, zstd, deflate\n\n"},
		{"gzip_second_header_line", "GET /client/v1/content/properties/P1 HTTP/1.1" + live + "\nAccept-Encoding: br\nAccept-Encoding: gzip\n\n"},
		{"gzip_stream", "POST /client/v1/search/by-property/stream HTTP/1.1" + live + "\nAccept-Encoding: gzip\n\n" + body},
		{"gzip_search", "POST /client/v1/search/by-property HTTP/1.1" + live + "\nAccept-Encoding: gzip\n\n" + body},
		{"lower_case_request_headers", "GET /client/v1/stats HTTP/1.1\nhost: api.example\nauthorization: {LIVE}\n\n"},
		{"http_1_0", "GET /client/v1/stats HTTP/1.0" + live + "\n\n"},
		{"connection_close", "GET /client/v1/stats HTTP/1.1" + live + "\nConnection: close\n\n"},
		{"expect_continue", "PUT " + put + " HTTP/1.1" + live + "\nExpect: 100-continue\nContent-Length: 0\n\n"},
		{"no_host", "GET /client/v1/stats HTTP/1.1\nAuthorization: {LIVE}\n\n"},
		{"bad_request_line", "GET /client/v1/stats\n\n"},
		{"bad_header", "GET /client/v1/stats HTTP/1.1" + host + "\nbad header\n\n"},
		{"both_lengths", "PUT " + put + " HTTP/1.1" + live + "\nContent-Length: 5\nTransfer-Encoding: chunked\n\n0\r\n\r\n"},
		{"unknown_transfer_encoding", "PUT " + put + " HTTP/1.1" + live + "\nTransfer-Encoding: gzip\n\n"},
		{"header_too_large", "GET /client/v1/stats HTTP/1.1" + live + "\nX-Pad: {1MiB+1}\n\n"},
		{"session_header", "GET /client/v1/stats HTTP/1.1" + live + "\nX-Abeds-Session: nope\n\n"},
	}

	// The second supplier answers late, so a stream has two events.
	late := func(store search.CandidateStore, name string) rawExchange {
		gate := make(chan struct{})
		time.AfterFunc(200*time.Millisecond, func() { close(gate) })
		exp, jp := expediaJuniper(gate)
		f := newStreamFixture(t, store, exp, jp)
		return exchange(t, strings.TrimPrefix(f.srv.URL, "http://"), name, send("POST", "/client/v1/search/by-property/stream", body))
	}
	streams := []rawExchange{
		late(streamCatalogue(), "search_stream"),
		late(&failingRooms{fakeSearchCandidateStore: streamCatalogue(), n: 2}, "search_stream_failed"),
	}

	record := func(list [][2]string, name string, more ...rawExchange) {
		var lines bytes.Buffer
		for _, c := range list {
			more = append(more, exchange(t, addr, c[0], c[1]))
		}
		for _, x := range more {
			b, err := json.Marshal(x)
			if err != nil {
				t.Fatal(err)
			}
			lines.Write(append(b, '\n'))
		}
		writeGolden(t, dir, name, lines.Bytes())
	}
	record(answers, "http_answers.jsonl", streams...)
	record(behaviour, "http_behaviour.jsonl")
}
