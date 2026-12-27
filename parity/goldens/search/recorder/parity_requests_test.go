package search

import (
	"compress/gzip"
	"encoding/json"
	"math/rand"
	"net/url"
	"os"
	"path/filepath"
	"testing"
	"time"

	"abeds/internal/apierr"
)

// TestParityRequests writes what ParseJSON and ParseQuery make of generated searches: the request
// with its defaults, or the refusal. The same seed gives the same file on the same day.
func TestParityRequests(t *testing.T) {
	dir := os.Getenv("SEARCH_GOLDEN_DIR")
	if dir == "" {
		t.Skip("SEARCH_GOLDEN_DIR is not set")
	}
	file, err := os.Create(filepath.Join(dir, "requests.jsonl.gz"))
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	zip := gzip.NewWriter(file)
	defer zip.Close()
	out := json.NewEncoder(zip)
	out.SetEscapeHTML(false)

	r := rand.New(rand.NewSource(20261224))
	today := time.Now().UTC().Format(DateLayout)
	accepted, refused := 0, 0
	write := func(form, input string, req *Request, aerr *apierr.Error) {
		line := map[string]any{"form": form, "input": input, "today": today}
		if aerr != nil {
			refused++
			line["error"] = map[string]any{"code": aerr.Code, "message": aerr.Message, "field": aerr.Field}
		} else {
			accepted++
			line["request"] = dumpRequest(req)
		}
		if err := out.Encode(line); err != nil {
			t.Fatal(err)
		}
	}
	for i := 0; i < 6000; i++ {
		// Most random searches break some rule. Two of three are drawn again until one is accepted.
		wantAccepted := i%3 > 0
		for {
			body, err := json.Marshal(randomSearch(r))
			if err != nil {
				t.Fatal(err)
			}
			if req, aerr := ParseJSON(body); aerr == nil || !wantAccepted {
				write("json", string(body), req, aerr)
				break
			}
		}
		for {
			query := randomQuery(r).Encode()
			values, err := url.ParseQuery(query)
			if err != nil {
				t.Fatal(err)
			}
			if req, aerr := ParseQuery(values); aerr == nil || !wantAccepted {
				write("query", query, req, aerr)
				break
			}
		}
	}
	for _, body := range []string{"", " \n", "{", "[]", "null", "{}", `"x"`, `{"geo":null,"bbox":null,"destination":"Dubai"}`} {
		req, aerr := ParseJSON([]byte(body))
		write("json", body, req, aerr)
	}
	t.Logf("%d accepted, %d refused", accepted, refused)
}

func dumpRequest(req *Request) map[string]any {
	var geo, box any
	if g := req.Geo; g != nil {
		geo = []float64{g.Latitude, g.Longitude, g.RadiusKM}
	}
	if b := req.BBox; b != nil {
		box = []float64{b.South, b.West, b.North, b.East}
	}
	f := req.Filters
	return map[string]any{
		"checkin": req.Checkin, "checkout": req.Checkout, "nights": req.nights,
		"party": req.Occupancies, "currency": req.Currency, "nationality": req.Nationality,
		"property_ids": req.PropertyIDs, "geo": geo, "bbox": box,
		"region_id": req.RegionID, "destination": req.Destination,
		"sort": req.Sort, "limit": req.Limit, "offset": req.Offset, "best": req.ShowBestRateOnly,
		"price": []*float64{f.PriceMin, f.PriceMax}, "star": []*float64{f.StarMin, f.StarMax},
		"lists": [][]string{f.Category, f.Amenities, f.Themes, f.Tags, f.RoomTags, f.BoardTypes,
			f.Refundability, f.Suppliers},
		"switches": []bool{f.RefundableOnly, f.BreakfastIncluded},
		"texts":    []string{f.CountryCode, f.City, f.NameContains},
	}
}

// often is true in most cases, so that several rules are reached by one request.
func often(r *rand.Rand) bool { return r.Intn(5) > 0 }

func day(r *rand.Rand, from, to int) string {
	return time.Date(2027, 1, 1, 0, 0, 0, 0, time.UTC).AddDate(0, 0, from+r.Intn(to-from)).Format(DateLayout)
}

func dates(r *rand.Rand) (string, string) {
	if often(r) {
		return day(r, 0, 10), day(r, 10, 38)
	}
	odd := []string{"", " ", "2027-02-30", "2027-1-5", "01-05-2027", "2027-01-05T00:00:00Z", " 2027-01-05", "20270105", "2027-01-05", "9999-12-31", "0000-01-01", "2027/01/05", "２027-01-05"}
	return pick(r, odd...), pick(r, append(odd, day(r, 0, 60))...)
}

func words(r *rand.Rand, values ...string) []string {
	out := make([]string, r.Intn(4))
	for i := range out {
		out[i] = pick(r, append(values, "", " ")...)
	}
	return out
}

func randomSearch(r *rand.Rand) map[string]any {
	m := map[string]any{}
	set := func(chance int, name string, value any) {
		if r.Intn(100) < chance {
			m[name] = value
		}
	}
	in, out := dates(r)
	set(90, "checkin", in)
	set(90, "checkout", out)
	set(40, "occupancy", pick(r, 0, 1, 2, 2, 3, 20, 21, -1))
	set(20, "children_ages", pick(r, []int{}, []int{5}, []int{0, 17}, []int{18}, []int{-1}, []int{1, 2, 3, 4, 5, 6, 7}))
	set(30, "rooms", pick(r, 0, 1, 1, 2, 3, 8, 9, -2))
	if r.Intn(3) == 0 {
		rooms := make([]any, pick(r, 0, 1, 1, 2, 2, 3, 8, 9))
		for i := range rooms {
			room := map[string]any{"adults": pick(r, 1, 2, 2, 2, 3, 20, 0, 21)}
			if r.Intn(3) == 0 {
				room["children_ages"] = pick(r, []int{}, []int{5}, []int{0, 17}, []int{18})
			}
			rooms[i] = room
		}
		m["occupancies"] = rooms
	}
	set(60, "currency", pick(r, "USD", " eur ", "sar", "", "EURO", "€", "ab"))
	set(40, "nationality", pick(r, "SA", " ae", "", "USA", "1A", "é"))
	set(70, "destination", pick(r, "Dubai", " Riyadh ", "", "Côte d'Azur \"x\""))
	set(20, "region_id", pick(r, "2734", " 1 ", ""))
	set(20, "property_ids", words(r, "H0000000001", " exp:12 ", "jp:JP046300"))
	if r.Intn(3) == 0 {
		geo := map[string]any{"latitude": pick(r, 25.2, -90, 90, 90.1, -91), "longitude": pick(r, 55.27, 180, -180.5), "radius_km": pick(r, 5, 1, 200, 0.5, 201, 0)}
		if r.Intn(6) == 0 {
			delete(geo, pick(r, "latitude", "longitude", "radius_km"))
		}
		m["geo"] = geo
	}
	if r.Intn(5) == 0 {
		south, west := pick(r, 24.9, -90, -91), pick(r, 55.0, -180, -181, 179)
		box := map[string]any{"south": south, "west": west, "north": south + pick(r, 0.4, 5, 5.5, 0, -1), "east": west + pick(r, 0.4, 5, 5.5, 0, 2)}
		if r.Intn(6) == 0 {
			delete(box, pick(r, "south", "west", "north", "east"))
		}
		m["bbox"] = box
	}
	set(40, "sort", pick(r, append(SortModes(), " PRICE_ASC ", "", "cheapest", "price\"")...))
	set(40, "limit", pick(r, 0, 1, 50, 250, 251, -5))
	set(30, "offset", pick(r, 0, 10, 10000, 10001, -1))
	set(30, "show_best_rate_only", r.Intn(2) == 0)
	if often(r) {
		m["filters"] = randomFilters(r)
	}
	// A value of another type, a null, another case of the name.
	if r.Intn(8) == 0 {
		names := []string{"checkin", "occupancy", "rooms", "children_ages", "currency", "property_ids", "geo", "filters", "sort", "limit", "show_best_rate_only"}
		m[pick(r, names...)] = pick[any](r, nil, "x", 1, 1.5, true, []any{nil}, map[string]any{})
	}
	if r.Intn(20) == 0 {
		m["CHECKIN"] = "2027-01-03"
		delete(m, "checkin")
	}
	return m
}

func randomFilters(r *rand.Rand) map[string]any {
	f := map[string]any{}
	set := func(name string, value any) {
		if r.Intn(4) == 0 {
			f[name] = value
		}
	}
	set("price_min", pick(r, 0, 50.5, 300))
	set("price_max", pick(r, 100, 299.99, 0))
	set("star_min", pick(r, 0, 3, 3.5, 5, -1))
	set("star_max", pick(r, 5, 4, 3, 6))
	set("category", words(r, "Hotel", " Resort "))
	set("amenities", words(r, "pool", "wifi"))
	set("themes", words(r, "Family"))
	set("tags", words(r, "Top Rated"))
	set("room_tags", words(r, "Sea View"))
	set("refundable_only", r.Intn(2) == 0)
	set("breakfast_included", r.Intn(2) == 0)
	set("board_types", words(r, "BB", " hb", "RO", "BB", pick(r, "AI", "XX")))
	set("refundability", words(r, "refundable", " NON_REFUNDABLE", "partially_refundable", pick(r, "refundable", "maybe")))
	set("suppliers", words(r, "Expedia", " JUNIPER "))
	set("country_code", pick(r, "AE", " sa "))
	set("city", " Dubai ")
	set("name_contains", pick(r, "hilton", " "))
	return f
}

func randomQuery(r *rand.Rand) url.Values {
	q := url.Values{}
	set := func(chance int, name string, values ...string) {
		if r.Intn(100) < chance {
			q.Set(name, pick(r, values...))
		}
	}
	in, out := dates(r)
	set(90, "checkin", in)
	set(90, "checkout", out)
	set(40, "occupancy", "0", "2", " 3 ", "+4", "21", "x", "2.0", "99999999999999999999")
	set(20, "children_ages", "", "5", "0, 17", "18", "x", "1,2,3,4,5,6,7", ",")
	set(30, "rooms", "0", "1", "2", "8", "9", "x")
	set(30, "occupancies", "2", "2|2", "2-8,1|1", " 2 - 8 , 1 | 1 ", "2-", "|", "-5", "2-19", "a", "1|1|1|1|1|1|1|1|1", " ")
	set(60, "currency", "USD", " eur ", "EURO", "")
	set(40, "nationality", "SA", "USA", " ae")
	set(80, "destination", "Dubai", " Riyadh ", "")
	set(20, "region_id", "2734", " ")
	set(20, "property_ids", "H1", " H1 , ,exp:2", ",")
	if r.Intn(3) == 0 {
		set(95, "latitude", "25.2", "91", "x", "", "1e1")
		set(95, "longitude", "55.27", "-181")
		set(95, "radius_km", "5", "0", "200.5", " 7 ")
	}
	set(40, "sort", append(SortModes(), "Price_Desc", "best")...)
	set(40, "limit", "10", "0", "999", "x")
	set(30, "offset", "20", "10001", "-4")
	set(30, "show_best_rate_only", "1", "true", "YES", "on", "0", "maybe")
	set(20, "price_min", "10", "x", "500")
	set(20, "price_max", "100", "")
	set(20, "star_min", "3", "0", "4.5")
	set(20, "star_max", "5", "4")
	set(20, "category", "Hotel, Resort", "")
	set(20, "amenities", "pool,,wifi")
	set(10, "themes", "Family")
	set(10, "tags", "Top Rated")
	set(10, "room_tags", "Sea View")
	set(20, "refundable_only", "true", "False")
	set(20, "breakfast_included", "1", "no")
	set(20, "board_types", "bb,HB,bb", "ZZ", ",")
	set(20, "refundability", "Refundable", "no")
	set(10, "suppliers", "Expedia, juniper")
	set(10, "country_code", "AE")
	set(10, "city", " Dubai")
	set(10, "name_contains", "hilton ")
	return q
}
