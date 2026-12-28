package search

import (
	"context"
	"fmt"
	"math"
	"regexp"
	"strings"
	"time"

	"github.com/arabiabeds/supplier-integrations-library/supplier"
)

// The booking half of a made-up supplier: what it says to its own quote right before the booking, to the
// create and to the question what became of it. The Rust test has the same one
// (`crates/search/tests/made_up/book.rs`).

func thousandths(amount float64, factor int) float64 {
	return float64(int(math.Round(amount*10000))*factor/1000) / 10000
}

func madeUpAgain(quoted string) (supplier.Quote, error) {
	h := number("again|" + quoted)
	bits := func(at, count uint64) int { return int(h >> at % count) }
	outcome := bits(3, 40)
	if failures := []error{supplier.ErrOfferUnavailable, supplier.ErrOfferChanged, supplier.ErrPending, supplier.ErrRejected, supplier.ErrAmbiguous, supplier.ErrUnavailable}; outcome < len(failures) {
		return supplier.Quote{}, fmt.Errorf("%w: made up", failures[outcome])
	}
	q, err := madeUpQuote(strings.Split(quoted, "&"))
	if err != nil {
		return q, err
	}
	factor := []int{1000, 1000, 950, 1020}[bits(10, 4)]
	q.State = []byte("again of " + quoted)
	switch outcome {
	case 6:
		q.Currency = "GBP"
	case 7:
		q.Refundable = !q.Refundable
	case 8:
		factor = 1500
	}
	q.TotalAmount, q.NightlyAmount = thousandths(q.TotalAmount, factor), thousandths(q.NightlyAmount, factor)
	switch bits(14, 4) {
	case 0:
		q.Rooms = nil
	case 1:
		for i := range q.Rooms {
			room := &q.Rooms[i]
			*room = supplier.QuoteRoom{RoomIndex: room.RoomIndex, NightlyAmount: room.NightlyAmount, TotalAmount: room.TotalAmount, Refundable: room.Refundable, CancellationPolicy: "As before"}
		}
	}
	if bits(17, 3) == 0 {
		q.CancelPenalties = nil
	}
	return q, nil
}

var parityKey = regexp.MustCompile(`^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$`)

func masked(key string) string {
	if parityKey.MatchString(key) {
		return "<uuid>"
	}
	return key
}

func (s seller) Create(_ context.Context, state []byte, req supplier.BookingRequest) (supplier.Booking, error) {
	rooms := []map[string]any{}
	for _, room := range req.Rooms {
		guests := [][]string{}
		for _, guest := range room.Guests {
			guests = append(guests, []string{guest.FirstName, guest.LastName, guest.Title, guest.BirthDate})
		}
		rooms = append(rooms, map[string]any{"room": room.RoomIndex, "guests": guests})
	}
	guest, address := req.Guest, req.Guest.Address
	ParityAsked.Lock()
	ParityAsked.List = append(ParityAsked.List, map[string]any{"supplier": s.code, "account": s.account, "what": "create", "state": string(state),
		"guest":   []string{guest.FirstName, guest.LastName, guest.Email, guest.Phone, guest.Title, guest.BirthDate},
		"address": []string{address.Line1, address.City, address.StateProvince, address.PostalCode, address.CountryCode},
		"rooms":   rooms, "special_instructions": req.SpecialInstructions, "key": masked(req.IdempotencyKey)})
	ParityAsked.Unlock()

	h := number("create|" + string(state))
	bits := func(at, count uint64) int { return int(h >> at % count) }
	id := fmt.Sprintf("B%d", h%1000000)
	found := supplier.Reference{LookupKey: req.IdempotencyKey, State: []byte("lookup of " + id)}
	named := supplier.Reference{ID: id, LookupKey: req.IdempotencyKey, State: []byte("booking " + id)}
	failed := func(kind error, reference supplier.Reference) (supplier.Booking, error) {
		return supplier.Booking{Reference: reference}, fmt.Errorf("%w: made up <create>", kind)
	}
	booking := supplier.Booking{Reference: named, Status: []supplier.Status{supplier.StatusConfirmed, supplier.StatusConfirmed, supplier.StatusPending, supplier.StatusOnRequest, supplier.StatusPendingPayment}[bits(9, 5)]}
	switch bits(3, 24) {
	case 0:
		return failed(supplier.ErrRejected, supplier.Reference{})
	case 1:
		return failed(supplier.ErrRejected, named)
	case 2:
		return failed(supplier.ErrAmbiguous, found)
	case 3:
		return failed(supplier.ErrAmbiguous, supplier.Reference{LookupKey: req.IdempotencyKey})
	case 4, 13:
		return failed(supplier.ErrAmbiguous, named)
	case 5:
		return failed(supplier.ErrUnavailable, supplier.Reference{})
	case 6:
		return failed(supplier.ErrOfferUnavailable, supplier.Reference{})
	case 7:
		return failed(supplier.ErrOfferChanged, supplier.Reference{})
	case 8:
		return failed(supplier.ErrPending, supplier.Reference{})
	case 9:
		booking.Reference = found
	case 10:
		booking.Status = supplier.StatusUnknown
	case 11:
		booking.Status = supplier.StatusRejected
	case 12:
		booking.Status = supplier.StatusCancelled
	}
	booking.HotelConfirmationNumber = []string{"", " HCN " + id + " ", ""}[bits(12, 3)]
	if quote, err := madeUpAgain(strings.TrimPrefix(string(state), "again of ")); err == nil {
		booking.TotalAmount, booking.Currency = quote.TotalAmount, quote.Currency
	}
	switch bits(14, 6) {
	case 0:
		booking.TotalAmount, booking.Currency = 0, ""
	case 2:
		booking.TotalAmount = thousandths(booking.TotalAmount, 1070)
	case 3:
		booking.Currency = "GBP"
	case 4:
		booking.TotalAmount = thousandths(booking.TotalAmount, 900)
	case 5:
		booking.Currency = strings.ToLower(booking.Currency)
	}
	if bits(17, 3) == 0 {
		booking.Bed = &supplier.BedChoice{ID: "9", Description: "Booked <bed>"}
	}
	return booking, nil
}

func (s seller) Retrieve(_ context.Context, ref supplier.Reference) (supplier.Snapshot, error) {
	ParityAsked.Lock()
	ParityAsked.List = append(ParityAsked.List, map[string]any{"supplier": s.code, "account": s.account, "what": "retrieve", "state": string(ref.State), "id": ref.ID, "key": masked(ref.LookupKey)})
	ParityAsked.Unlock()
	if snapshot, err, ok := found(ref); ok {
		return snapshot, err
	}
	found := supplier.Snapshot{Found: true, Reference: ref, Checkin: time.Now().Format("2006-01-02")}
	switch number("retrieve|"+string(ref.State)) >> 3 % 7 {
	case 0:
		return supplier.Snapshot{}, fmt.Errorf("%w: made up", supplier.ErrUnavailable)
	case 1:
		return supplier.Snapshot{}, nil
	case 2:
		found.Status, found.SupplierStatus = supplier.StatusConfirmed, "Booked & <paid>"
	case 3:
		found.Status = supplier.StatusConfirmed
	case 4:
		found.Status, found.SupplierStatus = supplier.StatusCancelled, "XX"
	case 5:
		found.Status = supplier.StatusRejected
	case 6:
		found.Status, found.SupplierStatus = supplier.StatusUnknown, "ein neues Wort für etwas, das länger ist als die Spalte, in der es steht: äöü"
	}
	return found, nil
}
