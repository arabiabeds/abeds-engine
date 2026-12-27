package grpcadapter

// Hotel content, geography and counters over gRPC: the real server and sign-in on the clone. Every key
// is synthetic.

import (
	"compress/gzip"
	"context"
	"encoding/hex"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/jackc/pgx/v5/pgxpool"
	"google.golang.org/grpc"
	"google.golang.org/grpc/credentials/insecure"
	"google.golang.org/grpc/metadata"
	"google.golang.org/grpc/status"
	"google.golang.org/protobuf/proto"

	"abeds/internal/db"
	"abeds/internal/grpcapi"
	pb "abeds/internal/grpcapi/abedspb"
	"abeds/internal/imagecdn"
)

type contentCase struct {
	Method string `json:"method"`
	Key    string `json:"key"`
	// Links says that the server names images by our own address.
	Links bool `json:"links,omitempty"`
	// Request is the message in hexadecimal, as is the answer.
	Request string `json:"request"`

	Code    int    `json:"code"`
	Message string `json:"message"`
	Answer  string `json:"answer,omitempty"`
}

func TestParityContentGRPC(t *testing.T) {
	dir, dsn := os.Getenv("CONTENT_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("CONTENT_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	if !strings.Contains(dsn, "@127.0.0.1:5435/abeds_catalogue") {
		t.Fatal("this runs on the clone in the test container and nowhere else")
	}
	ctx := context.Background()
	pool, err := pgxpool.New(ctx, dsn)
	if err != nil {
		t.Fatal(err)
	}
	defer pool.Close()

	settings := grpcapi.Config{Host: "127.0.0.1", Port: "0"}
	for key, modules := range map[string][]string{"key-free": nil, "local_test_key": nil, "key-content": {"content"}} {
		settings.Clients = append(settings.Clients, grpcapi.Client{Key: key, Secret: "secret of " + key, Mode: grpcapi.ModeLive, OrganizationID: 1, Modules: modules})
	}
	serve := func(adapter *Adapter) *grpc.ClientConn {
		server := grpcapi.New(settings, adapter, nil)
		if err := server.Start(); err != nil {
			t.Fatal(err)
		}
		conn, err := grpc.NewClient(server.Addr(), grpc.WithTransportCredentials(insecure.NewCredentials()),
			grpc.WithDefaultCallOptions(grpc.MaxCallRecvMsgSize(64<<20)))
		if err != nil {
			t.Fatal(err)
		}
		return conn
	}
	conn := serve(New(db.NewRepository(pool), nil))
	signer, err := imagecdn.NewSigner([]byte("synthetic image key"), "https://images.example")
	if err != nil {
		t.Fatal(err)
	}
	adapter := New(db.NewRepository(pool), nil)
	adapter.SetImageSigner(signer)
	naming, isNaming := serve(adapter), false

	var cases []*contentCase
	ask := func(key, method string, request, answer proto.Message) {
		wire, err := proto.Marshal(request)
		if err != nil {
			t.Fatal(err)
		}
		c := &contentCase{Method: method, Key: key, Links: isNaming, Request: hex.EncodeToString(wire)}
		out := metadata.AppendToOutgoingContext(ctx, "authorization", grpcapi.AuthorizationHeader(key, "secret of "+key, time.Now().Unix()))
		var header metadata.MD
		err = conn.Invoke(out, "/abeds.v1."+method, request, answer, grpc.Header(&header))
		if len(header.Get("x-abeds-session")) > 0 {
			t.Fatalf("%s names a session", method)
		}
		c.Code, c.Message = int(status.Code(err)), status.Convert(err).Message()
		if err == nil {
			if property, ok := answer.(*pb.PropertyDetail); ok {
				property.ExecutionTimeMs = 0
			}
			wire, _ := proto.MarshalOptions{Deterministic: true}.Marshal(answer)
			c.Answer = hex.EncodeToString(wire)
		}
		cases = append(cases, c)
	}
	star := func(star float64) *float64 { return &star }

	for _, key := range []string{"key-free", "local_test_key", "key-content"} {
		ask(key, "ContentService/GetStats", &pb.GetStatsRequest{}, &pb.Stats{})
		ask(key, "GeographyService/ListRegions", &pb.ListRegionsRequest{Limit: 2}, &pb.ListRegionsResponse{})
	}
	for _, request := range []*pb.ListPropertiesRequest{
		{}, {Limit: 3}, {Limit: -1, Q: "hilton"}, {Limit: 300, City: "Istanbul", StarMin: star(4.5)}, {Limit: 2, Offset: 10001}, {Limit: 2, Offset: -4}, {Limit: 2, Offset: 7},
		{Ids: []string{"made-up-1", "made-up:3", "made-up-2", ""}}, {Ids: []string{""}}, {CountryCode: "zz", StarMin: star(4.4), StarMax: star(4.5)}, {StarMax: star(0), Limit: 2},
		{Q: " hilton "}, {Q: "100%_sure\\"}, {City: " Dubai "},
	} {
		ask("key-free", "ContentService/ListProperties", request, &pb.ListPropertiesResponse{})
	}
	ids := []string{"", " ", "nobody", "made-up-1", "made-up-2", "made-up:3", "made-up:4", "made-up:5"}
	rows, err := pool.Query(ctx, `(SELECT property_id FROM own_portal.properties ORDER BY md5(property_id) LIMIT 60)
		UNION ALL (SELECT hotel_id FROM own_portal.hotels ORDER BY md5(hotel_id) LIMIT 5)`)
	if err != nil {
		t.Fatal(err)
	}
	for rows.Next() {
		var id string
		if err := rows.Scan(&id); err != nil {
			t.Fatal(err)
		}
		ids = append(ids, id)
	}
	for _, id := range ids {
		ask("key-free", "ContentService/GetProperty", &pb.GetPropertyRequest{PropertyId: id}, &pb.PropertyDetail{})
		ask("key-free", "ContentService/ListRooms", &pb.ListRoomsRequest{PropertyId: id}, &pb.ListRoomsResponse{})
	}

	for _, request := range []*pb.ListRegionsRequest{
		{}, {Limit: 300, CountryCode: "SA"}, {Limit: 2, Offset: 10001}, {Limit: 2, Offset: -4}, {Limit: 2, Offset: 7}, {Type: []string{" CITY ", "airport"}, Limit: 5}, {Type: []string{""}},
		{Q: "zzyzx"}, {Q: " dubai "}, {Q: "mecca"}, {CountryCode: "xx"}, {CountryCode: " sa "},
	} {
		ask("key-free", "GeographyService/ListRegions", request, &pb.ListRegionsResponse{})
	}
	for _, id := range []string{"", "nobody", "made-up-1", "made-up-2", "made-up-3", "3051", "1680", "481", "1639", "654078240806088704", "178043", "6053839"} {
		for _, include := range [][]string{nil, {"polygon"}, {" Property_IDs "}, {"ancestors", "x"}, {"polygon,ancestors"}, {"polygon", "property_ids", "ancestors"}} {
			ask("key-free", "GeographyService/GetRegion", &pb.GetRegionRequest{RegionId: id, Include: include}, &pb.RegionDetail{})
		}
	}
	for _, text := range []string{"", "d", " dubai ", "du", "Zzyzx", "mecca", "hilton", "%", "riyadh"} {
		for _, limit := range []int32{0, 1, 7, 30} {
			ask("key-free", "GeographyService/Autocomplete", &pb.AutocompleteRequest{Q: text, Limit: limit}, &pb.AutocompleteResponse{})
		}
	}

	conn, isNaming = naming, true
	ask("key-free", "ContentService/ListProperties", &pb.ListPropertiesRequest{Limit: 5}, &pb.ListPropertiesResponse{})
	for _, id := range ids[3:20] {
		ask("key-free", "ContentService/GetProperty", &pb.GetPropertyRequest{PropertyId: id}, &pb.PropertyDetail{})
		ask("key-free", "ContentService/ListRooms", &pb.ListRoomsRequest{PropertyId: id}, &pb.ListRoomsResponse{})
	}

	file, err := os.Create(filepath.Join(dir, "grpc.jsonl.gz"))
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	zip, _ := gzip.NewWriterLevel(file, gzip.BestCompression)
	defer zip.Close()
	out := json.NewEncoder(zip)
	codes := map[int]int{}
	for _, c := range cases {
		codes[c.Code]++
		if err := out.Encode(c); err != nil {
			t.Fatal(err)
		}
	}
	t.Logf("%d cases: %v", len(cases), codes)
}
