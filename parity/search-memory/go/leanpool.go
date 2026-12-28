// The offers of one search kept once, in the layout of crates/search's Pool, for a fair comparison:
// it shows what the Go service would use with the same design. Copied next to membench.go.

package search

import (
	"encoding/json"
	"math"
	"sort"

	"abeds/internal/avail"
	"abeds/internal/model"
)

type leanRow struct {
	total                                                                float64
	supplier, property, room, roomName, rate, offer, currency, boardName uint32
	board, refundability, confirmation                                   uint32
	penalties, taxes, remarks, beds, roomIndexes, states                 uint32 // where the row's part ends
	refundable                                                           bool
}

type leanPenalty struct {
	amount, percent              float64
	start, end, currency, nights uint32
}

type leanTax struct {
	amount, localAmount                                                 float64
	kind, name, description, currency, localCurrency, taxType, category uint32
	included                                                            bool
}

// LeanPool is one search's offers.
type LeanPool struct {
	bytes     string
	textEnds  []uint32
	rows      []leanRow
	penalties []leanPenalty
	taxes     []leanTax
	remarks   []uint32
	beds      [][2]uint32
	rooms     []uint8
	states    []byte
	byHotel   []uint32
	hotelEnds []uint32
	byOffer   []uint32 // row numbers ordered by offer id
}

type leanBuilder struct {
	pool   *LeanPool
	bytes  []byte
	known  map[string]uint32
	hotels []uint32
}

func (b *leanBuilder) text(s string) uint32 {
	if id, ok := b.known[s]; ok {
		return id
	}
	b.bytes = append(b.bytes, s...)
	b.pool.textEnds = append(b.pool.textEnds, uint32(len(b.bytes)))
	id := uint32(len(b.pool.textEnds) - 1)
	b.known[s] = id
	return id
}

func (b *leanBuilder) add(o *avail.Offer, hotel uint32, state []byte) {
	p := b.pool
	for _, c := range o.CancelPenalties {
		p.penalties = append(p.penalties, leanPenalty{amount: c.Amount, percent: c.Percent, nights: uint32(c.Nights),
			start: b.text(c.Start), end: b.text(c.End), currency: b.text(c.Currency)})
	}
	for _, t := range o.TaxLines {
		p.taxes = append(p.taxes, leanTax{amount: t.Amount, localAmount: t.LocalAmount, included: t.Included, kind: b.text(t.Kind), name: b.text(t.Name),
			description: b.text(t.Description), currency: b.text(t.Currency), localCurrency: b.text(t.LocalCurrency), taxType: b.text(t.Type), category: b.text(t.Category)})
	}
	for _, r := range o.Remarks {
		p.remarks = append(p.remarks, b.text(r))
	}
	for _, bed := range o.BedOptions {
		p.beds = append(p.beds, [2]uint32{b.text(bed.OfferID), b.text(bed.Description)})
	}
	for _, i := range o.RoomIndexes {
		p.rooms = append(p.rooms, uint8(i))
	}
	p.states = append(p.states, state...)
	p.rows = append(p.rows, leanRow{total: o.TotalAmount, supplier: b.text(o.SupplierCode), property: b.text(o.PropertyID), room: b.text(o.SourceRoomID),
		roomName: b.text(o.RoomName), rate: b.text(o.RateID), offer: b.text(o.OfferID), currency: b.text(o.Currency), boardName: b.text(o.BoardName),
		board: b.text(o.Board), refundability: b.text(o.Refundability), confirmation: b.text(o.Confirmation), refundable: o.Refundable,
		penalties: uint32(len(p.penalties)), taxes: uint32(len(p.taxes)), remarks: uint32(len(p.remarks)), beds: uint32(len(p.beds)),
		roomIndexes: uint32(len(p.rooms)), states: uint32(len(p.states))})
	b.hotels = append(b.hotels, hotel)
}

func (b *leanBuilder) finish(hotels int) *LeanPool {
	p := b.pool
	p.bytes = string(b.bytes)
	p.hotelEnds = make([]uint32, hotels)
	for _, h := range b.hotels {
		p.hotelEnds[h]++
	}
	total := uint32(0)
	for i := range p.hotelEnds {
		total += p.hotelEnds[i]
		p.hotelEnds[i] = total
	}
	next := exact(p.hotelEnds)
	p.byHotel = make([]uint32, len(b.hotels))
	for row := len(b.hotels) - 1; row >= 0; row-- {
		h := b.hotels[row]
		next[h]--
		p.byHotel[next[h]] = uint32(row)
	}
	p.byOffer = make([]uint32, len(p.rows))
	for i := range p.byOffer {
		p.byOffer[i] = uint32(i)
	}
	sort.Slice(p.byOffer, func(i, j int) bool { return p.text(p.rows[p.byOffer[i]].offer) < p.text(p.rows[p.byOffer[j]].offer) })
	p.textEnds, p.rows, p.penalties, p.taxes = exact(p.textEnds), exact(p.rows), exact(p.penalties), exact(p.taxes)
	p.remarks, p.beds, p.rooms, p.states = exact(p.remarks), exact(p.beds), exact(p.rooms), exact(p.states)
	return p
}

func exact[T any](s []T) []T {
	out := make([]T, len(s))
	copy(out, s)
	return out
}

func (p *LeanPool) text(id uint32) string {
	from := uint32(0)
	if id > 0 {
		from = p.textEnds[id-1]
	}
	return p.bytes[from:p.textEnds[id]]
}

func (p *LeanPool) offer(i uint32) avail.Offer {
	var from leanRow
	if i > 0 {
		from = p.rows[i-1]
	}
	r := &p.rows[i]
	o := avail.Offer{SupplierCode: p.text(r.supplier), PropertyID: p.text(r.property), SourceRoomID: p.text(r.room), RoomName: p.text(r.roomName),
		RateID: p.text(r.rate), OfferID: p.text(r.offer), Currency: p.text(r.currency), BoardName: p.text(r.boardName), Board: p.text(r.board),
		Refundability: p.text(r.refundability), Confirmation: p.text(r.confirmation), Refundable: r.refundable, TotalAmount: r.total}
	if n := r.penalties - from.penalties; n > 0 {
		o.CancelPenalties = make([]model.CancelPenalty, 0, n)
		for _, c := range p.penalties[from.penalties:r.penalties] {
			o.CancelPenalties = append(o.CancelPenalties, model.CancelPenalty{Start: p.text(c.start), End: p.text(c.end), Amount: c.amount,
				Percent: c.percent, Nights: int(c.nights), Currency: p.text(c.currency)})
		}
	}
	if n := r.taxes - from.taxes; n > 0 {
		o.TaxLines = make([]model.TaxLine, 0, n)
		for _, t := range p.taxes[from.taxes:r.taxes] {
			o.TaxLines = append(o.TaxLines, model.TaxLine{Kind: p.text(t.kind), Name: p.text(t.name), Description: p.text(t.description), Amount: t.amount,
				Currency: p.text(t.currency), Included: t.included, LocalAmount: t.localAmount, LocalCurrency: p.text(t.localCurrency), Type: p.text(t.taxType), Category: p.text(t.category)})
		}
	}
	for _, id := range p.remarks[from.remarks:r.remarks] {
		o.Remarks = append(o.Remarks, p.text(id))
	}
	for _, bed := range p.beds[from.beds:r.beds] {
		o.BedOptions = append(o.BedOptions, avail.BedOption{OfferID: p.text(bed[0]), Description: p.text(bed[1])})
	}
	for _, i := range p.rooms[from.roomIndexes:r.roomIndexes] {
		o.RoomIndexes = append(o.RoomIndexes, int(i))
	}
	return o
}

func (p *LeanPool) hotel(h uint32) []avail.Offer {
	from := uint32(0)
	if h > 0 {
		from = p.hotelEnds[h-1]
	}
	out := make([]avail.Offer, 0, p.hotelEnds[h]-from)
	for _, row := range p.byHotel[from:p.hotelEnds[h]] {
		out = append(out, p.offer(row))
	}
	return out
}

// LeanPool collects a search's offers, one supplier answer at a time.
func (e *MemEngine) LeanPool(answers [][]byte, states bool) *LeanPool {
	index := make(map[string]uint32, len(e.content.Hotels))
	for i, h := range e.content.Hotels {
		index[h.HotelID] = uint32(i)
	}
	b := &leanBuilder{pool: &LeanPool{}, known: map[string]uint32{}}
	n := 0
	for _, a := range answers {
		var part []avail.Offer
		if err := json.Unmarshal(a, &part); err != nil {
			panic(err)
		}
		for i := range part {
			hotel, ok := index[e.hotelOf[part[i].PropertyID]]
			if !ok {
				continue
			}
			var state []byte
			if states {
				state = MemState(n)
			}
			n++
			b.add(&part[i], hotel, state)
		}
	}
	return b.finish(len(e.content.Hotels))
}

// LeanPage prices every hotel but keeps only what ranks it, then builds the page's hotels again.
func (e *MemEngine) LeanPage(p *LeanPool, limit int) []byte {
	build := func(hotels []uint32) []model.PropertyAvailability {
		candidates, offers := e.content.Hotels[:0:0], map[string][]avail.Offer{}
		for _, h := range hotels {
			candidates = append(candidates, e.content.Hotels[h])
			offers[e.content.Hotels[h].HotelID] = p.hotel(h)
		}
		built, _ := e.svc.buildHotels(nil, candidates, offers, e.content.ContentOf, e.held, nil, e.req)
		return built
	}
	index := make(map[string]uint32, len(e.content.Hotels))
	var ranking []model.PropertyAvailability
	var parts []Facets
	batch := make([]uint32, 0, 50)
	for i, h := range e.content.Hotels {
		index[h.HotelID] = uint32(i)
		batch = append(batch, uint32(i))
		if len(batch) == cap(batch) || i == len(e.content.Hotels)-1 {
			built := build(batch)
			parts = append(parts, ComputeFacets(built))
			for _, pa := range built {
				ranking = append(ranking, model.PropertyAvailability{PropertyID: pa.PropertyID, StarRating: pa.StarRating, MinRatePerNight: pa.MinRatePerNight})
			}
			batch = batch[:0]
		}
	}
	Sort(ranking, e.req.Sort)
	page := make([]uint32, 0, min(limit, len(ranking)))
	for _, pa := range Page(ranking, limit, 0) {
		page = append(page, index[pa.PropertyID])
	}
	answer, err := json.Marshal(MemAnswer{Facets: mergeFacets(parts), Total: len(ranking), Properties: build(page)})
	if err != nil {
		panic(err)
	}
	return answer
}

func mergeFacets(parts []Facets) Facets {
	counts := func(of func(*Facets) []FacetValue) []FacetValue {
		sum := map[string]int{}
		for i := range parts {
			for _, v := range of(&parts[i]) {
				sum[v.Value] += v.Count
			}
		}
		out := make([]FacetValue, 0, len(sum))
		for value, count := range sum {
			out = append(out, FacetValue{Value: value, Count: count})
		}
		sort.Slice(out, func(i, j int) bool {
			if out[i].Count != out[j].Count {
				return out[i].Count > out[j].Count
			}
			return out[i].Value < out[j].Value
		})
		return out
	}
	widest := func(of func(*Facets) Range) Range {
		r := Range{Min: math.Inf(1), Max: math.Inf(-1)}
		for i := range parts {
			r.Min, r.Max = min(r.Min, of(&parts[i]).Min), max(r.Max, of(&parts[i]).Max)
		}
		return r
	}
	return Facets{
		Amenities:     counts(func(f *Facets) []FacetValue { return f.Amenities }),
		Themes:        counts(func(f *Facets) []FacetValue { return f.Themes }),
		Tags:          counts(func(f *Facets) []FacetValue { return f.Tags }),
		Categories:    counts(func(f *Facets) []FacetValue { return f.Categories }),
		RoomTags:      counts(func(f *Facets) []FacetValue { return f.RoomTags }),
		BoardTypes:    counts(func(f *Facets) []FacetValue { return f.BoardTypes }),
		Refundability: counts(func(f *Facets) []FacetValue { return f.Refundability }),
		Price:         widest(func(f *Facets) Range { return f.Price }),
		Star:          widest(func(f *Facets) Range { return f.Star }),
	}
}
