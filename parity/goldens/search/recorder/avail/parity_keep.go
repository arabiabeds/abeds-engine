package avail

import (
	"context"
	"time"

	"abeds/internal/commerce"
	"abeds/internal/db"
	"abeds/internal/model"
)

// ParityKeep registers an offer of a made-up supplier as LibraryProvider.Fetch does with one of a real
// supplier. state gives what the supplier needs for a quote of the bed at that place.
func ParityKeep(ctx context.Context, offers *SearchOfferRegistry, q Query, code string, account int64, o *Offer, state func(bed int) string) error {
	identity := db.OfferIdentity{
		PropertyID: o.PropertyID, RoomID: o.SourceRoomID, RateID: o.RateID,
		Checkin: q.Checkin.Format(model.DateLayout), Checkout: q.Checkout.Format(model.DateLayout), Occupancy: identityAdults(q.Occupancy, o.RoomIndexes),
		Currency: o.Currency, Occupancies: offerParty(q.Occupancy), RoomIndexes: o.RoomIndexes,
	}
	terms := commerce.OfferTerms{
		TotalAmount: o.TotalAmount, Refundable: o.Refundable, Confirmation: o.Confirmation,
		CancelDeadline: firstChargingWindow(o.CancelPenalties), Board: o.Board, Refundability: o.Refundability,
	}
	register := func(bed int, description string) (string, error) {
		terms.BedType = description
		return registerLiveOffer(ctx, offers, q, "made up", code, account, o.PropertyID, identity, terms, func() (commerce.OfferContext, time.Time, error) {
			sealed, err := sealState([]byte(state(bed)))
			return sealed, time.Time{}, err
		})
	}
	var err error
	if len(o.BedOptions) == 0 {
		o.OfferID, err = register(0, "")
		return err
	}
	for i := range o.BedOptions {
		if o.BedOptions[i].OfferID, err = register(i, o.BedOptions[i].Description); err != nil {
			return err
		}
	}
	o.OfferID = o.BedOptions[0].OfferID
	return nil
}

// ParityOpen is what was sealed.
func ParityOpen(ciphertext []byte) (string, error) {
	state, err := openState(commerce.OfferContext{Version: 1, Ciphertext: ciphertext})
	return string(state), err
}

// ParitySeal is the state as a booking keeps it.
func ParitySeal(state string) ([]byte, error) {
	sealed, err := sealState([]byte(state))
	return sealed.Ciphertext, err
}
