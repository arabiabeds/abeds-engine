package server

// Random instances of every partner API v1 answer type: a neutral rendering of
// the value beside the exact bytes writeJSON sends for it. The Rust service
// reads the first and must write the second.
//
//	V1_GOLDEN_DIR=... go test ./internal/server -run TestParityV1Answers

import (
	"bytes"
	"compress/gzip"
	"encoding/json"
	"fmt"
	"math"
	"math/rand/v2"
	"net/http/httptest"
	"os"
	"path/filepath"
	"reflect"
	"sort"
	"strings"
	"testing"
	"unicode/utf16"

	"abeds/internal/apierr"
	"abeds/internal/booking"
	"abeds/internal/content"
	"abeds/internal/db"
	"abeds/internal/model"
	"abeds/internal/partnerhooks"
	"abeds/internal/search"
)

func goldenDir(t *testing.T) string {
	t.Helper()
	dir := os.Getenv("V1_GOLDEN_DIR")
	if dir == "" {
		t.Skip("V1_GOLDEN_DIR not set")
	}
	return dir
}

func writeGolden(t *testing.T, dir, name string, body []byte) {
	t.Helper()
	path := filepath.Join(dir, name)
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if strings.HasSuffix(name, ".gz") {
		var b bytes.Buffer
		w, _ := gzip.NewWriterLevel(&b, gzip.BestCompression)
		_, _ = w.Write(body)
		_ = w.Close()
		body = b.Bytes()
	}
	if err := os.WriteFile(path, body, 0o644); err != nil {
		t.Fatal(err)
	}
}

// ---------------------------------------------------------------------------
// The neutral rendering: JSON, but nothing like encoding/json's. Keys are
// sorted, no field is ever left out, strings are pure ASCII and floats carry 17
// digits and an exponent, so a reader cannot pass by copying.
// ---------------------------------------------------------------------------

func neutralString(s string) string {
	var b strings.Builder
	b.WriteByte('"')
	for _, r := range s {
		if r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' || r >= '0' && r <= '9' || r == ' ' || r == '_' || r == '-' || r == ':' || r == '.' {
			b.WriteRune(r)
			continue
		}
		for _, u := range utf16.Encode([]rune{r}) {
			fmt.Fprintf(&b, `\u%04X`, u)
		}
	}
	b.WriteByte('"')
	return b.String()
}

var rawMessageType = reflect.TypeFor[json.RawMessage]()

func neutral(b *bytes.Buffer, v reflect.Value) {
	if v.IsValid() && v.Type() == rawMessageType {
		if v.Len() == 0 {
			b.WriteString("null")
		} else {
			b.Write(v.Bytes())
		}
		return
	}
	switch v.Kind() {
	case reflect.Invalid:
		b.WriteString("null")
	case reflect.Pointer, reflect.Interface:
		if v.IsNil() {
			b.WriteString("null")
		} else {
			neutral(b, v.Elem())
		}
	case reflect.Bool:
		fmt.Fprint(b, v.Bool())
	case reflect.Int, reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64:
		fmt.Fprint(b, v.Int())
	case reflect.Float64:
		fmt.Fprintf(b, "%.17E", v.Float())
	case reflect.String:
		b.WriteString(neutralString(v.String()))
	case reflect.Slice:
		b.WriteByte('[')
		for i := range v.Len() {
			if i > 0 {
				b.WriteByte(',')
			}
			neutral(b, v.Index(i))
		}
		b.WriteByte(']')
	case reflect.Map:
		keys := v.MapKeys()
		sort.Slice(keys, func(i, j int) bool { return keys[i].String() > keys[j].String() })
		b.WriteByte('{')
		for i, k := range keys {
			if i > 0 {
				b.WriteByte(',')
			}
			b.WriteString(neutralString(k.String()) + ":")
			neutral(b, v.MapIndex(k))
		}
		b.WriteByte('}')
	case reflect.Struct:
		fields := map[string]reflect.Value{}
		neutralFields(v, fields)
		names := make([]string, 0, len(fields))
		for n := range fields {
			names = append(names, n)
		}
		sort.Strings(names)
		b.WriteByte('{')
		for i, n := range names {
			if i > 0 {
				b.WriteByte(',')
			}
			b.WriteString(neutralString(n) + ":")
			neutral(b, fields[n])
		}
		b.WriteByte('}')
	default:
		panic("neutral: " + v.Type().String())
	}
}

func neutralFields(v reflect.Value, out map[string]reflect.Value) {
	for i := range v.NumField() {
		f := v.Type().Field(i)
		if f.Anonymous && f.Tag.Get("json") == "" {
			neutralFields(v.Field(i), out)
			continue
		}
		name, _, _ := strings.Cut(f.Tag.Get("json"), ",")
		if name == "-" || !f.IsExported() {
			continue
		}
		out[name] = v.Field(i)
	}
}

// ---------------------------------------------------------------------------
// The filler
// ---------------------------------------------------------------------------

var nastyStrings = []string{
	"", "", "", "USD", "H0000000001", "2099-03-01", "2026-11-01T10:00:00Z",
	"Tom & Jerry's <Bed> \"Suite\"", "a\\b/c", "tab\tnl\ncr\rbs\bff\f", "\x00\x01\x1f\x7f\u0080", "line\u2028para\u2029end",
	"فندق الرياض", "İstanbul Şişli Çığ", "🏨👨‍👩‍👧 family", "\ufffd\ufeff", "null", "<script>alert(1)</script>",
	"e\u0301 é", "日本語", "100%", "&amp;", "\U0010ffff\ue000", " lead and trail ",
}

var nastyFloats = []float64{
	0, 0, math.Copysign(0, -1), 0.1 + 0.2, 1, 100, 1234567, 1e20, 999999999999999868928, 1e21, 1.5e21, 1e22, -1e21, 1e-5, 1e-6, 9.999999e-7,
	1e-7, 1.234e-9, 1e-10, 1e-100, 1e100, 5e-324, math.MaxFloat64, 1.0 / 3, 2.675, 300.05, 119.99, -50.5, 9007199254740993, 123456789.12,
}

// rawDocuments are stored JSON documents as they come back from the database:
// jsonb text (a space after ':' and ',') and documents with everything
// encoding/json's compaction touches or must leave alone.
var rawDocuments = []string{
	`{}`, `[]`, `"x"`, `0`, `{"a": 1, "b": [1.50, 2E5, -0, 1e-9], "c": null}`,
	`{ "html" : "<b>&amp;</b>" , "esc" : "\u003c\/\u00e9\ud83c\udfe8\"\\" }`,
	"{\n\t\"sep\": \"\u2028\u2029\",\r\n \"text\": \"فندق İ 🏨\"\n}",
	`{"z": 1, "a": {"nested": [ [ ], { } ]}, "big": 12345678901234567890.123}`,
	`{"type": "MultiPolygon", "coordinates": [[[[46.6753, 24.7136], [46.70, 24.80]]]]}`,
}

type filler struct{ r *rand.Rand }

func newFiller(seed uint64) filler { return filler{rand.New(rand.NewPCG(seed, 42))} }

func (f filler) text() string {
	if f.r.IntN(12) > 0 {
		return nastyStrings[f.r.IntN(len(nastyStrings))]
	}
	alphabet := []rune("abcXYZ019 <>&\"\\/\u2028\u0007ığüşéعر🏨\u00a0'")
	out := make([]rune, f.r.IntN(12))
	for i := range out {
		out[i] = alphabet[f.r.IntN(len(alphabet))]
	}
	return string(out)
}

func (f filler) float() float64 {
	switch f.r.IntN(12) {
	case 0, 1, 2:
		return nastyFloats[f.r.IntN(len(nastyFloats))]
	case 3:
		for {
			if v := math.Float64frombits(f.r.Uint64()); !math.IsNaN(v) && !math.IsInf(v, 0) {
				return v
			}
		}
	default:
		return float64(f.r.IntN(200_00)) / 100
	}
}

func (f filler) integer() int64 {
	switch f.r.IntN(8) {
	case 0:
		return []int64{math.MaxInt64, math.MinInt64, -1, 1 << 53, 1<<53 + 1}[f.r.IntN(5)]
	case 1, 2:
		return 0
	default:
		return int64(f.r.IntN(100000))
	}
}

func (f filler) document() string { return rawDocuments[f.r.IntN(len(rawDocuments))] }

// anyValue is a value of the free-form maps (error details, policies, fees).
func (f filler) anyValue(depth int) any {
	n := 8
	if depth <= 0 {
		n = 5
	}
	switch f.r.IntN(n) {
	case 0:
		return f.text()
	case 1:
		return f.float()
	case 2:
		return f.r.IntN(2) == 0
	case 3:
		return nil
	case 4:
		return []string{f.text(), f.text()}
	case 5:
		out := make([]any, f.r.IntN(3))
		for i := range out {
			out[i] = f.anyValue(depth - 1)
		}
		return out
	default:
		return f.anyMap(depth - 1)
	}
}

func (f filler) anyMap(depth int) map[string]any {
	out := map[string]any{}
	for range f.r.IntN(5) {
		key := f.text()
		if f.r.IntN(2) == 0 {
			key = []string{"reason", "retry_after_sec", "Z", "a", "aa", "a-b", "a_b", "é", "1", "10", "2"}[f.r.IntN(11)]
		}
		out[key] = f.anyValue(depth)
	}
	return out
}

func (f filler) fill(v reflect.Value) {
	if v.Type() == rawMessageType {
		if f.r.IntN(4) > 0 {
			v.SetBytes([]byte(f.document()))
		}
		return
	}
	switch v.Kind() {
	case reflect.Pointer:
		if f.r.IntN(3) > 0 {
			v.Set(reflect.New(v.Type().Elem()))
			f.fill(v.Elem())
		}
	case reflect.Bool:
		v.SetBool(f.r.IntN(2) == 0)
	case reflect.Int, reflect.Int64:
		v.SetInt(f.integer())
	case reflect.Int16:
		v.SetInt(int64(int16(f.integer())))
	case reflect.Float64:
		v.SetFloat(f.float())
	case reflect.String:
		v.SetString(f.text())
	case reflect.Slice:
		n := f.r.IntN(4)
		if n == 3 {
			n = f.r.IntN(3)
		}
		v.Set(reflect.MakeSlice(v.Type(), n, n))
		for i := range n {
			f.fill(v.Index(i))
		}
	case reflect.Map:
		if m := reflect.ValueOf(f.anyMap(2)); m.Type().AssignableTo(v.Type()) {
			v.Set(m)
		}
	case reflect.Interface:
		// Region.Polygon and Region.Ancestors: the stored document or nothing.
		if f.r.IntN(2) == 0 {
			v.Set(reflect.ValueOf(json.RawMessage(f.document())))
		}
	case reflect.Struct:
		for i := range v.NumField() {
			sf := v.Type().Field(i)
			if !sf.IsExported() || sf.Tag.Get("json") == "-" {
				continue
			}
			f.fill(v.Field(i))
			// A nil and an empty list are one thing under omitempty; every
			// other list of a v1 answer is built with make or a literal and is
			// never nil.
			if sf.Type.Kind() == reflect.Slice && sf.Type != rawMessageType && strings.Contains(sf.Tag.Get("json"), ",omitempty") &&
				v.Field(i).Len() == 0 && f.r.IntN(2) == 0 {
				v.Field(i).SetZero()
			}
		}
	default:
		panic("fill: " + v.Type().String())
	}
}

// partnerView applies what the handlers do to an answer before it is written.
func partnerView(v any) {
	switch a := v.(type) {
	case *apierr.Error:
		a.Code = apierr.CodeConflict // a closed list; its codes are in the handler goldens
	case *search.Response:
		a.SearchRun, a.ActAs = nil, nil // portal sessions only
		search.StripSupplierVisibility(a)
		search.UseOfferHandles(a)
		search.HideMemberProperties(a)
	case *search.ClientResponse:
		a.Facets.Suppliers = nil // cleared by the best-rate-only search
	case *search.ClientSearchStreamEvent:
		if a.Summary != nil {
			a.Summary.Facets.Suppliers = nil
		}
	case *model.Booking:
		a.Lines = nil // back-office read only
	case *booking.CreateResponse:
		partnerBooking(a.Booking)
	case *booking.UpdateResponse:
		partnerBooking(a.Booking)
	case *booking.ChangeResponse:
		partnerBooking(a.NewBooking)
		partnerBooking(a.OldBooking)
	case *booking.ListResponse:
		for i := range a.Bookings {
			a.Bookings[i].Lines = nil
		}
	}
}

func partnerBooking(b *model.Booking) {
	if b != nil {
		b.Lines = nil
	}
}

func TestParityV1Answers(t *testing.T) {
	dir := goldenDir(t)
	answers := []struct {
		name string
		n    int
		zero any
	}{
		{"error", 400, apierr.Error{}},
		{"stats", 200, db.Stats{}},
		{"property_list", 200, content.PropertyListResponse{}},
		{"property", 200, model.PropertyDetail{}},
		{"room_list", 200, content.RoomListResponse{}},
		{"region_list", 200, content.RegionListResponse{}},
		{"region", 300, model.Region{}},
		{"autocomplete", 200, content.AutocompleteResponse{}},
		{"search", 200, search.ClientResponse{}},
		{"search_event", 150, search.ClientSearchStreamEvent{}},
		{"legacy_search", 200, search.Response{}},
		{"quote", 200, booking.QuoteResponse{}},
		{"booking", 200, model.Booking{}},
		{"booking_created", 200, booking.CreateResponse{}},
		{"booking_list", 150, booking.ListResponse{}},
		{"booking_updated", 200, booking.UpdateResponse{}},
		{"booking_cancelled", 200, booking.CancelResponse{}},
		{"cancel_penalties", 200, booking.CancelPenaltiesResponse{}},
		{"property_notices", 200, booking.PropertyNotificationsResponse{}},
		{"change_preview", 200, booking.ChangePreviewResponse{}},
		{"change", 150, booking.ChangeResponse{}},
		{"change_list", 200, booking.ListChangesResponse{}},
		{"change_requested", 200, booking.ChangeRequestResponse{}},
		{"change_request_list", 200, booking.ListChangeRequestsResponse{}},
		{"change_request", 200, model.BookingChangeRequest{}},
		{"message_list", 200, booking.MessagesResponse{}},
		{"message_sent", 200, booking.SendMessageResponse{}},
		{"notification_list", 200, booking.NotificationsListResponse{}},
		{"notification_simulated", 200, booking.PushNotificationResponse{}},
		{"webhook_subscription", 200, partnerhooks.SubscriptionResponse{}},
		{"webhook_unsubscribed", 2, partnerhooks.DeleteResponse{}},
		{"webhook_delivery", 200, partnerhooks.DeliveryResponse{}},
		{"webhook_delivery_list", 200, partnerhooks.DeliveryList{}},
		{"webhook_event", 200, db.PartnerEventEnvelope{}},
	}
	for i, a := range answers {
		f := newFiller(uint64(i + 1))
		var lines bytes.Buffer
		enc := json.NewEncoder(&lines)
		enc.SetEscapeHTML(false)
		for range a.n {
			v := reflect.New(reflect.TypeOf(a.zero))
			f.fill(v.Elem())
			partnerView(v.Interface())
			var in bytes.Buffer
			neutral(&in, v.Elem())
			rec := httptest.NewRecorder()
			if e, ok := v.Interface().(*apierr.Error); ok {
				apierr.Write(rec, e)
			} else {
				writeJSON(rec, 200, v.Interface())
			}
			if rec.Body.Len() == 0 {
				t.Fatalf("%s: encoding failed", a.name)
			}
			if a.name == "webhook_event" { // json.Marshal: no trailing newline
				rec.Body.Truncate(rec.Body.Len() - 1)
			}
			// The input goes in as text: RawMessage would be compacted.
			if err := enc.Encode([2]string{in.String(), rec.Body.String()}); err != nil {
				t.Fatal(err)
			}
		}
		writeGolden(t, dir, "answers/"+a.name+".jsonl.gz", lines.Bytes())
	}
}
