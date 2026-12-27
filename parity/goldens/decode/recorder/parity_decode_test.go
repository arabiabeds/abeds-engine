package decode

import (
	"compress/gzip"
	"encoding/json"
	"errors"
	"math/rand"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"testing"
)

// The struct of crates/foundation/tests/decode.rs, with one field of every kind.
type decoded struct {
	Text   string            `json:"text"`
	Flag   bool              `json:"isFlag"`
	Whole  int64             `json:"wholeNumber"`
	Small  uint8             `json:"small"`
	Price  float64           `json:"price"`
	ID     json.Number       `json:"id"`
	Maybe  *int64            `json:"maybe,omitempty"`
	Inner  decodedInner      `json:"inner"`
	Opt    *decodedInner     `json:"optional,omitempty"`
	Items  []decodedInner    `json:"items,omitempty"`
	Words  []string          `json:"words,omitempty"`
	Counts []int64           `json:"counts,omitempty"`
	Table  map[string]string `json:"table,omitempty"`
}

type decodedInner struct {
	Name   string  `json:"name"`
	Amount float64 `json:"amount"`
	Nights int64   `json:"nights"`
}

// decodeCase is a document, what Go reads of it and why Go calls it unreadable.
type decodeCase struct {
	Document string `json:"document"`
	Result   string `json:"result"`
	Error    string `json:"error,omitempty"`
}

// TestRecordDecode records what encoding/json makes of damaged documents.
func TestRecordDecode(t *testing.T) {
	dir := os.Getenv("DECODE_GOLDEN_DIR")
	if dir == "" {
		t.Skip("DECODE_GOLDEN_DIR is not set")
	}
	r := rand.New(rand.NewSource(1))
	inner := func() map[string]any {
		return map[string]any{"name": pick(r, "a", "", "Oda <Deniz> & \u2028", "مرحبا 😀"), "amount": json.Number(pick(r, "1", "1.10", "1e3", "-0.5", "0.1", "1e-7", "123456789.123")),
			"nights": json.Number(pick(r, "0", "3", "-4", "9223372036854775807")), "other": []any{map[string]any{"x": nil}}}
	}
	var cases []decodeCase
	record := func(raw string) {
		var v decoded
		err := json.Unmarshal([]byte(raw), &v)
		c := decodeCase{Document: raw, Result: encode(v)}
		if err != nil {
			c.Error = err.Error()
		}
		cases = append(cases, c)
	}
	for _, raw := range []string{"", " ", "null", "{}", "[]", "7", `"x"`, "true", "{", `{"text":"a"`, `{"text":"a"} x`, `{} {}`, " {} \n", `{"text":"a",}`,
		`{"text":"\ud83d"}`, `{"text":"\ud83d\ude00"}`, `{"text":"\ud83dx\ude00 \\ud83d"}`, `{"text":"\ude00\ud83d\ud83d\ude00"}`, "{\"text\":\"\xff\xc3\"}", "{\"text\":\"a\tb\"}",
		`{"TEXT":"a","Wholenumber":4,"ISFLAG":true}`, `{"te\u0078t":"a"}`, `{"wholeNumber":1.0}`, `{"wholeNumber":1e2}`, `{"wholeNumber":-0}`, `{"wholeNumber":9223372036854775808}`,
		`{"wholeNumber":-9223372036854775808}`, `{"small":255}`, `{"small":256}`, `{"small":-1}`, `{"price":-0}`, `{"price":-0.0}`, `{"price":12345678901234567890}`,
		`{"id":"12"}`, `{"id":""}`, `{"id":"x"}`, `{"id":1032480.2687413}`, `{"id":12345678901234567890.10}`, `{"id":1E5}`, `{"id":"1e5"}`, `{"id":true}`, `{"id":[]}`, `{"id":" 1"}`,
		`{"maybe":null}`, `{"maybe":"x"}`, `{"maybe":0}`, `{"optional":null}`, `{"optional":{}}`, `{"optional":[]}`, `{"items":null}`, `{"items":[null,{},1]}`, `{"counts":[1,"a",2.5,null,3]}`,
		`{"table":{"a":"b","A":"c","d":null,"e":5}}`, `{"table":[]}`, "\ufeff{}", `{"inner":{"NAME":"x","nights":"4","amount":2}}`} {
		record(raw)
	}
	// Fields sent twice: two documents behind one another in one object. Lists and maps are left out,
	// because there the two services differ on purpose, and so is a null that takes a value away.
	for _, raw := range []string{`{"maybe":1,"maybe":null}`, `{"maybe":null,"maybe":2}`, `{"optional":{"name":"a"},"optional":null,"optional":{"nights":2}}`,
		`{"optional":{"name":"a"},"optional":{"nights":2}}`, `{"inner":{"name":"a"},"inner":null}`, `{"text":"a","TEXT":"b"}`, `{"inner":{"name":"a","NAME":"b"}}`} {
		record(raw)
	}
	for range 1500 {
		half := func() string {
			doc := map[string]any{"text": pick(r, "a", "b"), "isFlag": r.Intn(2) == 0, "wholeNumber": r.Intn(9), "price": json.Number(pick(r, "1.5", "2")),
				"id": json.Number(pick(r, "1.50", "7")), "maybe": r.Intn(9), "inner": inner(), "optional": inner()}
			for range r.Intn(3) {
				damage(r, doc)
			}
			for name := range doc {
				if r.Intn(3) == 0 || doc[name] == nil {
					delete(doc, name)
				}
			}
			text := encode(doc)
			return text[1 : len(text)-1]
		}
		first, second := half(), half()
		if first != "" && second != "" {
			record("{" + first + "," + second + "}")
		}
	}
	record(`{"checKout":1,"\u212aind":2,"wor\u017fd\u017f":["x"],"i\u017fFlag":true}`)
	for range 3000 {
		doc := map[string]any{"text": pick(r, "a", "ü"), "isFlag": r.Intn(2) == 0, "wholeNumber": 12, "small": 7, "price": json.Number("72.22"), "id": json.Number("1032480.2687413"),
			"maybe": 5, "inner": inner(), "optional": inner(), "items": []any{inner(), inner()}, "words": []any{"a", "b"}, "counts": []any{1, 2}, "table": map[string]any{"k": "v", "K": "w"}, "unknown": inner()}
		for range 1 + r.Intn(3) {
			damage(r, doc)
		}
		record(encode(doc))
	}

	file, err := os.Create(filepath.Join(dir, "decode.jsonl.gz"))
	if err != nil {
		t.Fatal(err)
	}
	zip := gzip.NewWriter(file)
	enc := json.NewEncoder(zip)
	enc.SetEscapeHTML(false)
	for _, c := range cases {
		if err := enc.Encode(c); err != nil {
			t.Fatal(err)
		}
	}
	if err := errors.Join(zip.Close(), file.Close()); err != nil {
		t.Fatal(err)
	}
}

func encode(v any) string {
	raw, err := json.Marshal(v)
	if err != nil {
		panic(err)
	}
	return string(raw)
}

// damage changes one random place of a document: a null, another type, a missing field or a key in
// another case.
func damage(r *rand.Rand, doc any) {
	type place struct {
		set    func(any)
		drop   func()
		rename func()
	}
	var places []place
	var walk func(v any)
	walk = func(v any) {
		switch v := v.(type) {
		case map[string]any:
			keys := make([]string, 0, len(v))
			for k := range v {
				keys = append(keys, k)
			}
			sort.Strings(keys)
			for _, k := range keys {
				child := v[k]
				places = append(places, place{
					set:  func(x any) { v[k] = x },
					drop: func() { delete(v, k) },
					rename: func() {
						delete(v, k)
						if r.Intn(2) == 0 {
							v[strings.ToUpper(k)] = child
						} else {
							v[strings.ToLower(k)] = child
						}
					},
				})
				walk(child)
			}
		case []any:
			for i := range v {
				places = append(places, place{set: func(x any) { v[i] = x }})
				walk(v[i])
			}
		}
	}
	walk(doc)
	if len(places) == 0 {
		return
	}
	p := places[r.Intn(len(places))]
	switch n := r.Intn(8); {
	case n < 2 && p.drop != nil:
		p.drop()
	case n < 3 && p.rename != nil:
		p.rename()
	case n < 5:
		p.set(nil)
	default:
		p.set(pick[any](r, "", "text", "12", json.Number("0"), json.Number("7"), json.Number("-3"), json.Number("2.5"),
			json.Number("1.0"), json.Number("12345678901234567890"), true, false, []any{}, []any{"a"}, map[string]any{}))
	}
}

func pick[T any](r *rand.Rand, values ...T) T { return values[r.Intn(len(values))] }
