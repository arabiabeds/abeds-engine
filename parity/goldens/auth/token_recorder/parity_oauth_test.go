package server

// What the Go service answers where partners get their access tokens, and to the first calls with one.
//
//	AUTH_GOLDEN_DIR=... go test ./internal/server -run TestParityOAuth

import (
	"bytes"
	"compress/gzip"
	"encoding/json"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"

	"abeds/internal/auth"
	"abeds/internal/config"
)

type parityCall struct {
	// Server is "on", "off" (no tokens) or "empty" (no partner's key).
	Server  string      `json:"server"`
	Method  string      `json:"method"`
	Path    string      `json:"path"`
	Headers [][2]string `json:"headers"`
	Body    string      `json:"body"`

	Status  int                 `json:"status"`
	Answer  string              `json:"answer"`
	Answers map[string][]string `json:"answered"`
}

var (
	parityIssued = regexp.MustCompile(`"access_token":"[^"]*"`)
	parityWait   = regexp.MustCompile(`try again in \d+ seconds`)
)

func TestParityOAuth(t *testing.T) {
	dir := os.Getenv("AUTH_GOLDEN_DIR")
	if dir == "" {
		t.Skip("AUTH_GOLDEN_DIR not set")
	}
	const path, form = "/client/v1/oauth/token", "application/x-www-form-urlencoded"
	basic := refBasic(refLiveKey, refLiveSecret)
	good := grantForm(refLiveKey, refLiveSecret)
	signed := auth.BuildHeader("ABEDS", refLiveKey, refLiveSecret, time.Unix(1_790_000_000, 0))
	ask := func(server, authorization, body string) parityCall {
		c := parityCall{Server: server, Method: "POST", Path: path, Body: body, Headers: [][2]string{{"Content-Type", form}}}
		if authorization != "" {
			c.Headers = append(c.Headers, [2]string{"Authorization", authorization})
		}
		return c
	}
	with := func(c parityCall, change func(*parityCall)) parityCall { change(&c); return c }
	typed := func(contentType, authorization, body string) parityCall {
		return with(ask("on", authorization, body), func(c *parityCall) { c.Headers[0][1] = contentType })
	}
	at := func(method, path string) parityCall {
		return with(ask("on", "", good), func(c *parityCall) { c.Method, c.Path = method, path })
	}

	var calls []parityCall
	for _, body := range []string{
		good, grantForm(refTestKey, refTestSecret), grantForm(refContentKey, refContentSecret), grantForm(refIssuedKey, refIssuedSecret),
		good + "&scope=", good + "&audience=x&resource=y", "&&" + good + "&", good + "&scope=search", good + "&client_id=" + refLiveKey,
		good + "&x=1&x=2", good + "&scope=&scope=", good + "&pad=" + strings.Repeat("x", 8<<10), good + ";x=1", good + "&%zz=1", "",
		"grant_type=", "grant_type=password", "grant_type=Client_Credentials", "grant_type=client_credentials ", "client_id=" + refLiveKey, grantOnly,
		grantOnly + "&client_id=%zz", grantOnly + "&client_id=" + refLiveKey, grantOnly + "&client_secret=" + refLiveSecret,
		grantOnly + "&client_id=" + refLiveKey + "&client_secret=", grantForm(refLiveKey, "wrong"), grantForm("nobody", refLiveSecret),
		grantForm(refLiveKey, refTestSecret), grantForm(refLiveKey, refLiveSecret+" "), grantForm(" "+refLiveKey, refLiveSecret), grantForm("op", "pw"),
	} {
		calls = append(calls, ask("on", "", body))
	}
	for _, authorization := range []string{
		basic, strings.Replace(basic, "Basic", "bASIC", 1), refBasic("abeds%5Flive%5Fpk%5Freference", "abeds%5Flive%5Fsk%5Freference"),
		refBasic(refLiveKey, "wrong"), refBasic(refLiveKey, "a%zz"), refBasic(refLiveKey, ""), refBasic("", refLiveSecret), refBasic(refLiveKey, refLiveSecret+":x"),
		"Basic", "Basic ", "Basic  " + basic[6:], " " + basic, basic + " ", "Basic YWJlZHM=", "Basic %%%", strings.TrimRight(basic, "="), "Bearer abeds_at_x.y", signed,
	} {
		calls = append(calls, ask("on", authorization, grantOnly))
	}
	calls = append(calls,
		ask("on", basic, good), ask("on", basic, grantOnly+"&client_id="+refLiveKey), ask("on", basic, grantOnly+"&client_id="+refTestKey),
		ask("on", basic, grantOnly+"&client_secret="+refLiveSecret), ask("on", signed, good), ask("on", basic, "grant_type=refresh_token&refresh_token=x"),
		ask("on", refBasic("abeds%5Flive%5Fpk%5Freference", "abeds%5Flive%5Fsk%5Freference"), grantOnly+"&client_id="+refLiveKey),
		typed("application/json", basic, `{"grant_type":"client_credentials"}`), typed("multipart/form-data; boundary=x", "", good), typed("", basic, good),
		typed(form+"; charset=UTF-8", "", good), typed("APPLICATION/X-WWW-FORM-URLENCODED", "", good), typed(form+";", "", good), typed(form+"; charset", "", good),
		at("POST", path+"?client_id="+refLiveKey), at("POST", path+"?client_secret=x"), at("POST", path+"?x=1"), at("POST", path+"?client_id="),
		at("GET", path), at("PUT", path), at("HEAD", path), at("DELETE", path), at("POST", path+"/"), at("POST", "/api/v1/oauth/token"), at("POST", "/client/v1/oauth"),
		with(at("OPTIONS", path), func(c *parityCall) {
			c.Headers, c.Body = [][2]string{{"Origin", "https://partner.example.test"}, {"Access-Control-Request-Method", "POST"}}, ""
		}),
		with(at("POST", path), func(c *parityCall) {
			c.Headers = append(c.Headers, [2]string{"Origin", "https://partner.example.test"})
		}),
		ask("off", "", good), ask("off", basic, ""), ask("empty", "", good), ask("empty", basic, grantOnly), ask("empty", "", "grant_type=x"),
	)
	for _, server := range []string{"on", "off", "empty"} {
		for _, authorization := range []string{"", "Bearer abeds_at_e30.AAAA", "Bearer abeds_int_x", signed} {
			for _, p := range []string{"/client/v1/fx-rates", "/api/v1/stats"} {
				if server != "on" || authorization != signed {
					c := parityCall{Server: server, Method: "GET", Path: p, Headers: [][2]string{}}
					if authorization != "" {
						c.Headers = append(c.Headers, [2]string{"Authorization", authorization})
					}
					// The clock is not theirs.
					if authorization != signed || server == "empty" {
						calls = append(calls, c)
					}
				}
			}
		}
	}

	servers := func(name string) *Server {
		return tokenServer(t, func(cfg *config.Config) {
			cfg.PartnerOAuth = name != "off"
			if name == "empty" {
				cfg.SetPartnerKeys(nil)
			}
		})
	}
	send := func(s *Server, c *parityCall) {
		req := httptest.NewRequest(c.Method, c.Path, strings.NewReader(c.Body))
		for _, h := range c.Headers {
			req.Header.Add(h[0], h[1])
		}
		rec := httptest.NewRecorder()
		s.HandlerForTest().ServeHTTP(rec, req)
		c.Status, c.Answers = rec.Code, rec.Result().Header
		c.Answer = parityIssued.ReplaceAllString(refNormalise(rec.Body.String()), `"access_token":"T"`)
		c.Answer = parityWait.ReplaceAllString(c.Answer, "try again in N seconds")
	}
	for i := range calls {
		// Each on a server of its own, or the failures of one would throttle the next.
		send(servers(calls[i].Server), &calls[i])
	}
	// One after the other at one server: the ninth wrong secret of a minute waits, and so does the right one.
	throttled := servers("on")
	var row []parityCall
	for range 9 {
		row = append(row, ask("on", "", grantForm(refLiveKey, "wrong")))
	}
	row = append(row, ask("on", "", good), ask("on", basic, grantOnly))
	for i := range row {
		send(throttled, &row[i])
	}

	var b bytes.Buffer
	w, _ := gzip.NewWriterLevel(&b, gzip.BestCompression)
	if err := json.NewEncoder(w).Encode(map[string]any{"calls": calls, "row": row}); err != nil {
		t.Fatal(err)
	}
	_ = w.Close()
	if err := os.WriteFile(filepath.Join(dir, "oauth.json.gz"), b.Bytes(), 0o644); err != nil {
		t.Fatal(err)
	}
}
