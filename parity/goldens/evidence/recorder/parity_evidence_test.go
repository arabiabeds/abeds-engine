// Records what the evidence jobs of the matching make of some properties of the clone. The buildings, the places and most
// of the photos are made up here. Runs in a database of its own; see ../README.md.
package main

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/binary"
	"encoding/csv"
	"encoding/json"
	"fmt"
	"hash/fnv"
	"image"
	"image/color"
	"image/jpeg"
	"image/png"
	"io"
	"log/slog"
	"math"
	"math/rand"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"testing"

	"abeds/internal/db"
	"abeds/internal/extplaces"

	"github.com/jackc/pgx/v5"
)

// property is what both services are given of a property.
type property struct {
	PropertyID  string          `json:"property_id"`
	Supplier    string          `json:"supplier"`
	Name        string          `json:"name"`
	City        *string         `json:"city"`
	CountryCode *string         `json:"country_code"`
	Phone       *string         `json:"phone"`
	Latitude    *float64        `json:"latitude"`
	Longitude   *float64        `json:"longitude"`
	Images      json.RawMessage `json:"images,omitempty"`
}

func TestParityEvidence(t *testing.T) {
	dir := os.Getenv("EVIDENCE_GOLDEN_DIR")
	if dir == "" {
		t.Skip("EVIDENCE_GOLDEN_DIR is not set")
	}
	ctx := context.Background()
	clone, err := pgx.Connect(ctx, os.Getenv("EVIDENCE_CLONE"))
	check(err)
	conn, err := pgx.Connect(ctx, os.Getenv("EVIDENCE_DSN"))
	check(err)
	database, err := db.ConnectWithSettings(ctx, os.Getenv("EVIDENCE_DSN"), db.DefaultPoolSettings())
	check(err)
	defer database.Close()
	repo := database.Repository()
	log := slog.New(slog.NewTextHandler(os.Stderr, nil))

	// Photos of the clone lie on hosts of our suppliers. All of them end at this proxy, which refuses them.
	pictures := makePictures(filepath.Join(dir, "photos"))
	proxy := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		file, ok := pictures[filepath.Base(r.URL.Path)]
		if r.Method == http.MethodConnect || !ok {
			w.WriteHeader(http.StatusNotFound)
			return
		}
		_, _ = w.Write(file)
	}))
	defer proxy.Close()
	check(os.Setenv("HTTP_PROXY", proxy.URL))
	check(os.Setenv("HTTPS_PROXY", proxy.URL))

	properties := read[property](ctx, clone, "properties.sql", dir)
	properties = append(properties, farAway()...)
	properties = append(properties, withPictures(pictures)...)
	writeLines(filepath.Join(dir, "properties.jsonl.gz"), properties)
	text, err := json.Marshal(properties)
	check(err)
	setup, err := os.ReadFile(filepath.Join(dir, "setup.sql"))
	check(err)
	for _, statement := range strings.Split(string(setup), ";\n") {
		if strings.TrimSpace(statement) == "" {
			continue
		}
		if strings.Contains(statement, "$1") {
			_, err = conn.Exec(ctx, statement, string(text))
		} else {
			_, err = conn.Exec(ctx, statement)
		}
		check(err)
	}

	buildings := writeExport(dir, "buildings.csv", makeBuildings(properties))
	runImportOvertureBuildings(ctx, log, repo, buildingsFlags{File: buildings})
	for _, flags := range []buildingsFlags{
		{Scope: scopeCountry, Country: "JO"},
		{Scope: scopeCountry, Country: "OM", Suppliers: "expedia"},
		{Scope: imagesScopePending, MinScore: 0.75},
		{Scope: imagesScopeIDs, IDsFile: idFile(properties, "parity:")},
	} {
		runResolveBuildingsTable(ctx, log, repo, flags)
	}

	places := writeExport(dir, "places.csv", makePlaces(ctx, clone, dir))
	runImportOverturePlaces(ctx, log, repo, placesFlags{OvertureCSV: places})
	located := idFile(properties, "")
	runResolvePlaces(ctx, log, repo, placesFlags{Source: extplaces.SourceOverture, Scope: imagesScopeIDs, IDsFile: located},
		"", tableSink{repo: repo}, nil)
	recordGoogle(ctx, dir, repo, properties)

	runHashImages(ctx, log, repo, hashImagesFlags{Scope: imagesScopeIDs, IDsFile: idFile(properties, "", hasImages)}, repo.ImageHashStore())

	writeLines(filepath.Join(dir, "rows.jsonl.gz"), read[json.RawMessage](ctx, conn, "rows.sql", dir))
}

// recordGoogle asks a server of ours, which finds between none and four places, and writes down question and answer.
func recordGoogle(ctx context.Context, dir string, repo *db.Repository, properties []property) {
	type exchange struct {
		Mask     string          `json:"mask"`
		Question json.RawMessage `json:"question"`
		Answer   json.RawMessage `json:"answer"`
	}
	var exchanges []exchange
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		question, err := io.ReadAll(r.Body)
		check(err)
		places := []map[string]string{}
		for i := range seed(string(question)) % 5 {
			places = append(places, map[string]string{"id": fmt.Sprintf("G%d-%x", i, seed(string(question))%997)})
		}
		answer := map[string]any{"places": places}
		if len(places) == 0 {
			answer = map[string]any{}
		}
		text, err := json.Marshal(answer)
		check(err)
		exchanges = append(exchanges, exchange{Mask: r.Header.Get("X-Goog-FieldMask"), Question: question, Answer: text})
		_, _ = w.Write(text)
	}))
	defer server.Close()
	check(os.Setenv("NO_PROXY", "127.0.0.1"))
	client, err := extplaces.NewGoogleClient("made-up", extplaces.GoogleOptions{URL: server.URL, RatePerSec: 100})
	check(err)
	var ids []string
	for i, p := range properties {
		if i%40 == 0 {
			ids = append(ids, p.PropertyID)
		}
	}
	// One after the other, so that the exchanges have an order.
	check(resolvePlacesBatch(ctx, repo, placesFlags{Source: extplaces.SourceGoogle}, tableSink{repo: repo},
		googleResolver(client, 1), ids, map[string]int{}))
	sort.Slice(exchanges, func(i, j int) bool { return string(exchanges[i].Question) < string(exchanges[j].Question) })
	writeLines(filepath.Join(dir, "google.jsonl.gz"), exchanges)
	check(os.WriteFile(filepath.Join(dir, "asked.txt"), []byte(strings.Join(ids, "\n")+"\n"), 0o644))
}

// farAway are properties where a degree is another number of metres, and two without a position.
func farAway() []property {
	var out []property
	for i, latitude := range []float64{0.0003, 0.25, -0.0001, 12.5, -33.87, 47.3, 60.17, 64.14, 69.65, 78.22} {
		for j := range 6 {
			lat, lng := latitude+float64(j)*0.01, 11.04+float64(i)*3+float64(j)*0.02
			out = append(out, property{PropertyID: fmt.Sprintf("parity:%d-%d", i, j), Supplier: "juniper",
				Name: fmt.Sprintf("Made Up %d", i*10+j), Latitude: &lat, Longitude: &lng})
		}
	}
	zero, one := 0.0, 31.5
	return append(out,
		property{PropertyID: "parity:zero", Supplier: "juniper", Name: "Nowhere", Latitude: &zero, Longitude: &zero},
		property{PropertyID: "parity:half", Supplier: "juniper", Name: "Half", Latitude: &one},
		property{PropertyID: "parity:null", Supplier: "juniper", Name: "Unknown"})
}

const metresPerDegree = 6371000.0 * math.Pi / 180

// yard draws footprints in metres around a point.
type yard struct {
	lat, lng float64
	random   *rand.Rand
}

func (y yard) at(east, north float64) string {
	lng := y.lng + east/(metresPerDegree*math.Cos(y.lat*math.Pi/180))
	lat := y.lat + north/metresPerDegree
	return strconv.FormatFloat(lng, 'f', 8, 64) + " " + strconv.FormatFloat(lat, 'f', 8, 64)
}

// ring is a closed line through the corners, turned by angle around the point.
func (y yard) ring(angle float64, corners ...[2]float64) string {
	sin, cos := math.Sincos(angle)
	parts := make([]string, 0, len(corners)+1)
	for _, c := range append(corners, corners[0]) {
		parts = append(parts, y.at(c[0]*cos-c[1]*sin, c[0]*sin+c[1]*cos))
	}
	return "(" + strings.Join(parts, ", ") + ")"
}

func box(west, south, east, north float64) [][2]float64 {
	return [][2]float64{{west, south}, {east, south}, {east, north}, {west, north}}
}

// makeBuildings puts none, one or several buildings near each property, as DuckDB would write them.
func makeBuildings(properties []property) [][]string {
	rows := [][]string{{"id", "wkt", "height", "num_floors", "name", "class", "subtype", "sources"}}
	random := rand.New(rand.NewSource(25))
	add := func(id, wkt string) {
		row := []string{id, wkt, "", "", "", "hotel", "", "OpenStreetMap|Microsoft ML Buildings"}
		if random.Intn(3) == 0 {
			row[2], row[3] = strconv.FormatFloat(random.Float64()*90, 'f', 1, 64), strconv.Itoa(random.Intn(30)+1)
		}
		if random.Intn(4) == 0 {
			row[4] = fmt.Sprintf("Tower \"%d\", north", random.Intn(100))
		}
		rows = append(rows, row)
	}
	for i, p := range properties {
		if p.Latitude == nil || p.Longitude == nil || len(p.Images) > 0 {
			continue
		}
		id := func(part string) string { return fmt.Sprintf("b%05d%s", i, part) }
		y := yard{lat: *p.Latitude, lng: *p.Longitude, random: random}
		angle, w, d := random.Float64()*math.Pi, 6+random.Float64()*40, 5+random.Float64()*25
		// How far the point is from the wall in the west, inside of it or outside.
		in, out := random.Float64()*w*0.9+0.2, random.Float64()*22+0.05
		switch i % 10 {
		case 0, 1:
			add(id(""), "POLYGON ("+y.ring(angle, box(-in, -d/2, w-in, d/2)...)+")")
		case 2, 3:
			add(id(""), "POLYGON ("+y.ring(angle, box(out, -d/2, out+w, d/2)...)+")")
		case 4: // The point is in the yard of a large building, and sometimes in a small one there.
			wall := y.ring(angle, box(-40, -40, 40, 40)...)
			hole := y.ring(angle, box(-out-1, -out-1, out+1, out+1)...)
			add(id("a"), "POLYGON ("+wall+", "+hole+")")
			if random.Intn(2) == 0 {
				add(id("b"), "POLYGON ("+y.ring(angle, box(-0.5, -0.5, out*0.8, out*0.8)...)+")")
			}
		case 5: // One building in another one.
			add(id("a"), "POLYGON ("+y.ring(angle, box(-30, -30, 30, 30)...)+")")
			add(id("b"), "POLYGON ("+y.ring(angle, box(-4, -4, 5, 5)...)+")")
		case 6: // Two that share the corner that is nearest to the point.
			corner := out / 2
			add(id("b"), "POLYGON ("+y.ring(0, box(corner, corner, corner+12, corner+9)...)+")")
			add(id("a"), "POLYGON ("+y.ring(0, box(corner, corner-12, corner+7, corner)...)+")")
		case 7: // One in two parts, and one with a corner cut out in which the point is.
			add(id("a"), "MULTIPOLYGON (("+y.ring(angle, box(out, 0, out+w, d)...)+"), ("+y.ring(angle, box(-out-w-3, 0, -out-3, d)...)+"))")
			add(id("b"), "POLYGON ("+y.ring(angle, [2]float64{out + 1, -20}, [2]float64{out + 1, 20}, [2]float64{-30, 20},
				[2]float64{-30, out + 1.5}, [2]float64{out / 2, out + 1.5}, [2]float64{out / 2, -20})+")")
		case 8: // A building without an outline, and one without an id.
			add(id("a"), "POLYGON EMPTY")
			add("", "POLYGON ("+y.ring(angle, box(-5, -5, 5, 5)...)+")")
			add(id("c"), "POINT ("+y.at(1, 1)+")")
		}
	}
	return rows
}

// makePlaces are the properties of another supplier in the same countries, each written down a little differently.
func makePlaces(ctx context.Context, clone *pgx.Conn, dir string) [][]string {
	rows := [][]string{{"id", "name", "names", "basic_category", "taxonomy", "confidence", "phones", "websites", "brand",
		"address", "locality", "country", "lat", "lng", "license"}}
	random := rand.New(rand.NewSource(12))
	kinds := []string{"hotel", "resort", "hostel", "serviced_apartment", "guest_house", "holiday_rental_home"}
	for i, p := range read[property](ctx, clone, "places.sql", dir) {
		id, name, names := "p-"+p.PropertyID, p.Name, []string(nil)
		category, taxonomy := kinds[random.Intn(len(kinds))], `{"primary":"hotel","hierarchy":["lodging","hotel"]}`
		words := strings.Fields(name)
		switch i % 9 {
		case 1:
			name = strings.ToUpper(name)
		case 2:
			for a, b := 0, len(words)-1; a < b; a, b = a+1, b-1 {
				words[a], words[b] = words[b], words[a]
			}
			name = strings.Join(words, " ")
		case 3:
			category, taxonomy = "restaurant", `{"primary":"restaurant","hierarchy":["food_and_drink","restaurant"]}`
		case 4:
			name, names = "فندق "+strconv.Itoa(i), []string{p.Name, "فندق"}
		case 5:
			name = strings.Join(words[:max(1, len(words)-1)], " ")
		case 6:
			name += " by IHG"
		case 7:
			category, taxonomy = "event_space", `{"primary":"hotel","hierarchy":["Lodging"]}`
		case 8:
			name = strings.NewReplacer("Al ", "El ", "al ", "el ", "ee", "i", "ou", "u").Replace(name)
		}
		var phones []string
		if p.Phone != nil && i%4 != 0 {
			phones = append(phones, *p.Phone)
		}
		if i%11 == 0 {
			phones = append([]string{"+962 6 555 0" + strconv.Itoa(100+i%900)}, phones...)
		}
		city := ""
		if p.City != nil {
			city = *p.City
		}
		// Within some 150 metres of where the supplier has it.
		lat, lng := *p.Latitude+(random.Float64()-0.5)*0.0026, *p.Longitude+(random.Float64()-0.5)*0.0026
		add := func(id, name string, lat, lng float64) {
			rows = append(rows, []string{id, name, strings.Join(names, "|"), category, taxonomy,
				strconv.FormatFloat(random.Float64(), 'f', 4, 64), strings.Join(phones, "|"), "https://" + id + ".example|https://b.example", "",
				"Street \"" + strconv.Itoa(i) + "\", " + city, city, *p.CountryCode,
				strconv.FormatFloat(lat, 'f', 7, 64), strconv.FormatFloat(lng, 'f', 7, 64), "CDLA-Permissive-2.0"})
		}
		add(id, name, lat, lng)
		if i%7 == 0 { // The map has some hotels twice.
			add(id+"-twin", name, lat+0.0002, lng)
		}
		if i%50 == 0 {
			add("", name, lat, lng)
			add(id+"-nowhere", name, 0, 0)
		}
	}
	return rows
}

// makePictures writes some photos, unless they are there, and returns all of them by name. cjpeg makes the ones that Go cannot.
func makePictures(dir string) map[string][]byte {
	check(os.MkdirAll(dir, 0o755))
	write := func(name string, file []byte) { check(os.WriteFile(filepath.Join(dir, name), file, 0o644)) }
	if files, err := os.ReadDir(dir); err != nil || len(files) == 0 {
		for i := range 14 {
			sizes := [][2]int{{350, 233}, {350, 263}, {240, 160}, {500, 333}, {70, 47}}
			size := sizes[i%len(sizes)]
			picture := scene(int64(i), size[0], size[1])
			write(fmt.Sprintf("scene-%02d.jpg", i), encode(picture, 55+i*3))
		}
		house := scene(3, 640, 427)
		write("large.jpg", encode(house, 90))
		write("small.jpg", encode(shrink(house, 350, 233), 70))
		write("house.png", encodePNG(shrink(house, 350, 233)))
		write("grey.jpg", encode(grey(scene(5, 350, 233)), 80))
		write("grey.png", encodePNG(grey(scene(5, 200, 133))))
		write("palette.png", encodePNG(palette(scene(6, 120, 80))))
		write("white.jpg", encode(flat(350, 233, 255), 80))
		write("bars.jpg", encode(bars(scene(8, 350, 233)), 80))
		write("tiny.png", encodePNG(scene(9, 5, 4)))
		for name, options := range map[string][]string{
			"progressive.jpg": {"-progressive", "-quality", "75"},
			"full-colour.jpg": {"-baseline", "-sample", "1x1", "-quality", "85"},
			"half-colour.jpg": {"-baseline", "-sample", "2x1", "-quality", "60"},
		} {
			command := exec.Command("cjpeg", options...)
			command.Stdin = bytes.NewReader(ppm(scene(11, 350, 233)))
			file, err := command.Output()
			check(err)
			write(name, file)
		}
		write("page.jpg", []byte("<html><body>Not found</body></html>"))
		write("broken.png", encodePNG(scene(12, 100, 80))[:400])
	}
	files, err := os.ReadDir(dir)
	check(err)
	out := map[string][]byte{}
	for _, f := range files {
		file, err := os.ReadFile(filepath.Join(dir, f.Name()))
		check(err)
		out[f.Name()] = file
	}
	return out
}

// withPictures are properties that show these photos, and one that is not there.
func withPictures(pictures map[string][]byte) []property {
	var names []string
	for name := range pictures {
		names = append(names, name)
	}
	names = append(names, "missing.jpg")
	sort.Strings(names)
	var out []property
	for i := 0; i < len(names); i += 10 {
		type link struct {
			Href string `json:"href"`
		}
		var images []map[string]any
		for _, name := range names[i:min(i+10, len(names))] {
			images = append(images, map[string]any{"category": "photo",
				"links": map[string]link{"1000px": {Href: "http://photos.example/" + name}}})
		}
		list, err := json.Marshal(images)
		check(err)
		out = append(out, property{PropertyID: fmt.Sprintf("parity:photos-%d", i/10), Supplier: "hyperguest",
			Name: "Made Up Photos", Images: list})
	}
	return out
}

// scene is a house before a sky, with windows, a street and some noise.
func scene(number int64, w, h int) *image.RGBA {
	random := rand.New(rand.NewSource(number))
	out := image.NewRGBA(image.Rect(0, 0, w, h))
	horizon, west, east, roof := 0.5+random.Float64()*0.3, random.Float64()*0.4, 0.5+random.Float64()*0.45, 0.1+random.Float64()*0.3
	wall := [3]float64{120 + random.Float64()*120, 90 + random.Float64()*120, 60 + random.Float64()*120}
	bright := 150 + random.Float64()*170
	for y := range h {
		for x := range w {
			u, v := float64(x)/float64(w), float64(y)/float64(h)
			c := [3]float64{bright - 90*v - 30*u, bright - 60*v, bright + 20 - 20*v}
			if v > horizon {
				c = [3]float64{70 + 60*u, 75 + 50*u, 70 + 40*v}
			}
			if u > west && u < east && v > roof && v < horizon+0.1 {
				c = wall
				if int(u*24)%2 == 0 && int(v*18)%3 != 0 {
					c = [3]float64{30 + 40*v, 40 + 40*u, 60}
				}
			}
			noise := random.Float64()*10 - 5
			at := func(value float64) uint8 { return uint8(max(0, min(255, value+noise))) }
			out.SetRGBA(x, y, color.RGBA{R: at(c[0]), G: at(c[1]), B: at(c[2]), A: 255})
		}
	}
	return out
}

func shrink(from *image.RGBA, w, h int) *image.RGBA {
	out := image.NewRGBA(image.Rect(0, 0, w, h))
	b := from.Bounds()
	for y := range h {
		for x := range w {
			out.SetRGBA(x, y, from.RGBAAt(x*b.Dx()/w, y*b.Dy()/h))
		}
	}
	return out
}

func grey(from *image.RGBA) *image.Gray {
	out := image.NewGray(from.Bounds())
	for y := range from.Bounds().Dy() {
		for x := range from.Bounds().Dx() {
			out.Set(x, y, from.At(x, y))
		}
	}
	return out
}

func palette(from *image.RGBA) *image.Paletted {
	var colours color.Palette
	for i := range 64 {
		colours = append(colours, color.RGBA{R: uint8(i % 4 * 85), G: uint8(i / 4 % 4 * 85), B: uint8(i / 16 * 85), A: 255})
	}
	out := image.NewPaletted(from.Bounds(), colours)
	for y := range from.Bounds().Dy() {
		for x := range from.Bounds().Dx() {
			out.Set(x, y, from.At(x, y))
		}
	}
	return out
}

func flat(w, h int, value uint8) *image.Gray {
	out := image.NewGray(image.Rect(0, 0, w, h))
	for i := range out.Pix {
		out.Pix[i] = value
	}
	return out
}

// bars puts the photo between two black bars, as some suppliers do.
func bars(from *image.RGBA) *image.RGBA {
	for y := range from.Bounds().Dy() {
		for x := range from.Bounds().Dx() {
			if x < from.Bounds().Dx()/5 || x > from.Bounds().Dx()*4/5 {
				from.SetRGBA(x, y, color.RGBA{A: 255})
			}
		}
	}
	return from
}

func encode(picture image.Image, quality int) []byte {
	var out bytes.Buffer
	check(jpeg.Encode(&out, picture, &jpeg.Options{Quality: quality}))
	return out.Bytes()
}

func encodePNG(picture image.Image) []byte {
	var out bytes.Buffer
	check(png.Encode(&out, picture))
	return out.Bytes()
}

func ppm(from *image.RGBA) []byte {
	var out bytes.Buffer
	fmt.Fprintf(&out, "P6 %d %d 255\n", from.Bounds().Dx(), from.Bounds().Dy())
	for i := 0; i < len(from.Pix); i += 4 {
		out.Write(from.Pix[i : i+3])
	}
	return out.Bytes()
}

func seed(text string) uint32 {
	h := fnv.New64a()
	_, _ = h.Write([]byte(text))
	return binary.BigEndian.Uint32(h.Sum(nil)[4:])
}

func hasImages(p property) bool { return len(p.Images) > 0 }

// idFile names the properties whose id starts with prefix, and for which all of the tests are true.
func idFile(properties []property, prefix string, tests ...func(property) bool) string {
	var ids []string
	for _, p := range properties {
		ok := strings.HasPrefix(p.PropertyID, prefix)
		for _, test := range tests {
			ok = ok && test(p)
		}
		if ok {
			ids = append(ids, p.PropertyID)
		}
	}
	file, err := os.CreateTemp("", "parity-ids")
	check(err)
	defer file.Close()
	_, err = file.WriteString(strings.Join(ids, "\n"))
	check(err)
	return file.Name()
}

// writeExport keeps an export compressed, and returns a file as the service reads it.
func writeExport(dir, name string, rows [][]string) string {
	var text bytes.Buffer
	check(csv.NewWriter(&text).WriteAll(rows))
	plain := filepath.Join(os.TempDir(), name)
	check(os.WriteFile(plain, text.Bytes(), 0o644))
	writeCompressed(filepath.Join(dir, name+".gz"), text.Bytes())
	return plain
}

func read[T any](ctx context.Context, conn *pgx.Conn, file, dir string) []T {
	query, err := os.ReadFile(filepath.Join(dir, file))
	check(err)
	rows, err := conn.Query(ctx, string(query))
	check(err)
	out, err := pgx.CollectRows(rows, func(row pgx.CollectableRow) (T, error) {
		var text []byte
		var value T
		if err := row.Scan(&text); err != nil {
			return value, err
		}
		return value, json.Unmarshal(text, &value)
	})
	check(err)
	return out
}

func writeLines[T any](file string, values []T) {
	var text bytes.Buffer
	lines := json.NewEncoder(&text)
	lines.SetEscapeHTML(false)
	for _, value := range values {
		check(lines.Encode(value))
	}
	writeCompressed(file, text.Bytes())
}

func writeCompressed(file string, text []byte) {
	var out bytes.Buffer
	w, err := gzip.NewWriterLevel(&out, gzip.BestCompression)
	check(err)
	_, err = w.Write(text)
	check(err)
	check(w.Close())
	check(os.WriteFile(file, out.Bytes(), 0o644))
}

func check(err error) {
	if err != nil {
		panic(err)
	}
}
