package search

import (
	"compress/gzip"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"math/rand"
	"os"
	"path/filepath"
	"strconv"
	"testing"
	"time"

	"abeds/internal/avail"
	"abeds/internal/db"
	"abeds/internal/fx"
	"abeds/internal/model"
	"abeds/internal/sandboxrates"
	"abeds/internal/supplieraccess"
)

// goldenFile opens a file of the golden folder for JSON lines, or skips the test without one.
func goldenFile(t *testing.T, name string) *json.Encoder {
	t.Helper()
	dir := os.Getenv("SEARCH_GOLDEN_DIR")
	if dir == "" {
		t.Skip("SEARCH_GOLDEN_DIR is not set")
	}
	file, err := os.Create(filepath.Join(dir, name))
	if err != nil {
		t.Fatal(err)
	}
	zip, _ := gzip.NewWriterLevel(file, gzip.BestCompression)
	t.Cleanup(func() {
		zip.Close()
		file.Close()
	})
	out := json.NewEncoder(zip)
	out.SetEscapeHTML(false)
	return out
}

func write(t *testing.T, out *json.Encoder, line any) {
	t.Helper()
	if err := out.Encode(line); err != nil {
		t.Fatal(err)
	}
}

// goldenOffer is avail.Offer with JSON names.
type goldenOffer struct {
	SupplierCode    string                `json:"supplier_code,omitempty"`
	PropertyID      string                `json:"property_id"`
	SourceRoomID    string                `json:"source_room_id"`
	RoomName        string                `json:"room_name,omitempty"`
	RateID          string                `json:"rate_id"`
	OfferID         string                `json:"offer_id,omitempty"`
	Refundable      bool                  `json:"refundable,omitempty"`
	Refundability   string                `json:"refundability,omitempty"`
	TotalAmount     float64               `json:"total_amount"`
	Currency        string                `json:"currency"`
	Confirmation    string                `json:"confirmation,omitempty"`
	Board           string                `json:"board,omitempty"`
	BoardName       string                `json:"board_name,omitempty"`
	CancelPenalties []model.CancelPenalty `json:"cancel_penalties,omitempty"`
	TaxLines        []model.TaxLine       `json:"tax_lines,omitempty"`
	Remarks         []string              `json:"remarks,omitempty"`
	RoomIndexes     []int                 `json:"room_indexes,omitempty"`
	BedOptions      []model.BedOption     `json:"bed_options,omitempty"`
}

func dumpOffer(o avail.Offer) goldenOffer {
	g := goldenOffer{SupplierCode: o.SupplierCode, PropertyID: o.PropertyID, SourceRoomID: o.SourceRoomID, RoomName: o.RoomName,
		RateID: o.RateID, OfferID: o.OfferID, Refundable: o.Refundable, Refundability: o.Refundability, TotalAmount: o.TotalAmount,
		Currency: o.Currency, Confirmation: o.Confirmation, Board: o.Board, BoardName: o.BoardName, CancelPenalties: o.CancelPenalties,
		TaxLines: o.TaxLines, Remarks: o.Remarks, RoomIndexes: o.RoomIndexes}
	for _, b := range o.BedOptions {
		g.BedOptions = append(g.BedOptions, model.BedOption{RateID: b.OfferID, Description: b.Description})
	}
	return g
}

// scene is one destination with its content and what the suppliers answer for it.
type scene struct {
	r        *rand.Rand
	store    *fakeCandidateStore
	fx       map[string]float64
	priority map[string]int
	checkin  time.Time
	nights   int
	rooms    int // requested
	sandbox  bool
	flat     bool
	offers   int // ids given out so far
}

type member struct {
	supplier, property string
	rooms              []string
	star               float64
}

const sceneSuppliers = 4

func (s *scene) stars() *float64 {
	v := pick(s.r, 0, -1, 0.04, 1, 2.96, 3, 3, 3.45, 4, 4, 4.25, 4.45, 4.5, 5)
	if s.r.Intn(6) == 0 {
		return nil
	}
	return &v
}

func (s *scene) place() (*float64, *float64) {
	lat, lng := 25.2+float64(s.r.Intn(400))/1000, 55.27+float64(s.r.Intn(400))/1000
	switch s.r.Intn(8) {
	case 0:
		return nil, nil
	case 1:
		return &lat, nil
	case 2:
		return nil, &lng
	case 3: // the same place as others, for equal distances
		lat, lng = 25.3, 55.3
	}
	return &lat, &lng
}

// hotel adds a hotel with one to three supplier properties and returns them.
func (s *scene) hotel(h int) []member {
	r := s.r
	id := fmt.Sprintf("H%03d", 100-h) // the order of the list is not the order of the ids
	c := db.CanonicalCandidate{HotelID: id, Name: pick(r, "Canonical "+id, "canonical hotel", ""), City: pick(r, "Dubai", "İzmir", ""),
		CountryCode: pick(r, "AE", "TR", ""), StarRating: pick(r, 0.0, 0, 3.5, 4.5, 4.96, -1)}
	if lat, lng := s.place(); lat != nil && lng != nil {
		c.Latitude, c.Longitude = *lat, *lng
	} else if lat != nil {
		c.Latitude = *lat
	}
	s.store.byIDs = append(s.store.byIDs, c)

	codes := []string{"expedia", "juniper", "HyperGuest", "iol"}
	prefixes := []string{"", "jp:JP", "hg:", "iol:"}
	r.Shuffle(sceneSuppliers, func(i, j int) {
		codes[i], codes[j] = codes[j], codes[i]
		prefixes[i], prefixes[j] = prefixes[j], prefixes[i]
	})
	var members []member
	for m := 0; m < 1+r.Intn(3); m++ {
		pid := fmt.Sprintf("%s%d", prefixes[m], 1000+h)
		if m > 0 && r.Intn(5) < 2 { // a supplier that lists the hotel twice
			codes[m] = codes[0]
			pid = fmt.Sprintf("%s%d-%d", prefixes[0], 1000+h, m)
		}
		s.store.members = append(s.store.members, db.HotelMember{HotelID: id, SupplierCode: codes[m], PropertyID: pid, Primary: r.Intn(3) == 0})
		at := member{supplier: codes[m], property: pid}
		if r.Intn(8) > 0 {
			row := s.content(pid)
			s.store.candidates = append(s.store.candidates, row)
			at.star = knownStar(row.Star)
		}
		for n := 0; n < 1+r.Intn(3); n++ {
			at.rooms = append(at.rooms, s.room(id, pid, n))
		}
		members = append(members, at)
	}
	return members
}

func (s *scene) content(pid string) db.CandidateProperty {
	r := s.r
	row := db.CandidateProperty{PropertyID: pid, Star: s.stars(),
		Name:         pick(r, "Grand Hotel", "grand hotel", "GRAND HOTEL "+pid, "İstanbul Palas", "istanbul palas", "Zürich Hof", "ZÜRICH HOF", "Ωmega & Söhne <Dubai>", "Al Bahar", ""),
		CategoryName: pick(r, "Hotel", "Hotel", "Beach RESORT", "Apartment", "Hostel", " Villa resort", ""),
		Address:      pick(r, "1 Sheikh Zayed Rd", ""), City: pick(r, "Dubai", "DUBAI", "Köln", "KÖLN", "İzmir", ""), CountryCode: pick(r, "AE", "ae", "TR", ""),
	}
	row.Latitude, row.Longitude = s.place()
	for i := r.Intn(6); i > 0; i-- {
		row.AmenityNames = append(row.AmenityNames, pick(r, "Free WiFi", "Outdoor swimming pool", "Private beach", "Full-service spa", "Casino", "Golf course", "Kids club", "Meeting rooms", "Spare keys", "Adults only", " "))
	}
	hero := r.Intn(9)
	for i := r.Intn(9); i > 0; i-- {
		image := model.Image{URL: fmt.Sprintf("https://x/%s/%d.jpg", pid, i), Hero: i == hero || i == hero+3}
		if r.Intn(4) == 0 {
			image.Caption, image.Category = "Lobby", "Interior"
		}
		row.Images = append(row.Images, image)
	}
	return row
}

func (s *scene) room(hotel, pid string, n int) string {
	r := s.r
	if s.sandbox && r.Intn(2) == 0 {
		id, _, _, _, _ := sandboxrates.SyntheticRoom(pid)
		return id
	}
	id := fmt.Sprintf("%s-r%d", pid, n)
	if r.Intn(5) > 0 {
		row := db.RoomRow{PropertyID: pid, RoomID: id, Name: pick(r, "Deluxe Room", "Standard", ""), RoomCategory: pick(r, "Suite", "Deluxe", " ", ""),
			BedSummary: pick(r, "1 King Bed", ""), MaxOccupancy: pick(r, 0, 2, 3, 4), ViewType: pick(r, "Sea View", "City view", "")}
		for i := r.Intn(4); i > 0; i-- {
			row.Tags = append(row.Tags, pick(r, "Balcony", " Sea View", "Suite", "", "Non-smoking"))
		}
		for i := r.Intn(4); i > 0; i-- {
			row.AmenityNames = append(row.AmenityNames, pick(r, "Free WiFi", "Minibar", "Private pool", "Spare keys", " Hair dryer ", ""))
		}
		s.store.rooms = append(s.store.rooms, row)
	}
	if r.Intn(4) > 0 {
		s.store.canonicalRoomIDs[id] = pick(r, fmt.Sprintf("C-%s-%d", hotel, n), fmt.Sprintf("C-%s-0", hotel), fmt.Sprintf("C-%s-0", hotel), "")
	}
	return id
}

// offersFor is one answer of a supplier for some of its properties. Amounts, names and rate ids come
// from short lists, so that equal ones meet.
func (s *scene) offersFor(m member) []avail.Offer {
	r := s.r
	var out []avail.Offer
	id := func() string {
		s.offers++
		return fmt.Sprintf("of_%05d", s.offers*7919%100003)
	}
	for _, room := range m.rooms {
		if s.sandbox && r.Intn(3) > 0 {
			out = append(out, s.sandboxOffers(m, room)...)
			continue
		}
		for n := r.Intn(5); n > 0; n-- {
			currency := pick(r, "USD", "USD", "EUR", "SAR", "sar", "AED")
			if r.Intn(25) == 0 {
				currency = pick(r, "GBP", "XTS", "")
			}
			o := avail.Offer{SupplierCode: m.supplier, PropertyID: m.property, SourceRoomID: room, OfferID: id(),
				RoomName: pick(r, "Deluxe Room", "Deluxe Room", "deluxe room", "Suite with Sea View", ""),
				RateID:   pick(r, "BAR", "BAR", "NRF", "rate_x", fmt.Sprintf("R%d", r.Intn(100))),
				Currency: currency, Refundable: r.Intn(2) == 0, Refundability: pick(r, "", "refundable", "non_refundable", "partially_refundable"),
				TotalAmount:  pick(r, 100, 100, 375, 360, 367, 1000.05, 1200, 3600.123, 0.005, 0, 45.675, 99.995, 100+float64(r.Intn(90000))/100),
				Confirmation: pick(r, "", "instant", "on_request"), Board: pick(r, "", "RO", "BB", "HB", "FB", "AI"), BoardName: pick(r, "", "Kahvaltı dahil", "Room Only")}
			if s.flat && o.TotalAmount < 400 { // the same lowest price from everybody, in any currency
				o.Currency = pick(r, "USD", "EUR", "SAR", "AED")
				o.TotalAmount = map[string]float64{"USD": 100, "EUR": 90, "SAR": 375, "AED": 367}[o.Currency]
			}
			if r.Intn(40) == 0 {
				o.SupplierCode = ""
			}
			if s.rooms > 1 && r.Intn(4) > 0 {
				o.RoomIndexes = []int{r.Intn(s.rooms)}
				switch r.Intn(12) {
				case 0:
					o.RoomIndexes = []int{0, 1}
				case 1:
					o.RoomIndexes = []int{s.rooms}
				case 2:
					o.RoomIndexes = []int{10}
				}
			}
			s.terms(&o)
			if r.Intn(3) == 0 {
				o.BedOptions = []avail.BedOption{{OfferID: o.OfferID, Description: "1 King Bed"}}
				if r.Intn(2) == 0 {
					o.BedOptions = append(o.BedOptions, avail.BedOption{OfferID: id(), Description: "2 Twin Beds"}, avail.BedOption{OfferID: id(), Description: ""})
				}
			}
			out = append(out, o)
		}
	}
	return out
}

func (s *scene) terms(o *avail.Offer) {
	r := s.r
	for n := r.Intn(4) - 1; n > 0; n-- {
		o.CancelPenalties = append(o.CancelPenalties, model.CancelPenalty{
			Start: pick(r, "2020-01-01T00:00:00Z", "2095-03-01T00:00:00Z", "2095-02-01T00:00:00+03:00", "2095-02-01T00:00:00.250Z", "2095-02-01 00:00:00", "", "2095-04-01T10:00:00+00:00"),
			End:   pick(r, "", "2095-05-01T00:00:00Z"), Amount: pick(r, 0, 0, 50, 33.335), Percent: pick(r, 0, 0, 0, 50.0), Nights: pick(r, 0, 0, 0, 1),
			Currency: pick(r, "", "USD", "eur", "XTS")})
	}
	for n := r.Intn(5) - 2; n > 0; n-- {
		line := model.TaxLine{Kind: pick(r, "tax", "fee"), Name: pick(r, "VAT", "Tourism dirham"), Amount: pick(r, 0, 10, 15.555, -2.5), Currency: pick(r, "", o.Currency, "USD", "aed", "XTS"), Included: r.Intn(2) == 0}
		if r.Intn(3) == 0 {
			line.Description, line.LocalAmount, line.LocalCurrency, line.Type, line.Category = "Paid at the property", 45, "AED", "local_tax", "tax"
		}
		o.TaxLines = append(o.TaxLines, line)
	}
	if r.Intn(4) == 0 {
		o.Remarks = []string{"Check-in from 15:00.", "City tax < 5 & more"}
	}
}

func (s *scene) sandboxOffers(m member, room string) []avail.Offer {
	var out []avail.Offer
	star := sandboxrates.StarRating(m.property, &m.star)
	for _, p := range sandboxrates.PlansForRoom(m.property, room, pick(s.r, "", "Test Room"), star, s.checkin, s.checkin.AddDate(0, 0, s.nights), "USD") {
		o := avail.Offer{SupplierCode: m.supplier, PropertyID: m.property, SourceRoomID: room, RoomName: p.RoomName, RateID: p.RatePlanCode,
			Refundable: p.Refundable, TotalAmount: p.TotalRate, Currency: pick(s.r, "USD", "EUR", "", "XTS"),
			Confirmation: sandboxrates.Confirmation(m.supplier, m.property, room)}
		switch s.r.Intn(8) {
		case 0:
			o.TotalAmount += 0.01 // the id of a test rate at another price
		case 1:
			o.Refundable = !o.Refundable
			o.Board, o.Refundability = "FB", "partially_refundable"
			s.terms(&o)
			s.offers++
			o.OfferID = fmt.Sprintf("of_t%d", s.offers)
		}
		out = append(out, o)
	}
	return out
}

func randomScene(r *rand.Rand, i int) (*scene, []FanoutBatch, int) {
	s := &scene{r: r, sandbox: i%4 == 3, flat: i%4 == 1, rooms: pick(r, 1, 1, 1, 2, 3), nights: pick(r, 1, 3, 7),
		store:    &fakeCandidateStore{canonicalRoomIDs: map[string]string{}},
		fx:       map[string]float64{"USD": 1, "EUR": 0.9, "SAR": 3.75, "AED": 3.67, "KWD": 0.3069},
		priority: map[string]int{},
		checkin:  time.Date(2027, 1, 5, 0, 0, 0, 0, time.UTC).AddDate(0, 0, r.Intn(700))}
	for _, code := range []string{"expedia", "juniper", "HyperGuest"} {
		if r.Intn(2) == 0 {
			s.priority[code] = pick(r, 1, 50, 100, 200)
		}
	}
	// A call asks one supplier about some of its properties.
	var calls [][]member
	at := map[string]int{}
	for h := 0; h < 2+r.Intn(6); h++ {
		for _, m := range s.hotel(h) {
			call, open := at[m.supplier]
			if !open || r.Intn(2) == 0 {
				call = len(calls)
				calls = append(calls, nil)
				at[m.supplier] = call
			}
			calls[call] = append(calls[call], m)
		}
	}
	var batches []FanoutBatch
	for call, members := range calls {
		tiers := pick(r, 1, 2, 2, 3)
		for tier := 0; tier < tiers; tier++ {
			b := FanoutBatch{Supplier: members[0].supplier, Job: call, Tier: tier, Tiers: tiers}
			switch r.Intn(9) {
			case 0:
				b.Err = errors.New("timed out")
			case 1: // answered with nothing
			default:
				for _, m := range members {
					b.Offers = append(b.Offers, s.offersFor(m)...)
				}
				if len(b.Offers) > 0 && r.Intn(4) == 0 {
					stray := b.Offers[0]
					stray.PropertyID, stray.OfferID, stray.BedOptions = "stray", "of_stray", nil
					b.Offers = append(b.Offers, stray)
				}
			}
			batches = append(batches, b)
		}
	}
	r.Shuffle(len(batches), func(i, j int) { batches[i], batches[j] = batches[j], batches[i] })
	return s, batches, len(calls)
}

// request is a search of the scene as a caller writes it, drawn until no rule refuses it.
func (s *scene) request(reader string) string {
	for {
		text := s.draw(reader)
		if _, aerr := ParseJSON([]byte(text)); aerr == nil {
			return text
		}
	}
}

func (s *scene) draw(reader string) string {
	r := s.r
	m := map[string]any{"checkin": s.checkin.Format(DateLayout), "checkout": s.checkin.AddDate(0, 0, s.nights).Format(DateLayout),
		"rooms": s.rooms, "currency": pick(r, "USD", "USD", "SAR", "EUR", "KWD", "GBP")}
	if r.Intn(2) == 0 {
		m["geo"] = map[string]any{"latitude": 25.3, "longitude": 55.3, "radius_km": 50}
	} else {
		m["destination"] = "Dubai"
	}
	sorts := SortModes()
	if sort := pick(r, sorts...); sort != SortDistanceAsc || m["geo"] != nil {
		m["sort"] = sort
	}
	if r.Intn(3) > 0 {
		m["limit"] = pick(r, 1, 2, 3)
		m["offset"] = pick(r, 0, 0, 1, 2, 7)
	}
	m["show_best_rate_only"] = r.Intn(5) < 2
	f := map[string]any{}
	set := func(chance int, name string, value any) {
		if r.Intn(100) < chance {
			f[name] = value
		}
	}
	if r.Intn(3) > 0 {
		set(12, "price_min", pick(r, 0, 33.34, 100, 120.01))
		set(12, "price_max", pick(r, 99.99, 100, 400, 0))
		set(12, "star_min", pick(r, 1, 3, 3.5, 4.5))
		set(12, "star_max", pick(r, 4.5, 3, 4.9))
		set(6, "category", pick(r, []string{"hotel"}, []string{"beach resort"}, []string{"Hotel", "Hostel"}, []string{"villa resort"}))
		set(12, "amenities", pick(r, []string{"wifi"}, []string{"POOL "}, []string{"Free WiFi"}, []string{"spa", "wifi"}))
		set(8, "themes", pick(r, []string{"luxury"}, []string{"Beachfront"}, []string{"Resort", "luxury"}))
		set(12, "tags", pick(r, []string{"free cancellation"}, []string{"Great Value"}, []string{"Top Rated"}, []string{"Instant Confirmation", "Great value"}))
		set(10, "room_tags", pick(r, []string{"sea view"}, []string{"Balcony"}, []string{"SUITE", "balcony"}))
		set(15, "refundable_only", true)
		set(12, "breakfast_included", true)
		set(15, "board_types", pick(r, []string{"BB"}, []string{"ro", "HB"}, []string{"AI"}))
		set(15, "refundability", pick(r, []string{"refundable"}, []string{"partially_refundable", "non_refundable"}))
		set(6, "country_code", pick(r, "ae", "TR"))
		set(6, "city", pick(r, "dubai", "köln", "izmir", "İZMİR"))
		set(8, "name_contains", pick(r, "grand", "HOTEL", "istanbul", "İST", "zürich", "ωmega"))
		if reader == "operator" {
			set(20, "suppliers", pick(r, []string{"expedia"}, []string{" JUNIPER", "hyperguest"}, []string{"iol"}, []string{"nobody"}))
		}
	}
	m["filters"] = f
	b, err := json.Marshal(m)
	if err != nil {
		panic(err)
	}
	return string(b)
}

// oddBounds sometimes sets a bound that JSON cannot carry but a query string can. A comparison with
// such a number is false, so what it filters depends on how the comparison is written.
func oddBounds(r *rand.Rand, f *Filters) map[string]string {
	if r.Intn(10) > 0 {
		return nil
	}
	name, value := pick(r, "price_min", "price_max", "star_min", "star_max"), pick(r, "NaN", "NaN", "inf", "-inf")
	number, err := strconv.ParseFloat(value, 64)
	if err != nil {
		panic(err)
	}
	*map[string]**float64{"price_min": &f.PriceMin, "price_max": &f.PriceMax, "star_min": &f.StarMin, "star_max": &f.StarMax}[name] = &number
	return map[string]string{name: value}
}

// goldenAnswer is the part of a response that the merge makes.
func goldenAnswer(res *Response) map[string]any {
	return map[string]any{"facets": res.Facets, "total": res.TotalMatched, "has_unknown_currency": res.PartialResults, "hotels": res.Properties}
}

func (s *scene) dump(prep *gatherPrep, batches []FanoutBatch, changed []bool) map[string]any {
	type property struct {
		db.CandidateProperty
		Images []model.Image
	}
	var properties []property
	for _, c := range s.store.candidates {
		properties = append(properties, property{c, c.Images})
	}
	members := map[string]string{}
	for _, m := range s.store.members {
		members[m.PropertyID] = m.HotelID
	}
	var answers []any
	for i, b := range batches {
		offers := []goldenOffer{}
		for _, o := range b.Offers {
			offers = append(offers, dumpOffer(o))
		}
		answers = append(answers, map[string]any{"call": b.Job, "tier": b.Tier, "failed": b.Err != nil, "offers": offers, "changed": changed[i]})
	}
	return map[string]any{"hotels": s.store.byIDs, "properties": properties, "members": members, "fallbacks": prep.contentOf,
		"rooms": s.store.rooms, "canonical_rooms": s.store.canonicalRoomIDs, "fx": s.fx, "priority": s.priority, "answers": answers}
}

// TestParityMerge writes generated searches with their whole answers: what the merge makes of the
// supplier answers for many requests, and what a stream sends while they arrive.
//
// Every cancellation window starts far in the past or the future, so that the tags do not depend on
// the day this runs.
func TestParityMerge(t *testing.T) {
	out := goldenFile(t, "merge.jsonl.gz")
	r := rand.New(rand.NewSource(20261224))
	ctx := context.Background()
	hotels, rates, events := 0, 0, 0
	for i := 0; i < 260; i++ {
		s, batches, calls := randomScene(r, i)
		svc := newService(s.store, NewFanout(nil), 0).WithFXTable(fx.NewTable(s.fx)).WithSupplierPriority(s.priority)
		parse := func(text string) *Request {
			req, aerr := ParseJSON([]byte(text))
			if aerr != nil {
				t.Fatalf("%s: %v", text, aerr)
			}
			return req
		}
		start := func(req *Request) *progressiveRun {
			prep, aerr := svc.prepareGather(ctx, s.store.byIDs, false, req)
			if aerr != nil || prep == nil {
				t.Fatalf("prepareGather: %v", aerr)
			}
			run := &progressiveRun{s: svc, ctx: ctx, req: req, pool: &hotelPool{hotels: s.store.byIDs}, prep: prep,
				clock: &stageClock{}, start: time.Now(), emit: func(Snapshot) {}}
			run.memo = newHotelMemo(svc, req, prep, newRunReads())
			run.plan(calls)
			return run
		}

		run := start(parse(s.request("operator")))
		changed := make([]bool, len(batches))
		for i, b := range batches {
			run.dirty = false
			run.record(b)
			changed[i] = run.dirty
		}
		offers, _ := run.state()
		line := s.dump(run.prep, batches, changed)

		var requests []any
		for n := 0; n < 12; n++ {
			reader := pick(r, "operator", "operator", "viewer", "partner")
			text := s.request(reader)
			req := parse(text)
			odd := oddBounds(r, &req.Filters)
			asked := req.ShowBestRateOnly
			acting := reader == "operator" && r.Intn(4) == 0
			if acting {
				searchAsClient(req)
			}
			prep, aerr := svc.prepareGather(ctx, s.store.byIDs, false, req)
			if aerr != nil {
				t.Fatal(aerr)
			}
			g := withOffers(&gathered{hotels: prep.hotels}, prep, offers)
			req.supplierFacet = g.supplierFacet
			built, aerr := svc.buildPool(ctx, g, req.Filters.Suppliers, req, false, nil)
			if aerr != nil {
				t.Fatal(aerr)
			}
			res := svc.present(ctx, req, g, built, nil, false, false, time.Now(), model.SearchTimings{})
			if asked || reader != "operator" {
				StripSupplierVisibility(res)
			}
			if reader == "partner" {
				UseOfferHandles(res)
				HideMemberProperties(res)
			}
			one := map[string]any{"request": text, "reader": reader, "answer": goldenAnswer(res)}
			if odd != nil {
				one["odd_bounds"] = odd
			}
			if acting {
				one["client_rates"] = ClientRates(res)
			}
			requests = append(requests, one)
			hotels += len(res.Properties)
			for _, p := range res.Properties {
				for _, room := range p.Rooms {
					rates += len(room.Rates)
				}
			}
		}
		line["requests"] = requests

		text := s.request("operator")
		run = start(parse(text))
		var prev *Response
		var steps []any
		for at, b := range batches {
			run.record(b)
			// Several answers often make one page, and a slow reader misses some pages.
			last := at == len(batches)-1
			if !last && (r.Intn(3) == 0 || !run.dirty) {
				continue
			}
			run.dirty = false
			changes, order, n, timings := run.take()
			run.memo.apply(changes, order)
			res, _, aerr := run.respond(&gathered{hotels: run.prep.hotels}, n > 0, timings, 0, false)
			if aerr != nil {
				t.Fatal(aerr)
			}
			step := map[string]any{"answers": at + 1, "total": res.TotalMatched}
			if last || r.Intn(4) > 0 {
				diff := DiffSnapshots(prev, res)
				step["hotels"], step["removed"], step["order"] = diff.Upserts, diff.Removed, diff.Order
				prev = res
				events++
			}
			steps = append(steps, step)
		}
		line["stream"] = map[string]any{"request": text, "steps": steps}
		write(t, out, line)
	}
	t.Logf("%d hotels with %d rates, %d events of streams", hotels, rates, events)
}

// searchAsClient does to a request what the portal handler does for an operator who searches as a
// client.
func searchAsClient(req *Request) {
	req.ShowBestRateOnly = true
	req.KeepSupplierVisibility = true
}

// TestParityTestRates writes the made-up rates and rooms of test mode.
func TestParityTestRates(t *testing.T) {
	out := goldenFile(t, "test-rates.jsonl.gz")
	r := rand.New(rand.NewSource(20261224))
	for i := 0; i < 1500; i++ {
		property := pick(r, fmt.Sprint(r.Intn(1e7)), fmt.Sprintf("jp:JP%06d", r.Intn(1e6)), "Ω-otel")
		room := pick(r, "", fmt.Sprintf("%s-r%d", property, r.Intn(4)), fmt.Sprint(r.Intn(1e6)))
		dbStar := pick(r, 0, 0, -1, 0.5, 2.96, 3, 4.5, 5, 7)
		checkin := time.Date(2027, 1, 1, 0, 0, 0, 0, time.UTC).AddDate(0, 0, r.Intn(1500))
		nights := 1 + r.Intn(30)
		plans := sandboxrates.Plans(sandboxrates.PlanInput{PropertyID: property, RoomID: room, Star: sandboxrates.StarRating(property, &dbStar), Checkin: checkin, Nights: nights})
		id, name, bed, category, occupancy := sandboxrates.SyntheticRoom(property)
		write(t, out, map[string]any{"property_id": property, "room_id": room, "star": dbStar, "checkin": checkin.Format(DateLayout), "nights": nights,
			"rates": plans, "room": map[string]any{"room_id": id, "name": name, "bed_summary": bed, "category": category, "max_occupancy": occupancy}})
	}
}

// withoutID clears the one part of a run that is drawn anew every time.
func withoutID(info *RunInfo) *RunInfo {
	if info != nil {
		info.ID = ""
	}
	return info
}

// TestParityRuns writes which kept search answers a request: by the identity of the search, and by
// owner, age and number.
func TestParityRuns(t *testing.T) {
	out := goldenFile(t, "runs.jsonl.gz")
	r := rand.New(rand.NewSource(20261224))

	type caller struct {
		Tenant        string   `json:"tenant"`
		Organization  int64    `json:"organization_id"`
		SeesSuppliers bool     `json:"sees_suppliers"`
		PointOfSale   string   `json:"point_of_sale"`
		Allowed       []string `json:"allowed_suppliers"` // null for no limit
	}
	type search struct {
		Request string `json:"request"`
		Caller  caller `json:"caller"`
		Cap     int    `json:"candidate_cap"`
	}
	svc := newService(&fakeCandidateStore{}, NewFanout(nil), 0)
	base := func() (map[string]any, caller) {
		m := map[string]any{"checkin": "2027-03-01", "checkout": "2027-03-04", "destination": "Dubai", "currency": "USD",
			"filters": map[string]any{}, "occupancies": []any{map[string]any{"adults": 2}}}
		return m, caller{Tenant: "portal:1", Organization: 1, SeesSuppliers: true}
	}
	change := func(m map[string]any, c *caller) {
		f := m["filters"].(map[string]any)
		switch r.Intn(26) {
		case 0:
			m["checkin"] = "2027-03-02"
		case 1:
			m["checkout"] = "2027-03-05"
		case 2:
			m["destination"] = pick(r, "Riyadh", "dubai", " Dubai ")
		case 3:
			m["currency"] = pick(r, "SAR", "usd", "")
		case 4:
			m["occupancies"] = pick(r, []any{map[string]any{"adults": 1}}, []any{map[string]any{"adults": 2, "children_ages": []int{5}}}, []any{map[string]any{"adults": 2}, map[string]any{"adults": 2}}, []any{})
		case 5:
			m["nationality"] = pick(r, "SA", "sa")
		case 6:
			m["property_ids"] = pick(r, []string{"H1"}, []string{"H1", "H2"}, []string{"H2", "H1"})
		case 7:
			m["region_id"] = "2734"
		case 8:
			m["geo"] = map[string]any{"latitude": 25.3, "longitude": 55.3, "radius_km": pick(r, 5, 6)}
		case 9:
			m["bbox"] = map[string]any{"south": 25, "west": 55, "north": 26, "east": pick(r, 56, 56.5)}
		case 10:
			m["show_best_rate_only"] = r.Intn(2) == 0
		case 11:
			m["sort"] = pick(r, "price_asc", "name_desc")
		case 12:
			m["limit"], m["offset"] = pick(r, 10, 50), pick(r, 0, 20)
		case 13: // looks further than the usual cap, which is another search
			m["limit"], m["offset"] = 250, 9000
		case 14:
			f["price_max"], f["refundable_only"] = 100, true
		case 15:
			f["suppliers"], f["amenities"] = []string{"expedia"}, []string{"wifi"}
		case 16:
			f["star_min"] = pick(r, 3, 4)
		case 17:
			f["star_max"] = 4
		case 18:
			f["city"] = pick(r, "Dubai", "dubai")
		case 19:
			f["country_code"] = "AE"
		case 20:
			f["name_contains"] = "grand"
		case 21:
			c.Tenant = "client-key"
		case 22:
			c.Organization = 2
		case 23:
			c.SeesSuppliers = false
		case 24:
			c.PointOfSale = pick(r, "SA", "US")
		case 25:
			c.Allowed = pick(r, []string{}, []string{"expedia"}, []string{"expedia", "juniper"})
		}
	}
	read := func(m map[string]any, c caller) (search, string, string) {
		b, err := json.Marshal(m)
		if err != nil {
			t.Fatal(err)
		}
		req, aerr := ParseJSON(b)
		if aerr != nil {
			t.Fatal(aerr)
		}
		req.TenantID, req.OrganizationID, req.CanViewSuppliers, req.pointOfSale = c.Tenant, c.Organization, c.SeesSuppliers, c.PointOfSale
		if c.Allowed != nil {
			req.restriction = supplieraccess.Only(c.Allowed)
		}
		return search{Request: string(b), Caller: c, Cap: svc.candidateCapFor(req)}, svc.runIdentityOf(req), narrowKeyOf(req)
	}
	same, narrowed := 0, 0
	for i := 0; i < 2500; i++ {
		// The two start equal and then differ in up to two places.
		m1, c1 := base()
		m2, c2 := base()
		if seed := r.Int63(); r.Intn(2) == 0 {
			keep := r
			r = rand.New(rand.NewSource(seed))
			change(m1, &c1)
			r = rand.New(rand.NewSource(seed))
			change(m2, &c2)
			r = keep
		}
		for n := r.Intn(3); n > 0; n-- {
			change(m2, &c2)
		}
		a, identityA, narrowA := read(m1, c1)
		b, identityB, narrowB := read(m2, c2)
		line := map[string]any{"first": a, "second": b, "same_search": identityA == identityB, "same_narrowing": narrowA == narrowB}
		if identityA == identityB {
			same++
		}
		if narrowA == narrowB {
			narrowed++
		}
		write(t, out, map[string]any{"pair": line})
	}

	kept := 0
	for i := 0; i < 60; i++ {
		start := time.Date(2027, 1, 1, 12, 0, 0, 0, time.UTC)
		now := start
		cache := newRunCache()
		cache.now = func() time.Time { return now }
		var ids, ownerOf []string
		var expiries []time.Time
		var steps []any
		// Every third sequence is a busy one, which reaches the limit of all owners together.
		busy := i%3 == 0
		owners := pick(r, 2, 6, 30)
		if busy {
			owners = 30
		}
		for n := 0; n < 160; n++ {
			// Never the same moment twice: of two runs of one moment Go drops either.
			pause := 1 + r.Intn(pick(r, 5, 5, 40))
			if busy {
				pause = 1 + r.Intn(2)
			}
			now = now.Add(time.Duration(pause) * time.Second)
			owner := fmt.Sprintf("portal:%d", r.Intn(owners))
			which := -1
			if !busy && len(ids) > 0 && r.Intn(6) == 0 {
				// The very second in which a run ends, or the one before.
				which = max(0, len(ids)-1-r.Intn(3))
				if end := expiries[which].Add(time.Duration(pick(r, -1, 0)) * time.Second); end.After(now) {
					now = end
				}
			}
			at := int(now.Sub(start) / time.Second)
			if which < 0 && (len(ids) == 0 || r.Intn(5) < 3) {
				run := cache.newRun(owner, "x", &gathered{})
				cache.add(run)
				ids, ownerOf = append(ids, run.id), append(ownerOf, owner)
				expiries = append(expiries, now.Add(RunTTL))
				steps = append(steps, map[string]any{"at": at, "owner": owner, "hold": len(ids) - 1, "run": withoutID(run.info(false))})
				continue
			}
			if which < 0 {
				which = max(0, len(ids)-1-pick(r, r.Intn(80), r.Intn(5), 58+r.Intn(10)))
			}
			// Mostly the right owner, so that age and number decide.
			if r.Intn(6) > 0 {
				owner = ownerOf[which]
			}
			var info *RunInfo
			if run := cache.get(ids[which], owner, "x"); run != nil {
				info = run.info(true)
				kept++
			}
			steps = append(steps, map[string]any{"at": at, "owner": owner, "find": which, "run": withoutID(info)})
		}
		write(t, out, map[string]any{"sequence": steps})
	}
	t.Logf("%d of 2500 pairs are the same search, %d have the same narrowing; %d runs found again", same, narrowed, kept)
}
