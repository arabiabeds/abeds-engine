package server

// The e-mails to made-up agencies: those about bookings that are made and changed, and those about bookings that are
// given back. The recorders of retail_bookings and retail_cancel do the work.

import (
	"context"
	"encoding/json"
	"errors"
	"log/slog"
	"slices"
	"testing"

	"github.com/jackc/pgx/v5/pgxpool"

	"abeds/internal/notify"
	"abeds/internal/retail"
)

func TestParityRetailMail(t *testing.T) {
	parityPost = keepLetters
	recordRetailBookings(t, "retail_mail", 109, 260)
}

func TestParityRetailMailCancel(t *testing.T) {
	parityPost = keepLetters
	recordRetailCancels(t, "retail_mail", 113, 500)
}

// keptLetters is a mail provider that keeps what it gets, and refuses everything for one address.
type keptLetters struct{ letters []parityLetter }

func (k *keptLetters) Live() bool { return true }

func (k *keptLetters) Send(_ context.Context, m notify.Message) (string, error) {
	letter := parityLetter{To: m.To, Subject: m.Subject, Text: m.Text, HTML: m.HTML, Tag: m.Tag, Files: []string{}}
	for _, file := range m.Attachments {
		letter.Files = append(letter.Files, file.Filename)
	}
	k.letters = append(k.letters, letter)
	if slices.Contains(m.To, "bounce@parity.example") {
		return "", errors.New("mailgun: 400 made up <refusal>")
	}
	return "<made-up@parity.example>", nil
}

func keepLetters(t *testing.T, pool *pgxpool.Pool, store retail.Store, booker *retail.Booker) func() []parityLetter {
	notifier, letters := keptNotifier(t, pool, store)
	booker.SetNotifier(notifier)
	return letters
}

// keptNotifier also gives what reads the letters since the last time, each with its line in the journal.
func keptNotifier(t *testing.T, pool *pgxpool.Pool, store retail.Store) (*retail.Notifier, func() []parityLetter) {
	ctx, kept := context.Background(), &keptLetters{}
	notifier := retail.NewNotifier(kept, store, slog.New(slog.DiscardHandler))
	notifier.ParityAtOnce()
	last := int64(0)
	if err := pool.QueryRow(ctx, `SELECT coalesce(max(id), 0) FROM own_portal.retail_notifications`).Scan(&last); err != nil {
		t.Fatal(err)
	}
	return notifier, func() []parityLetter {
		letters := kept.letters
		kept.letters = nil
		rows, err := pool.Query(ctx, `SELECT id, jsonb_build_object('agency_id', agency_id, 'booking_id', booking_id, 'kind', kind, 'recipients', recipients,
			'language', language, 'status', status, 'provider_id', provider_id, 'error', error)::text
			FROM own_portal.retail_notifications WHERE id > $1 ORDER BY id`, last)
		if err != nil {
			t.Fatal(err)
		}
		defer rows.Close()
		noted := 0
		for rows.Next() {
			var row string
			if err := rows.Scan(&last, &row); err != nil {
				t.Fatal(err)
			}
			if noted < len(letters) {
				letters[noted].Noted = json.RawMessage(row)
			}
			noted++
		}
		if rows.Err() != nil || noted != len(letters) {
			t.Fatalf("%d e-mails and %d rows: %v", len(letters), noted, rows.Err())
		}
		return letters
	}
}
