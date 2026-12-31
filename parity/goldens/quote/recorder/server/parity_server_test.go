package server

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/hex"
	"io"
	"math/rand"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/jackc/pgx/v5/pgxpool"
	"google.golang.org/grpc"
	"google.golang.org/grpc/credentials/insecure"
	"google.golang.org/grpc/metadata"
	"google.golang.org/grpc/status"
	"google.golang.org/protobuf/proto"

	"abeds/internal/auth"
	"abeds/internal/avail"
	"abeds/internal/booking"
	"abeds/internal/commerce"
	"abeds/internal/config"
	"abeds/internal/fx"
	"abeds/internal/grpcadapter"
	"abeds/internal/grpcapi"
	pb "abeds/internal/grpcapi/abedspb"
	"abeds/internal/search"
	"abeds/internal/sessionlog/sqlitestore"
	"abeds/internal/taxlabel"
)

// parityServer is the real router, sign-in, session log, commerce service and tables on the clone, over
// HTTP and gRPC, with the made-up suppliers of internal/search/parity_made_up.go behind them. Every key
// is synthetic.
type parityServer struct {
	t        *testing.T
	shop     *search.ParityShop
	keys     []string
	url      string
	client   pb.BookingServiceClient
	authn    *auth.Authenticator
	pool     *pgxpool.Pool
	store    *sqlitestore.Store
	messages pb.MessagingServiceClient
	webhooks pb.WebhookServiceClient
	server   *Server
	// bookings is for what a deployment switches on.
	bookings *booking.Service
}

func (p *parityServer) must(err error) {
	if err != nil {
		p.t.Helper()
		p.t.Fatal(err)
	}
}

func newParityServer(t *testing.T, dsn string) *parityServer {
	if !strings.Contains(dsn, "@127.0.0.1:5435/abeds_catalogue") {
		t.Fatal("this runs on the clone in the test container and nowhere else")
	}
	t.Setenv("SUPPLIER_CREDENTIALS_KEY", base64.StdEncoding.EncodeToString(bytes.Repeat([]byte{7}, 32)))
	p := &parityServer{t: t, keys: []string{"key-free", "key-some", "key-test"}}
	p.must(taxlabel.Replace(taxlabel.Table{Types: map[string]taxlabel.Type{"city_tax": {Category: "tax", EN: "City tax", TR: "Şehir vergisi"}},
		Suppliers: map[string]taxlabel.Supplier{"juniper": {Names: map[string]string{"Şehir vergisi": "city_tax"}}}}))
	t.Cleanup(taxlabel.Reset)
	search.ParityOffers = avail.NewSearchOfferRegistry(0, 10_000_000)
	p.shop = search.NewParityShop(t, dsn)
	p.pool = p.shop.Repo.PoolForTest()

	all := []string{"content", "geography", "search", "booking", "messaging", "webhooks"}
	cfg := &config.Config{EnabledModules: all, SessionLogMaxBodyBytes: 4 << 20, SessionSecret: "synthetic-session-secret",
		PortalUsers: []config.PortalUser{{Username: "operator", Role: config.PortalRoleOperator, OrganizationID: 1}, {Username: "viewer", Role: config.PortalRoleViewer, OrganizationID: 1}}}
	calls := grpcapi.Config{Host: "127.0.0.1", Port: "0"}
	keys, callers := []config.APIClient{}, map[string]grpcapi.Client{}
	for _, key := range p.keys {
		client := config.APIClient{Key: key, Secret: "secret of " + key, Mode: "live", Modules: all}
		caller := grpcapi.Client{Key: key, Secret: client.Secret, Mode: grpcapi.ModeLive, OrganizationID: 1}
		if key == "key-test" {
			client.Mode, caller.Mode = "test", grpcapi.ModeTest
		}
		keys, callers[key] = append(keys, client), caller
	}
	cfg.SetPartnerKeys(keys)
	calls.LookupClient = func(key string, _ time.Time) (grpcapi.Client, bool) {
		caller, ok := callers[key]
		return caller, ok
	}
	bookings := booking.NewParityService(cfg, p.shop.Repo, p.shop.Search)
	bookings.SetFXTable(fx.NewTable(map[string]float64{"USD": 1, "EUR": 0.92, "SAR": 3.75, "AED": 3.6725, "TRY": 41.2}))
	p.shop.Search.WithSupplierPriority(map[string]int{"expedia": 30, "juniper": 20})
	live := commerce.NewService(p.shop.Repo, nil, commerce.OpaqueContextCipher{})
	live.SetOfferResolver(search.ParityOffers)
	live.SetSupplierResolver(p.shop.Runtime)
	bookings.SetCommerceService(live)
	p.bookings = bookings

	s := New(cfg, nil, nil, nil, nil, bookings)
	p.authn = s.authn
	var err error
	p.store, err = sqlitestore.Open(sqlitestore.Config{Dir: t.TempDir(), Key: bytes.Repeat([]byte{7}, 32), RetentionDays: 30})
	p.must(err)
	t.Cleanup(func() { p.store.Close(context.Background()) })
	s.SetSessionStore(p.store)
	s.httpServer.Handler = s.buildHandler()
	srv := httptest.NewServer(s.HandlerForTest())
	t.Cleanup(srv.Close)
	p.url = srv.URL
	adapter := grpcadapter.New(p.shop.Repo, bookings)
	adapter.SetSessionSink(p.store)
	server := grpcapi.New(calls, adapter, nil)
	p.must(server.Start())
	t.Cleanup(server.Stop)
	conn, err := grpc.NewClient(server.Addr(), grpc.WithTransportCredentials(insecure.NewCredentials()))
	p.must(err)
	t.Cleanup(func() { conn.Close() })
	p.client, p.messages, p.webhooks = pb.NewBookingServiceClient(conn), pb.NewMessagingServiceClient(conn), pb.NewWebhookServiceClient(conn)
	p.server = s
	return p
}

func (p *parityServer) post(target, key, body, session string) (int, string, http.Header) {
	return p.send("POST", target, key, body, session)
}

// send signs with the key, or in to the portal for "portal:operator" and "portal:viewer".
func (p *parityServer) send(method, target, key, body, session string) (int, string, http.Header) {
	req, err := http.NewRequest(method, p.url+target, strings.NewReader(body))
	p.must(err)
	if user, ok := strings.CutPrefix(key, "portal:"); ok {
		req.AddCookie(&http.Cookie{Name: auth.SessionCookieName, Value: p.authn.IssueSession(user, time.Now().Add(time.Hour))})
	} else {
		req.Header.Set("Authorization", auth.BuildHeader("ABEDS", key, "secret of "+key, time.Now()))
	}
	req.Header.Set("Content-Type", "application/json")
	if session != "" {
		req.Header.Set("X-Abeds-Session", session)
	}
	res, err := http.DefaultClient.Do(req)
	p.must(err)
	defer res.Body.Close()
	raw, err := io.ReadAll(res.Body)
	p.must(err)
	return res.StatusCode, string(raw), res.Header
}

// call signs a gRPC call. The answer is in hexadecimal.
func (p *parityServer) call(key string, run func(context.Context, ...grpc.CallOption) (proto.Message, error)) (code int, message, body, session string) {
	var headers metadata.MD
	out := metadata.AppendToOutgoingContext(context.Background(), "authorization", grpcapi.AuthorizationHeader(key, "secret of "+key, time.Now().Unix()))
	answer, err := run(out, grpc.Header(&headers))
	if err == nil {
		body = p.wire(answer)
	}
	return int(status.Code(err)), status.Convert(err).Message(), body, strings.Join(headers.Get("x-abeds-session"), ",")
}

func (p *parityServer) wire(message proto.Message) string {
	wire, err := proto.MarshalOptions{Deterministic: true}.Marshal(message)
	p.must(err)
	return hex.EncodeToString(wire)
}

// session is what the log has of a session of one request, once that has ended.
func (p *parityServer) session(id string) map[string]any {
	if id == "" {
		return nil
	}
	ctx := context.Background()
	for tries := 0; ; tries++ {
		p.must(p.store.Sync(ctx))
		session, entries, err := p.store.GetSession(ctx, id)
		if err == nil && len(entries) > 0 && entries[len(entries)-1].Kind == "client_response" {
			links, err := p.store.Links(ctx, id)
			p.must(err)
			linked := []string{}
			for _, link := range links {
				linked = append(linked, link.Relation+" "+link.ItineraryID)
			}
			meta := entries[0].Meta
			return map[string]any{"kind": session.Kind, "status": session.Status, "itinerary_id": session.ItineraryID, "steps": session.Steps, "links": linked,
				"name": entries[0].Name, "about": meta["itinerary_id"], "answered": entries[len(entries)-1].Status, "entries": len(entries)}
		}
		if tries > 500 {
			p.t.Fatalf("session %s does not end: %v", id, err)
		}
		time.Sleep(time.Millisecond)
	}
}

// pick2 is one of the numbers.
func pick2(r *rand.Rand, numbers ...int) int { return numbers[r.Intn(len(numbers))] }
