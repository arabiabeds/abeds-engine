package grpcadapter

// The partner searches over gRPC: the real server, sign-in and session log on the clone, with the
// made-up suppliers of internal/search/parity_made_up.go behind them. Every key is synthetic.

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/hex"
	"encoding/json"
	"io"
	"math/rand"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"

	"google.golang.org/grpc"
	"google.golang.org/grpc/credentials/insecure"
	"google.golang.org/grpc/metadata"
	"google.golang.org/grpc/status"
	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/proto"

	"abeds/internal/booking"
	"abeds/internal/config"
	"abeds/internal/grpcapi"
	pb "abeds/internal/grpcapi/abedspb"
	"abeds/internal/search"
	"abeds/internal/sessionlog/sqlitestore"
)

type grpcCase struct {
	Stream  bool   `json:"stream"`
	Key     string `json:"key"`
	Session string `json:"session,omitempty"`
	// Request is the message in hexadecimal, as are the answers.
	Request string `json:"request"`

	Code    int    `json:"code"`
	Message string `json:"message"`
	Named   bool   `json:"named"`
	// Continues says whether the answer names the session of the request.
	Continues bool   `json:"continues"`
	Answer    string `json:"answer,omitempty"`
	// Last is the last event with all hotels the client then holds, in their order.
	Last string         `json:"last,omitempty"`
	Log  map[string]any `json:"log,omitempty"`
}

func TestParitySearchGRPC(t *testing.T) {
	dir, dsn := os.Getenv("SEARCH_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("SEARCH_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	if !strings.Contains(dsn, "@127.0.0.1:5435/abeds_catalogue") {
		t.Fatal("this runs on the clone in the test container and nowhere else")
	}
	ctx, r := context.Background(), rand.New(rand.NewSource(11))
	searches, requests := search.NewParityPipeline(t, dsn)

	keys := []string{"key-free", "key-free", "key-some", "key-some", "key-unknown", "key-nothing", "key-test"}
	settings := grpcapi.Config{Host: "127.0.0.1", Port: "0"}
	for _, key := range []string{"key-free", "key-some", "key-unknown", "key-nothing", "key-test", "key-content"} {
		client := grpcapi.Client{Key: key, Secret: "secret of " + key, Mode: grpcapi.ModeLive, OrganizationID: 1}
		if key == "key-test" {
			client.Mode = grpcapi.ModeTest
		}
		if key == "key-content" {
			client.Modules = []string{"content"}
		}
		settings.Clients = append(settings.Clients, client)
	}
	adapter := New(nil, booking.NewServiceWithSearch(&config.Config{}, searches))
	logs := sqlitestore.Config{Dir: t.TempDir(), Key: bytes.Repeat([]byte{7}, 32), RetentionDays: 30}
	store, err := sqlitestore.Open(logs)
	if err != nil {
		t.Fatal(err)
	}
	adapter.SetSessionSink(store)
	server := grpcapi.New(settings, adapter, nil)
	if err := server.Start(); err != nil {
		t.Fatal(err)
	}
	conn, err := grpc.NewClient(server.Addr(), grpc.WithTransportCredentials(insecure.NewCredentials()),
		grpc.WithDefaultCallOptions(grpc.MaxCallRecvMsgSize(64<<20)))
	if err != nil {
		t.Fatal(err)
	}
	client := pb.NewSearchServiceClient(conn)

	var cases []*grpcCase
	var sessions []string
	send := func(c *grpcCase, session string, request *pb.SearchRequest) {
		wire, err := proto.Marshal(request)
		if err != nil {
			t.Fatal(err)
		}
		c.Request = hex.EncodeToString(wire)
		pairs := []string{"authorization", grpcapi.AuthorizationHeader(c.Key, "secret of "+c.Key, time.Now().Unix())}
		if session != "" {
			pairs = append(pairs, "x-abeds-session", session)
		}
		out := metadata.AppendToOutgoingContext(ctx, pairs...)
		var header metadata.MD
		if c.Stream {
			var stream grpc.ServerStreamingClient[pb.SearchStreamEvent]
			if stream, err = client.SearchStream(out, request); err != nil {
				t.Fatal(err)
			}
			hotels := map[string]*pb.PropertyAvailability{}
			var last *pb.SearchStreamEvent
			for {
				var event *pb.SearchStreamEvent
				if event, err = stream.Recv(); err != nil {
					break
				}
				for _, hotel := range event.Properties {
					hotels[hotel.PropertyId] = hotel
				}
				for _, id := range event.RemovedPropertyIds {
					delete(hotels, id)
				}
				last = event
			}
			if err == io.EOF {
				err = nil
				last.Properties = nil
				for _, id := range last.OrderedPropertyIds {
					last.Properties = append(last.Properties, hotels[id])
				}
				last.Revision, last.OrderedPropertyIds, last.RemovedPropertyIds = 0, nil, nil
				last.Summary.ExecutionTimeMs = 0
				wire, _ := proto.MarshalOptions{Deterministic: true}.Marshal(last)
				c.Last = hex.EncodeToString(wire)
			}
			header, _ = stream.Header()
			if header.Len() == 0 {
				header = stream.Trailer()
			}
		} else {
			var answer *pb.SearchResponse
			if answer, err = client.Search(out, request, grpc.Header(&header)); err == nil {
				answer.ExecutionTimeMs = 0
				wire, _ := proto.MarshalOptions{Deterministic: true}.Marshal(answer)
				c.Answer = hex.EncodeToString(wire)
			}
		}
		c.Code, c.Message = int(status.Code(err)), status.Convert(err).Message()
		id := strings.Join(header.Get("x-abeds-session"), "")
		c.Named, c.Continues = id != "", id != "" && id == session
		cases, sessions = append(cases, c), append(sessions, id)
	}
	read := func(body string) *pb.SearchRequest {
		request := &pb.SearchRequest{}
		if err := (protojson.UnmarshalOptions{DiscardUnknown: true}).Unmarshal([]byte(body), request); err != nil {
			t.Fatalf("%v: %s", err, body)
		}
		return request
	}

	for i, request := range requests[120:] {
		body, err := json.Marshal(request)
		if err != nil {
			t.Fatal(err)
		}
		send(&grpcCase{Stream: i%2 == 0, Key: keys[r.Intn(len(keys))]}, "", read(string(body)))
	}
	const location = `{"region_id":"178043","checkin":"2027-06-01","checkout":"2027-06-03","limit":2}`
	for _, body := range []string{`{}`, `{"checkin":"2027-06-01"}`, `{"checkin":"2027-06-01","checkout":"2027-06-03"}`,
		`{"region_id":"178043","property_ids":["nobody"],"checkin":"2027-06-01","checkout":"2027-06-03"}`,
		`{"region_id":"178043","checkin":"2020-06-01","checkout":"2020-06-03"}`,
		`{"region_id":"6244543","checkin":"2027-06-01","checkout":"2027-06-03"}`,
		`{"geo":{},"checkin":"2027-06-01","checkout":"2027-06-03"}`,
		`{"geo":{"latitude":25.2,"longitude":55.3},"checkin":"2027-06-01","checkout":"2027-06-03","limit":2}`,
		`{"region_id":"178043","checkin":"2027-06-01","checkout":"2027-06-03","limit":2,"show_best_rate_only":true}`,
		`{"region_id":"178043","checkin":"2027-06-01","checkout":"2027-06-03","limit":2,"filters":{"breakfast_included":true}}`,
		`{"region_id":"178043","checkin":"2027-06-01","checkout":"2027-06-03","limit":-2,"offset":-1,"occupancy":-3}`,
	} {
		for _, stream := range []bool{false, true} {
			send(&grpcCase{Stream: stream, Key: "key-free"}, "", read(body))
		}
	}
	for _, stream := range []bool{false, true} {
		send(&grpcCase{Stream: stream, Key: "key-content"}, "", read(location))
	}

	logged := len(cases)
	past := strings.ReplaceAll(location, "2027", "2020")
	for _, c := range []struct {
		stream             bool
		key, session, body string
	}{
		{false, "key-free", "", location}, {false, "key-free", "last", location}, {true, "key-free", "last", location},
		{false, "key-some", "last", location}, {true, "key-free", "nope", location}, {false, "key-free", "", past}, {true, "key-free", "", past},
	} {
		// A session is found once it is written, which follows the answer.
		time.Sleep(100 * time.Millisecond)
		session := c.session
		if session == "last" {
			session = sessions[len(sessions)-1]
		}
		send(&grpcCase{Stream: c.stream, Key: c.key, Session: c.session}, session, read(c.body))
	}

	_ = conn.Close()
	server.Stop()
	if err := store.Close(ctx); err != nil {
		t.Fatal(err)
	}
	if store, err = sqlitestore.Open(logs); err != nil {
		t.Fatal(err)
	}
	defer store.Close(ctx)
	millis := regexp.MustCompile(`"([a-z_]+_ms)":\d+`)
	for i := logged; i < len(cases); i++ {
		if i+1 < len(cases) && sessions[i+1] == sessions[i] {
			continue
		}
		session, entries, err := store.GetSession(ctx, sessions[i])
		if err != nil {
			t.Fatal(err)
		}
		list := []map[string]any{}
		for _, entry := range entries {
			if strings.HasPrefix(entry.Name, "fanout:") {
				continue
			}
			full, err := store.EntryBody(ctx, sessions[i], entry.Seq)
			if err != nil {
				t.Fatal(err)
			}
			list = append(list, map[string]any{"step": entry.Step, "kind": entry.Kind, "name": entry.Name, "status": entry.Status,
				"content_type": entry.ContentType, "meta": entry.Meta, "body": string(millis.ReplaceAll(full.Body, []byte(`"$1":0`)))})
		}
		cases[i].Log = map[string]any{"kind": session.Kind, "status": session.Status, "client_id": session.ClientID,
			"principal": session.Principal, "steps": session.Steps, "summary": session.Summary, "entries": list}
	}

	file, err := os.Create(filepath.Join(dir, "grpc.jsonl.gz"))
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	zip, _ := gzip.NewWriterLevel(file, gzip.BestCompression)
	defer zip.Close()
	out := json.NewEncoder(zip)
	out.SetEscapeHTML(false)
	_ = out.Encode(map[string]any{"today": time.Now().UTC().Format("2006-01-02")})
	messages := map[string]int{}
	for i, c := range cases {
		messages[c.Message]++
		if c.Log != nil {
			raw, _ := json.Marshal(c.Log)
			raw = bytes.ReplaceAll(raw, []byte(sessions[i]), []byte("<session>"))
			c.Log = nil
			_ = json.Unmarshal(raw, &c.Log)
		}
		if err := out.Encode(c); err != nil {
			t.Fatal(err)
		}
	}
	t.Logf("%d cases: %v", len(cases), messages)
}
