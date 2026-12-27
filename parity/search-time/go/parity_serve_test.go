package server

// The partner search as a server to send load to: the real router, sign-in, session log and database
// reads, with the made-up suppliers of the goldens. It serves until it is stopped.

import (
	"bytes"
	"net"
	"net/http"
	"os"
	"strings"
	"testing"

	"abeds/internal/avail"
	"abeds/internal/booking"
	"abeds/internal/config"
	"abeds/internal/search"
	"abeds/internal/sessionlog/sqlitestore"
)

func TestParityServe(t *testing.T) {
	address, dsn := os.Getenv("SERVE_ADDRESS"), os.Getenv("CATALOGUE_DSN")
	if address == "" || dsn == "" {
		t.Skip("SERVE_ADDRESS or CATALOGUE_DSN is not set")
	}
	if !strings.Contains(dsn, "@127.0.0.1:5435/abeds_catalogue") {
		t.Fatal("this runs on the clone in the test container and nowhere else")
	}
	search.ParityNameless = true
	// Both services keep the offers of 15 minutes, up to 200,000.
	search.ParityOffers = avail.NewSearchOfferRegistry(0, 0)
	searches, _ := search.NewParityPipeline(t, dsn)
	all := []string{"content", "geography", "search", "booking", "messaging", "webhooks"}
	cfg := &config.Config{EnabledModules: all, SessionLogMaxBodyBytes: 4 << 20}
	for _, key := range []string{"key-free", "key-some", "key-unknown", "key-nothing", "key-test"} {
		client := config.APIClient{Key: key, Secret: "secret of " + key, Mode: "live", Modules: all}
		if key == "key-test" {
			client.Mode = "test"
		}
		cfg.APIClients = append(cfg.APIClients, client)
		cfg.Clients()[key] = client
	}
	s := New(cfg, nil, nil, nil, nil, booking.NewServiceWithSearch(cfg, searches))
	store, err := sqlitestore.Open(sqlitestore.Config{Dir: t.TempDir(), Key: bytes.Repeat([]byte{7}, 32), RetentionDays: 30})
	if err != nil {
		t.Fatal(err)
	}
	s.SetSessionStore(store)
	s.httpServer.Handler = s.buildHandler()
	listener, err := net.Listen("tcp", address)
	if err != nil {
		t.Fatal(err)
	}
	t.Fatal(http.Serve(listener, s.HandlerForTest()))
}
