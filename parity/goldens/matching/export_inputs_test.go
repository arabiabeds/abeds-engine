package matching

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/json"
	"flag"
	"fmt"
	"math"
	"math/rand"
	"os"
	"path/filepath"
	"slices"
	"sort"
	"strings"
	"testing"
	"unicode"

	"abeds/internal/db"
	"abeds/internal/extbuildings"
	"abeds/internal/extplaces"
	"abeds/internal/imagehash"
	"abeds/internal/roomlist"
)

// Exports the inputs behind the two goldens, and a second page that stresses
// what the goldens leave out, for the Rust port (crates/matching).
//
// Run it on GOARCH=amd64: on arm64 Go fuses x*y+z, which moves the last bits of
// both the synthetic coordinates and the scores. The export refuses to run
// where the score golden does not reproduce.
var (
	exportDir     = flag.String("export-dir", "", "write the golden inputs and the small stress pages here")
	exportExtra   = flag.String("export-extra", "", "write the large stress pages and the primitive tables here")
	exportRescore = flag.String("export-rescore", "", "rescore the hotel pages of this directory on this architecture and count the differences")
)

type xCandidate struct {
	ID       string            `json:"id"`
	Property string            `json:"property,omitempty"`
	Supplier string            `json:"supplier,omitempty"`
	Name     string            `json:"name,omitempty"`
	City     string            `json:"city,omitempty"`
	Country  string            `json:"country,omitempty"`
	Postal   string            `json:"postal,omitempty"`
	Address  string            `json:"address,omitempty"`
	Lat      float64           `json:"lat,omitempty"`
	Lng      float64           `json:"lng,omitempty"`
	Star     float64           `json:"star,omitempty"`
	Phone    string            `json:"phone,omitempty"`
	Giata    string            `json:"giata,omitempty"`
	Codes    map[string]string `json:"codes,omitempty"`
	Refs     map[string]string `json:"refs,omitempty"`
}

func toX(c Candidate) xCandidate {
	return xCandidate{c.HotelID, c.PropertyID, c.Supplier, c.Name, c.City, c.CountryCode, c.PostalCode, c.Address,
		c.Latitude, c.Longitude, c.StarRating, c.Phone, c.GiataCode, c.ExternalCodes, c.SourceRefs}
}

func (x xCandidate) candidate() Candidate {
	return Candidate{HotelID: x.ID, PropertyID: x.Property, Supplier: x.Supplier, Name: x.Name, City: x.City,
		CountryCode: x.Country, PostalCode: x.Postal, Address: x.Address, Latitude: x.Lat, Longitude: x.Lng,
		StarRating: x.Star, Phone: x.Phone, GiataCode: x.Giata, ExternalCodes: x.Codes, SourceRefs: x.Refs}
}

type xSource struct {
	xCandidate
	Counterparts []xCandidate `json:"counterparts"`
}

type xCityPair struct {
	A      string `json:"a"`
	B      string `json:"b"`
	Hotels int    `json:"hotels"`
}

type xPlace struct {
	Source  string `json:"source"`
	PlaceID string `json:"place_id"`
	Rank    int    `json:"rank"`
	Status  string `json:"status"`
}

type xBuilding struct {
	Source     string `json:"source"`
	BuildingID string `json:"building_id"`
	Complex    bool   `json:"complex"`
}

type xHotelPage struct {
	Sources       []xSource                  `json:"sources"`
	SharedPhones  []string                   `json:"shared_phones,omitempty"`
	SuspectCoords [][2]int64                 `json:"suspect_coords,omitempty"`
	CityPairs     []xCityPair                `json:"city_pairs,omitempty"`
	GenericImages []uint64                   `json:"generic_images,omitempty"`
	Images        map[string][]uint64        `json:"images,omitempty"`
	Places        map[string][]xPlace        `json:"places,omitempty"`
	Buildings     map[string]xBuilding       `json:"buildings,omitempty"`
	Rooms         map[string][]roomlist.Room `json:"rooms,omitempty"`
}

func hotelPageOf(p synthPage) xHotelPage {
	x := xHotelPage{SharedPhones: sortedSet(p.sharedPhones)}
	for k := range p.suspect {
		x.SuspectCoords = append(x.SuspectCoords, [2]int64{k.Lat, k.Lng})
	}
	sort.Slice(x.SuspectCoords, func(i, j int) bool {
		a, b := x.SuspectCoords[i], x.SuspectCoords[j]
		return a[0] < b[0] || (a[0] == b[0] && a[1] < b[1])
	})
	for _, s := range p.sources {
		xs := xSource{xCandidate: toX(s)}
		for _, c := range p.counterparts[s.HotelID] {
			xs.Counterparts = append(xs.Counterparts, toX(c))
		}
		x.Sources = append(x.Sources, xs)
	}
	return x
}

// page and scorer read the exported form back, so what is scored is what a
// reader of the file sees.
func (x xHotelPage) page() synthPage {
	p := synthPage{counterparts: map[string][]Candidate{}, sharedPhones: map[string]bool{}, suspect: map[CoordKey]bool{}}
	for _, s := range x.Sources {
		p.sources = append(p.sources, s.candidate())
		var list []Candidate
		for _, c := range s.Counterparts {
			list = append(list, c.candidate())
		}
		p.counterparts[s.ID] = list
	}
	for _, k := range x.SharedPhones {
		p.sharedPhones[k] = true
	}
	for _, k := range x.SuspectCoords {
		p.suspect[CoordKey{k[0], k[1]}] = true
	}
	return p
}

func (x xHotelPage) scorer() Scorer {
	s := x.page().scorer()
	var pairs []db.CityPair
	for _, p := range x.CityPairs {
		pairs = append(pairs, db.CityPair{A: p.A, B: p.B, Hotels: p.Hotels})
	}
	s.CityPairs = LearnCityPairs(pairs, CityPairMinHotels)
	s.GenericImages = map[uint64]bool{}
	for _, h := range x.GenericImages {
		s.GenericImages[h] = true
	}
	s.Images = map[string][]imagehash.Image{}
	for id, hashes := range x.Images {
		for _, h := range hashes {
			s.Images[id] = append(s.Images[id], imagehash.Image{DHash: h})
		}
	}
	s.ExternalPlaces = map[string][]extplaces.Ref{}
	for id, refs := range x.Places {
		for _, r := range refs {
			s.ExternalPlaces[id] = append(s.ExternalPlaces[id], extplaces.Ref{Source: r.Source, PlaceID: r.PlaceID, Rank: r.Rank, Status: r.Status})
		}
	}
	s.Buildings = map[string]extbuildings.Ref{}
	for id, b := range x.Buildings {
		s.Buildings[id] = extbuildings.Ref{Source: b.Source, BuildingID: b.BuildingID, Complex: b.Complex}
	}
	s.Rooms = ParseRoomLists(x.Rooms)
	return s
}

// lines is scoreGoldenLines over an exported page and its full scorer.
func (x xHotelPage) lines() []string {
	page, scorer := x.page(), x.scorer()
	plain := Scorer{Weights: DefaultWeights()}
	var out []string
	n := 0
	for _, src := range page.sources {
		list := page.counterparts[src.HotelID]
		for _, dst := range list {
			if src.HotelID == dst.HotelID || (src.Supplier != "" && src.Supplier == dst.Supplier) {
				out = append(out, fmt.Sprintf("%s %s rejected", src.HotelID, dst.HotelID))
				continue
			}
			out = append(out, goldenLine(src, dst, "among", scorer.ScoreAmong(src, dst, list)))
			if n%4 == 0 {
				out = append(out, goldenLine(src, dst, "plain", plain.Score(src, dst)))
			}
			n++
		}
	}
	return out
}

// ---- text that stresses folding ----

type mangler struct{ *rand.Rand }

func (m mangler) one(xs ...string) string { return xs[m.Intn(len(xs))] }

func (m mangler) eachRune(s string, p float64, f func(rune) string) string {
	var b strings.Builder
	for _, r := range s {
		if m.Float64() < p {
			b.WriteString(f(r))
		} else {
			b.WriteRune(r)
		}
	}
	return b.String()
}

func (m mangler) anyRune() rune {
	for {
		r := rune(m.Intn(unicode.MaxRune + 1))
		if m.Intn(3) > 0 {
			r = rune(m.Intn(0x3000))
		}
		if r != 0 && (r < 0xD800 || r > 0xDFFF) {
			return r
		}
	}
}

// text rewrites s the way a supplier feed might, or worse.
func (m mangler) text(s string) string {
	for range 1 + m.Intn(2) {
		switch m.Intn(18) {
		case 0:
			s = strings.NewReplacer("i", "ı", "I", "İ").Replace(s)
		case 1:
			s = strings.ToUpper(strings.NewReplacer("i", "İ").Replace(s))
		case 2:
			s = strings.NewReplacer("ss", "ß", "s", "ß").Replace(s)
		case 3:
			s = m.eachRune(s, 0.2, func(r rune) string { return string(r) + m.one("\u0301", "\u0307", "\u0327", "\u0308", "\u064E") })
		case 4:
			s = m.eachRune(s, 0.7, func(r rune) string {
				if r > ' ' && r < 0x7F {
					return string(r + 0xFEE0)
				}
				return string(r)
			})
		case 5:
			s = s + " " + m.one("فندق الأيام", "فُنْدُق", "مكة المكرمة", "١٢٣", "برج الساعة", "الـهـدى")
		case 6:
			s = m.one("فندق الأيام", "أجنحة طيبة", "برج الساعة ٧")
		case 7:
			s = m.one("", " ", "   \t\n", "\u3000", "\u00a0", "--", "'’`", "\u200b", "!!! ???")
		case 8:
			s = strings.ReplaceAll(s, " ", m.one("\u00a0", "\u2009", "\u200d", "-", " & ", "\u3000", "  ", "·", "/"))
		case 9:
			s = m.eachRune(s, 0.3, func(r rune) string {
				switch unicode.ToLower(r) {
				case 'k':
					return "\u212A"
				case 'a':
					return m.one("å", "Å", "\u212B", "ā", "ᾀ", "а")
				case 'o':
					return m.one("ø", "Ō", "ο", "ő", "０")
				case 's':
					return m.one("ſ", "Σ", "ς", "Ş", "ẞ")
				case 'e':
					return m.one("Ê", "ě", "е", "É")
				case 'd':
					return m.one("ǅ", "đ", "Ð")
				}
				return string(r)
			})
		case 10:
			s = s + " " + m.one("ΟΔΟΣ", "МОСКВА", "東京ホテル", "호텔", "โรงแรม", "होटल", "ŒUVRE", "ŉ", "ﬁn", "𝐇otel", "Ⅳ", "½", "²", "🏨", "ꟋX", "𖺠")
		case 11:
			s = m.eachRune(s, 0.08, func(rune) string { return string(m.anyRune()) })
		case 12:
			s = s + m.one(" by IHG", ", Autograph Collection", " an IHG Hotel", " by Hilton Worldwide", ", The Luxury Collection",
				" Curio Collection by Hilton", " a Tribute Portfolio Resort", " by Marriott Bonvoy", " MGallery Hotel Collection")
		case 13:
			s = m.one("Al ", "El ", "As ", "Al-", "al", "The ", "Dar Al ", "Ar R", "Ass") + s
		case 14:
			s = m.eachRune(s, 0.25, func(r rune) string { return string(r) + string(r) })
		case 15:
			s = strings.ReplaceAll(s, "a", "ah ")
		case 16:
			s = s + " " + m.one("1", "2", "٢", "２", "IV", "ix", "x", "007", "7", "12b", "V")
		default:
			s = s + " " + m.one("Apartments", "B&B", "Holiday Park", "Guest House", "Appart'hôtel", "Pension", "Villa", "Hostel", "Funduq", "Otel", "Mecca", "Makkah", "Riyadh")
		}
	}
	return s
}

func (m mangler) digits(s string) string {
	return m.eachRune(s, 0.3, func(r rune) string {
		if r >= '0' && r <= '9' {
			return m.one(string(r), string(r+0xFEE0), string(r-'0'+0x0660), " "+string(r))
		}
		return string(r)
	})
}

// ---- the hotel stress page ----

var (
	stressRoomClasses = []string{"Deluxe", "Standard", "DLX", "Executive", "Superior", "Royal", "std", "Grand", ""}
	stressRoomKinds   = []string{"Room", "Suite", "Triple", "Quad", "Dbl Room", "1 Bedroom Apartment", "Two Bed Room Villa", "Single Bed Room", "Studio", "2bedroom apt", "Twin", "Double Room Single Use"}
	stressRoomTails   = []string{"", "", "Haram View", "Kaaba view", "Partial Sea View", "Hajar Tower", "Safwah Tower", "East Wing", "Bosphorus View", "Ottoman", "Zamzam", "cityview", "HV", "35m2", "View", "Orchid Garden View", "Marwah Building", "Panoramic", "Seraglio"}
	stressRoomNoise   = []string{"Room Assigned on Arrival", "Run of House", "ROH", "", "--", "غرفة", "Ｄｅｌｕｘｅ Ｒｏｏｍ", "DELUXE SUİTE", "Kral Dairesi"}
)

func (m mangler) roomName() string {
	if m.Intn(15) == 0 {
		return m.one(stressRoomNoise...)
	}
	return strings.TrimSpace(m.one(stressRoomClasses...) + " " + m.one(stressRoomKinds...) + ", " + m.one(stressRoomTails...))
}

func (m mangler) roomList() []roomlist.Room {
	var out []roomlist.Room
	for range m.Intn(8) {
		r := roomlist.Room{Name: m.roomName()}
		if m.Intn(2) == 0 {
			r.MaxOccupancy = m.Intn(6)
			r.AreaSqM = float64(m.Intn(800)) / 10
		}
		out = append(out, r)
	}
	return out
}

// hash is a dHash with enough structure to count, or now and then a flat one.
func (m mangler) hash() uint64 {
	switch m.Intn(12) {
	case 0:
		return 0
	case 1:
		return ^uint64(0) << m.Intn(6)
	}
	return m.Uint64()
}

func (m mangler) near(h uint64) uint64 {
	for range m.Intn(11) {
		h ^= 1 << m.Intn(64)
	}
	return h
}

// newStressPage is newSynthPage with the text mangled and every kind of page
// evidence attached: images, places, buildings, room lists, learned cities.
func newStressPage(seed int64, nSources int) xHotelPage {
	page := newSynthPage(seed, nSources, 1, 12)
	m := mangler{rand.New(rand.NewSource(seed + 1))}
	x := hotelPageOf(page)
	x.Images, x.Places = map[string][]uint64{}, map[string][]xPlace{}
	x.Buildings, x.Rooms = map[string]xBuilding{}, map[string][]roomlist.Room{}
	for range 4 {
		x.GenericImages = append(x.GenericImages, m.Uint64())
	}
	x.CityPairs = []xCityPair{{"Dubai", "Bur Dubai", 2}, {"DUBAI", "bur dubaı", 1}, {"Makkah", "Mecca", 5}, {"Mecca", "Makkah City", 2},
		{"Bangalore", "Bengaluru", 3}, {"İstanbul", "Fatih", 9}, {"Istanbul", "İstanbul", 7}, {"", "Belek", 4}, {"Straße", "Strasse", 8}}

	base := func(c *xCandidate) {
		c.Property = "P" + c.ID
		switch m.Intn(12) {
		case 0:
			c.City = m.text(c.City)
		case 1:
			c.City = m.one("Bur Dubai", "Fatih", "Makkah City", "")
		}
		if m.Intn(4) == 0 {
			c.Country = m.one("SA", " sa", "sa ", "HK", "CN", "mo", "Mo\u00a0", "", "TR", "tr")
		}
		switch m.Intn(12) {
		case 0:
			c.Postal = " " + strings.ToLower("SK"+c.Postal) + "\u3000"
		case 1:
			c.Postal = "ſ\u212A" + c.Postal
		case 2:
			c.Postal = m.one("ı1", "I1", "i1", "İ1", "ΣΑΣ", "σας", "ß", "ẞ", "Ａ１", "ａ１")
		}
		switch m.Intn(10) {
		case 0:
			c.Address = m.one("Via Guglielmo Marconi, 47/E, Roma", "#204, Prashant Extension", ", , 9-11 Bath Road", "12", "12,", "12A Main St",
				"No:5 K:2, Lara Yolu", "１２ Bath Road", "Straße 7 b", "Sanur, Bali, Indonesia", "--, 5 Main St", "7 7 7", "İstiklal Cd. 12 a", "12 A")
		case 1:
			c.Address = m.text(c.Address)
		}
		switch m.Intn(14) {
		case 0:
			c.Phone = m.digits(c.Phone)
		case 1:
			c.Phone = m.one("12345678", "+1 (123) 456-7890", "15555555", "9876543210", "1234567", "44/1202/554794", "44-01202-554794", "٠١٢٣٤٥٦٧٨٩")
		}
		if m.Intn(6) == 0 {
			c.Star += 0.5
		}
	}
	for i := range x.Sources {
		s := &x.Sources[i]
		base(&s.xCandidate)
		if m.Intn(4) == 0 {
			s.Name = m.text(s.Name)
		}
		prop := s.Property
		if m.Intn(2) == 0 {
			for range 1 + m.Intn(6) {
				x.Images[prop] = append(x.Images[prop], m.hash())
			}
			if m.Intn(4) == 0 {
				x.Images[prop] = append(x.Images[prop], x.GenericImages[m.Intn(4)], x.Images[prop][0])
			}
		}
		if m.Intn(2) == 0 {
			x.Rooms[prop] = m.roomList()
		}
		if m.Intn(2) == 0 {
			x.Buildings[prop] = xBuilding{extbuildings.SourceOverture, "B" + s.ID, m.Intn(5) == 0}
		}
		place := func(id string) []xPlace {
			var out []xPlace
			if m.Intn(3) > 0 {
				out = append(out, xPlace{extplaces.SourceOverture, "O" + id, 1, m.one(extplaces.StatusConfident, extplaces.StatusConfident, extplaces.StatusAmbiguous)})
			}
			if m.Intn(2) == 0 {
				out = append(out, xPlace{extplaces.SourceGoogle, "G" + id, 1, extplaces.StatusRanked},
					xPlace{extplaces.SourceGoogle, m.one("GX1", "GX2", "G"+s.ID), 2, extplaces.StatusRanked})
			}
			return out
		}
		if m.Intn(2) == 0 {
			x.Places[prop] = place(s.ID)
		}
		seen := map[string]bool{s.ID: true}
		for j := range s.Counterparts {
			c := &s.Counterparts[j]
			if seen[c.ID] || c.Supplier == s.Supplier {
				continue // the pairs a guard refuses stay as they are
			}
			seen[c.ID] = true
			if m.Intn(6) == 0 {
				c.Name = s.Name
			}
			base(c)
			if m.Intn(4) == 0 {
				c.Name = m.text(c.Name)
			}
			if imgs := x.Images[prop]; len(imgs) > 0 && m.Intn(3) == 0 {
				for range 1 + m.Intn(3) {
					x.Images[c.Property] = append(x.Images[c.Property], m.near(imgs[m.Intn(len(imgs))]))
				}
			}
			if m.Intn(3) == 0 {
				x.Images[c.Property] = append(x.Images[c.Property], m.hash())
			}
			if rooms := x.Rooms[prop]; len(rooms) > 0 && m.Intn(3) == 0 {
				list := slices.Clone(rooms)
				m.Shuffle(len(list), func(a, b int) { list[a], list[b] = list[b], list[a] })
				if m.Intn(3) == 0 {
					list = append(list[1:], roomlist.Room{Name: m.roomName()})
				}
				x.Rooms[c.Property] = list
			} else if m.Intn(3) == 0 {
				x.Rooms[c.Property] = m.roomList()
			}
			if b, ok := x.Buildings[prop]; ok && m.Intn(4) == 0 {
				b.Complex = m.Intn(6) == 0
				x.Buildings[c.Property] = b
			} else if m.Intn(3) == 0 {
				x.Buildings[c.Property] = xBuilding{extbuildings.SourceOverture, "B" + c.ID, false}
			}
			switch m.Intn(5) {
			case 0:
				x.Places[c.Property] = place(s.ID)
			case 1:
				x.Places[c.Property] = place(c.ID)
			}
			if m.Intn(40) == 0 && (c.Lat != 0 || c.Lng != 0) {
				k := CoordKeyOf(c.Lat, c.Lng)
				x.SuspectCoords = append(x.SuspectCoords, [2]int64{k.Lat, k.Lng})
			}
		}
	}
	return x
}

// ---- rooms ----

type xRoomRun struct {
	Threshold float64  `json:"threshold"`
	Hold      []string `json:"hold,omitempty"`
	// Rejected applies the page's rejected pairs; Survivors lets every merge
	// that is not refused absorb one of its sides.
	Rejected  bool `json:"rejected,omitempty"`
	Survivors bool `json:"survivors,omitempty"`
}

type xRoomPage struct {
	Rows     []db.RoomProposalCandidate `json:"rows"`
	Rejected [][2]string                `json:"rejected,omitempty"`
	Runs     []xRoomRun                 `json:"runs"`
}

// survivingRoomStore merges like the database: one side absorbs the other.
type survivingRoomStore struct{ recordingRoomStore }

func (s *survivingRoomStore) MergeCanonical(ctx context.Context, entity db.MergeEntity, idA, idB, actor string) (db.MergeResult, error) {
	r, err := s.recordingRoomStore.MergeCanonical(ctx, entity, idA, idB, actor)
	if err != nil {
		return r, err
	}
	if strings.HasSuffix(idA, "3") || strings.HasSuffix(idA, "4") {
		return db.MergeResult{Merged: true, SurvivorID: idB, AbsorbedID: idA}, nil
	}
	return db.MergeResult{Merged: true, SurvivorID: idA, AbsorbedID: idB}, nil
}

func (x xRoomPage) rejectedKeys() map[string]bool {
	out := map[string]bool{}
	for _, p := range x.Rejected {
		out["room:"+p[0]+":"+p[1]] = true
	}
	return out
}

// lines is roomGoldenLines over an exported page and its list of runs.
func (x xRoomPage) lines(t testing.TB) []string {
	cands := toMatchCandidates(x.Rows)
	var out []string
	prop := func(kind string, p RoomProposal) string {
		return fmt.Sprintf("%s %s %s %s %s %s|%s|%s|%s|%s|%s|%s|%s|%s|%s|%s|%s|%s",
			kind, p.CanonicalHotelID, p.IDA, p.IDB, hexFloat(p.Score), strings.Join(p.Signals, ","),
			p.CanonicalRoomIDA, p.CanonicalRoomIDB, p.SourceRoomIDA, p.SourceRoomIDB, p.SupplierA, p.SupplierB,
			p.PropCodeA, p.PropCodeB, p.NameA, p.NameB, p.NormalizedNameA, p.NormalizedNameB)
	}
	for _, p := range ProposeExactRooms(cands) {
		out = append(out, prop("exact", p))
	}
	for _, p := range ProposeSimilarRooms(cands) {
		out = append(out, prop("similar", p))
	}
	for _, rec := range DetectAmbiguousRooms(cands) {
		var counts, ids []string
		for s, n := range rec.SupplierCounts {
			counts = append(counts, fmt.Sprintf("%s=%d", s, n))
		}
		sort.Strings(counts)
		for _, c := range rec.Candidates {
			ids = append(ids, c.CanonicalRoomID+"/"+c.NormalizedName)
		}
		out = append(out, fmt.Sprintf("ambiguous %s %q %s %s", rec.CanonicalHotelID, rec.NormalizedName, strings.Join(counts, ","), strings.Join(ids, ",")))
	}
	for _, run := range x.Runs {
		o := roomProcessOptions{threshold: run.Threshold, applyWorkers: 1, hold: map[string]bool{}}
		for _, c := range run.Hold {
			o.hold[c] = true
		}
		if run.Rejected {
			o.rejected = x.rejectedKeys()
		}
		rec := &recordingRoomStore{}
		var store RoomStore = rec
		if run.Survivors {
			s := &survivingRoomStore{}
			store, rec = s, &s.recordingRoomStore
		}
		res, err := processRoomCandidates(context.Background(), store, x.Rows, o)
		if err != nil {
			t.Fatal(err)
		}
		out = append(out, fmt.Sprintf("process %v %+v", run.Threshold, res))
		out = append(out, rec.writes...)
	}
	// One line per entry whatever a name holds, so the file reads by line.
	for i, l := range out {
		out[i] = strings.NewReplacer("\n", "\\n", "\r", "\\r").Replace(l)
	}
	return out
}

func newStressRooms(seed int64, hotels int) xRoomPage {
	m := mangler{rand.New(rand.NewSource(seed + 1))}
	rows := newSynthRoomRows(seed, hotels, 4, 18)
	n := len(rows)
	var out []db.RoomProposalCandidate
	add := func(r db.RoomProposalCandidate, supplier, name string) db.RoomProposalCandidate {
		n++
		r.CanonicalRoomID, r.SourceRoomID = fmt.Sprintf("R%09d", n), fmt.Sprintf("%s-%d", supplier, n)
		r.SupplierCode, r.Name, r.RoomCode = supplier, name, ""
		r.PropertyID, r.SupplierPropertyCode = "P-"+supplier+"-"+r.CanonicalHotelID, supplier+"-"+r.CanonicalHotelID
		return r
	}
	codeOf := map[string]string{} // hotel -> the last expedia room code
	for i, r := range rows {
		if m.Intn(5) == 0 {
			r.Name = m.text(r.Name)
		}
		if r.SupplierCode == "expedia" && m.Intn(2) == 0 {
			r.RoomCode = fmt.Sprintf("%d", 100+m.Intn(900000000))
			codeOf[r.CanonicalHotelID] = r.RoomCode
		}
		if r.SupplierCode == "juniper" && m.Intn(3) == 0 {
			r.RoomCode = codeOf[r.CanonicalHotelID]
		}
		// A canonical room already holding two rows, a row with no canonical
		// room, and codes written with spaces.
		switch m.Intn(30) {
		case 0:
			if i > 0 && rows[i-1].CanonicalHotelID == r.CanonicalHotelID {
				r.CanonicalRoomID = rows[i-1].CanonicalRoomID
			}
		case 1:
			r.CanonicalRoomID = ""
		case 2:
			r.SupplierCode = m.one("", " juniper ", "\u00a0")
		case 3:
			r.CanonicalHotelID = " " + r.CanonicalHotelID + "\t"
		}
		out = append(out, r)
		if m.Intn(4) == 0 {
			hg := add(r, "hyperguest", r.Name)
			out = append(out, hg)
			for range m.Intn(3) {
				out = append(out, add(r, "hyperguest", r.Name+m.one(" - FIT BB", " RO", ", Full Breakfast", " Room Only", " (Non Refundable)", " with free hot breakfast", "")))
			}
		}
		switch m.Intn(25) {
		case 0:
			out = append(out, add(r, "hyperguest", m.one("Room Only", "BB", "Deluxe Room (F)", "Dorm Bed Female", "Room 102", "Room 0102", "A Bed in Dorm B")))
		case 1:
			out = append(out, add(r, m.one("expedia", "juniper"), r.Name+" "+m.one("102", "104", "West Wing", "not accessible", "NSMK", "with tub", "Pavillion", "Pavilion", "VIP", "II")))
		}
	}
	x := xRoomPage{Rows: out}
	cands := toMatchCandidates(out)
	for _, ps := range [][]RoomProposal{ProposeExactRooms(cands), ProposeSimilarRooms(cands), proposalsOfClass(cands, RoomClassBase, nil)} {
		for _, p := range ps {
			if m.Intn(8) == 0 {
				x.Rejected = append(x.Rejected, [2]string{p.IDA, p.IDB})
			}
		}
	}
	x.Runs = []xRoomRun{
		{Threshold: 0}, {Threshold: 0.8}, {Threshold: AutoApplyDefault, Survivors: true}, {Threshold: 0.7, Rejected: true, Survivors: true},
		{Threshold: 0.7, Hold: []string{RoomClassBase, RoomClassSimilar}, Survivors: true}, {Threshold: AutoApplyOff, Rejected: true},
	}
	return x
}

// ---- files ----

func writeJSON(t testing.TB, path string, v any) {
	t.Helper()
	raw, err := json.Marshal(v)
	if err != nil {
		t.Fatal(err)
	}
	var buf bytes.Buffer
	zw, _ := gzip.NewWriterLevel(&buf, gzip.BestCompression)
	zw.Write(raw)
	zw.Close()
	if err := os.WriteFile(path, buf.Bytes(), 0o644); err != nil {
		t.Fatal(err)
	}
	t.Logf("%s: %d bytes", path, buf.Len())
}

func writeHotelPage(t testing.TB, dir, name string, x xHotelPage) {
	lines := x.lines()
	writeJSON(t, filepath.Join(dir, name+"_inputs.json.gz"), x)
	writeGolden(t, filepath.Join(dir, name+"_golden.txt.gz"), lines)
	fired := map[string]int{}
	for _, l := range lines {
		if _, f, ok := strings.Cut(l, "fired="); ok {
			for _, s := range strings.Split(f, ",") {
				fired[s]++
			}
		}
	}
	t.Logf("%s: %d lines, fired %v", name, len(lines), fired)
}

func writeRoomPage(t testing.TB, dir, name string, x xRoomPage) {
	lines := x.lines(t)
	writeJSON(t, filepath.Join(dir, name+"_inputs.json.gz"), x)
	writeGolden(t, filepath.Join(dir, name+"_golden.txt.gz"), lines)
	kinds := map[string]int{}
	for _, l := range lines {
		kind, _, _ := strings.Cut(l, " ")
		kinds[kind]++
		if kind == "process" {
			t.Log(l)
		}
	}
	t.Logf("%s: %d rows, %d lines, %v", name, len(x.Rows), len(lines), kinds)
}

func TestExportMatchingInputs(t *testing.T) {
	if *exportDir == "" && *exportExtra == "" {
		t.Skip("no -export-dir or -export-extra")
	}
	page := newSynthPage(goldenSeed, goldenSources, goldenMinPer, goldenMaxPer)
	golden := hotelPageOf(page)
	compareGolden(t, readScoreGolden(t), golden.lines())
	rooms := xRoomPage{Rows: newSynthRoomRows(roomGoldenSeed, roomGoldenHotels, 4, 18),
		Runs: []xRoomRun{{Threshold: 0}, {Threshold: 0.8}, {Threshold: AutoApplyDefault}}}
	compareGolden(t, readGolden(t, roomGoldenPath), rooms.lines(t))

	if dir := *exportDir; dir != "" {
		writeJSON(t, filepath.Join(dir, "score_inputs.json.gz"), golden)
		writeJSON(t, filepath.Join(dir, "room_inputs.json.gz"), rooms)
		writeHotelPage(t, dir, "score_stress", newStressPage(20261223, 320))
		writeRoomPage(t, dir, "room_stress", newStressRooms(20261223, 60))
	}
	if dir := *exportExtra; dir != "" {
		writeHotelPage(t, dir, "score_stress", newStressPage(7, 3100))
		writeRoomPage(t, dir, "room_stress", newStressRooms(7, 1200))
		writeGolden(t, filepath.Join(dir, "unicode.txt.gz"), unicodeLines())
		writeGolden(t, filepath.Join(dir, "math.txt.gz"), mathLines())
	}
}

// unicodeLines is every code point the matching text rules treat as anything
// but a plain separator.
func unicodeLines() []string {
	var out []string
	for r := rune(0); r <= unicode.MaxRune; r++ {
		if r >= 0xD800 && r <= 0xDFFF {
			continue
		}
		low, up, orbit := unicode.ToLower(r), unicode.ToUpper(r), r
		for o := unicode.SimpleFold(r); o != r; o = unicode.SimpleFold(o) {
			orbit = min(orbit, o)
		}
		if !unicode.IsLetter(r) && !unicode.IsDigit(r) && !unicode.IsSpace(r) && low == r && up == r && orbit == r {
			continue
		}
		out = append(out, fmt.Sprintf("%x letter=%t digit=%t space=%t lower=%x upper=%x orbit=%x norm=%x", r,
			unicode.IsLetter(r), unicode.IsDigit(r), unicode.IsSpace(r), low, up, orbit, NormalizeName(string(r))))
	}
	return out
}

func mathLines() []string {
	rng := rand.New(rand.NewSource(11))
	b := math.Float64bits
	var out []string
	for range 100_000 {
		n := float64(1+rng.Intn(1_000_000)) / float64(1+rng.Intn(2000))
		out = append(out, fmt.Sprintf("log %016x %016x", b(n), b(math.Log(n))))
		a := (rng.Float64()*2 - 1) * math.Exp2(float64(rng.Intn(30)-25))
		out = append(out, fmt.Sprintf("sin %016x %016x", b(a), b(math.Sin(a))), fmt.Sprintf("cos %016x %016x", b(a), b(math.Cos(a))))
		x, y := rng.NormFloat64(), rng.NormFloat64()*math.Exp2(float64(-rng.Intn(20)))
		out = append(out, fmt.Sprintf("atan2 %016x %016x %016x", b(y), b(x), b(math.Atan2(y, x))))
		lat, lng := rng.Float64()*180-90, rng.Float64()*360-180
		spread := math.Exp2(float64(-rng.Intn(24)))
		lat2, lng2 := lat+(rng.Float64()*2-1)*90*spread, lng+(rng.Float64()*2-1)*180*spread
		out = append(out, fmt.Sprintf("dist %016x %016x %016x %016x %016x", b(lat), b(lng), b(lat2), b(lng2), b(DistanceM(lat, lng, lat2, lng2))))
	}
	return out
}

// TestRescoreExportedInputs scores exported pages on whatever architecture this
// runs on and reports how far it is from the exported goldens.
func TestRescoreExportedInputs(t *testing.T) {
	if *exportRescore == "" {
		t.Skip("no -export-rescore")
	}
	for _, name := range []string{"score", "score_stress"} {
		f, err := os.Open(filepath.Join(*exportRescore, name+"_inputs.json.gz"))
		if err != nil {
			t.Log(err)
			continue
		}
		zr, err := gzip.NewReader(f)
		if err != nil {
			t.Fatal(err)
		}
		var x xHotelPage
		if err := json.NewDecoder(zr).Decode(&x); err != nil {
			t.Fatal(err)
		}
		f.Close()
		got, want := x.lines(), readGolden(t, filepath.Join(*exportRescore, name+"_golden.txt.gz"))
		diff, totals, bands, maxUlp := 0, 0, 0, 0
		band := func(f float64) int {
			for i, c := range []float64{AutoApplyDefault, 0.93, 0.90, 0.5} {
				if f >= c {
					return i
				}
			}
			return 9
		}
		for i := range want {
			if got[i] == want[i] {
				continue
			}
			diff++
			var g, w float64
			fmt.Sscanf(strings.Fields(got[i])[3], "total=%g", &g)
			fmt.Sscanf(strings.Fields(want[i])[3], "total=%g", &w)
			if g != w {
				totals++
				d := int(math.Float64bits(g)) - int(math.Float64bits(w))
				maxUlp = max(maxUlp, max(d, -d))
			}
			if band(g) != band(w) {
				bands++
			}
			if diff <= 2 {
				t.Logf("want %s\n got %s", want[i], got[i])
			}
		}
		t.Logf("%s: %d of %d lines differ, %d totals, at most %d ulp, %d cross 0.95/0.93/0.90/0.50", name, diff, len(want), totals, maxUlp, bands)
	}
}

// TestExportUnicodeTables prints the letter and digit ranges of this Go
// release's unicode package as the Rust source of crates/matching.
func TestExportUnicodeTables(t *testing.T) {
	if *exportDir == "" {
		t.Skip("no -export-dir")
	}
	var b strings.Builder
	fmt.Fprintf(&b, "//! Unicode %s, as Go 1.25 ships it. Generated by `parity/goldens/matching/export_inputs_test.go`.\n", unicode.Version)
	table := func(name, doc string, in func(rune) bool) {
		var ranges []string
		for r := rune(0x80); r <= unicode.MaxRune; r++ {
			if !in(r) {
				continue
			}
			lo := r
			for in(r + 1) {
				r++
			}
			ranges = append(ranges, fmt.Sprintf("(0x%X, 0x%X),", lo, r))
		}
		fmt.Fprintf(&b, "\n/// %s\n#[rustfmt::skip]\npub(super) const %s: &[(u32, u32)] = &[\n", doc, name)
		for line := range slices.Chunk(ranges, 5) {
			fmt.Fprintf(&b, "    %s\n", strings.Join(line, " "))
		}
		b.WriteString("];\n")
	}
	table("LETTERS", "Category L beyond ASCII.", unicode.IsLetter)
	table("DIGITS", "Category Nd beyond ASCII.", unicode.IsDigit)
	if err := os.WriteFile(filepath.Join(*exportDir, "tables.rs"), []byte(b.String()), 0o644); err != nil {
		t.Fatal(err)
	}
}
