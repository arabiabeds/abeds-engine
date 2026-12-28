package server

// Operators correct the map and say which of our tax types the taxes of the suppliers are.

import (
	"encoding/json"
	"fmt"
	"math/rand"
	"net/url"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"abeds/internal/db"
)

func TestParityGeography(t *testing.T) {
	d, clean := newOperatorDesk(t)
	defer clean()
	d.exec(d.script("../geography/setup.sql"))
	d.rows = d.script("../geography/rows.sql")
	d.before = d.read()
	d.server.taxStore = db.NewRepository(d.pool)

	c := &chance{t: t, r: rand.New(rand.NewSource(311)), oneIn: 12}
	r, pick := c.r, c.pick
	list := func(values ...any) []any { return values }
	caller := func() map[string]string {
		switch r.Intn(20) {
		case 0:
			return d.somebody(pick("", "parity-gone", "token nobody", "token expired"), 0)
		case 1:
			return d.somebody(pick("parity-viewer", "Parity-Dev", "parity-bare", "token writes", "token reads maps"), 0)
		case 2, 3:
			return d.somebody("parity-owner", []int64{9000004, 0, 9000001}[r.Intn(3)])
		case 4, 5, 6:
			return d.somebody("token maps", 0)
		}
		return d.somebody("parity-operator", 0)
	}
	// At most one thing is wrong, because the two services need not look at the mistakes in the same order.
	form := func(fields map[string]any, wrong map[string][]any) []byte {
		if r.Intn(40) == 0 {
			return []byte(pick("", "null", "[]", "{", `"text"`))
		}
		if len(wrong) > 0 && r.Intn(4) == 0 {
			names := []string{}
			for name := range wrong {
				names = append(names, name)
			}
			slices.Sort(names)
			name := names[r.Intn(len(names))]
			fields[name] = wrong[name][r.Intn(len(wrong[name]))]
		}
		raw, err := json.Marshal(fields)
		if err != nil {
			t.Fatal(err)
		}
		return raw
	}
	query := func(values ...string) string {
		out := url.Values{}
		for at := 0; at < len(values); at += 2 {
			out.Set(values[at], values[at+1])
		}
		return "?" + out.Encode()
	}
	region := func() string {
		if r.Intn(20) == 0 {
			return pick("parity-missing", "%20", "PARITY-CITY", "parity%2Fcity")
		}
		return pick("parity-city", "parity-city", "parity-north", "parity-south", "parity-wide", "parity-sure", "parity-nowhere", "parity-same-1")
	}
	ring := func() [][]any {
		x, y := 39+float64(r.Intn(900))/1000, 21+float64(r.Intn(900))/1000
		return [][]any{{x, y}, {x + 0.1, y}, {x + 0.1, y + 0.123456789}, {x, y}}
	}
	const surface = "/internal/v1"
	const geography = surface + "/geography"
	const taxes = surface + "/mapping/taxes"
	aliases := []int64{9000001, 9000002, 9000003}
	count := 0

	for at := 0; at < 1100; at++ {
		who := caller()
		switch r.Intn(14) {
		case 0, 1, 2:
			fields := [][]string{{"q", "Parity", "parity makkah", " Parity Mecca ", "مكة", "100%", "_\\", "parity-same-2", "çeşme", "Güney", "nobody calls it so"},
				{"type", "city", "CITY", " neighborhood ", "airport"}, {"country_code", "XP", "xp", "XQ", "ZZ"}, {"only_customised", "true", "false", "1"},
				{"limit", "1", "2", "3", "0", "-1", "x", "101"}, {"offset", "1", "2", "-3", "x", "10000", "10001"}}
			filter := url.Values{}
			if r.Intn(5) > 0 {
				// Never without a filter that only finds what is made up.
				filter.Set("q", fields[0][1+r.Intn(len(fields[0])-1)])
				if r.Intn(3) == 0 {
					filter.Del("q")
					filter.Set("country_code", fields[2][1+r.Intn(4)])
				}
				for range r.Intn(3) {
					field := fields[1+r.Intn(len(fields)-1)]
					filter.Set(field[0], field[1+r.Intn(len(field)-1)])
				}
			}
			target := geography + "/regions"
			if len(filter) > 0 {
				target += "?" + filter.Encode()
			}
			d.send(who, "GET "+target, nil)
		case 3:
			d.send(who, "GET "+geography+"/regions/"+region(), nil)
		case 4, 5, 6:
			fields := map[string]any{}
			for name, values := range map[string][]any{"name": list("Parity Mekke", " <Parity> & Co ", "", nil), "name_full": list("Parity Mekke, Uydurma", "  "),
				"country_code": list("XQ", " tr ", "", "12345678"), "notes": list("As the ministry says.", "a\nb", nil)} {
				fields[name] = values[at%len(values)]
			}
			for _, name := range []string{"country_code", "name", "name_full", "notes"} {
				if r.Intn(3) == 0 {
					delete(fields, name)
				}
			}
			switch r.Intn(4) {
			case 0:
				fields["center_latitude"], fields["center_longitude"] = c.some(list(21.4225, -90, 0)), c.some(list(39.8262, 180, -0.12345678901))
			case 1:
				fields["center_latitude"], fields["center_longitude"] = nil, nil
			}
			wrong := map[string][]any{"name": list(7), "country_code": list("123456789"), "center_latitude": list(90.1, -91, "21"), "center_longitude": list(180.5, -1e9)}
			d.send(who, "PUT "+geography+"/regions/"+region()+"/override", form(fields, wrong))
		case 7:
			d.send(who, "DELETE "+geography+"/regions/"+region()+"/override", nil)
		case 8, 9, 10:
			count++
			alias := c.some(list(fmt.Sprintf("Uydurma %d", count), fmt.Sprintf(" Şehir %d ", count), fmt.Sprintf("x%d", count)))
			wrong := map[string][]any{"alias": list("", "  ", "x", " ı ", strings.Repeat("a", 257), nil, 7, "Mecca", " parity MECCA ", "uydurma 1")}
			answer := d.send(who, "POST "+geography+"/regions/"+region()+"/aliases", form(map[string]any{"alias": alias}, wrong))
			var made struct{ Aliases []struct{ ID int64 } }
			_ = json.Unmarshal([]byte(answer), &made)
			for _, alias := range made.Aliases {
				if !slices.Contains(aliases, alias.ID) {
					aliases = append(aliases, alias.ID)
				}
			}
		case 11:
			id := fmt.Sprint(aliases[r.Intn(len(aliases))])
			if r.Intn(10) == 0 {
				id = pick("0", "-1", "x", "8999999", "99999999999999999999")
			}
			d.send(who, "DELETE "+geography+"/aliases/"+id, nil)
		case 12, 13:
			destination := pick("parity-d-city", "parity-d-city", "parity-d-north", "parity-d-wide", "parity-missing")
			target := geography + "/destinations/" + destination + "/geometry"
			if r.Intn(4) == 0 {
				d.send(who, "DELETE "+target, nil)
				break
			}
			var geometry any = map[string]any{"type": "Polygon", "coordinates": []any{ring()}}
			if r.Intn(2) == 0 {
				geometry = map[string]any{"type": "MultiPolygon", "coordinates": []any{[]any{ring()}, []any{ring(), ring()}}}
			}
			open := ring()[:3]
			wrong := map[string][]any{"geometry": list(map[string]any{}, map[string]any{"type": "Polygon"}, map[string]any{"type": "", "coordinates": []any{}},
				map[string]any{"type": "Point", "coordinates": list(1, 2)}, map[string]any{"type": "Polygon", "coordinates": []any{}},
				map[string]any{"type": "MultiPolygon", "coordinates": []any{}}, map[string]any{"type": "Polygon", "coordinates": list(open)},
				map[string]any{"type": "Polygon", "coordinates": list(append(open, []any{1, 1}))}, map[string]any{"type": "Polygon", "coordinates": list(append(open, []any{1}))},
				map[string]any{"type": "MultiPolygon", "coordinates": list(list(ring()), list(append(open, []any{181, 0})))},
				map[string]any{"type": "Polygon", "coordinates": list(append(open, []any{0, -90.25}))},
				map[string]any{"type": "Polygon", "coordinates": list(append(open, []any{"0", "0"}))}, map[string]any{"type": "Polygon", "coordinates": "text"})}
			fields := map[string]any{"geometry": geometry}
			if r.Intn(20) == 0 {
				delete(fields, "geometry")
			}
			d.send(who, "PUT "+target, form(fields, wrong))
		}
	}

	types := []string{"parity_city_tax", "parity_towels"}
	codes := []string{"parity-one", "parity-one", "parity-two", " Parity-THREE "}
	names := []string{"city tax", "şehir vergisi", "vat", "unknown 1", "unknown 2", " UNKNOWN 3 ", "KDV & Ötv", "a+b=c"}
	for at := 0; at < 900; at++ {
		who := caller()
		code, name := codes[r.Intn(len(codes))], names[r.Intn(len(names))]
		if r.Intn(15) == 0 {
			code, name = pick("", " ", code), pick("", name, "nobody sends it")
		}
		switch r.Intn(10) {
		case 0, 1:
			d.send(who, "GET "+taxes, nil)
		case 2, 3:
			made := fmt.Sprintf("parity_%d", r.Intn(12))
			if !slices.Contains(types, made) && r.Intn(2) == 0 {
				types = append(types, made)
			}
			target := url.PathEscape(mostly(r, types[r.Intn(len(types))], " "+strings.ToUpper(types[r.Intn(len(types))])+" "))
			if r.Intn(15) == 0 {
				target = pick("%20", "parity-tax", "parity.tax", strings.Repeat("p", 65), "%C5%9Fehir")
			}
			fields := map[string]any{"category": c.some(list("tax", " service_fee ", "resort_fee", "other")), "label_en": c.some(list("Made-up tax", " <A> & Co ", strings.Repeat("ş", 120))),
				"label_tr": c.some(list("Uydurma vergi", "Ücret"))}
			wrong := map[string][]any{"category": list("", "TAX", "fee", nil, 7), "label_en": list("", " ", strings.Repeat("ş", 121), nil), "label_tr": list("", strings.Repeat("t", 121))}
			d.send(who, "PUT "+taxes+"/types/"+target, form(fields, wrong))
		case 4:
			d.send(who, "DELETE "+taxes+"/types/"+url.PathEscape(pick("taxes", "parity-none", types[r.Intn(len(types))], types[r.Intn(len(types))], " PARITY_TOWELS ")), nil)
		case 5, 6:
			fields := map[string]any{"supplier_code": code, "name": name, "tax_type": pick("taxes", " TAXES ", types[r.Intn(len(types))], types[r.Intn(len(types))])}
			wrong := map[string][]any{"supplier_code": list("", "parity one", "şirket", strings.Repeat("p", 65), nil), "name": list("", " ", strings.Repeat("ş", 121), 7),
				"tax_type": list("", nil, "parity_none")}
			d.send(who, "PUT "+taxes+"/mappings", form(fields, wrong))
		case 7:
			d.send(who, "DELETE "+taxes+"/mappings"+query("supplier_code", code, "name", name), nil)
		case 8:
			d.send(who, "DELETE "+taxes+"/unmapped"+query("supplier_code", code, "name", name), nil)
		case 9:
			target := url.PathEscape(pick("parity-one", "parity-two", " Parity-Three ", "parity.four"))
			d.send(who, "PUT "+taxes+"/notices/"+target, form(map[string]any{"notice": c.some(list("tax_recovery", " tax_recovery ", "", nil))}, map[string][]any{"notice": list("TAX_RECOVERY", 7)}))
		}
	}
	d.write(filepath.Join(d.dir(), "../geography/requests.jsonl.gz"))
}

// mostly is the first, most of the time.
func mostly(r *rand.Rand, usual, other string) string {
	if r.Intn(5) == 0 {
		return other
	}
	return usual
}
