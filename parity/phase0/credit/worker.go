// credit-worker hammers the service's own credit functions from one process, for the
// Go + Rust locking experiment. It prints one JSON line with what it was granted. Build it inside a
// copy of the Go repository, as cmd/credit-worker.
package main

import (
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"math/rand"
	"os"
	"sync"
	"time"

	"abeds/internal/db"
)

type tally struct {
	APIGranted, APIRefused       int
	RetailGranted, RetailRefused int
	Reversed, Released, Relinked int
	Errors                       []string
}

var errNoCredit = errors.New("no credit")

func main() {
	dsn := flag.String("dsn", "", "")
	workers := flag.Int("workers", 8, "")
	seconds := flag.Int("seconds", 10, "")
	seed := flag.Int64("seed", 1, "")
	relink := flag.Bool("relink", false, "one worker keeps moving the shared link")
	flag.Parse()

	ctx := context.Background()
	settings := db.DefaultPoolSettings()
	settings.MaxConns, settings.MinConns = *workers+2, *workers
	d, err := db.ConnectWithSettings(ctx, *dsn, settings)
	if err != nil {
		panic(err)
	}
	defer d.Close()
	repo := d.Repository()

	var mu sync.Mutex
	var t tally
	count := func(f func(*tally)) { mu.Lock(); f(&t); mu.Unlock() }
	fail := func(op string, err error) {
		count(func(t *tally) {
			if len(t.Errors) < 5 {
				t.Errors = append(t.Errors, op+": "+err.Error())
			}
		})
	}

	until := time.Now().Add(time.Duration(*seconds) * time.Second)
	var wg sync.WaitGroup
	for w := range *workers {
		wg.Add(1)
		go func() {
			defer wg.Done()
			rng := rand.New(rand.NewSource(*seed*1000 + int64(w)))
			for time.Now().Before(until) {
				if *relink && w == 0 {
					source := []string{"client", "retail_ledger"}[rng.Intn(2)]
					if _, _, err := repo.PutClientRetailLink(ctx, 1, 1, 1, source, "go"); err != nil {
						fail("relink", err)
					}
					count(func(t *tally) { t.Relinked++ })
					time.Sleep(20 * time.Millisecond)
					continue
				}
				switch rng.Intn(10) {
				case 0, 1, 2, 3, 4:
					client := 1 + rng.Intn(2)
					amount := 1.0
					id, _, err := repo.ReserveClientCredit(ctx, fmt.Sprintf("key-%d", client), amount, time.Hour, func(c db.ClientCredit) error {
						if available, limited := c.AvailableUSD(); limited && available < amount {
							return errNoCredit
						}
						return nil
					})
					switch {
					case errors.Is(err, errNoCredit):
						count(func(t *tally) { t.APIRefused++ })
					case err != nil:
						fail("api", err)
					default:
						count(func(t *tally) { t.APIGranted++ })
						if rng.Intn(4) == 0 {
							if err := repo.ReleaseClientCreditReservation(ctx, id); err != nil {
								fail("release", err)
							}
							count(func(t *tally) { t.Released++ })
						}
					}
				default:
					chain := chains[rng.Intn(len(chains))]
					charges := make([]db.RetailChainCharge, len(chain))
					for i, agency := range chain {
						charges[i] = db.RetailChainCharge{AgencyID: agency, CreditCurrency: "USD", CreditAmount: 1, NetTotal: 1}
					}
					id, err := repo.ReserveRetailBooking(ctx, db.RetailBooking{
						AgencyID: chain[len(chain)-1], UserID: 1, PropertyID: "H1", HotelName: "Hotel", Checkin: "2099-01-01",
						Checkout: "2099-01-02", Nights: 1, Adults: 1, GuestFirstName: "A", GuestLastName: "B", GuestEmail: "a@b.c",
						Currency: "USD", NetTotal: 1, SaleTotal: 1, SupplierTotal: 1, SupplierCurrency: "USD",
						Refundability: "refundable", PaymentMethod: "credit", Chain: charges,
					}, "go")
					var refused *db.RetailCreditExceeded
					switch {
					case errors.As(err, &refused):
						count(func(t *tally) { t.RetailRefused++ })
					case err != nil:
						fail("retail", err)
					default:
						count(func(t *tally) { t.RetailGranted++ })
						if rng.Intn(4) == 0 {
							if err := repo.FailRetailBooking(ctx, id, "test", "go"); err != nil {
								fail("reverse", err)
							}
							count(func(t *tally) { t.Reversed++ })
						}
					}
				}
			}
		}()
	}
	wg.Wait()
	_ = json.NewEncoder(os.Stdout).Encode(t)
}

// chains are root first, as internal/retail.PriceChain builds them. Agency 1 is
// linked to client 1; the ids are deliberately not in tree order.
var chains = [][]int64{{1}, {1, 5}, {1, 5, 3}, {1, 4}, {2}, {2, 6}}
