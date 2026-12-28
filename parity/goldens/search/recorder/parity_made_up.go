package search

import (
	"context"
	"fmt"
	"hash/fnv"
	"math"
	"math/rand"
	"strings"
	"sync"
	"testing"
	"time"

	"abeds/internal/avail"
	"abeds/internal/commerce"
	"abeds/internal/db"
	"abeds/internal/fx"
	"abeds/internal/model"
	"abeds/internal/supplieraccess"
)

func pick[T any](r *rand.Rand, values ...T) T { return values[r.Intn(len(values))] }

// madeUp is a supplier whose offers follow from the question alone. The Rust test has the same one
// (`crates/search/tests/pipeline.rs`), so every difference in what is asked shows up as other prices.
type madeUp struct {
	code    string
	account int64
	rooms   map[string][]string
}

func (s madeUp) Code() string { return s.code }
func (s madeUp) MaxCodesPerRequest() int {
	return map[string]int{"expedia": 60, "juniper": 90, "hyperguest": 25, "iol": 10}[s.code]
}
func (s madeUp) HonoursEngineTimeout() bool { return s.code == "juniper" }
func (s madeUp) OneCountryPerRequest() bool { return s.code == "iol" }

func number(text string) uint64 {
	h := fnv.New64a()
	h.Write([]byte(text))
	// The low bits of FNV are poor.
	n := h.Sum64()
	return n ^ n>>29
}

// ParityOffers keeps every offer of the made-up suppliers for a quote, as the service's own provider
// does. The recorders of the search leave it nil, because the ids it gives are random.
var ParityOffers *avail.SearchOfferRegistry

// ParityNames has the supplier's own rate id of every id in ParityOffers, with the place of the bed
// after a + when it is not the first.
var ParityNames sync.Map

// ParityNameless leaves ParityNames empty. A server that is measured under load must not hold a name for every offer that
// it has ever made up: the service itself forgets them.
var ParityNameless bool

// keep gives an offer its ids. What a supplier needs for the quote is kept with each.
func (s madeUp) keep(ctx context.Context, q avail.Query, o *avail.Offer) error {
	slot := ""
	if len(o.RoomIndexes) > 0 {
		slot = fmt.Sprint(o.RoomIndexes[0])
	}
	nights := int(q.Checkout.Sub(q.Checkin).Hours() / 24)
	state := func(bed int) string {
		return fmt.Sprintf("%s|%d|%d|%s|%s|%d|%d", o.RateID, bed, int(math.Round(o.TotalAmount*100)), o.Currency, slot, nights, max(len(q.Occupancy), 1))
	}
	if err := avail.ParityKeep(ctx, ParityOffers, q, s.code, s.account, o, state); err != nil {
		return err
	}
	if ParityNameless {
		return nil
	}
	ParityNames.Store(o.OfferID, o.RateID)
	for i, bed := range o.BedOptions[min(1, len(o.BedOptions)):] {
		ParityNames.Store(bed.OfferID, fmt.Sprintf("%s+%d", o.RateID, i+1))
	}
	return nil
}

func (s madeUp) Fetch(ctx context.Context, q avail.Query) ([]avail.Offer, error) {
	if number(s.code+"|"+strings.Join(q.PropertyCodes, ","))%13 == 0 {
		return nil, fmt.Errorf("supplier: unavailable: made up failure")
	}
	var party []string
	for _, room := range q.Occupancy {
		party = append(party, fmt.Sprintf("%d%v", room.Adults, room.Children))
	}
	question := fmt.Sprintf("%s|%d|%s|%s|%s|%s|%s|%s|%t", s.code, s.account, q.Checkin.Format(DateLayout), q.Checkout.Format(DateLayout),
		strings.Join(party, ","), q.Currency, q.Nationality, q.PointOfSale, q.SingleProduct)
	var offers []avail.Offer
	for _, property := range q.PropertyCodes {
		h := number(question + "|" + property)
		if h%5 == 0 {
			continue
		}
		rooms := s.rooms[property]
		if len(rooms) == 0 || h%23 == 1 {
			rooms = []string{"unknown-" + property}
		}
		for i := range min(len(rooms), 1+int(h>>8%3)) {
			room := rooms[(int(h>>16%1000)+i)%len(rooms)]
			slots := [][]int{nil}
			if len(q.Occupancy) > 1 && (s.code == "hyperguest" || s.code == "iol") {
				slots = nil
				for at := range q.Occupancy {
					slots = append(slots, []int{at})
				}
			}
			for _, slot := range slots {
				for n := range 1 + int(h>>24%3) {
					offers = append(offers, s.offer(fmt.Sprintf("%s|%s|%s|%v|%d", question, property, room, slot, n), property, room, slot, q.Currency))
				}
			}
		}
	}
	// A room we know has our name, which the bridge to the supplier library sets.
	for i, o := range offers {
		for _, room := range q.Rooms.PropertyRooms(o.PropertyID).Rooms {
			if room.RoomID == o.SourceRoomID && room.Name != "" {
				offers[i].RoomName = room.Name
				break
			}
		}
		if ParityOffers != nil {
			if err := s.keep(ctx, q, &offers[i]); err != nil {
				return nil, err
			}
		}
	}
	return offers, nil
}

func (s madeUp) offer(seed, property, room string, slot []int, asked string) avail.Offer {
	h := number(seed)
	bits := func(at, count uint64) int { return int(h >> at % count) }
	id := fmt.Sprintf("r%x", h)
	price := float64(4000+bits(3, 60000)) / 100
	if bits(5, 9) == 0 {
		price = 120
	}
	o := avail.Offer{SupplierCode: s.code, PropertyID: property, SourceRoomID: room, RoomName: "Their name of " + room, RateID: id, OfferID: id,
		TotalAmount: price, Currency: map[string]string{"expedia": asked, "juniper": "EUR", "hyperguest": "SAR", "iol": "AED"}[s.code],
		Confirmation: "instant", Refundable: bits(7, 2) == 0, RoomIndexes: slot,
		Refundability: []string{"", "refundable", "non_refundable", "partially_refundable"}[bits(9, 4)],
		Board:         append([]string{""}, model.BoardTypes...)[bits(11, 6)], BoardName: "Kahvaltı & more"}
	if bits(13, 211) == 0 {
		o.Currency = "XXX"
	}
	if s.code == "iol" && bits(15, 2) == 0 {
		o.Confirmation = "on_request"
	}
	if bits(17, 3) > 0 {
		o.CancelPenalties = []model.CancelPenalty{{Start: "2027-05-20T10:00:00Z", End: "2027-05-25T10:00:00+03:00", Percent: 50}, {Start: "2027-05-25T10:00:00+03:00", Amount: price, Currency: o.Currency}}
	}
	if bits(19, 4) == 0 {
		line := model.TaxLine{Kind: "tax", Name: "Şehir vergisi", Amount: 12.5, Currency: o.Currency, Category: "other"}
		if s.code == "juniper" {
			// The one name the test has mapped.
			line.Type, line.Category = "city_tax", "tax"
		}
		o.TaxLines = []model.TaxLine{line, {Kind: "fee", Name: "Resort", Amount: 7, Currency: o.Currency, Included: true, Category: "other"}}
	}
	if bits(21, 5) == 0 {
		o.Remarks = []string{"Bring <a passport>"}
	}
	if s.code == "expedia" && bits(23, 3) == 0 {
		o.BedOptions = []avail.BedOption{{OfferID: id, Description: "1 King Bed"}, {OfferID: id + "+1", Description: "2 Twin Beds"}}
	}
	return o
}

// pipeline is the search service on the clone, with a made-up supplier behind every profile and
// account.
type pipeline struct {
	t       *testing.T
	runtime *avail.RuntimeConfigStore
	ctx     context.Context
	repo    *db.Repository
	search  *Service
	rand    *rand.Rand
}

func (p *pipeline) must(err error) {
	if err != nil {
		p.t.Helper()
		p.t.Fatal(err)
	}
}

func (p *pipeline) texts(sql string) []string {
	rows, err := p.repo.PoolForTest().Query(p.ctx, sql)
	p.must(err)
	defer rows.Close()
	var out []string
	for rows.Next() {
		var text string
		p.must(rows.Scan(&text))
		out = append(out, text)
	}
	p.must(rows.Err())
	return out
}

func newPipeline(t *testing.T, dsn string) *pipeline {
	ctx := context.Background()
	database, err := db.Connect(ctx, dsn)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(database.Close)
	p := &pipeline{t: t, ctx: ctx, repo: database.Repository(), rand: rand.New(rand.NewSource(20261224))}

	rooms := map[string][]string{}
	for _, text := range p.texts("SELECT property_id || '|' || room_id FROM own_portal.rooms ORDER BY property_id COLLATE \"C\", room_id COLLATE \"C\"") {
		property, room, _ := strings.Cut(text, "|")
		rooms[property] = append(rooms[property], room)
	}

	registry := avail.NewRegistry(avail.Config{})
	var profiles []avail.ProfileRecord
	for i, code := range []string{"expedia", "juniper", "hyperguest", "iol"} {
		registry.RegisterDriver(code, func(_ context.Context, c avail.DriverConfig) (avail.Provider, error) {
			return madeUp{code: code, account: c.AccountID, rooms: rooms}, nil
		})
		registry.RegisterCommerceDriver(code, func(_ context.Context, c avail.DriverConfig) (commerce.Supplier, error) {
			return madeUpSeller(code, c.AccountID), nil
		})
		profile := avail.ProfileRecord{OrganizationID: 1, SupplierID: int64(i + 1), SupplierCode: code, SupplierStatus: "active", ProfileID: int64(i + 1),
			AdapterCode: code, AdapterState: "ready", Enabled: true, Secret: map[string]string{"username": "main"}}
		for _, text := range p.texts("SELECT a.id || ' ' || a.enabled FROM own_portal.supplier_accounts a JOIN own_portal.suppliers s ON s.id = a.supplier_id WHERE s.code = '" + code + "' ORDER BY a.id") {
			account := avail.AccountRecord{Secret: map[string]string{"username": text}, Code: text}
			_, err := fmt.Sscan(text, &account.ID, &account.Enabled)
			p.must(err)
			profile.Accounts = append(profile.Accounts, account)
		}
		profiles = append(profiles, profile)
	}
	runtime := avail.NewRuntimeConfigStore(avail.ProfileLoaderFunc(func(context.Context, any) ([]avail.ProfileRecord, error) { return profiles, nil }), registry, nil)
	p.must(runtime.Load(ctx))
	p.runtime = runtime

	set, err := p.repo.LoadSupplierAccessRules(ctx)
	p.must(err)
	// What reloadSupplierAccess of the server does.
	rules := supplieraccess.Rules{ClientCountries: map[string]string{}}
	for _, c := range set.Clients {
		rules.Clients = append(rules.Clients, supplieraccess.ClientRule{APIKey: c.APIKey, Codes: c.SupplierCodes})
	}
	for _, a := range set.Agencies {
		rules.Agencies = append(rules.Agencies, supplieraccess.Agency{ID: a.ID, ParentID: a.ParentID, HasRule: a.HasRule, Codes: a.SupplierCodes, Country: a.CountryCode})
	}
	for _, b := range set.Bindings {
		rules.Bindings = append(rules.Bindings, supplieraccess.AccountBinding{APIKey: b.APIKey, AgencyID: b.AgencyID, SupplierCode: b.SupplierCode, AccountID: b.AccountID})
	}
	for _, c := range set.ClientCountries {
		rules.ClientCountries[c.APIKey] = c.CountryCode
	}
	access := supplieraccess.NewStore()
	access.Replace(supplieraccess.Build(rules))

	fanout := NewFanout(nil).WithSupplierTimeout(8 * time.Second).WithConcurrencyLimit(20).WithRuntimeConfig(runtime)
	p.search = New(p.repo, fanout, 150).WithCandidateCache(2 * time.Minute).WithSupplierPriority(map[string]int{"expedia": 30, "juniper": 20}).
		WithFXTable(fx.NewTable(map[string]float64{"USD": 1, "EUR": 0.92, "SAR": 3.75, "AED": 3.6725, "TRY": 41.2}))
	p.search.SetSupplierAccess(access)
	p.search.SetSupplierAccounts(access)
	p.search.SetPointOfSale(access)
	return p
}

// places are the parts of a request that say where.
func (p *pipeline) places() []map[string]any {
	var places []map[string]any
	add := func(key string, values ...string) {
		for _, value := range values {
			places = append(places, map[string]any{key: value})
		}
	}
	const inside = `SELECT DISTINCT dm.region_id FROM (SELECT geog FROM own_portal.hotels ORDER BY md5(hotel_id) LIMIT 60) h
		JOIN own_portal.destination_effective de ON %s JOIN own_portal.destination_members dm USING (destination_id) ORDER BY 1`
	add("region_id", p.texts(fmt.Sprintf(inside, "ST_Covers(de.geom::geometry, h.geog::geometry)")+" LIMIT 60")...)
	add("region_id", p.texts(fmt.Sprintf(inside, "de.geom IS NULL AND ST_DWithin(de.centre, h.geog, de.search_radius_m)")+" LIMIT 40")...)
	add("region_id", "178043", "6053839", "3051", "1680", "481", "1639", "6244543", "1003030346411106304", "no such region")
	// No word that more hotels have in their name than a search reads: which of them it finds is chance.
	add("destination", "Mecca", " MEKKE", "Er Riyad", "cidde, suudi arabistan", "Antalya", "Antalya Merkez", "istanbul, istanbul, türkiye", "Dubai", "Riyadh",
		"no such place", "Hilton", "grand", "100%", `\`)
	add("destination", p.texts("SELECT r.name FROM own_portal.regions r JOIN own_portal.region_properties rp USING (region_id) GROUP BY 1 ORDER BY count(*) DESC, 1 LIMIT 40")...)
	add("destination", p.texts("SELECT city FROM own_portal.properties WHERE city <> '' GROUP BY 1 ORDER BY md5(city) LIMIT 50")...)
	add("destination", p.texts("SELECT property_id FROM own_portal.properties ORDER BY md5(property_id || '7') LIMIT 12")...)
	add("destination", p.texts("SELECT name FROM own_portal.hotels WHERE name <> '' ORDER BY md5(hotel_id || '8') LIMIT 25")...)

	hotels := p.texts("SELECT h.hotel_id FROM own_portal.hotels h JOIN own_portal.hotel_members m USING (hotel_id) GROUP BY 1 ORDER BY count(*) DESC, md5(h.hotel_id) LIMIT 60")
	hotels = append(hotels, p.texts("SELECT hotel_id FROM own_portal.hotels ORDER BY md5(hotel_id) LIMIT 60")...)
	hotels = append(hotels, p.texts("SELECT property_id FROM own_portal.properties ORDER BY md5(property_id) LIMIT 90")...)
	for range 90 {
		ids := []string{}
		for range pick(p.rand, 1, 1, 2, 3, 12, 40) {
			ids = append(ids, hotels[p.rand.Intn(len(hotels))])
		}
		places = append(places, map[string]any{"property_ids": ids})
	}
	// Behind the first there is no connection; the second is nobody's.
	places = append(places, map[string]any{"property_ids": []string{"juniper_uat:JP046300"}}, map[string]any{"property_ids": []string{"nobody"}},
		map[string]any{"property_ids": []string{"juniper_uat:JP046300", hotels[0], hotels[1]}})

	for i, text := range p.texts("SELECT latitude || ' ' || longitude FROM own_portal.hotels WHERE latitude IS NOT NULL AND longitude IS NOT NULL ORDER BY md5(hotel_id || '9') LIMIT 80") {
		var lat, lng float64
		_, err := fmt.Sscan(text, &lat, &lng)
		p.must(err)
		if i%2 == 0 {
			places = append(places, map[string]any{"geo": map[string]any{"latitude": lat, "longitude": lng, "radius_km": pick(p.rand, 0.5, 2.0, 12.5, 60.0)}})
		} else {
			size := pick(p.rand, 0.02, 0.2, 1.0)
			places = append(places, map[string]any{"bbox": map[string]any{"south": lat - size, "west": lng - size, "north": lat + size, "east": lng + size/2}})
		}
	}
	return places
}

// vary adds the rest of a request.
func (p *pipeline) vary(request map[string]any) {
	r := p.rand
	if r.Intn(2) == 0 {
		request["currency"] = pick(r, "USD", "EUR", "SAR", "TRY")
	}
	if r.Intn(3) == 0 {
		request["nationality"] = pick(r, "SA", "TR", "DE")
	}
	switch r.Intn(6) {
	case 0:
		request["occupancies"] = []any{map[string]any{"adults": 2}, map[string]any{"adults": 1, "children_ages": []int{3, 9}}}
	case 1:
		request["occupancy"], request["rooms"] = 1, 2
	case 2:
		request["occupancy"], request["children_ages"] = 2, []int{0}
	}
	request["show_best_rate_only"] = r.Intn(3) == 0
	p.turn(request)
}

// turn changes what a kept search can answer again: the view of the same offers.
func (p *pipeline) turn(request map[string]any) {
	r := p.rand
	request["limit"], request["offset"] = pick(r, 1, 2, 3, 5), pick(r, 0, 0, 0, 1, 4, 60)
	request["sort"] = pick(r, "recommended", "price_asc", "price_desc", "star_desc", "name_asc")
	filters := map[string]any{}
	add := func(oneIn int, name string, value any) {
		if r.Intn(oneIn) == 0 {
			filters[name] = value
		}
	}
	add(8, "price_max", pick(r, 90, 250))
	add(8, "price_min", pick(r, 40.5, 110))
	add(10, "star_min", pick(r, 3, 4.5))
	add(12, "refundable_only", true)
	add(12, "board_types", pick(r, []string{"BB"}, []string{"HB", "AI"}))
	add(10, "suppliers", pick(r, []string{"juniper"}, []string{"expedia", "iol"}, []string{"hyperguest"}))
	add(15, "name_contains", pick(r, "hotel", "a"))
	add(20, "country_code", pick(r, "SA", "TR"))
	add(20, "amenities", []string{"Free WiFi"})
	request["filters"] = filters
}

func copied(request map[string]any) map[string]any {
	out := map[string]any{}
	for name, value := range request {
		out[name] = value
	}
	return out
}

// ParityShop is the same service for a recorder of another package.
type ParityShop struct {
	Search  *Service
	Runtime *avail.RuntimeConfigStore
	Repo    *db.Repository
	// Requests has one for every place, in an order of its own.
	Requests []map[string]any
}

func NewParityShop(t *testing.T, dsn string) *ParityShop {
	p := newPipeline(t, dsn)
	places := p.places()
	p.rand.Shuffle(len(places), func(i, j int) { places[i], places[j] = places[j], places[i] })
	for _, request := range places {
		checkin := time.Date(2027, 6, 1+p.rand.Intn(20), 0, 0, 0, 0, time.UTC)
		request["checkin"], request["checkout"] = checkin.Format(DateLayout), checkin.AddDate(0, 0, 1+p.rand.Intn(4)).Format(DateLayout)
		p.vary(request)
	}
	return &ParityShop{Search: p.search, Runtime: p.runtime, Repo: p.repo, Requests: places}
}

func NewParityPipeline(t *testing.T, dsn string) (*Service, []map[string]any) {
	shop := NewParityShop(t, dsn)
	return shop.Search, shop.Requests
}
