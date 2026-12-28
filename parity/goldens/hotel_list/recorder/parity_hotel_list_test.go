// The recorder of what the Go service makes of a supplier's hotel list. It is copied into internal/suppliermap by record.sh.

package suppliermap

import (
	"compress/gzip"
	"context"
	"encoding/csv"
	"encoding/json"
	"fmt"
	"hash/fnv"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"

	"abeds/internal/db"
	"abeds/internal/matching"
)

// named leaves out the hotels without a name. The Go service offers them as candidates, and counts them among the names that
// say how rare a word is; the Rust service does neither.
type named struct{ Store }

func (s named) SupplierMapHotels(ctx context.Context, countries []string) ([]Hotel, error) {
	all, err := s.Store.SupplierMapHotels(ctx, countries)
	var hotels []Hotel
	for _, h := range all {
		if matching.NormalizeName(h.Name) != "" {
			hotels = append(hotels, h)
		}
	}
	return hotels, err
}

// recorder makes up the files that come from outside, and keeps them beside the results.
type recorder struct {
	t      *testing.T
	golden string
	work   string
	cat    *Catalogue
}

func TestParityHotelList(t *testing.T) {
	golden, dsn := os.Getenv("HOTEL_LIST_GOLDEN_DIR"), os.Getenv("HOTEL_LIST_DSN")
	if golden == "" || dsn == "" {
		t.Skip("record.sh sets where to read and to write")
	}
	every, err := strconv.Atoi(os.Getenv("HOTEL_LIST_EVERY"))
	must(t, err)
	ctx := context.Background()
	settings := db.DefaultPoolSettings()
	settings.MaxConns, settings.MinConns, settings.StatementTimeoutMS, settings.ReadOnly = 2, 1, 120000, true
	database, err := db.ConnectWithSettings(ctx, dsn, settings)
	must(t, err)
	defer database.Close()
	store := named{database.Repository()}

	cfg, err := LoadConfig(filepath.Join(golden, "settings.json"))
	must(t, err)
	work := t.TempDir()
	cfg.SetInput(filepath.Join(work, "list.csv"))
	cfg.WorkDir = filepath.Join(work, "work")
	cfg.Data.CodeHits = filepath.Join(work, "code_hits.csv")
	cfg.Data.Overture = filepath.Join(work, "places.csv")
	cat, err := LoadCatalogue(ctx, store, cfg.Countries)
	must(t, err)
	r := recorder{t: t, golden: golden, work: work, cat: cat}
	r.makeInputs(every)

	run := func(stages ...string) {
		for _, stage := range stages {
			must(t, Run(ctx, Options{Config: cfg, Stage: stage, Store: store}))
		}
	}
	run("normalize", "codes", "enrich", "match", "arbitrate")
	r.answer(cfg.WorkDir)
	run("combine", "web")
	r.lookUp(cfg.WorkDir)
	run("finalize")

	workbook, err := os.ReadFile(filepath.Join(cfg.WorkDir, "acme-mapping.xlsx"))
	must(t, err)
	must(t, os.WriteFile(filepath.Join(golden, "workbook.xlsx"), workbook, 0o644))
	for _, name := range []string{"01_codes.json", "02_enrichment.json"} {
		text, err := os.ReadFile(filepath.Join(cfg.WorkDir, name))
		must(t, err)
		r.keep(name, text)
	}
}

func must(t *testing.T, err error) {
	t.Helper()
	if err != nil {
		t.Fatal(err)
	}
}

// pick is a number below n that is always the same for the same words.
func pick(n int, words ...string) int {
	h := fnv.New32a()
	h.Write([]byte(strings.Join(words, "\x00")))
	return int(h.Sum32() % uint32(n))
}

func (r recorder) keep(name string, text []byte) {
	f, err := os.Create(filepath.Join(r.golden, name+".gz"))
	must(r.t, err)
	z := gzip.NewWriter(f)
	_, err = z.Write(text)
	must(r.t, err)
	must(r.t, z.Close())
	must(r.t, f.Close())
}

func (r recorder) table(name string, comma rune, rows [][]string) {
	var b strings.Builder
	w := csv.NewWriter(&b)
	w.Comma = comma
	must(r.t, w.WriteAll(rows))
	must(r.t, os.WriteFile(filepath.Join(r.work, name), []byte(b.String()), 0o644))
	r.keep(name, []byte(b.String()))
}

func number(v float64) string { return strconv.FormatFloat(v, 'f', -1, 64) }

func (r recorder) member(code string) *Hotel {
	if i, ok := r.cat.byMember[code]; ok {
		return &r.cat.Hotels[i]
	}
	return nil
}

// makeInputs takes hotels from the reference list, whose positions have lost their decimal points, and hotels of our own
// without a position. What the map and the company know about them is made up.
func (r recorder) makeInputs(every int) {
	list := [][]string{{"Hotel ID", "Hotel Name", "LATITUDE", "LONGITUDE", "Town", "Country", "Stars"}}
	places := [][]string{{"id", "name", "names", "basic_category", "category", "phones", "country", "lat", "lng", "lon"}}
	hits := [][]string{{"code", "namespace", "hotel_id", "hotel_name", "lat", "lng", "eps_code", "jp_code"}}

	place := func(id, name, phone string, lat, lon float64) {
		category := []string{"hotel", "resort", "hostel", "guest_house"}[pick(4, id, "category")]
		places = append(places, []string{id, name, "", category, category, phone, "TR", number(lat), number(lon), number(lon)})
	}
	hit := func(code, namespace, name string, lat, lon float64, expedia, juniper string) {
		hits = append(hits, []string{code, namespace, "C" + code, name, number(lat), number(lon), expedia, juniper})
	}
	for i, ref := range loadReference(r.t) {
		if i%every != 0 {
			continue
		}
		id := ref.ExternalID
		raw := func(v float64) string {
			switch pick(9, id, "cell") {
			case 0:
				return number(v) + ".0"
			case 1:
				if v > 1000 || v < -1000 {
					return number(v)
				}
				return strings.Replace(number(v), ".", ",", 1)
			}
			return number(v)
		}
		ours := r.member("expedia:" + ref.FinalPID)
		city, country := "", []string{"TR", "", "tr", "Turkey", "TR", "", "DE", "TR"}[pick(8, id, "country")]
		if ours != nil && pick(3, id, "city") == 0 {
			city = ours.City
		} else if pick(20, id, "city") == 1 {
			city = "Antalya"
		}
		list = append(list, []string{id, ref.Name, raw(ref.LatRaw), raw(ref.LonRaw), city, country, "4"})
		if ref.Lat == nil {
			continue
		}
		lat, lon := *ref.Lat, *ref.Lon
		near := func(what string, metres int) (float64, float64) {
			off := func(way string) float64 { return float64(pick(2*metres, id, what, way)-metres) / 111000 }
			return lat + off("north"), lon + off("east")
		}

		// The map calls the hotel what the list calls it, what we call it, or something else.
		if known := pick(5, id, "place"); known < 4 {
			name, phone := ref.Name, fmt.Sprintf("+90 232 555 %02d %02d", pick(100, id, "a"), pick(100, id, "b"))
			if ours != nil && known > 1 {
				name = ours.Name
			}
			if ours != nil && ours.Phone != "" && pick(2, id, "phone") == 0 {
				// The Go service does not see a number with dots in it.
				digits := strings.NewReplacer("+", "", ".", " ", "/", " ").Replace(ours.Phone)
				phone = "0" + strings.TrimPrefix(digits, "90")
			}
			if known == 3 {
				phone += "|0000000"
			}
			a, b := near("place", 400)
			place("p"+id, name, phone, a, b)
			if known == 1 {
				a, b = near("other place", 1600)
				place("q"+id, name+" Apart", "", a, b)
			}
		}

		// An id of the list can be one of anybody.
		if pick(2, id, "coincidence") == 0 {
			hit(id, "nuitee", "Somewhere Inn", float64(pick(120, id, "x")-60), float64(pick(340, id, "y")-170), "", "")
		}
		if ours == nil {
			continue
		}
		juniper := ""
		for _, member := range ours.Members {
			if code, ok := strings.CutPrefix(member, "juniper:"); ok {
				juniper = code
			}
		}
		a, b := near("hit", 300)
		switch pick(12, id, "hit") {
		case 0:
			hit(id, "expedia_rapid", ours.Name, a, b, ref.FinalPID, "")
		case 1:
			hit(id, "expedia", ours.Name, a, b, ref.FinalPID, "")
		case 2:
			hit(id, "expedia_rapid", ours.Name, a, b, "1", "")
		case 3:
			hit(id, "expedia_rapid", ours.Name, a+1, b, ref.FinalPID, "")
		case 4:
			hit(id, "juniper", ours.Name, a, b, "", juniper)
			hit(id, "expedia_rapid", ours.Name, a+0.002, b, ref.FinalPID, juniper)
		}
	}

	for i, ours := range r.cat.Hotels {
		if i%(20*every) != 0 || ours.City == "" {
			continue
		}
		name := ours.Name
		words := strings.Fields(name)
		switch pick(4, ours.HotelID, "name") {
		case 0:
			name = strings.ToUpper(matching.NormalizeName(name))
		case 1:
			if len(words) > 1 {
				name = strings.Join(words[:len(words)-1], " ")
			}
		case 2:
			name += " & Spa"
		}
		id, city := fmt.Sprintf("N%d.0", i), ours.City
		if pick(6, ours.HotelID, "city") == 0 {
			city = ""
		}
		position := []string{"", "0", "n/a"}[pick(3, ours.HotelID, "position")]
		list = append(list, []string{id, name, position, position, city, []string{"TR", "", "Turkey"}[pick(3, ours.HotelID, "country")], ""})
	}
	list = append(list,
		[]string{"5550001.0", "Two \n Lines Hotel", "41,01", "28.97", "", "", ""},
		[]string{"5550001", "The Same Id Hotel", "41,012", "28,973", "", "", ""},
		[]string{"", "No Id \"Quoted\" Hotel", "0.2", "9.4", "", "", ""},
		[]string{"", "", "", "", "", "", ""},
		[]string{"5550002", " ", "41", "29", "", "", ""},
		[]string{"5550003", "...", "41", "29", "", "", ""},
		[]string{"5550004", "Beach & Spa Resort Hotel"})
	r.table("list.csv", ';', list)
	r.table("places.csv", ',', places)
	r.table("code_hits.csv", ',', hits)
}

func (r recorder) json(name string, value any) []byte {
	text, err := json.Marshal(value)
	must(r.t, err)
	r.keep(name, text)
	return text
}

func load[T any](r recorder, file string) T {
	var value T
	text, err := os.ReadFile(file)
	must(r.t, err)
	must(r.t, json.Unmarshal(text, &value))
	return value
}

// answer is the agent of the second opinion. It mostly takes the first candidate, and is wrong now and then.
func (r recorder) answer(work string) {
	answers := map[string]map[string]any{}
	for _, m := range load[[]Matched](r, filepath.Join(work, FileCandidates)) {
		if len(m.Candidates) == 0 {
			continue
		}
		var hotel any
		switch by := pick(20, m.ExternalID, "answer"); {
		case by < 12:
			hotel = m.Candidates[0].HotelID
		case by < 15:
			hotel = m.Candidates[len(m.Candidates)-1].HotelID
		case by == 15:
			hotel = "H0000000000"
		case by > 17:
			continue
		}
		answers[m.ExternalID] = map[string]any{"hotel_id": hotel, "confidence": 40 + pick(61, m.ExternalID, "sure"),
			"reason": "because of " + m.Name}
	}
	text := r.json("answers.json", answers)
	must(r.t, os.WriteFile(filepath.Join(work, DirArbitration, "out", "chunk-01.json"), text, 0o644))
}

// lookUp is the agent with the web. It never gives another phone number than ours: the Go service would take a hotel with one
// for confirmed by its number.
func (r recorder) lookUp(work string) {
	packets, err := filepath.Glob(filepath.Join(work, DirWeb, "batch-*.txt"))
	must(r.t, err)
	var asked []string
	for _, packet := range packets {
		text, err := os.ReadFile(packet)
		must(r.t, err)
		for _, line := range strings.Split(string(text), "\n") {
			if id, ok := strings.CutPrefix(line, "### "); ok {
				asked = append(asked, id)
			}
		}
	}
	r.keep("asked.txt", []byte(strings.Join(asked, "\n")))

	findings := map[string]map[string]string{}
	for _, d := range load[[]Decided](r, filepath.Join(work, FileDecided)) {
		final := d.Decision.Final
		if final == nil {
			continue
		}
		finding := map[string]string{"hotel_id": final.HotelID, "phone": "", "district": "Merkez", "address": "",
			"source": "https://hotel.example/" + d.ExternalID, "note": "found it"}
		switch pick(9, d.ExternalID, "web") {
		case 0:
			finding["verdict"], finding["phone"] = WebConfirmed, final.Phone
		case 1:
			finding["verdict"] = WebConfirmed
		case 2:
			finding["verdict"] = WebRefuted
		case 3:
			finding["verdict"] = WebAbsent
		case 4:
			finding["verdict"] = WebUnclear
		case 5:
			finding["verdict"], finding["hotel_id"] = WebRefuted, "H0000000000"
		default:
			continue
		}
		findings[d.ExternalID] = finding
	}
	text := r.json("findings.json", findings)
	must(r.t, os.WriteFile(filepath.Join(work, DirWeb, "out", "batch-01.json"), text, 0o644))
}
