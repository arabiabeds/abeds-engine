package booking

// What a client gets back by our terms, for made-up bookings at made-up moments.

import (
	"compress/gzip"
	"encoding/json"
	"errors"
	"math/rand"
	"os"
	"path/filepath"
	"testing"
	"time"

	"abeds/internal/commerce"
	"abeds/internal/db"
	"abeds/internal/model"
)

type refundCase struct {
	Now        string              `json:"now"`
	Total      float64             `json:"total"`
	Currency   string              `json:"currency"`
	Refundable bool                `json:"refundable"`
	Checkin    string              `json:"checkin"`
	Checkout   string              `json:"checkout"`
	Rooms      []model.BookingRoom `json:"rooms"`
	// Supplier has its refund and its penalty, either of which it may not have stated.
	Supplier [2]*float64 `json:"supplier"`
	Whole    refundWhole `json:"whole"`
	// Schedule is what the whole booking gives back from now on: a moment and the share from then on.
	Schedule [][2]any `json:"schedule"`

	// Price are the rooms to price, and Gone what the rooms cancelled before were sold for when these
	// are the last ones.
	Price   []int        `json:"price"`
	Gone    *float64     `json:"gone"`
	Figures []refundRoom `json:"figures"`
	Error   string       `json:"error"`
}

type refundWhole struct {
	Penalty, Refund, Fraction float64
	Deadline                  string
	Known                     bool
}

type refundRoom struct {
	Room                  int
	Sale, Refund, Penalty float64
	Deadline              string
}

func TestParityRefund(t *testing.T) {
	dir := os.Getenv("REFUND_GOLDEN_DIR")
	if dir == "" {
		t.Skip("REFUND_GOLDEN_DIR is not set")
	}
	r := rand.New(rand.NewSource(53))
	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	rates := map[string]float64{"USD": 1, "EUR": 0.92, "SAR": 3.75}
	convert := func(amount float64, from, to string) (float64, error) {
		a, b := rates[from], rates[to]
		if a == 0 || b == 0 {
			return 0, errors.New("no rate")
		}
		return amount / a * b, nil
	}
	base := time.Date(2026, 6, 10, 12, 0, 0, 0, time.UTC)
	moment := func() string {
		at := base.Add(time.Duration(r.Intn(9)-4) * 24 * time.Hour)
		switch r.Intn(12) {
		case 0:
			return ""
		case 1:
			return pick("soon", "2026-06-10", "2026-06-10 12:00:00")
		case 2:
			return at.In(time.FixedZone("", 3*3600)).Format(time.RFC3339)
		}
		return at.Format(time.RFC3339)
	}

	file, err := os.Create(filepath.Join(dir, "refunds.jsonl.gz"))
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	zip, _ := gzip.NewWriterLevel(file, gzip.BestCompression)
	defer zip.Close()
	out := json.NewEncoder(zip)
	var known, partly, failed int
	for range 6000 {
		c := refundCase{Total: float64(r.Intn(200000)) / 100, Currency: pick("USD", "USD", "SAR", "EUR", "usd", ""), Refundable: r.Intn(3) > 0, Checkin: "2026-07-01", Checkout: pick("2026-07-02", "2026-07-04", "2026-07-08", "2026-07-01")}
		if r.Intn(20) == 0 {
			c.Total = 0
		}
		now := base.Add(time.Duration(r.Intn(9)-4) * 24 * time.Hour)
		if r.Intn(2) == 0 {
			now = now.Add(time.Duration(r.Intn(3)-1) * time.Second)
		}
		c.Now = now.Format(time.RFC3339)
		count, isPriced, isTouched := r.Intn(5), r.Intn(4) > 0, r.Intn(3) == 0
		for at := range count {
			room := model.BookingRoom{RoomIndex: at, Adults: 2, Refundable: r.Intn(4) > 0, Refundability: pick("", "", "refundable", "partially_refundable", "non_refundable")}
			if isPriced && r.Intn(12) > 0 {
				room.TotalAmount = float64(r.Intn(60000)) / 100
			}
			if r.Intn(2) == 0 {
				room.CancelDeadline = moment()
			}
			for range r.Intn(4) {
				window := model.CancelPenalty{Start: moment()}
				if r.Intn(2) == 0 {
					window.End = moment()
				}
				switch r.Intn(5) {
				case 0:
					window.Percent = float64(r.Intn(130))
				case 1:
					window.Nights = 1 + r.Intn(4)
				case 2, 3:
					window.Amount, window.Currency = float64(r.Intn(40000))/100, pick("USD", "SAR", "EUR", "usd", "XXX", "")
				}
				room.CancelPenalties = append(room.CancelPenalties, window)
			}
			if isTouched && r.Intn(2) == 0 {
				room.Status = pick(model.RoomStatusCancelled, model.RoomStatusCancelled, model.RoomStatusCancelled, "cancelled")
				if r.Intn(8) > 0 {
					refund, penalty := float64(r.Intn(20000))/100, float64(r.Intn(20000))/100
					room.RefundAmount, room.PenaltyAmount = &refund, &penalty
				}
			}
			c.Rooms = append(c.Rooms, room)
		}
		if count > 1 && r.Intn(30) == 0 {
			c.Rooms[1].RoomIndex = 0
		}
		if r.Intn(3) > 0 {
			figure := func() *float64 {
				if r.Intn(5) == 0 {
					return nil
				}
				v := float64(r.Intn(4)*r.Intn(20000)) / 100
				return &v
			}
			c.Supplier = [2]*float64{figure(), figure()}
		}

		rec := &db.BookingRecord{TotalAmount: c.Total, Currency: c.Currency, Refundable: c.Refundable, CheckinDate: c.Checkin, CheckoutDate: c.Checkout}
		if c.Rooms != nil {
			rec.Rooms, _ = json.Marshal(c.Rooms)
		}
		supplier := commerce.CancelResult{RefundUnknown: c.Supplier[0] == nil, PenaltyReported: c.Supplier[1] != nil}
		if v := c.Supplier[0]; v != nil {
			supplier.RefundAmount = *v
		}
		if v := c.Supplier[1]; v != nil {
			supplier.PenaltyAmount = *v
		}
		whole := withSupplierFallback(policyPenalty(rec, now, convert), rec, supplier)
		c.Whole = refundWhole{whole.Penalty, whole.Refund, whole.Fraction, whole.Deadline, whole.Known}

		for _, step := range PolicySchedule(c.Rooms, c.Total, c.Currency, c.Checkin, c.Checkout, now, convert) {
			c.Schedule = append(c.Schedule, [2]any{step.From.UTC().Format(time.RFC3339Nano), step.RefundRatio})
		}

		input := roomPolicyInput{Rooms: c.Rooms, Total: c.Total, Currency: c.Currency, Checkin: c.Checkin, Checkout: c.Checkout, LastRooms: r.Intn(2) == 0}
		for _, room := range c.Rooms {
			if r.Intn(3) > 0 {
				input.Price = append(input.Price, room.RoomIndex)
			}
		}
		if r.Intn(40) == 0 {
			input.Price = append(input.Price, 9)
		}
		r.Shuffle(len(input.Price), func(i, j int) { input.Price[i], input.Price[j] = input.Price[j], input.Price[i] })
		if input.LastRooms {
			gone := float64(r.Intn(3)*r.Intn(int(c.Total*50)+1)) / 100
			input.Cancelled, c.Gone = []commerce.CancelledRoom{{SaleAmount: gone}}, &gone
		}
		c.Price = input.Price
		figures, err := policyPenaltyRooms(input, now, convert)
		if err != nil {
			c.Error = err.Error()
			failed++
		}
		for _, f := range figures {
			c.Figures = append(c.Figures, refundRoom{f.RoomIndex, f.SaleAmount, f.PartnerRefund, f.PartnerPenalty, f.Deadline})
		}
		if whole.Known {
			known++
		}
		if whole.Fraction > 0 && whole.Fraction < 1 {
			partly++
		}
		if err := out.Encode(c); err != nil {
			t.Fatal(err)
		}
	}
	t.Logf("%d by stored terms, %d forfeit a part, %d cannot be priced room by room", known, partly, failed)
}
