package db

import (
	"compress/gzip"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"math/rand"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"testing"

	"abeds/internal/model"
)

// recorder writes one line for each call: what was asked, and the answer as rows of text. Long
// answers are kept as their first rows, their length and a hash of them all.
type recorder struct {
	t    *testing.T
	ctx  context.Context
	db   *DB
	repo *Repository
	out  *json.Encoder
	rand *rand.Rand
}

const keptRows = 12

func (r *recorder) write(call string, args map[string]any, rows []string) {
	sum := sha256.Sum256([]byte(strings.Join(rows, "\n")))
	line := map[string]any{
		"call": call, "args": args, "count": len(rows), "sha256": hex.EncodeToString(sum[:]),
		"first": rows[:min(len(rows), keptRows)],
	}
	if err := r.out.Encode(line); err != nil {
		r.t.Fatal(err)
	}
}

func (r *recorder) must(err error) {
	if err != nil {
		r.t.Helper()
		r.t.Fatal(err)
	}
}

func (r *recorder) texts(sql string) []string {
	rows, err := r.db.pool.Query(r.ctx, sql)
	r.must(err)
	defer rows.Close()
	out := []string{}
	for rows.Next() {
		var text string
		r.must(rows.Scan(&text))
		out = append(out, text)
	}
	r.must(rows.Err())
	return out
}

func row(fields ...any) string {
	texts := make([]string, len(fields))
	for i, field := range fields {
		switch f := field.(type) {
		case float64:
			texts[i] = strconv.FormatFloat(f, 'f', -1, 64)
		case *float64:
			texts[i] = "null"
			if f != nil {
				texts[i] = strconv.FormatFloat(*f, 'f', -1, 64)
			}
		case []string:
			texts[i] = strings.Join(f, "; ")
		default:
			texts[i] = fmt.Sprint(f)
		}
	}
	return strings.Join(texts, " | ")
}

func hotelRows(inside int, hotels []CanonicalCandidate) []string {
	rows := []string{row(inside)}
	for _, h := range hotels {
		rows = append(rows, row(h.HotelID, h.Name, h.City, h.CountryCode, h.Latitude, h.Longitude, h.StarRating))
	}
	return rows
}

// scopes are the supplier limits a selection is asked with. nil is no limit: there the function
// without a scope is called, because the scoped ones read nil as "none allowed".
var scopes = [][]string{nil, nil, nil, {}, {"iol"}, {"expedia", "hyperguest"}, {"juniper"}, {"unknown", `a","b\`}}

func (r *recorder) scope() []string { return scopes[r.rand.Intn(len(scopes))] }

func (r *recorder) cap() int {
	return []int{-1, 0, 1, 7, 50, 300, 1000, 5000, 9000}[r.rand.Intn(9)]
}

// picked is a statement both sides run to get the same ids, so that no list has to be stored.
func picked(column, table string, seed, count int) string {
	return fmt.Sprintf("SELECT %[1]s FROM own_portal.%[2]s ORDER BY md5(%[1]s || '%[3]d') LIMIT %[4]d", column, table, seed, count)
}

// TestParityCatalogue records what a search reads of the catalogue.
func TestParityCatalogue(t *testing.T) {
	dir, dsn := os.Getenv("CATALOGUE_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("CATALOGUE_GOLDEN_DIR and CATALOGUE_DSN are not set")
	}
	if !strings.Contains(dsn, "@127.0.0.1:5435/abeds_catalogue") {
		t.Fatal("this runs on the clone in the test container and nowhere else")
	}
	ctx := context.Background()
	database, err := Connect(ctx, dsn)
	if err != nil {
		t.Fatal(err)
	}
	defer database.Close()
	file, err := os.Create(filepath.Join(dir, "reads.jsonl.gz"))
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	zip := gzip.NewWriter(file)
	defer zip.Close()
	r := &recorder{t: t, ctx: ctx, db: database, repo: database.Repository(), out: json.NewEncoder(zip), rand: rand.New(rand.NewSource(20261224))}
	r.out.SetEscapeHTML(false)

	r.places()
	r.destinations()
	r.points()
	r.ids()
	r.content()
	r.rules()
}

func (r *recorder) places() {
	texts := []string{"", "  ", "Mecca", "mekke", " MEKKE", "Kayseri", "Er Riyad", "Riyadh", "cidde, suudi arabistan", "Jeddah",
		"Antalya Merkez", "Antalya", "Istanbul", "istanbul, istanbul, türkiye", "İstanbul", "no such place", "100%", "_", `\`, "Hilton"}
	texts = append(texts, r.texts(picked("name", "regions", 1, 150))...)
	texts = append(texts, r.texts(picked("upper(name_full)", "regions", 2, 80))...)
	texts = append(texts, r.texts("SELECT name FROM own_portal.regions GROUP BY name HAVING count(*) > 1 ORDER BY md5(name) LIMIT 150")...)
	texts = append(texts, r.texts("SELECT lower(city) FROM own_portal.properties WHERE city <> '' GROUP BY 1 ORDER BY md5(lower(city)) LIMIT 150")...)
	texts = append(texts, r.texts(picked("property_id", "properties", 3, 40))...)
	for _, text := range texts {
		found, err := r.repo.ResolveText(r.ctx, text)
		r.must(err)
		rows := []string{}
		if found != nil && found.Kind != "text" {
			rows = append(rows, row(found.Kind, found.Label, found.RegionID+found.City+strings.Join(found.PropertyIDs, "")))
			if found.Kind == "property" {
				rows[0] = row(found.Kind, found.Label, found.PropertyIDs[0])
			}
			if found.Kind == "region" {
				rows[0] = row(found.Kind, found.Label, found.RegionID)
			}
		}
		r.write("find_by_name", map[string]any{"text": text}, rows)
	}

	regions := append(r.texts(picked("region_id", "regions", 4, 200)),
		"178043", "6053839", "3051", "1680", "481", "1639", "654078240806088704", "6244543", "no such region", "")
	for _, id := range regions {
		place, err := r.repo.LocateRegion(r.ctx, id)
		rows := []string{}
		if err == nil {
			shape := "none"
			if place.HasGeom {
				shape = "outline"
			} else if place.HasCentre {
				shape = "radius"
			}
			rows = append(rows, row(place.DestinationID, shape, place.Label))
		} else if !errors.Is(err, ErrNotFound) {
			r.t.Fatal(err)
		}
		r.write("of_region", map[string]any{"region_id": id}, rows)
	}
}

// destinations starts with no outline cut, so its first call for each one cuts it.
func (r *recorder) destinations() {
	_, err := r.db.pool.Exec(r.ctx, "TRUNCATE own_portal.destination_polygon_parts")
	r.must(err)
	ids := r.texts(`SELECT destination_id FROM own_portal.destination_effective WHERE geom IS NOT NULL ORDER BY ST_NPoints(geom::geometry) DESC, 1 LIMIT 25`)
	ids = append(ids, r.texts(`SELECT de.destination_id FROM own_portal.destination_effective de WHERE geom IS NOT NULL ORDER BY md5(destination_id) LIMIT 40`)...)
	// Most outlines hold no hotel of the copy, so the rest are picked by a hotel inside.
	ids = append(ids, r.texts(`SELECT DISTINCT de.destination_id FROM (SELECT geog FROM own_portal.hotels ORDER BY md5(hotel_id) LIMIT 12) h
		JOIN own_portal.destination_effective de ON ST_Covers(de.geom::geometry, h.geog::geometry)`)...)
	ids = append(ids, r.texts(`SELECT DISTINCT de.destination_id FROM (SELECT geog FROM own_portal.hotels ORDER BY md5(hotel_id) LIMIT 6) h
		JOIN own_portal.destination_effective de ON de.geom IS NULL AND ST_DWithin(de.centre, h.geog, de.search_radius_m)`)...)
	ids = append(ids, r.texts(`SELECT de.destination_id FROM own_portal.destination_effective de WHERE geom IS NULL AND centre IS NOT NULL ORDER BY md5(destination_id) LIMIT 30`)...)
	ids = append(ids, r.texts(`SELECT destination_id FROM own_portal.destination_members WHERE region_id IN ('178043', '6053839', '3051', '1680', '481', '1639') ORDER BY 1`)...)
	slices.Sort(ids)
	for _, id := range slices.Compact(ids) {
		for range 2 {
			cap, scope := r.cap(), r.scope()
			hotels, inside, err := r.repo.CanonicalHotelsInDestination(r.ctx, id, cap)
			if scope != nil {
				hotels, inside, err = r.repo.CanonicalHotelsInDestinationScoped(r.ctx, id, cap, scope)
			}
			shape := "outline"
			if parts := r.parts(id); len(parts) == 0 {
				shape = "radius"
			}
			r.must(err)
			r.write("in_destination", map[string]any{"destination_id": id, "shape": shape, "cap": cap, "suppliers": scope}, hotelRows(inside, hotels))
		}
		r.write("parts", map[string]any{"destination_id": id}, r.parts(id))
	}

	// Outlines the reader has to answer without cutting them. Their pieces are dropped again, so that
	// the clone has none.
	uncut := r.texts(`SELECT DISTINCT de.destination_id FROM (SELECT geog FROM own_portal.hotels ORDER BY md5(hotel_id) DESC LIMIT 5) h
		JOIN own_portal.destination_effective de ON ST_Covers(de.geom::geometry, h.geog::geometry)`)
	for _, id := range uncut {
		if slices.Contains(ids, id) {
			continue
		}
		hotels, inside, err := r.repo.CanonicalHotelsInDestination(r.ctx, id, 200)
		r.must(err)
		r.write("in_uncut_destination", map[string]any{"destination_id": id, "shape": "outline", "cap": 200, "suppliers": nil}, hotelRows(inside, hotels))
		_, err = r.db.pool.Exec(r.ctx, "DELETE FROM own_portal.destination_polygon_parts WHERE destination_id = $1", id)
		r.must(err)
	}
}

func (r *recorder) parts(id string) []string {
	return r.texts("SELECT part_no || ' ' || md5(ST_AsEWKB(part)) FROM own_portal.destination_polygon_parts WHERE destination_id = '" + id + "' ORDER BY part_no")
}

func (r *recorder) points() {
	at := r.texts("SELECT latitude || ' ' || longitude FROM own_portal.hotels WHERE latitude IS NOT NULL AND longitude IS NOT NULL ORDER BY md5(hotel_id) LIMIT 220")
	at = append(at, "0 0", "-89.5 179.5", "24.7 -170")
	for i, text := range at {
		var lat, lng float64
		if _, err := fmt.Sscan(text, &lat, &lng); err != nil {
			r.t.Fatal(err)
		}
		lat, lng = lat+r.rand.Float64()/20, lng-r.rand.Float64()/20
		cap, scope := r.cap(), r.scope()
		if i%2 == 0 {
			radius := []float64{0, 750.5, 5000, 25000, 60000, 200000, 200000}[r.rand.Intn(7)]
			hotels, inside, err := r.repo.CanonicalHotelsNearPoint(r.ctx, lat, lng, radius, cap)
			if scope != nil {
				hotels, inside, err = r.repo.CanonicalHotelsNearPointScoped(r.ctx, lat, lng, radius, cap, scope)
			}
			r.must(err)
			r.write("near_point", map[string]any{"latitude": lat, "longitude": lng, "radius_m": radius, "cap": cap, "suppliers": scope}, hotelRows(inside, hotels))
			continue
		}
		height, width := r.rand.Float64()*2, r.rand.Float64()*3
		hotels, inside, err := r.repo.CanonicalHotelsInBBox(r.ctx, lat-height, lng-width, lat+height/2, lng+width/3, cap)
		if scope != nil {
			hotels, inside, err = r.repo.CanonicalHotelsInBBoxScoped(r.ctx, lat-height, lng-width, lat+height/2, lng+width/3, cap, scope)
		}
		r.must(err)
		r.write("in_viewport", map[string]any{"south": lat - height, "west": lng - width, "north": lat + height/2, "east": lng + width/3, "cap": cap, "suppliers": scope}, hotelRows(inside, hotels))
	}
}

func (r *recorder) ids() {
	for i := range 40 {
		count := []int{0, 1, 5, 80, 900, 6000}[i%6]
		hotels, properties := picked("hotel_id", "hotels", i, count), picked("property_id", "properties", i, count)
		both := fmt.Sprintf(`(%s) UNION ALL (%s) UNION ALL SELECT 'x","y'`, hotels, properties)
		cap, scope := r.cap(), r.scope()

		found, err := r.repo.CanonicalHotelsByIDs(r.ctx, r.texts(both), cap)
		if scope != nil {
			found, err = r.repo.CanonicalHotelsByIDsScoped(r.ctx, r.texts(both), cap, scope)
		}
		r.must(err)
		r.write("by_ids", map[string]any{"ids": both, "cap": cap, "suppliers": scope}, hotelRows(len(found), found))

		found, err = r.repo.CanonicalHotelsForProperties(r.ctx, r.texts(properties))
		if scope != nil {
			found, err = r.repo.CanonicalHotelsForPropertiesScoped(r.ctx, r.texts(properties), scope)
		}
		r.must(err)
		r.write("of_properties", map[string]any{"ids": properties, "suppliers": scope}, hotelRows(len(found), found))

		members, err := r.repo.HotelMembers(r.ctx, r.texts(hotels))
		r.must(err)
		rows := []string{}
		for _, m := range members {
			rows = append(rows, row(m.HotelID, m.PropertyID, m.Primary, m.SupplierID, m.SupplierOrganizationID, m.SupplierCode, m.Country))
		}
		r.write("members", map[string]any{"ids": hotels}, rows)
	}

	cities := r.texts("SELECT lower(city) FROM own_portal.properties WHERE city <> '' GROUP BY 1 ORDER BY count(*) DESC, 1 LIMIT 60")
	names := []string{"", "", "", "hilton", "Suites", "100%", "_", `\`, "a", "otel"}
	stars := []*float64{nil, nil, nil, ptr(0), ptr(3), ptr(3.5), ptr(4.1), ptr(5)}
	for i := range 260 {
		f := CandidateFilter{
			City: cities[r.rand.Intn(len(cities))], NameContains: names[r.rand.Intn(len(names))],
			StarMin: stars[r.rand.Intn(len(stars))], StarMax: stars[r.rand.Intn(len(stars))],
			CountryCode: []string{"", "", "sa", "TR", "AE"}[r.rand.Intn(5)], SupplierCodes: r.scope(), Limit: 5000,
		}
		switch i % 4 {
		case 0:
			f.City = ""
			if f.NameContains == "" {
				f.NameContains = "resort"
			}
		case 1, 2:
			f.NameContains, f.CountryCode = "", ""
		}
		if i%10 == 1 {
			f.Limit = 20
		}
		ids, err := r.repo.FetchCandidateIDs(r.ctx, f)
		r.must(err)
		r.write("ids_of", map[string]any{"city": f.City, "country_code": f.CountryCode, "name_contains": f.NameContains, "star_min": f.StarMin,
			"star_max": f.StarMax, "suppliers": f.SupplierCodes, "cap": f.Limit}, ids)
	}
}

func ptr(f float64) *float64 { return &f }

func (r *recorder) content() {
	// The rows setup.sql changed are the first ones by the hash of their id.
	properties := []string{"SELECT property_id FROM own_portal.properties ORDER BY md5(property_id) LIMIT 1000", "SELECT 'no such property'", "SELECT 'x' LIMIT 0"}
	rooms := []string{"SELECT property_id FROM own_portal.rooms ORDER BY md5(room_id) LIMIT 9000"}
	for i := range 12 {
		properties = append(properties, picked("property_id", "properties", 100+i, 500*(i%4)+1))
		rooms = append(rooms, picked("property_id", "properties", 200+i, 300*(i%4)+1))
	}
	for _, sql := range properties {
		ids := r.texts(sql)
		found := []CandidateProperty{}
		if len(ids) > 0 {
			var err error
			found, err = r.repo.FetchCandidates(r.ctx, CandidateFilter{PropertyIDs: ids, Limit: len(ids), OmitImages: true})
			r.must(err)
		}
		rows := []string{}
		for _, p := range found {
			rows = append(rows, row(p.PropertyID, p.Name, p.CategoryName, p.Address, p.City, p.CountryCode, p.Latitude, p.Longitude, p.Star, p.AmenityNames))
		}
		r.write("properties", map[string]any{"ids": sql}, rows)

		images, err := r.repo.FetchPropertyImages(r.ctx, ids)
		r.must(err)
		r.write("images", map[string]any{"ids": sql}, imageRows(images))
	}
	for _, sql := range rooms {
		found, err := r.repo.FetchRoomsForProperties(r.ctx, r.texts(sql), false)
		r.must(err)
		rows := []string{}
		for _, m := range found {
			rows = append(rows, row(m.PropertyID, m.RoomID, m.Name, m.RoomCategory, m.BedSummary, m.MaxOccupancy, m.ViewType, m.Tags, m.AmenityNames))
		}
		r.write("rooms", map[string]any{"ids": sql}, rows)
	}
	for i := range 8 {
		sql := picked("room_id", "rooms", i, 700*i)
		found, err := r.repo.CanonicalRoomIDs(r.ctx, r.texts(sql))
		r.must(err)
		rows := []string{}
		for source, canonical := range found {
			rows = append(rows, row(source, canonical))
		}
		slices.Sort(rows)
		r.write("canonical_ids", map[string]any{"ids": sql}, rows)
	}
}

func imageRows(images map[string][]model.Image) []string {
	rows := []string{}
	for id, list := range images {
		fields := []any{id, len(list)}
		for _, image := range list {
			fields = append(fields, image.URL, image.Caption, image.Hero, image.Category)
		}
		rows = append(rows, row(fields...))
	}
	slices.Sort(rows)
	return rows
}

func (r *recorder) rules() {
	table, err := r.repo.LoadFXRates(r.ctx)
	r.must(err)
	rows := []string{row(table.UpdatedAt().UnixMicro())}
	rates := table.Rates()
	for _, code := range table.Codes() {
		rows = append(rows, row(code, rates[code]))
	}
	r.write("fx_rates", nil, rows)

	active, err := r.repo.ActiveSupplierCodes(r.ctx)
	r.must(err)
	priorities, err := r.repo.SupplierPriorities(r.ctx)
	r.must(err)
	rows = []string{}
	for code, priority := range priorities {
		rows = append(rows, row(code, slices.Contains(active, code), priority))
	}
	slices.Sort(rows)
	r.write("suppliers", nil, rows)

	set, err := r.repo.LoadSupplierAccessRules(r.ctx)
	r.must(err)
	rows = []string{}
	for _, c := range set.Clients {
		rows = append(rows, row("client", c.APIKey, len(c.SupplierCodes), c.SupplierCodes))
	}
	for _, a := range set.Agencies {
		rows = append(rows, row("agency", a.ID, a.ParentID, a.HasRule, a.SupplierCodes, a.CountryCode))
	}
	for _, b := range set.Bindings {
		rows = append(rows, row("account", b.APIKey, b.AgencyID, b.SupplierCode, b.AccountID))
	}
	for _, c := range set.ClientCountries {
		rows = append(rows, row("country", c.APIKey, c.CountryCode))
	}
	slices.Sort(rows)
	r.write("supplier_access", nil, rows)
}
