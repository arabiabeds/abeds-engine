package search

import (
	"context"
	"fmt"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/arabiabeds/supplier-integrations-library/supplier"

	"abeds/internal/avail"
	"abeds/internal/commerce"
	"abeds/internal/model"
)

// seller is the other half of a made-up supplier. Its answers follow from the state of the offers alone,
// and the Rust test has the same one (`crates/search/tests/made_up/quote.rs`).
type seller struct {
	code    string
	account int64
}

// severalRoomsSeller also confirms the offers of several rooms together.
type severalRoomsSeller struct{ seller }

// ParityAsked has every question to a seller, in their order.
var ParityAsked struct {
	sync.Mutex
	List []map[string]any
}

func madeUpSeller(code string, account int64) commerce.Supplier {
	s := seller{code, account}
	switch code {
	case "hyperguest":
		return avail.NewLibrarySupplier(severalRoomsSeller{s})
	case "expedia":
		terms := func(language string) []model.TermsLink {
			agent := "Agent terms"
			if language == "tr" {
				agent = "Acente koşulları"
			}
			return []model.TermsLink{{Type: "supplier_terms", Label: "Terms & conditions", URL: "https://terms.example/?a=1&b=2"}, {Type: "agent_terms", Label: agent, URL: "https://terms.example/agent"}}
		}
		return avail.NewLibrarySupplier(detailsSeller{roomSeller{s}}, avail.WithTermsLinks(terms), avail.WithQuoteWindows(), avail.WithUnknownCreateFollowUp())
	}
	if code == "iol" {
		return avail.NewLibrarySupplier(roomSeller{s})
	}
	return avail.NewLibrarySupplier(s)
}

func (s seller) Code() string { return s.code }

func (s seller) asked(what string, states [][]byte, req supplier.RevalidationRequest) []string {
	texts := make([]string, len(states))
	for i, state := range states {
		texts[i] = string(state)
	}
	ParityAsked.Lock()
	defer ParityAsked.Unlock()
	ParityAsked.List = append(ParityAsked.List, map[string]any{"supplier": s.code, "account": s.account, "what": what, "states": texts,
		"property_id": req.PropertyID, "room_id": req.RoomID, "rate_id": req.RateID, "checkin": req.Checkin, "checkout": req.Checkout,
		"occupancy": req.Occupancy, "currency": req.Currency})
	return texts
}

func (s seller) Revalidate(_ context.Context, state []byte, req supplier.RevalidationRequest) (supplier.Quote, error) {
	return madeUpQuote(s.asked("revalidate", [][]byte{state}, req))
}

func (s severalRoomsSeller) RevalidateSelection(_ context.Context, states [][]byte, req supplier.RevalidationRequest) (supplier.Quote, error) {
	return madeUpQuote(s.asked("revalidate_selection", states, req))
}

// pricedRoom is a requested room in ten-thousandths of the currency.
type pricedRoom struct {
	rate         string
	index, units int
}

func madeUpQuote(states []string) (supplier.Quote, error) {
	if quoted, ok := strings.CutPrefix(states[0], "quote of "); ok {
		return madeUpAgain(quoted)
	}
	h := number("quote|" + strings.Join(states, "&"))
	bits := func(at, count uint64) int { return int(h >> at % count) }
	outcome := bits(3, 30)
	if failures := []error{supplier.ErrOfferUnavailable, supplier.ErrOfferChanged, supplier.ErrPending, supplier.ErrRejected, supplier.ErrAmbiguous, supplier.ErrUnavailable}; outcome < len(failures) {
		return supplier.Quote{}, fmt.Errorf("%w: made up", failures[outcome])
	}

	var rooms []pricedRoom
	var currency string
	var bed, nights int
	total := 0
	for _, state := range states {
		part := strings.Split(state, "|")
		whole := func(at int) int { n, _ := strconv.Atoi(part[at]); return n }
		units := whole(2) * 100 * []int{1000, 1000, 900, 1070, 333}[bits(8, 5)] / 1000
		total += units
		bed, currency, nights = whole(1), part[3], whole(5)
		if part[4] != "" {
			rooms = append(rooms, pricedRoom{part[0], whole(4), units})
			continue
		}
		each := units / whole(6)
		for i := range whole(6) {
			room := pricedRoom{part[0], i, each}
			if i == 0 {
				room.units += units - each*whole(6)
			}
			rooms = append(rooms, room)
		}
	}
	amount := func(units int) float64 { return float64(units) / 10000 }
	switch outcome {
	case 6:
		currency = "GBP"
	case 7:
		total = -total
	}

	zone := time.FixedZone("", 3*3600+1800)
	q := supplier.Quote{NightlyAmount: amount(total / nights), TotalAmount: amount(total), Currency: currency, Refundable: bits(19, 2) == 0,
		CancellationPolicy: []string{"", "Free until the week before <arrival>."}[bits(20, 2)], Confirmation: []string{"instant", "on_request"}[bits(18, 2)],
		Refundability: []string{"", "refundable", "non_refundable", "partially_refundable"}[bits(21, 4)],
		State:         []byte("quote of " + strings.Join(states, "&"))}
	if outcome == 8 {
		q.Confirmation = ""
	}
	if bits(17, 3) > 0 {
		q.CancelPenalties = []supplier.CancelPenalty{{Start: "2027-05-20T10:00:00Z", End: "2027-05-25T10:00:00+03:00", Percent: 50}, {Start: "2027-05-25T10:00:00+03:00", End: "2027-05-28T10:00:00Z", Amount: amount(total / 3), Currency: currency},
			{Start: "2027-05-28T10:00:00Z", Nights: 1}}
	}
	switch bits(23, 3) {
	case 1:
		q.CancelDeadline = time.Date(2027, 5, 20, 10, 0, 0, 0, time.UTC)
	case 2:
		q.CancelDeadline = time.Date(2027, 5, 20, 10, 0, 0, 0, zone)
	}
	switch bits(25, 4) {
	case 1:
		q.ExpiresAt = time.Now().Add(5 * time.Minute)
	case 2:
		q.ExpiresAt = time.Now().Add(2 * time.Hour)
	}
	if outcome == 9 {
		q.ExpiresAt = time.Now().Add(-time.Minute)
	}
	taxes := func(units int) []supplier.TaxLine {
		return []supplier.TaxLine{{Kind: "tax", Name: "Şehir vergisi", Amount: amount(units / 7), Currency: currency},
			{Kind: "fee", Name: "Resort", Description: "Pool & <gym>", Amount: 7.125, Currency: currency, Included: true},
			{Kind: "fee", Name: "Parking", Amount: 3.3, Currency: "USD", LocalAmount: 12.375, LocalCurrency: "SAR"}}
	}
	if n := bits(27, 5); n < 3 {
		q.TaxLines = taxes(total)[:n+1]
	}
	if bits(29, 3) == 0 {
		q.Remarks = []string{"Bring <a passport>", "No pets"}
	}
	if bed > 0 && bits(30, 3) > 0 {
		q.Bed = &supplier.BedChoice{ID: strconv.Itoa(bed), Description: "Confirmed bed " + strconv.Itoa(bed)}
	}

	// Some state no room, some only the prices, some price the rooms only together.
	style := bits(13, 4)
	if style == 0 {
		return q, nil
	}
	for _, room := range rooms {
		more := number(fmt.Sprintf("%s|%d", room.rate, room.index))
		bits := func(at, count uint64) int { return int(more >> at % count) }
		r := supplier.QuoteRoom{RoomIndex: room.index, NightlyAmount: amount(room.units / nights), TotalAmount: amount(room.units), Refundable: bits(3, 2) == 0}
		if style == 2 {
			r.NightlyAmount, r.TotalAmount = 0, 0
		}
		if style != 3 {
			r.RoomID, r.RoomName, r.RateID = "their-"+room.rate, "Confirmed <room>", room.rate+"-room"
			r.Board = append([]string{""}, model.BoardTypes...)[bits(5, 6)]
			r.Refundability = []string{"", "refundable", "non_refundable", "partially_refundable"}[bits(8, 4)]
			r.CancellationPolicy = "Ask for room " + strconv.Itoa(room.index)
			if bits(11, 2) == 0 {
				r.Adults, r.ChildrenAges = 3, []int{4}
			}
			if bits(13, 2) == 0 {
				r.CancelDeadline = time.Date(2027, 5, 10+room.index, 12, 0, 0, 0, zone)
			}
			if bits(15, 3) == 0 {
				r.CancelPenalties = []supplier.CancelPenalty{{Start: "2027-05-10T12:00:00+03:30", Amount: amount(room.units / 2), Currency: currency}}
			}
			if bits(17, 3) == 0 {
				r.TaxLines = taxes(room.units)
			}
			if bits(19, 3) == 0 {
				r.Remarks = []string{"Of the room"}
			}
		}
		q.Rooms = append(q.Rooms, r)
	}
	// And some forget one.
	if len(rooms) > 1 && bits(31, 9) == 0 {
		q.Rooms = q.Rooms[1:]
	}
	return q, nil
}
