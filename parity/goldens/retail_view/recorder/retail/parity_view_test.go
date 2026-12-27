package retail

// What an agency sees of generated hotels: prices, terms, taxes, filters and orders. Nothing here is real.

import (
	"compress/gzip"
	"encoding/json"
	"fmt"
	"math"
	"math/rand"
	"os"
	"path/filepath"
	"testing"
	"time"

	"abeds/internal/db"
	"abeds/internal/model"
	"abeds/internal/search"
	"abeds/internal/taxlabel"
)

type viewCase struct {
	Now      time.Time   `json:"now"`
	Chain    []*float64  `json:"chain"`
	Markup   float64     `json:"default_markup"`
	Buffer   int         `json:"buffer_hours"`
	Nights   int         `json:"nights"`
	Input    SearchInput `json:"input"`
	Ref      *[2]float64 `json:"reference"`
	Hotels   []viewHotel `json:"hotels"`
	Expected string      `json:"expected"`
}

type viewHotel struct {
	ID        string     `json:"id"`
	Content   string     `json:"content"`
	Name      string     `json:"name"`
	Star      float64    `json:"star"`
	Latitude  *float64   `json:"latitude"`
	Longitude *float64   `json:"longitude"`
	Rooms     []viewRoom `json:"rooms"`
}

type viewRoom struct {
	ID    string     `json:"id"`
	Name  string     `json:"name"`
	Plans []viewPlan `json:"plans"`
}

type viewPlan struct {
	OfferID          string                `json:"offer_id"`
	Supplier         string                `json:"supplier"`
	Property         string                `json:"property"`
	Total            float64               `json:"total"`
	Currency         string                `json:"currency"`
	SupplierTotal    float64               `json:"supplier_total"`
	SupplierCurrency string                `json:"supplier_currency"`
	Refundable       bool                  `json:"refundable"`
	Refundability    string                `json:"refundability"`
	Deadline         string                `json:"deadline"`
	Penalties        []model.CancelPenalty `json:"penalties"`
	Board            string                `json:"board"`
	Confirmation     string                `json:"confirmation"`
	Taxes            []model.TaxLine       `json:"taxes"`
	BedType          string                `json:"bed_type"`
	Beds             []string              `json:"beds"`
	RoomIndexes      []int                 `json:"room_indexes"`
}

func TestParityView(t *testing.T) {
	dir := os.Getenv("VIEW_GOLDEN_DIR")
	if dir == "" {
		t.Skip("VIEW_GOLDEN_DIR is not set")
	}
	must := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	file, err := os.Create(filepath.Join(dir, "views.jsonl.gz"))
	must(err)
	defer file.Close()
	packed := gzip.NewWriter(file)
	defer packed.Close()
	lines := json.NewEncoder(packed)

	table := taxlabel.Table{
		Types: map[string]taxlabel.Type{
			"city_tax": {Category: "tax", EN: "City tax", TR: "Şehir vergisi"},
			"resort":   {Category: "resort_fee", EN: "Resort fee", TR: "Tesis ücreti"},
		},
		Suppliers: map[string]taxlabel.Supplier{
			"expedia": {Notice: taxlabel.NoticeTaxRecovery, Names: map[string]string{"city": "city_tax"}},
			"juniper": {Names: map[string]string{"city": "city_tax", "resort": "resort"}},
		},
	}
	must(taxlabel.Replace(table))
	defer taxlabel.Reset()
	must(lines.Encode(table))

	r := rand.New(rand.NewSource(71))
	one := func(of ...string) string { return of[r.Intn(len(of))] }
	chance := func(in int) bool { return r.Intn(in) == 0 }
	number := 0
	shown, terms := 0, 0
	for range 4000 {
		now := time.Date(2027, 3, 1, 0, 0, 0, 0, time.UTC).Add(time.Duration(r.Intn(90*24*3600)) * time.Second)
		if chance(3) {
			now = now.Add(time.Duration(r.Intn(1e9)))
		}
		checkin := now.AddDate(0, 0, 1+r.Intn(50)).Truncate(24 * time.Hour)
		c := viewCase{Now: now, Nights: 1 + r.Intn(5), Buffer: []int{24, 24, 24, 0, 48, 1, 336}[r.Intn(7)], Markup: []float64{0, 0, 12.5}[r.Intn(3)]}
		for range 1 + r.Intn(3) {
			percent := []float64{0, 5, 10, 7.5, 12.34, 33.333}[r.Intn(6)]
			c.Chain = append(c.Chain, &percent)
			if chance(3) {
				c.Chain[len(c.Chain)-1] = nil
			}
		}
		in := SearchInput{Checkin: checkin.Format(search.DateLayout), Checkout: checkin.AddDate(0, 0, c.Nights).Format(search.DateLayout),
			Currency: one("USD", "USD", "EUR"), MarkupPct: []float64{0, 0, 10, 7.77}[r.Intn(4)], Sort: one("price", "price_desc", "stars", "name", "distance")}
		for range []int{1, 1, 2, 3}[r.Intn(4)] {
			in.Occupancies = append(in.Occupancies, search.RoomOccupancy{Adults: 2})
		}
		if chance(5) {
			in.BoardTypes = [][]string{{"BB"}, {"RO", "AI"}}[r.Intn(2)]
		}
		if chance(5) {
			in.RefundabilityIn = [][]string{{"refundable"}, {"non_refundable"}, {"partially_refundable", "refundable"}}[r.Intn(3)]
		}
		switch r.Intn(4) {
		case 0, 1:
			in.PropertyID = "h1"
		case 2:
			in.PropertyID, in.Nearby = "h1", true
			if !chance(4) {
				c.Ref = &[2]float64{24.7, 46.6}
			}
		default:
			in.Destination = "Riyadh"
		}

		when := func() string {
			at := now.Add(time.Duration(r.Intn(40*24)-5*24) * time.Hour)
			switch r.Intn(12) {
			case 0:
				return ""
			case 1:
				return "soon"
			case 2:
				return at.Format("2006-01-02")
			case 3, 4, 5:
				return at.In(time.FixedZone("", 3*3600)).Format(time.RFC3339)
			case 6:
				return at.Format(time.RFC3339Nano)
			}
			return at.Truncate(time.Second).Format(time.RFC3339)
		}
		money := func() float64 {
			if chance(6) {
				return []float64{0, -3, 100, 300, 199.999999999}[r.Intn(5)]
			}
			if chance(5) {
				return r.Float64() * 500
			}
			return math.Round(r.Float64()*50000) / 100
		}
		plan := func(property string) viewPlan {
			number++
			p := viewPlan{OfferID: fmt.Sprintf("o%d", number), Supplier: one("expedia", "juniper", "iol"), Property: property + one("", "", "b"),
				Total: money(), Currency: in.Currency, SupplierTotal: money(), Refundable: chance(2),
				Refundability: one("", "refundable", "refundable", "non_refundable", "partially_refundable", "partially_refundable"),
				Board:         one("", "RO", "BB", "BB", "HB", "FB", "AI"), Confirmation: one("", "instant", "on_request")}
			p.SupplierCurrency = one(in.Currency, "SAR", "sar")
			if chance(25) {
				p.OfferID = ""
			}
			if chance(25) {
				p.Currency = one("XXX", "usd", "eur")
			}
			for range r.Intn(4) {
				w := model.CancelPenalty{Start: when()}
				switch r.Intn(6) {
				case 0, 1:
					w.Percent = []float64{0, 30, 50, 100, 120}[r.Intn(5)]
				case 2, 3:
					w.Amount, w.Currency = math.Abs(money()), one("", p.SupplierCurrency, p.SupplierCurrency, "SAR", "GBP")
				case 4:
					w.Nights = 1 + r.Intn(3)
				}
				if chance(3) {
					w.End = when()
				}
				p.Penalties = append(p.Penalties, w)
			}
			if chance(3) {
				p.Deadline = when()
			} else if len(p.Penalties) > 0 {
				p.Deadline = p.Penalties[0].Start
			}
			for range r.Intn(5) * r.Intn(2) {
				p.Taxes = append(p.Taxes, model.TaxLine{Kind: one("tax", "tax", "fee"), Name: one("city", " City", "resort", "resort", "vat", ""),
					Description: one("", "", " per night ", "per night"), Amount: []float64{0, 1, 2.5, 7.125, 12.345, 80, 0.005}[r.Intn(7)],
					Currency: one(in.Currency, in.Currency, in.Currency, "", "SAR", " usd"), Included: chance(2),
					LocalAmount: []float64{0, 0, 9.999}[r.Intn(3)], LocalCurrency: one("", "", "TRY", "try")})
			}
			if chance(4) {
				p.BedType = "1 King Bed"
				for i := range r.Intn(4) {
					p.Beds = append(p.Beds, fmt.Sprintf("%s+%d", p.OfferID, i))
				}
			}
			if len(in.Occupancies) > 1 && !chance(4) || chance(20) {
				p.RoomIndexes = []int{r.Intn(len(in.Occupancies) + chanceOf(r, 10))}
				if chance(12) {
					p.RoomIndexes = append(p.RoomIndexes, 1)
				}
			}
			return p
		}
		for i := range 1 + r.Intn(5) {
			h := viewHotel{ID: fmt.Sprintf("h%d", i), Name: one("Alpha", "alpha", "Beta", "İstanbul", "istanbul", "Zed"), Star: []float64{0, 3, 4.5, 5}[r.Intn(4)]}
			if !chance(5) {
				h.Content = one("expedia", "juniper") + ":" + h.ID
			}
			if !chance(5) {
				lat, lng := 24.7+[]float64{0, 0.01, 0.013579}[r.Intn(3)], 46.6+[]float64{0, 0.02, -0.0123}[r.Intn(3)]
				h.Latitude, h.Longitude = &lat, &lng
			}
			for k := range r.Intn(4) {
				room := viewRoom{ID: fmt.Sprint(100 + r.Intn(3))}
				room.Name = one("Deluxe", "Suite ", room.ID, "329447630", "", "Room "+fmt.Sprint(k))
				for range r.Intn(6) {
					room.Plans = append(room.Plans, plan(h.ID))
				}
				h.Rooms = append(h.Rooms, room)
			}
			c.Hotels = append(c.Hotels, h)
		}
		c.Input = in

		var path []db.RetailChainLevel
		for _, percent := range c.Chain {
			path = append(path, db.RetailChainLevel{CommissionPercent: percent})
		}
		run := newSearchRun()
		run.input, run.chain, run.buffer = in, ChainFor(path, c.Markup), time.Duration(c.Buffer)*time.Hour
		run.offers, run.contents, run.shown = map[string]offerRef{}, map[string]string{}, map[string]shownRate{}
		if c.Ref != nil {
			run.ref = &geoPoint{lat: c.Ref[0], lng: c.Ref[1]}
		}
		hotels := run.hotels(c.response(), now)
		for i := range hotels {
			// A key is salted, so the property it stands for is recorded.
			hotels[i].ContentKey = run.contentRead(hotels[i].PropertyID)
			for _, room := range hotels[i].Rooms {
				for _, rate := range room.Rates {
					shown++
					if rate.CancelSchedule != nil && len(*rate.CancelSchedule) > 1 {
						terms++
					}
				}
			}
		}
		raw, err := json.Marshal(hotels)
		must(err)
		c.Expected = string(raw)
		must(lines.Encode(c))
	}
	t.Logf("%d rates shown, %d with a schedule of several steps", shown, terms)
}

func chanceOf(r *rand.Rand, in int) int {
	if r.Intn(in) == 0 {
		return 1
	}
	return 0
}

func (c viewCase) response() *search.Response {
	response := &search.Response{Nights: c.Nights}
	for _, h := range c.Hotels {
		property := model.PropertyAvailability{PropertyID: h.ID, ContentPropertyID: h.Content, Name: h.Name, StarRating: h.Star,
			Latitude: h.Latitude, Longitude: h.Longitude, Address: "Street 1", City: "Riyadh", CountryCode: "SA", ImageURL: "https://example.com/1.jpg"}
		for _, rm := range h.Rooms {
			room := model.RoomAvailability{RoomID: rm.ID, Name: rm.Name}
			for _, p := range rm.Plans {
				plan := model.RatePlan{RateID: "their " + p.OfferID, OfferID: p.OfferID, SelectionKey: p.Supplier + "\x00" + p.Property, PropertyID: p.Property,
					TotalRate: p.Total, Currency: p.Currency, SupplierTotalRate: p.SupplierTotal, SupplierCurrency: p.SupplierCurrency,
					Refundable: p.Refundable, Refundability: p.Refundability, CancelDeadline: p.Deadline, CancelPenalties: p.Penalties,
					BoardType: p.Board, BoardName: "Board & more", Confirmation: p.Confirmation, TaxLines: p.Taxes, BedType: p.BedType, RoomIndexes: p.RoomIndexes}
				for i, id := range p.Beds {
					plan.BedOptions = append(plan.BedOptions, model.BedOption{RateID: id, Description: fmt.Sprintf("Bed %d", i)})
				}
				room.Rates = append(room.Rates, plan)
			}
			property.Rooms = append(property.Rooms, room)
		}
		response.Properties = append(response.Properties, property)
	}
	return response
}
