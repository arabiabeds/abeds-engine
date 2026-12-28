package server

// What encoding/json writes for single values (the serialiser's own goldens)
// and what it makes of a request body: the decoded value or its error text,
// which is part of a v1 answer ("request body is not valid JSON: " + err).

import (
	"bytes"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"hash/fnv"
	"math"
	"math/rand/v2"
	"reflect"
	"regexp"
	"sort"
	"strconv"
	"testing"
	"time"
	"unicode/utf8"

	"abeds/internal/booking"
	"abeds/internal/partnerhooks"
	"abeds/internal/search"
)

func encodeGo(t *testing.T, v any) string {
	t.Helper()
	var b bytes.Buffer
	if err := json.NewEncoder(&b).Encode(v); err != nil {
		t.Fatal(err)
	}
	return b.String()
}

func indentGolden(t *testing.T, v any) []byte {
	t.Helper()
	var b bytes.Buffer
	enc := json.NewEncoder(&b)
	enc.SetEscapeHTML(false)
	enc.SetIndent("", " ")
	if err := enc.Encode(v); err != nil {
		t.Fatal(err)
	}
	return b.Bytes()
}

// floatBits is a stream of float64 bit patterns both languages can produce:
// splitmix64, every second one a price in cents scaled by a small integer.
func floatBits(i uint64) uint64 {
	z := (i + 1) * 0x9e3779b97f4a7c15
	z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9
	z = (z ^ (z >> 27)) * 0x94d049bb133111eb
	z ^= z >> 31
	if i%2 == 0 {
		return z
	}
	return math.Float64bits(float64(z%100_000_00) / 100 * float64(z>>60+1) / 3)
}

func TestParityJSONValues(t *testing.T) {
	dir := goldenDir(t)
	type pair [2]string
	golden := struct {
		Strings     []pair `json:"strings"`
		Floats      []pair `json:"floats"`
		FloatStream struct {
			Count uint64 `json:"count"`
			FNV   string `json:"fnv1a64"`
		} `json:"float_stream"`
		Integers  []pair      `json:"integers"`
		Documents []pair      `json:"documents"`
		Anys      []pair      `json:"any"`
		Times     [][4]string `json:"times"`
		Keys      pair        `json:"keys"`
	}{}

	f := newFiller(7)
	texts := append([]string(nil), nastyStrings...)
	for c := rune(0); c < 0x100; c++ {
		texts = append(texts, string(c))
	}
	texts = append(texts, "\xff", "a\xc3", "\xed\xa0\x80", "ok\xf0\x9f\x8f", "\xffü\ufffd")
	for range 200 {
		texts = append(texts, f.text()+f.text())
	}
	for _, s := range texts {
		golden.Strings = append(golden.Strings, pair{hex.EncodeToString([]byte(s)), encodeGo(t, s)})
	}

	floats := append([]float64(nil), nastyFloats...)
	for e := -30; e <= 30; e++ {
		floats = append(floats, math.Pow(10, float64(e)), 1.5*math.Pow(10, float64(e)), math.Nextafter(math.Pow(10, float64(e)), 0))
	}
	for i := range uint64(500) {
		if v := math.Float64frombits(floatBits(i)); !math.IsNaN(v) && !math.IsInf(v, 0) {
			floats = append(floats, v)
		}
	}
	for _, v := range floats {
		golden.Floats = append(golden.Floats, pair{fmt.Sprintf("%016x", math.Float64bits(v)), encodeGo(t, v)})
	}
	h := fnv.New64a()
	golden.FloatStream.Count = 1_000_000
	for i := range golden.FloatStream.Count {
		v := math.Float64frombits(floatBits(i))
		if math.IsNaN(v) || math.IsInf(v, 0) {
			continue
		}
		b, err := json.Marshal(v)
		if err != nil {
			t.Fatal(err)
		}
		_, _ = h.Write(append(b, '\n'))
	}
	golden.FloatStream.FNV = fmt.Sprintf("%016x", h.Sum64())

	for _, v := range []int64{0, 1, -1, math.MaxInt64, math.MinInt64, 1 << 53, 1e15} {
		golden.Integers = append(golden.Integers, pair{fmt.Sprint(v), encodeGo(t, v)})
	}

	docs := append([]string{`null`, ` [ 1 , 2 ] `, `"\u2028 raw \/ \u003C"`, `{"b":1,"a":1,"b":2}`, `[1.0,1E+2,-0.0,1e400]`}, rawDocuments...)
	for _, d := range docs {
		golden.Documents = append(golden.Documents, pair{d, encodeGo(t, json.RawMessage(d))})
		var v any
		if json.Unmarshal([]byte(d), &v) == nil {
			golden.Anys = append(golden.Anys, pair{d, encodeGo(t, v)})
		}
	}
	for range 200 {
		v := f.anyMap(3)
		var in bytes.Buffer
		neutral(&in, reflect.ValueOf(v))
		golden.Anys = append(golden.Anys, pair{in.String(), encodeGo(t, v)})
	}

	for _, base := range []string{"2026-11-01T10:00:00Z", "0001-01-01T00:00:00Z", "1969-12-31T23:59:59Z", "9999-12-31T23:59:59Z", "2028-02-29T00:00:00Z"} {
		at, err := time.Parse(time.RFC3339, base)
		if err != nil {
			t.Fatal(err)
		}
		for _, nanos := range []int{0, 1, 10, 120000000, 123456000, 123456789, 999999999, 500} {
			for _, offset := range []int{0, 3 * 3600, -5*3600 - 1800, 5*3600 + 2700, 14 * 3600} {
				v := at.Add(time.Duration(nanos))
				local := v.In(time.FixedZone("x", offset))
				out, err := json.Marshal(local)
				if err != nil {
					continue // a year outside 0..9999
				}
				if local.Year() < 1 {
					continue
				}
				golden.Times = append(golden.Times, [4]string{
					fmt.Sprintf("%s.%09dZ", base[:19], nanos), strconv.Itoa(offset), string(out), local.UTC().Format(time.RFC3339),
				})
			}
		}
	}

	keys := map[string]int{"b": 1, "a": 2, "Z": 3, "é": 4, "aa": 5, "a-b": 6, "10": 7, "9": 8, "<k>": 9, "": 10, "🏨": 11, "\uffff": 12}
	var in bytes.Buffer
	neutral(&in, reflect.ValueOf(map[string]any{"b": 1, "a": 2, "Z": 3, "é": 4, "aa": 5, "a-b": 6, "10": 7, "9": 8, "<k>": 9, "": 10, "🏨": 11, "\uffff": 12}))
	golden.Keys = pair{in.String(), encodeGo(t, keys)}

	writeGolden(t, dir, "json_values.json", indentGolden(t, golden))
}

// ---------------------------------------------------------------------------
// Request bodies
// ---------------------------------------------------------------------------

var requestTypes = []struct {
	name string
	zero any
	good []string
}{
	{"QuoteRequest", booking.QuoteRequest{}, []string{
		`{"offer_id":"o","property_id":"H1","room_id":"R1","rate_id":"r","rate_ids":["a","b"],"checkin":"2099-04-01","checkout":"2099-04-03","occupancy":2,"currency":"USD"}`}},
	{"CreateRequest", booking.CreateRequest{}, []string{
		`{"hold_token":"h","guest":{"first_name":"Ada","last_name":"Lovelace","email":"a@b.c","phone":"1","address":{"line1":"x","city":"y","country_code":"SA"}},"rooms":[{"room_index":0,"guests":[{"first_name":"A","last_name":"B"}]},{"room_index":1}],"client_reference":"ref-1"}`}},
	{"UpdateRequest", booking.UpdateRequest{}, []string{`{"guest":{"first_name":"Ada","phone":null},"special_instructions":"late"}`}},
	{"ChangePreviewRequest", booking.ChangePreviewRequest{}, []string{`{"hold_token":"h","prebook_token":"p"}`}},
	{"ChangeRequest", booking.ChangeRequest{}, []string{`{"hold_token":"h","guest":{"first_name":"A"},"rooms":[],"special_instructions":""}`}},
	{"CreateChangeRequest", booking.CreateChangeRequest{}, []string{`{"type":"guest_name","guest":{"first_name":"A","last_name":"B"},"room_index":1,"message":"m"}`}},
	{"SendMessageRequest", booking.SendMessageRequest{}, []string{`{"message_text":"hi","category":"c","sender_type":"guest","sender_name":"A"}`}},
	{"SimulateRequest", booking.SimulateRequest{}, []string{`{"event_type":"e","itinerary_id":"i","status":"s"}`}},
	{"SubscriptionRequest", partnerhooks.SubscriptionRequest{}, []string{`{"url":"https://example.com/x","events":["booking.created"]}`}},
	{"SearchRequest", search.Request{}, []string{
		`{"checkin":"2099-04-01","checkout":"2099-04-03","occupancy":2,"children_ages":[4,7],"rooms":1,"occupancies":[{"adults":2,"children_ages":[3]}],"currency":"SAR","destination":"Dubai","property_ids":["H1"],"geo":{"latitude":24.7,"longitude":46.7,"radius_km":5},"bbox":{"south":1,"west":2,"north":3,"east":4},"filters":{"price_min":10.5,"star_max":null,"category":["a"],"refundable_only":true,"city":"x"},"sort":"price_asc","limit":10,"offset":0,"show_best_rate_only":false}`}},
}

var badBodies = []string{
	``, ` `, "\u00a0", "\ufeff{}", `null`, `[]`, `"x"`, `1`, `true`, `{}`, `{} `, `{}x`, `{}{}`, `{`, `[`, `{"a"`, `{"a":`, `{"a":1`, `{"a":1,`, `{"a":1,}`, `{a:1}`, `{'a':1}`,
	`{"a" 1}`, `{"a":1 "b"}`, `{"a":[1 2]}`, `{"a":[1,]}`, `{"a":tru}`, `{"a":trux}`, `{"a":txue}`, `{"a":trxe}`, `{"a":fxlse}`, `{"a":faxse}`, `{"a":falxe}`, `{"a":falsx}`,
	`{"a":nxll}`, `{"a":nuxl}`, `{"a":nulx}`, `{"a":True}`, `{"a":NaN}`, `{"a":-}`, `{"a":-x}`, `{"a":01}`, `{"a":1.}`, `{"a":1.x}`, `{"a":1e}`, `{"a":1e+}`, `{"a":1ex}`, `{"a":+1}`, `{"a":.5}`,
	"{\"a\":\"x\ny\"}", "{\"a\":\"x\ty\"}", "{\"a\":\"\x00\"}", `{"a":"\x"}`, `{"a":"\u12"}`, `{"a":"\u12g4"}`, `{"a":"\u1x34"}`, `{"a":"\uzzzz"}`, `{"a":"`, `{"a":"\`, `{"a":"\u`,
	"{\"a\":\xff}", "{\"a\":é}", `{"a":'x'}`, `{"a":\}`, `{"a":1}/`, `// c`, `{"a":1,"a"}`, `{,}`, `{"":1}`, "{\"a\":\x7f}", "{\"a\":\u2028}", `{"a":"}`, `{"a":1;}`, `]`, `}`, `:`, `,`,
}

// typedBodies hit the fields themselves; F is replaced by a field name.
func typedBodies(field string) []string {
	k := strconv.Quote(field)
	var out []string
	for _, v := range []string{`1`, `-1`, `1.0`, `1.5`, `1e2`, `-0`, `99999999999999999999`, `1e400`, `"1"`, `""`, `true`, `null`, `[]`, `{}`, `[1]`, `[1.5]`, `["a"]`, `["a",2]`, `[null]`, `[[]]`, `[{}]`, `[{"a":1},3]`,
		`{"first_name":1}`, `{"first_name":"A","last_name":[]}`, `{"FIRST_NAME":"up","address":{"city":3}}`, `{"latitude":"x"}`, `{"latitude":1,"longitude":2}`,
		`[{"room_index":"x"}]`, `[{"room_index":1,"guests":[{"first_name":2}]}]`, `[{"adults":"2"}]`, `[{"adults":1,"children_ages":["x"]}]`, `{"price_min":"x","category":"y"}`, `{"price_min":1,"refundable_only":"x"}`} {
		out = append(out, "{"+k+":"+v+"}")
	}
	return append(out,
		"{"+k+":\"a\","+k+":\"b\"}", "{"+k+":\"a\","+k+":null}", "{"+k+":[\"a\",\"b\"],"+k+":[\"c\"]}", "{"+k+":1,\"nope\":{\"x\":[1,2]},"+k+":2}",
		"{"+k+":{\"first_name\":\"A\",\"phone\":\"1\"},"+k+":{\"first_name\":\"B\"}}",
		"{"+k+":[{\"room_index\":3,\"guests\":[{\"first_name\":\"A\",\"title\":\"MR\"}]}],"+k+":[{\"guests\":[{\"first_name\":\"B\"}]}]}",
		"{"+strconv.Quote(string(bytes.ToUpper([]byte(field))))+":\"upper\"}", "{"+k+":\"exact\","+strconv.Quote(string(bytes.ToUpper([]byte(field))))+":\"upper\"}",
		"{"+k+":\"\\ud83c\\udfe8 \\ud800 \\ud800\\u0041 \\udc00 \\u0000 \\/\"}", "{"+k+":\"\xff\xc3 ok\"}",
		"{"+strconv.Quote(string(bytes.ReplaceAll([]byte(field), []byte("s"), []byte("ſ"))))+":\"long s\"}",
		"{"+strconv.Quote(string(bytes.ReplaceAll([]byte(field), []byte("k"), []byte("\u212a"))))+":\"kelvin\"}",
	)
}

func TestParityRequestBodies(t *testing.T) {
	dir := goldenDir(t)
	var lines bytes.Buffer
	enc := json.NewEncoder(&lines)
	enc.SetEscapeHTML(false)
	type row struct {
		Type string `json:"type"`
		// BodyHex: the body may hold bytes that are not UTF-8.
		Body  string `json:"body,omitempty"`
		Hex   string `json:"body_hex,omitempty"`
		Error string `json:"error,omitempty"`
		Value string `json:"value,omitempty"`
	}
	classes := map[string]int{}
	seen := map[string]bool{}
	add := func(name string, zero any, body []byte) {
		if seen[name+string(body)] {
			return
		}
		seen[name+string(body)] = true
		v := reflect.New(reflect.TypeOf(zero))
		r := row{Type: name}
		if utf8.Valid(body) {
			r.Body = string(body)
		} else {
			r.Hex = hex.EncodeToString(body)
		}
		if err := json.Unmarshal(body, v.Interface()); err != nil {
			r.Error = err.Error()
			classes[errorClass(r.Error)]++
		} else {
			var b bytes.Buffer
			neutral(&b, v.Elem())
			r.Value = b.String()
		}
		if err := enc.Encode(r); err != nil {
			t.Fatal(err)
		}
	}
	rng := rand.New(rand.NewPCG(11, 42))
	alphabet := []byte("{}[]:,\"\\/ \n0123456789+-.eEtrufalsn'x\x00\x1f\x7f\x80\xc3\xff")
	for _, rt := range requestTypes {
		for _, b := range badBodies {
			add(rt.name, rt.zero, []byte(b))
		}
		ty := reflect.TypeOf(rt.zero)
		for i := range ty.NumField() {
			f := ty.Field(i)
			name := regexp.MustCompile(`^[a-z_0-9]*`).FindString(f.Tag.Get("json"))
			if !f.IsExported() || name == "" {
				continue
			}
			for _, b := range typedBodies(name) {
				add(rt.name, rt.zero, []byte(b))
			}
		}
		for _, g := range rt.good {
			add(rt.name, rt.zero, []byte(g))
			for range 120 {
				b := []byte(g)
				for range 1 + rng.IntN(2) {
					at := rng.IntN(len(b))
					switch rng.IntN(4) {
					case 0:
						b = b[:at]
					case 1:
						b = append(b[:at:at], b[at+1:]...)
					case 2:
						b[at] = alphabet[rng.IntN(len(alphabet))]
					default:
						b = append(b[:at:at], append([]byte{alphabet[rng.IntN(len(alphabet))]}, b[at:]...)...)
					}
					if len(b) == 0 {
						break
					}
				}
				add(rt.name, rt.zero, b)
			}
		}
	}
	deep := bytes.Repeat([]byte("["), 10001)
	add("QuoteRequest", booking.QuoteRequest{}, deep)
	add("QuoteRequest", booking.QuoteRequest{}, append([]byte(`{"x":`), append(bytes.Repeat([]byte("["), 9999), append(bytes.Repeat([]byte("]"), 9999), '}')...)...))
	writeGolden(t, dir, "request_bodies.jsonl.gz", lines.Bytes())

	names := make([]string, 0, len(classes))
	for c := range classes {
		names = append(names, c)
	}
	sort.Strings(names)
	t.Logf("%d error classes", len(names))
	for _, c := range names {
		t.Logf("%5d  %s", classes[c], c)
	}
}

var (
	reChar  = regexp.MustCompile(`invalid character '(\\.[^']*|.|\\'|\\")'`)
	reField = regexp.MustCompile(`into Go struct field \S+ of type`)
	reNum   = regexp.MustCompile(`unmarshal number \S+ into`)
)

func errorClass(e string) string {
	e = reChar.ReplaceAllString(e, "invalid character <c>")
	e = reField.ReplaceAllString(e, "into Go struct field <S.f> of type")
	return reNum.ReplaceAllString(e, "unmarshal number <n> into")
}
