package search

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"slices"
	"time"

	"github.com/arabiabeds/supplier-integrations-library/supplier"
)

// The cancelling half of a made-up supplier. What it answers is written in the state of the booking itself,
// as JSON, so that a test says what happens at its supplier. The Rust test has the same one
// (`crates/search/tests/made_up/cancel.rs`).

// roomSeller also cancels single rooms.
type roomSeller struct{ seller }

// detailsSeller also changes the guest and the special request of a room.
type detailsSeller struct{ roomSeller }

func (s detailsSeller) ChangeRoomDetails(_ context.Context, ref supplier.Reference, change supplier.RoomDetailsChange) error {
	state := s.cancels("change_room_details", ref, []int{change.RoomIndex}, "")
	ParityAsked.Lock()
	defer ParityAsked.Unlock()
	asked := ParityAsked.List[len(ParityAsked.List)-1]
	asked["given_name"], asked["family_name"], asked["special_request"] = change.GivenName, change.FamilyName, change.SpecialRequest
	if state.Details != "" {
		return madeUpFailure(state.Details)
	}
	return nil
}

// ParityCancels is the state of a booking. An answer that is left out is the refusal of an unusable state.
type ParityCancels struct {
	Cancel     *ParityFigures  `json:"cancel,omitempty"`
	Quote      *ParityFigures  `json:"quote,omitempty"`
	Rooms      *ParityRooms    `json:"rooms,omitempty"`
	RoomsQuote []ParityFigures `json:"rooms_quote,omitempty"`
	// Details is the name of an error, or nothing when a room can be changed.
	Details string `json:"details,omitempty"`
	// Retrieve is what a lookup finds. Without it the state itself decides that.
	Retrieve *ParityFound `json:"retrieve,omitempty"`
}

// ParityFound is a booking as its supplier has it, or the name of an error.
type ParityFound struct {
	Error          string  `json:"error,omitempty"`
	Missing        bool    `json:"missing,omitempty"`
	Status         string  `json:"status,omitempty"`
	SupplierStatus string  `json:"supplier_status,omitempty"`
	Total          float64 `json:"total,omitempty"`
	Currency       string  `json:"currency,omitempty"`
	HCN            string  `json:"hcn,omitempty"`
	// ID and State are the reference it answers with. Without both it answers with the one it was asked by.
	ID    string `json:"id,omitempty"`
	State string `json:"state,omitempty"`
	// Silent answers with no reference at all.
	Silent bool `json:"silent,omitempty"`
}

// found is the answer that is written in the state, if there is one.
func found(ref supplier.Reference) (snapshot supplier.Snapshot, err error, ok bool) {
	var state ParityCancels
	if len(ref.State) == 0 || json.Unmarshal(ref.State, &state) != nil || state.Retrieve == nil {
		return snapshot, nil, false
	}
	f := state.Retrieve
	switch {
	case f.Error != "":
		return snapshot, madeUpFailure(f.Error), true
	case f.Missing:
		return snapshot, nil, true
	}
	snapshot = supplier.Snapshot{Found: true, Reference: ref, Status: supplier.Status(f.Status), SupplierStatus: f.SupplierStatus, TotalAmount: f.Total, Currency: f.Currency,
		HotelConfirmationNumber: f.HCN, Checkin: time.Now().Format("2006-01-02")}
	if f.Silent || f.ID != "" || f.State != "" {
		snapshot.Reference = supplier.Reference{ID: f.ID, State: []byte(f.State)}
		if !f.Silent {
			snapshot.Reference.LookupKey = ref.LookupKey
		}
	}
	return snapshot, nil, true
}

// ParityFigures are what a supplier gives back and keeps, or the name of an error.
type ParityFigures struct {
	Error    string   `json:"error,omitempty"`
	Refused  bool     `json:"refused,omitempty"`
	Refund   *float64 `json:"refund,omitempty"`
	Penalty  *float64 `json:"penalty,omitempty"`
	Currency string   `json:"currency,omitempty"`
	Deadline string   `json:"deadline,omitempty"`
}

// ParityRooms is an answer to the cancellation of rooms. The figures are by room; the lists name rooms
// that the answer gets wrong, or that an incomplete one is about.
type ParityRooms struct {
	Error      string          `json:"error,omitempty"`
	Figures    []ParityFigures `json:"figures,omitempty"`
	Refused    bool            `json:"refused,omitempty"`
	AllGone    bool            `json:"all_gone,omitempty"`
	Already    []int           `json:"already,omitempty"`
	Live       []int           `json:"live,omitempty"`
	Missing    []int           `json:"missing,omitempty"`
	Extra      []int           `json:"extra,omitempty"`
	Cancelled  []int           `json:"cancelled,omitempty"`
	Unknown    []int           `json:"unknown,omitempty"`
	Unexpected []int           `json:"unexpected,omitempty"`
}

func madeUpFailure(name string) error {
	kind, ok := map[string]error{"unavailable": supplier.ErrUnavailable, "offer_unavailable": supplier.ErrOfferUnavailable, "offer_changed": supplier.ErrOfferChanged,
		"rejected": supplier.ErrRejected, "ambiguous": supplier.ErrAmbiguous, "pending": supplier.ErrPending, "not_supported": supplier.ErrNotSupported,
		"partial_not_allowed": supplier.ErrPartialCancelNotAllowed}[name]
	if !ok {
		panic(name)
	}
	return fmt.Errorf("%w: made up <cancel>", kind)
}

func (s seller) cancels(what string, ref supplier.Reference, rooms []int, reason string) ParityCancels {
	ParityAsked.Lock()
	defer ParityAsked.Unlock()
	ParityAsked.List = append(ParityAsked.List, map[string]any{"supplier": s.code, "account": s.account, "what": what, "id": ref.ID, "key": ref.LookupKey, "rooms": rooms, "reason": reason})
	var state ParityCancels
	if len(ref.State) > 0 {
		if err := json.Unmarshal(ref.State, &state); err != nil {
			panic(err)
		}
	}
	return state
}

func (f *ParityFigures) result() (supplier.CancelResult, error) {
	if f == nil {
		return supplier.CancelResult{}, madeUpFailure("unavailable")
	}
	if f.Error != "" {
		return supplier.CancelResult{}, madeUpFailure(f.Error)
	}
	result := supplier.CancelResult{Cancelled: !f.Refused, RefundUnknown: f.Refund == nil, PenaltyReported: f.Penalty != nil, Currency: f.Currency}
	if f.Refund != nil {
		result.RefundAmount = *f.Refund
	}
	if f.Penalty != nil {
		result.PenaltyAmount = *f.Penalty
	}
	return result, nil
}

func (f *ParityFigures) quote() (supplier.CancelQuote, error) {
	result, err := f.result()
	if err != nil {
		return supplier.CancelQuote{}, err
	}
	quote := supplier.CancelQuote{RefundAmount: result.RefundAmount, RefundUnknown: result.RefundUnknown, PenaltyAmount: result.PenaltyAmount, Currency: result.Currency}
	if f.Deadline != "" {
		quote.Deadline, err = time.Parse(time.RFC3339, f.Deadline)
	}
	return quote, err
}

func (s seller) CancellationQuote(_ context.Context, ref supplier.Reference) (supplier.CancelQuote, error) {
	return s.cancels("cancellation_quote", ref, nil, "").Quote.quote()
}

func (s seller) Cancel(_ context.Context, ref supplier.Reference, reason string) (supplier.CancelResult, error) {
	return s.cancels("cancel", ref, nil, reason).Cancel.result()
}

func (s roomSeller) CancellationQuoteRooms(_ context.Context, ref supplier.Reference, rooms []int) (supplier.RoomsCancelQuote, error) {
	figures := s.cancels("cancellation_quote_rooms", ref, rooms, "").RoomsQuote
	var all supplier.RoomsCancelQuote
	for _, room := range rooms {
		if room >= len(figures) {
			return supplier.RoomsCancelQuote{}, madeUpFailure("unavailable")
		}
		quote, err := figures[room].quote()
		if err != nil {
			return supplier.RoomsCancelQuote{}, err
		}
		all.Rooms = append(all.Rooms, supplier.RoomCancelQuote{RoomIndex: room, PenaltyAmount: quote.PenaltyAmount, RefundAmount: quote.RefundAmount, RefundUnknown: quote.RefundUnknown, Currency: quote.Currency, Deadline: quote.Deadline})
		all.PenaltyAmount, all.RefundAmount, all.RefundUnknown, all.Currency = all.PenaltyAmount+quote.PenaltyAmount, all.RefundAmount+quote.RefundAmount, all.RefundUnknown || quote.RefundUnknown, quote.Currency
		if !quote.Deadline.IsZero() && (all.Deadline.IsZero() || quote.Deadline.Before(all.Deadline)) {
			all.Deadline = quote.Deadline
		}
	}
	return all, nil
}

func (s roomSeller) CancelRooms(_ context.Context, ref supplier.Reference, rooms []int, reason string) (supplier.RoomsCancelResult, error) {
	answer := s.cancels("cancel_rooms", ref, rooms, reason).Rooms
	if answer == nil {
		return supplier.RoomsCancelResult{}, madeUpFailure("unavailable")
	}
	if answer.Error == "incomplete" {
		return supplier.RoomsCancelResult{}, &supplier.PartialCancelError{Cancelled: answer.Cancelled, NotCancelled: answer.Live, Unknown: answer.Unknown, Unexpected: answer.Unexpected, Cause: errors.New("made up cause")}
	}
	if answer.Error != "" {
		return supplier.RoomsCancelResult{}, madeUpFailure(answer.Error)
	}
	all := supplier.RoomsCancelResult{CancelResult: supplier.CancelResult{Cancelled: !answer.Refused, PenaltyReported: true}, BookingCancelled: answer.AllGone}
	for _, room := range append(slices.Clone(rooms), answer.Extra...) {
		if slices.Contains(answer.Missing, room) {
			continue
		}
		outcome := supplier.RoomCancelOutcome{RoomIndex: room, Cancelled: !slices.Contains(answer.Live, room), AlreadyCancelled: slices.Contains(answer.Already, room), RefundUnknown: true}
		if room < len(answer.Figures) {
			result, err := answer.Figures[room].result()
			if err != nil {
				return supplier.RoomsCancelResult{}, err
			}
			outcome.RefundAmount, outcome.RefundUnknown, outcome.PenaltyAmount, outcome.PenaltyReported, outcome.Currency = result.RefundAmount, result.RefundUnknown, result.PenaltyAmount, result.PenaltyReported, result.Currency
		}
		all.Rooms = append(all.Rooms, outcome)
	}
	return all, nil
}
