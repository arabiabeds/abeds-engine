package imagecdn

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"testing"
)

// What a supplier has under an address: the first bytes of a file and its size, or a status without one.
type madeUpSource struct {
	Status int    `json:"status"`
	Begins string `json:"begins,omitempty"` // hex
	Size   int    `json:"size,omitempty"`
}

func (s madeUpSource) body() []byte {
	begins, _ := hex.DecodeString(s.Begins)
	return append(begins, bytes.Repeat([]byte{7}, s.Size-len(begins))...)
}

type photoRequest struct {
	Method string `json:"method"`
	// The photo that is asked for by its link. Without one, Link has the last two parts as they are.
	Source  string            `json:"source,omitempty"`
	Link    string            `json:"link,omitempty"`
	Peer    string            `json:"peer"`
	Headers map[string]string `json:"headers,omitempty"`
}

type photoAnswer struct {
	Status  int               `json:"status"`
	Headers map[string]string `json:"headers"`
	Size    int               `json:"size"`
	SHA256  string            `json:"sha256"`
	// What a refusal says.
	Text string `json:"text,omitempty"`
}

type photoExchange struct {
	Request photoRequest `json:"request"`
	Answer  photoAnswer  `json:"answer"`
}

type photoVisits struct {
	Address  string `json:"address"`
	Range    int64  `json:"range"`
	Outcome  string `json:"outcome"`
	Requests int64  `json:"requests"`
	Bytes    int64  `json:"bytes"`
}

type allowed []string

func (a allowed) ImageCDNAllowlist(context.Context) ([]AllowEntry, error) {
	var out []AllowEntry
	for i, cidr := range a {
		out = append(out, AllowEntry{ID: int64(i + 1), Prefix: netip.MustParsePrefix(cidr)})
	}
	return out, nil
}

const (
	outside = "203.0.113.7"  // on the list
	unknown = "198.51.100.9" // not on it
	traefik = "10.0.1.2"
	edge    = "162.158.1.1" // Cloudflare
)

// TestRecordPhotos records what the photo service answers to a series of requests, how often it asks the suppliers and
// what it has counted at the end.
func TestRecordPhotos(t *testing.T) {
	dir := os.Getenv("PHOTOS_GOLDEN_DIR")
	if dir == "" {
		t.Skip("PHOTOS_GOLDEN_DIR is not set")
	}
	const key, base = "a made-up signing key", "https://engine.example"
	ranges := allowed{"203.0.113.0/24", "2001:db8:1::/48", "192.0.2.4/32"}
	at := func(name string) string { return "http://photos.example/" + name }
	file := func(begins string, size int) madeUpSource {
		return madeUpSource{Status: 200, Begins: hex.EncodeToString([]byte(begins)), Size: size}
	}
	sources := map[string]madeUpSource{
		at("lobby.jpg"):           file("\xff\xd8\xff\xe0\x00\x10JFIF", 5000),
		at("room.png"):            file("\x89PNG\r\n\x1a\n", 300),
		at("pool.gif"):            file("GIF89a", 200),
		at("view.webp?w=800&q=ü"): file("RIFF\x00\x00\x00\x00WEBPVP8 ", 700),
		at("old.bmp"):             file("BM", 90),
		at("no-extension"):        file("\xff\xd8\xff\xdb", 64),
		at("wrong-name.png"):      file("\xff\xd8\xff\xe1", 80),
		at("page.jpg"):            file("<!DOCTYPE html><html>", 400),
		at("drawing.svg"):         file(`<svg xmlns="http://www.w3.org/2000/svg">`, 400),
		at("empty.jpg"):           {Status: 200},
		at("gone.jpg"):            {Status: 404},
		at("forbidden.jpg"):       {Status: 403},
		at("broken.jpg"):          {Status: 503},
	}
	asked := map[string]int{}
	signer, err := NewSigner([]byte(key), base)
	if err != nil {
		t.Fatal(err)
	}
	resolver, err := NewClientIPResolver(nil)
	if err != nil {
		t.Fatal(err)
	}
	cache, err := NewCache(t.TempDir(), 1<<30, nil)
	if err != nil {
		t.Fatal(err)
	}
	usage := NewUsage(nil, nil)
	h := &Handler{Signer: signer, Allowlist: NewAllowlist(ranges, nil), ClientIP: resolver, Cache: cache, Usage: usage,
		// What HTTPFetcher makes of the same answers.
		Fetch: func(_ context.Context, src string) ([]byte, error) {
			asked[src]++
			source, ok := sources[src]
			switch {
			case !ok:
				t.Fatalf("nobody has %s", src)
			case source.Status >= 400 && source.Status < 500:
				return nil, ErrSourceGone
			case source.Status != http.StatusOK:
				return nil, errors.New("the supplier is down")
			}
			return source.body(), nil
		}}

	var exchanges []photoExchange
	tags := map[string]string{}
	ask := func(request photoRequest) {
		link := strings.TrimPrefix(signer.URL(request.Source), base+PathPrefix)
		if request.Source == "" {
			link = request.Link
		}
		signature, name, _ := strings.Cut(link, "/")
		r := httptest.NewRequest(request.Method, "/", nil)
		r.RemoteAddr = netip.AddrPortFrom(netip.MustParseAddr(request.Peer), 40000).String()
		for header, value := range request.Headers {
			// The tag of the photo is the service's own: whoever asks sends the one it got before.
			r.Header.Set(header, strings.ReplaceAll(value, "THE TAG", tags[request.Source]))
		}
		w := httptest.NewRecorder()
		h.ServeImage(w, r, signature, name)
		answer := w.Result()
		if tag := answer.Header.Get("ETag"); tag != "" {
			tags[request.Source] = tag
		}
		headers := map[string]string{}
		for _, header := range []string{"Content-Type", "Cache-Control", "X-Abeds-Image-Fallback", "Content-Range", "X-Content-Type-Options"} {
			if value := answer.Header.Get(header); value != "" {
				headers[strings.ToLower(header)] = value
			}
		}
		body := w.Body.Bytes()
		sum := sha256.Sum256(body)
		recorded := photoAnswer{Status: answer.StatusCode, Headers: headers, Size: len(body), SHA256: hex.EncodeToString(sum[:])}
		if answer.StatusCode >= 400 {
			recorded.Text = string(body)
		}
		exchanges = append(exchanges, photoExchange{request, recorded})
	}

	var names []string
	for name := range sources {
		names = append(names, name)
	}
	sort.Strings(names)
	for _, name := range names {
		for _, method := range []string{"GET", "GET", "HEAD"} {
			ask(photoRequest{Method: method, Source: name, Peer: outside})
		}
	}
	for _, headers := range []map[string]string{
		{"If-None-Match": "THE TAG"}, {"If-None-Match": `"another", THE TAG`}, {"If-None-Match": "W/THE TAG"}, {"If-None-Match": `"another"`}, {"If-None-Match": "*"},
		{"If-Modified-Since": "Fri, 01 Jan 2100 00:00:00 GMT"}, {"If-Modified-Since": "Fri, 01 Jan 2010 00:00:00 GMT"},
		{"Range": "bytes=0-99"}, {"Range": "bytes=4900-"}, {"Range": "bytes=-100"}, {"Range": "bytes=4000-9999"},
	} {
		ask(photoRequest{Method: "GET", Source: at("lobby.jpg"), Peer: outside, Headers: headers})
	}

	link := strings.TrimPrefix(signer.URL(at("lobby.jpg")), base+PathPrefix)
	signature, name, _ := strings.Cut(link, "/")
	other, _, _ := strings.Cut(strings.TrimPrefix(signer.URL(at("room.png")), base+PathPrefix), "/")
	bare := strings.TrimSuffix(name, ".jpg")
	for _, link := range []string{
		signature + "/" + bare, signature + "/" + bare + ".png", signature + "/" + name + ".x", other + "/" + name, signature[:20] + "/" + name,
		signature + "A/" + name, strings.ToLower(signature) + "/" + name, "x/" + name, signature + "/x", signature + "/.jpg", signature + "/" + bare + "A.jpg",
		signature + "/" + strconv.Itoa(7),
	} {
		ask(photoRequest{Method: "GET", Link: link, Peer: outside})
	}

	// Who asks, whatever they say.
	photo := at("lobby.jpg")
	from := func(peer string, headers ...string) {
		request := photoRequest{Method: "GET", Source: photo, Peer: peer, Headers: map[string]string{}}
		for i := 0; i < len(headers); i += 2 {
			request.Headers[headers[i]] = headers[i+1]
		}
		ask(request)
	}
	const chain, named = "X-Forwarded-For", "CF-Connecting-IP"
	from(unknown)
	from(unknown, chain, "203.0.113.20")
	from(unknown, named, "203.0.113.21")
	from("127.0.0.1")
	from(traefik)
	from(traefik, chain, "203.0.113.22")
	from(traefik, chain, "198.51.100.23", named, "203.0.113.23")
	from(traefik, chain, "203.0.113.24, 198.51.100.24")
	from(traefik, chain, edge, named, "203.0.113.25")
	from(traefik, chain, edge, named, "198.51.100.26")
	from(traefik, chain, edge)
	from(traefik, chain, "203.0.113.27, "+edge, named, "203.0.113.27")
	from(traefik, chain, "203.0.113.28, 198.51.100.28, "+edge, named, "198.51.100.28")
	// A program that runs at Cloudflare.
	from(traefik, chain, "203.0.113.29, 2a06:98c0:3600::103, "+edge, named, "2a06:98c0:3600::103")
	from(traefik, chain, "203.0.113.30, 172.18.0.5")
	from(edge, named, "203.0.113.31")
	from(traefik, chain, "2400:cb00::1", named, "2001:db8:1::7")
	from(traefik, chain, "2001:db8:1::8")
	from(traefik, chain, "2001:db8:2::8")
	from("::ffff:203.0.113.32")
	from(traefik, chain, "192.0.2.4")
	from(traefik, chain, "192.0.2.5")

	var visits []photoVisits
	for _, row := range usage.Snapshot() {
		visits = append(visits, photoVisits{row.ClientIP, row.AllowlistID, row.Outcome, row.Requests, row.Bytes})
	}
	sort.Slice(visits, func(i, j int) bool {
		a, b := visits[i], visits[j]
		if a.Address != b.Address {
			return a.Address < b.Address
		}
		return a.Outcome < b.Outcome
	})
	recorded, err := json.MarshalIndent(map[string]any{"key": key, "base": base, "ranges": ranges, "sources": sources, "exchanges": exchanges,
		"asked": asked, "visits": visits}, "", " ")
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "photos.json"), append(recorded, '\n'), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(os.Getenv("PHOTOS_PLACEHOLDER"), Placeholder(), 0o644); err != nil {
		t.Fatal(err)
	}
}
