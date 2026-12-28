// Measurement shim, copied into internal/search of a scratch copy of the Go service. It adds no
// behaviour: it calls the same unexported stages Search calls.

package search

import (
	"encoding/json"
	"fmt"
	"time"

	"abeds/internal/avail"
	"abeds/internal/commerce"
	"abeds/internal/db"
	"abeds/internal/fx"
	"abeds/internal/model"
)

// MemContent is everything a search reads from the database, shared by every run.
type MemContent struct {
	Hotels     []db.CanonicalCandidate
	Members    map[string][]MemberRef
	ContentOf  map[string]string
	Properties map[string]db.CandidateProperty
	Rooms      map[string]db.RoomRow
}

type memOffer struct {
	SupplierCode    string
	PropertyID      string
	SourceRoomID    string
	RoomName        string
	RateID          string
	Refundable      bool
	TotalAmount     float64
	Currency        string
	Confirmation    string
	OfferID         string
	Board           string
	BoardName       string
	Refundability   string
	CancelPenalties []model.CancelPenalty
	TaxLines        []model.TaxLine
	Remarks         []string
	BedOptions      []avail.BedOption
}

// memOfferSnake is memOffer under the Rust side's field names.
type memOfferSnake struct {
	SupplierCode    string                `json:"supplier_code"`
	PropertyID      string                `json:"property_id"`
	SourceRoomID    string                `json:"source_room_id"`
	RoomName        string                `json:"room_name"`
	RateID          string                `json:"rate_id"`
	Refundable      bool                  `json:"refundable"`
	TotalAmount     float64               `json:"total_amount"`
	Currency        string                `json:"currency"`
	Confirmation    string                `json:"confirmation"`
	OfferID         string                `json:"offer_id"`
	Board           string                `json:"board"`
	BoardName       string                `json:"board_name"`
	Refundability   string                `json:"refundability,omitempty"`
	CancelPenalties []model.CancelPenalty `json:"cancel_penalties,omitempty"`
	TaxLines        []model.TaxLine       `json:"tax_lines,omitempty"`
	Remarks         []string              `json:"remarks,omitempty"`
	BedOptions      []avail.BedOption     `json:"bed_options,omitempty"`
}

var roomNames = []string{"Deluxe Room, 1 King Bed, City View", "Superior Twin Room", "Classic Room, 2 Double Beds", "Executive Suite, Lounge Access",
	"Family Room, Balcony", "Studio, Kitchenette", "Premier Room, Sea View", "Standard Double Room"}

// memOfferID is 32 hexadecimal digits that do not compress to a pattern, as the service's are.
func memOfferID(n int) string {
	x := uint64(n+1) * 0x9E3779B97F4A7C15
	return fmt.Sprintf("%016x%016x", x, (x^x>>31)*0xBF58476D1CE4E5B9)
}

var memRates = map[string]float64{"USD": 1, "EUR": 0.9, "SAR": 3.75, "AED": 3.67}

// MemGenerate builds the catalogue and one supplier answer per supplier and tenth of the hotels:
// nHotels hotels, two suppliers, four rooms each, five rates per room (40 offers per hotel). The answers come back twice, once
// under each side's field names.
func MemGenerate(nHotels int) (c MemContent, goAnswers, rustAnswers [][]byte) {
	c = MemContent{Members: map[string][]MemberRef{}, ContentOf: map[string]string{},
		Properties: map[string]db.CandidateProperty{}, Rooms: map[string]db.RoomRow{}}
	suppliers := []string{"juniper", "expedia"}
	currencies := []string{"EUR", "USD"}
	stars := []float64{3, 4, 5}
	const jobs = 10
	answers := make([][]memOffer, len(suppliers)*jobs)
	n := 0
	for h := 0; h < nHotels; h++ {
		hid := fmt.Sprintf("H%010d", h)
		star, lat, lng := stars[h%3], 25.2+float64(h)/10000, 55.3-float64(h)/10000
		c.Hotels = append(c.Hotels, db.CanonicalCandidate{HotelID: hid, Name: "Hotel", City: "Dubai", CountryCode: "AE", Latitude: lat, Longitude: lng})
		for si, s := range suppliers {
			pid := fmt.Sprintf("%s:%d", s, h)
			c.Members[s] = append(c.Members[s], MemberRef{HotelID: hid, SupplierCode: s, PropertyID: pid})
			if si == 0 {
				c.ContentOf[hid] = pid
			}
			c.Properties[pid] = db.CandidateProperty{PropertyID: pid, Name: "Grand Hotel " + pid, City: "Dubai", CountryCode: "AE", Star: &star, Latitude: &lat, Longitude: &lng,
				AmenityNames: []string{"Free WiFi", "Outdoor swimming pool", "Full-service spa", "Bar/lounge"},
				Images:       []model.Image{{URL: "https://x/1.jpg", Hero: true}, {URL: "https://x/2.jpg"}}}
			job := si*jobs + h*jobs/nHotels
			for r := 0; r < 4; r++ {
				rid := fmt.Sprintf("%s-r%d", pid, r)
				c.Rooms[rid] = db.RoomRow{PropertyID: pid, RoomID: rid, Name: fmt.Sprintf("Deluxe %d", r), MaxOccupancy: 2,
					AmenityNames: []string{"Free WiFi", "Air conditioning", "Minibar", "Safe"}, Tags: []string{"City View"}}
				for k := 0; k < 5; k++ {
					total := float64(180+(h*37)%700+r*15+k*10+si) + 0.35
					o := memOffer{SupplierCode: s, PropertyID: pid, SourceRoomID: rid, RoomName: roomNames[(h+r*3+k%2)%len(roomNames)],
						RateID: fmt.Sprintf("%s-%09d", currencies[si], n*7919), Refundable: k%2 == 0, TotalAmount: total, Currency: currencies[si],
						OfferID: memOfferID(n), Board: model.BoardRoomOnly, BoardName: "Room Only", Confirmation: "instant",
						CancelPenalties: []model.CancelPenalty{
							{Start: fmt.Sprintf("2027-06-%02dT00:00:00Z", 1+h%20), Amount: total / 3, Currency: currencies[si]},
							{Start: fmt.Sprintf("2027-06-%02dT00:00:00Z", 3+h%20), Amount: total, Currency: currencies[si]}}}
					if k%2 == 1 {
						o.Board, o.BoardName = model.BoardBreakfast, "Bed & Breakfast"
					}
					if s == "expedia" {
						o.Refundability = model.RefundabilityOf(o.Refundable)
						o.TaxLines = []model.TaxLine{
							{Kind: "tax", Name: "Tax and service fee", Amount: total * 0.15, Currency: "USD", Included: true, Type: "tax_and_service_fee"},
							{Kind: "fee", Name: "Tourism dirham", Description: "Paid at the property", Amount: 12.25, Currency: "USD", LocalAmount: 45, LocalCurrency: "AED"}}
						o.BedOptions = []avail.BedOption{{OfferID: o.OfferID, Description: "1 King Bed"}, {OfferID: memOfferID(n + 1<<30), Description: "2 Twin Beds"}}
					} else {
						o.Remarks = []string{fmt.Sprintf("Check-in from 15:00 at hotel %d. The city tax is paid at the hotel. Guests must show an identity card and the card used for the booking.", h)}
					}
					answers[job] = append(answers[job], o)
					n++
				}
			}
		}
	}
	encode := func(v any) []byte {
		b, err := json.Marshal(v)
		if err != nil {
			panic(err)
		}
		return b
	}
	for _, answer := range answers {
		snake := make([]memOfferSnake, len(answer))
		for i, o := range answer {
			snake[i] = memOfferSnake(o)
		}
		goAnswers, rustAnswers = append(goAnswers, encode(answer)), append(rustAnswers, encode(snake))
	}
	return c, goAnswers, rustAnswers
}

// MemEngine runs the in-memory part of a search over fixed content.
type MemEngine struct {
	svc     *Service
	req     *Request
	content MemContent
	held    heldContent
	hotelOf map[string]string
}

// NewMemEngine prepares the engine.
func NewMemEngine(c MemContent) *MemEngine {
	svc := newService(nil, nil, 0)
	svc.WithFXTable(fx.NewTable(memRates))
	day := func(n int) string { return time.Now().UTC().AddDate(0, 0, n).Format("2006-01-02") }
	req, aerr := Normalize(&Request{Checkin: day(20), Checkout: day(23), Occupancy: 2, Currency: "USD", Destination: "x", Limit: 200})
	if aerr != nil {
		panic(aerr)
	}
	return &MemEngine{svc: svc, req: req, content: c, hotelOf: HotelsByProperty(c.Members),
		held: heldContent{properties: c.Properties, rooms: c.Rooms, starOf: map[string]float64{}}}
}

// MemDecode reads the suppliers' answers into offers.
func MemDecode(answers [][]byte) []avail.Offer {
	var offers []avail.Offer
	for _, a := range answers {
		var part []avail.Offer
		if err := json.Unmarshal(a, &part); err != nil {
			panic(err)
		}
		offers = append(offers, part...)
	}
	return offers
}

// Merge groups the offers and builds every hotel.
func (e *MemEngine) Merge(offers []avail.Offer) []model.PropertyAvailability {
	built, _ := e.svc.buildHotels(nil, e.content.Hotels, GroupOffersByHotel(offers, e.hotelOf), e.content.ContentOf, e.held, nil, e.req)
	return built
}

// MemAnswer is the page a client gets.
type MemAnswer struct {
	Facets     Facets                       `json:"facets"`
	Total      int                          `json:"total"`
	Properties []model.PropertyAvailability `json:"properties"`
}

// Finish computes facets, filters, sorts and encodes the first page.
func (e *MemEngine) Finish(built []model.PropertyAvailability, limit int) []byte {
	facets := ComputeFacets(built)
	kept := ApplyFilters(ApplyRatePlanFilters(built, e.req.Filters), e.req.Filters)
	Sort(kept, e.req.Sort)
	b, err := json.Marshal(MemAnswer{Facets: facets, Total: len(kept), Properties: Page(kept, limit, 0)})
	if err != nil {
		panic(err)
	}
	return b
}

// MemState stands for one offer's sealed supplier state: 600 bytes, the size the service's own
// registry benchmark uses.
func MemState(n int) []byte {
	state := make([]byte, 600)
	x := uint64(n+1) * 0x9E3779B97F4A7C15
	for i := range state {
		x ^= x << 13
		x ^= x >> 7
		x ^= x << 17
		state[i] = byte(x)
	}
	return state
}

// MemRegister puts every offer in the service's offer registry, as a provider's Fetch does.
func MemRegister(reg *avail.SearchOfferRegistry, offers []avail.Offer, hotelOf map[string]string) {
	party := []model.RoomOccupancy{{Adults: 2}}
	for i := range offers {
		o := &offers[i]
		identity := db.OfferIdentity{PropertyID: o.PropertyID, RoomID: o.SourceRoomID, RateID: o.RateID,
			Checkin: "2027-06-20", Checkout: "2027-06-23", Occupancy: 2, Currency: o.Currency, Occupancies: party}
		id, err := reg.RegisterOffer("tenant", 1, 1, o.SupplierCode, hotelOf[o.PropertyID], identity,
			commerce.OfferContext{Version: 1, Ciphertext: MemState(i)}, time.Time{}, "")
		if err != nil {
			panic(err)
		}
		o.OfferID = id
		reg.SetOfferTerms(id, commerce.OfferTerms{TotalAmount: o.TotalAmount, Refundable: o.Refundable,
			Confirmation: o.Confirmation, Board: o.Board, Refundability: o.Refundability})
	}
}

// HotelOf maps a supplier property to its hotel.
func (e *MemEngine) HotelOf() map[string]string { return e.hotelOf }
