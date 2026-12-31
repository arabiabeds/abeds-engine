package server

// Hotel content, geography, counters and rates over HTTP: the real router and sign-in on the clone.
// Every key is synthetic.

import (
	"compress/gzip"
	"context"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"

	"github.com/jackc/pgx/v5/pgxpool"

	"abeds/internal/auth"
	"abeds/internal/booking"
	"abeds/internal/config"
	"abeds/internal/db"
	"abeds/internal/imagecdn"
)

type contentCase struct {
	Target string `json:"target"`
	Key    string `json:"key,omitempty"`
	// Links says that the server names images by our own address.
	Links bool `json:"links,omitempty"`

	Status      int    `json:"status"`
	ContentType string `json:"content_type"`
	Mode        string `json:"mode,omitempty"`
	// Body is the answer with its timings set to 0, or Digest its SHA-256 where there are many.
	Body   string `json:"body,omitempty"`
	Digest string `json:"digest,omitempty"`
}

// strangeTexts is what somebody types into a destination field, or tries on it.
var strangeTexts = []string{"", " ", "d", "du", "dub", "Dubai", "DUBAI ", "dubai i", "is", "ist", "İstanbul", "ıstanbul", "istanbul", "Mak", "makkah",
	"mecca", "mek", "  Mekke ", "er r", "er riyad", "riyadh", "cidde", "jed", "antalya", "antalya merkez", "kay", "%", "%%", "_a", "a_", "\\", "du%", "50%_", "100%_sure\\",
	"zz", "Zzyzx", "zzyzx 50%_off\\", "hilton", "hil", "hotel", "ho", "a", "al", "the", "é", "éc", "دبي", "دب", "airport", "dxb", "st.", "o'", "\"", "'; --", "x y z", "mövenpick", "voco", "ritz", "北京", "downtown view studios", "doolv hotel"}

func TestParityContentHTTP(t *testing.T) {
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
	repo := db.NewRepository(pool)

	all := []string{"content", "geography", "search", "booking", "messaging", "webhooks"}
	cfg := &config.Config{EnabledModules: all}
	keys := []config.APIClient{}
	for key, modules := range map[string][]string{"key-free": all, "key-content": {"content"}, "key-test": all, "local_test_key": all} {
		client := config.APIClient{Key: key, Secret: "secret of " + key, Mode: "live", Modules: modules}
		if key == "key-test" {
			client.Mode = "test"
		}
		keys = append(keys, client)
	}
	cfg.SetPartnerKeys(keys)
	s := New(cfg, repo, nil, nil, nil, booking.NewService(cfg, repo, nil, nil))
	s.httpServer.Handler = s.buildHandler()
	srv := httptest.NewServer(s.HandlerForTest())
	defer srv.Close()

	const linkBase, linkKey, sharedKey = "https://images.example", "synthetic image key", "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc="
	named := *cfg
	named.ImageCDNMode, named.ImageCDNBaseURL, named.ImageCDNSigningKey, named.ImageCDNCacheDir = config.ImageCDNRewrite, linkBase, linkKey, t.TempDir()
	naming := New(&named, repo, nil, nil, nil, booking.NewService(&named, repo, nil, nil))
	naming.httpServer.Handler = naming.buildHandler()
	namingServer := httptest.NewServer(naming.HandlerForTest())
	defer namingServer.Close()

	millis := regexp.MustCompile(`"execution_time_ms":\d+`)
	var cases []*contentCase
	at := srv.URL
	ask := func(key, target string, digest bool) {
		req, err := http.NewRequest("GET", at+target, nil)
		if err != nil {
			t.Fatal(err)
		}
		if key != "" {
			req.Header.Set("Authorization", auth.BuildHeader("ABEDS", key, "secret of "+key, time.Now()))
		}
		req.Header.Set("Accept-Encoding", "identity")
		res, err := http.DefaultClient.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		defer res.Body.Close()
		raw, err := io.ReadAll(res.Body)
		if err != nil {
			t.Fatal(err)
		}
		raw = millis.ReplaceAll(raw, []byte(`"execution_time_ms":0`))
		c := &contentCase{Target: target, Key: key, Links: at != srv.URL, Status: res.StatusCode, ContentType: res.Header.Get("Content-Type"), Mode: res.Header.Get("X-Abeds-Mode")}
		if digest {
			sum := sha256.Sum256(raw)
			c.Digest = hex.EncodeToString(sum[:])
		} else {
			c.Body = string(raw)
		}
		cases = append(cases, c)
	}
	ids := func(sql string) (out []string) {
		rows, err := pool.Query(ctx, sql)
		if err != nil {
			t.Fatal(err)
		}
		defer rows.Close()
		for rows.Next() {
			var id string
			if err := rows.Scan(&id); err != nil {
				t.Fatal(err)
			}
			out = append(out, id)
		}
		return out
	}
	with := func(path string, pairs ...string) string {
		query := url.Values{}
		for i := 0; i < len(pairs); i += 2 {
			query.Set(pairs[i], pairs[i+1])
		}
		return path + "?" + query.Encode()
	}

	const list, regions, suggest = "/client/v1/content/properties", "/client/v1/geography/regions", "/client/v1/geography/autocomplete"
	for _, path := range []string{"/health", "/client/v1/health", "/api/v1/health"} {
		ask("", path, false)
	}
	for _, api := range []string{"/client/v1", "/api/v1"} {
		for _, key := range []string{"", "key-free", "key-content", "key-test", "local_test_key"} {
			ask(key, api+"/stats", false)
			ask(key, api+"/fx-rates", false)
		}
		ask("key-free", api+"/content/properties/made-up-1", false)
		ask("key-free", api+"/content/properties/made-up-2/rooms", false)
		ask("key-free", api+"/content/properties/made-up:5/raw", false)
		ask("key-free", api+"/content/properties?limit=2", false)
		ask("key-free", api+"/geography/regions?limit=2", false)
		ask("key-free", api+"/geography/regions/made-up-1", false)
		ask("key-free", api+"/geography/autocomplete?q=dubai", false)
	}
	for _, path := range []string{"/api/v1/properties/made-up:5", "/api/v1/expedia/properties/made-up:5", "/api/v1/regions/search?q=dubai&limit=3",
		"/api/v1/expedia/autocomplete?q=dubai&limit=3", "/client/v1/properties/made-up-1", list + "/", list + "/made-up-1/images", regions + "/", "/client/v1/geography"} {
		ask("key-free", path, false)
	}
	for _, path := range []string{list, regions, suggest + "?q=dubai", regions + "/178043", list + "/nobody"} {
		ask("key-content", path, false)
		ask("", path, false)
	}

	// Lists.
	for _, pairs := range [][]string{
		{}, {"limit", "3"}, {"limit", "0"}, {"limit", "-5"}, {"limit", "251"}, {"limit", "x"}, {"limit", "3.5"}, {"limit", " 4 "}, {"limit", "3", "offset", "3"}, {"limit", "3", "offset", "-3"},
		{"limit", "2", "offset", "10000"}, {"limit", "2", "offset", "10001"}, {"limit", "2", "offset", "10001", "cursor", "9"}, {"limit", "2", "offset", "-1", "cursor", " 9 "}, {"limit", "2", "cursor", "zzzz"},
		{"limit", "3", "cursor", "made-up"}, {"limit", "2", "cursor", " ", "offset", "3"}, {"ids", "made-up-1,made-up:3, ,nobody,made-up-1"}, {"ids", ","}, {"ids", "nobody"}, {"ids", "made-up-1,made-up-2", "limit", "1"}, {"ids", `a"b\,{}`},
		{"city", "dubai", "limit", "5"}, {"city", " DUBAI ", "limit", "5", "offset", "5"}, {"city", "50%_off"}, {"city", "50"}, {"country_code", "sa", "limit", "4"}, {"country_code", "zz"}, {"country_code", " "},
		{"star_min", "5", "limit", "4"}, {"star_min", "4.4", "star_max", "4.5", "country_code", "zz"}, {"star_max", "0", "limit", "4"}, {"star_min", "x", "limit", "2"}, {"star_min", "5", "star_max", "4"},
		{"star_min", "4.5", "city", "Istanbul", "limit", "250"}, {"q", "hilton", "limit", "6"}, {"q", "HILTON", "country_code", "AE", "star_min", "4", "limit", "6"}, {"q", "made-up-1"}, {"q", "100%_sure\\"},
		{"q", "zzyzx"}, {"q", "50%_"}, {"q", "%", "limit", "3"}, {"q", "_", "limit", "3"}, {"q", "\\", "limit", "3"}, {"q", "istanbul", "limit", "3", "cursor", "5"}, {"q", "é", "limit", "3"},
	} {
		ask("key-free", with(list, pairs...), false)
	}
	ask("key-free", list+"?limit=2&limit=3&q=hilton;x&city=%zz", false)

	// One property. The second sample has a property of every kind in setup.sql of ../catalogue.
	made := ids(`SELECT property_id FROM own_portal.properties WHERE property_id LIKE 'made-up%' ORDER BY 1`)
	for _, id := range append(made, ids(`(SELECT property_id FROM own_portal.properties WHERE property_id NOT LIKE '%:%' ORDER BY md5(property_id) LIMIT 12)
		UNION ALL (SELECT property_id FROM own_portal.properties WHERE property_id LIKE 'jp:%' ORDER BY md5(property_id) LIMIT 6)
		UNION ALL (SELECT property_id FROM own_portal.properties WHERE property_id LIKE 'iol:%' ORDER BY md5(property_id) LIMIT 3)
		UNION ALL (SELECT property_id FROM own_portal.properties WHERE property_id LIKE 'hg:%' ORDER BY md5(property_id) LIMIT 3)
		UNION ALL (SELECT hotel_id FROM own_portal.hotels ORDER BY md5(hotel_id) LIMIT 3)`)...) {
		one := list + "/" + url.PathEscape(id)
		ask("key-free", one, false)
		ask("key-free", one+"/rooms", false)
		ask("key-free", one+"/raw", true)
	}
	for _, id := range []string{"nobody", "a%2Fb", "%20", "%C3%A9", "H0000000000", "%00"} {
		for _, part := range []string{"", "/rooms", "/raw"} {
			ask("key-free", list+"/"+id+part, false)
		}
	}
	for _, id := range ids(`(SELECT property_id FROM own_portal.properties ORDER BY md5(property_id) LIMIT 700)
		UNION ALL (SELECT property_id FROM own_portal.properties WHERE policies::text LIKE '%&%' ORDER BY md5(property_id) LIMIT 125)
		UNION ALL (SELECT property_id FROM own_portal.properties WHERE payload_meta IS NOT NULL)
		UNION ALL (SELECT property_id FROM own_portal.properties WHERE jsonb_typeof(raw_payload->'checkin') = 'object' ORDER BY md5(property_id || 'x') LIMIT 700)
		UNION ALL (SELECT property_id FROM (SELECT DISTINCT property_id FROM own_portal.rooms WHERE amenity_ids IS NOT NULL) r ORDER BY md5(property_id) LIMIT 200)
		UNION ALL (SELECT hotel_id FROM own_portal.hotels WHERE primary_property_id IS NULL ORDER BY md5(hotel_id) LIMIT 60)
		UNION ALL (SELECT hotel_id FROM own_portal.hotels ORDER BY md5(hotel_id || 'x') LIMIT 100)`) {
		ask("key-free", list+"/"+url.PathEscape(id), true)
	}

	// Geography.
	for _, pairs := range [][]string{
		{}, {"limit", "250"}, {"limit", "3", "offset", "3"}, {"limit", "2", "offset", "10000"}, {"limit", "2", "offset", "10001"}, {"offset", "-2", "limit", "2"}, {"type", "city", "limit", "5"},
		{"type", " CITY ,airport", "limit", "5"}, {"type", ",", "limit", "2"}, {"type", "nothing"}, {"country_code", "sa", "limit", "6"}, {"country_code", "SA", "type", "city", "limit", "6", "offset", "2"}, {"country_code", "xx"},
		{"country_code", "zz"}, {"country_code", "TR", "type", "city,province_state", "limit", "8"}, {"q", "dubai", "country_code", "AE", "type", "neighborhood", "limit", "5"},
	} {
		ask("key-free", with(regions, pairs...), false)
	}
	for i, text := range strangeTexts {
		ask("key-free", with(regions, "q", text, "limit", "7"), false)
		ask("key-free", with(suggest, "q", text), false)
		ask("key-free", with(suggest, "q", text, "limit", []string{"1", "3", "6", "25", "26", "-1", "x"}[i%7]), false)
	}
	for _, id := range append([]string{"made-up-1", "made-up-2", "made-up-3", "3051", "1680", "481", "1639", "654078240806088704", "178043", "nobody", "%20"},
		ids(`(SELECT region_id FROM own_portal.regions WHERE polygon IS NOT NULL ORDER BY md5(region_id) LIMIT 15)
		UNION ALL (SELECT region_id FROM own_portal.regions ORDER BY md5(region_id) LIMIT 25)
		UNION ALL (SELECT region_id FROM own_portal.region_properties GROUP BY 1 ORDER BY count(*) DESC, 1 LIMIT 3)`)...) {
		ask("key-free", regions+"/"+id, false)
		ask("key-free", regions+"/"+id+"?include=polygon,%20Property_IDs,ancestors,x", false)
		ask("key-free", regions+"/"+id+"?include=ancestors", false)
	}
	ask("key-free", regions+"/178043?include=polygon&include=ancestors", false)
	ask("key-free", regions+"/178043?include=", false)

	at = namingServer.URL
	ask("key-free", list+"?limit=5", false)
	ask("key-free", list+"?ids=made-up-1,made-up-2", false)
	for _, id := range append(made, ids(`SELECT property_id FROM own_portal.properties WHERE jsonb_typeof(raw_payload->'images') = 'array' ORDER BY md5(property_id || 'links') LIMIT 6`)...) {
		ask("key-free", list+"/"+url.PathEscape(id), false)
		ask("key-free", list+"/"+url.PathEscape(id)+"/rooms", false)
	}
	links := map[string]any{"base": linkBase, "key": linkKey, "shared_key": sharedKey}
	var pairs [][2]string
	for _, source := range []string{"https://i.travelapi.com/lodging/1/2/3/1c6e1f3b_z.jpg", "http://x.example/a b.JPEG?w=1.gif", " https://x.example/a.png ", "HTTPS://X.example/a.webp#b.jpg",
		"https://x.example", "https://x.example/", "https://x.example/a.b/c", "https://x.example/a.tiff", "https://x.example/.avif", "https://u:p@x.example:80/é.gif", "https://x.example/a/b.jpg/",
		"", " ", "not a url", "ftp://x/y.jpg", "/relative/path.jpg", "https://", "https:///a.jpg", "https:x.jpg", "//x.example/a.jpg", "https://a b/c.jpg", "https://x.example/a\nb.jpg",
		"https://x.example/" + strings.Repeat("a", 2030), "https://x.example/" + strings.Repeat("a", 2031), "https://x.example?a=/b.jpg"} {
		pairs = append(pairs, [2]string{source, naming.imageSigner.URL(source)})
	}
	links["links"] = pairs
	shared, _ := base64.StdEncoding.DecodeString(sharedKey)
	derived, err := imagecdn.NewSigner(imagecdn.DeriveKey(shared), linkBase)
	if err != nil {
		t.Fatal(err)
	}
	links["shared_link"] = derived.URL(pairs[0][0])
	written, _ := json.MarshalIndent(links, "", "  ")
	if err := os.WriteFile(filepath.Join(dir, "links.json"), append(written, '\n'), 0o644); err != nil {
		t.Fatal(err)
	}

	file, err := os.Create(filepath.Join(dir, "http.jsonl.gz"))
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	zip, _ := gzip.NewWriterLevel(file, gzip.BestCompression)
	defer zip.Close()
	out := json.NewEncoder(zip)
	out.SetEscapeHTML(false)
	statuses := map[string]int{}
	for _, c := range cases {
		statuses[fmt.Sprint(c.Status)]++
		if err := out.Encode(c); err != nil {
			t.Fatal(err)
		}
	}
	t.Logf("%d cases: %v", len(cases), statuses)
}
