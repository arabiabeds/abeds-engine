package auth_test

// What the Go service answers to every kind of credential. The Rust service
// reads the same input and must answer the same.
//
//	AUTH_GOLDEN_DIR=... go test ./internal/auth -run TestParityAuth

import (
	"bytes"
	"compress/gzip"
	"context"
	chmac "crypto/hmac"
	"crypto/pbkdf2"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"math/rand/v2"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
	"time"

	"abeds/internal/auth"
	"abeds/internal/auth/accesstoken"
	"abeds/internal/auth/hmac"
	"abeds/internal/config"
	"abeds/internal/grpcapi"
	"abeds/internal/retail"
)

type m = map[string]any

const (
	now           = int64(1_790_000_000)
	sessionSecret = "synthetic-session-secret"
	apiClients    = "live-key:live-secret:live:Live partner; test-key:test-secret:TEST ;" +
		"search-key:search-secret:Live:Search only:search|Content:7;eq=key:eq=secret:live::"
	portalUsers = "op:pw-op:operator,view.er:pw-view,owner:pw-owner:platform_owner,dev:pw-dev:Developer,ayşe k:pw-a:operator"
)

func save(t *testing.T, name string, v any) {
	t.Helper()
	dir := os.Getenv("AUTH_GOLDEN_DIR")
	if dir == "" {
		t.Skip("AUTH_GOLDEN_DIR not set")
	}
	var b bytes.Buffer
	w, _ := gzip.NewWriterLevel(&b, gzip.BestCompression)
	if err := json.NewEncoder(w).Encode(v); err != nil {
		t.Fatal(err)
	}
	_ = w.Close()
	if err := os.WriteFile(filepath.Join(dir, name), b.Bytes(), 0o644); err != nil {
		t.Fatal(err)
	}
}

func must[T any](v T, err error) T {
	if err != nil {
		panic(err)
	}
	return v
}

func clientJSON(c config.APIClient) m {
	modules := c.Modules
	if modules == nil {
		modules = []string{}
	}
	return m{"key": c.Key, "secret": c.Secret, "mode": c.Mode, "name": c.Name, "modules": modules,
		"organization_id": c.OrganizationID, "organization_slug": c.OrganizationSlug}
}

func newConfig() *config.Config {
	cfg := &config.Config{SessionSecret: sessionSecret, PortalUsers: must(config.ParsePortalUsers(portalUsers))}
	cfg.SetPartnerKeys(must(config.ParseAPIClients(apiClients)))
	for i := range cfg.PortalUsers {
		if cfg.PortalUsers[i].Role != config.PortalRolePlatformOwner {
			cfg.PortalUsers[i].OrganizationID = 1
		}
	}
	return cfg
}

func TestParityAuthSignature(t *testing.T) {
	cfg := newConfig()
	a := auth.New(cfg, nil)
	clients := map[string]grpcapi.Client{}
	for _, c := range must(config.ParseAPIClients(apiClients)) {
		clients[c.Key] = grpcapi.Client{Key: c.Key, Secret: c.Secret, Mode: grpcapi.Mode(c.Mode), Name: c.Name,
			Modules: c.Modules, OrganizationID: c.OrganizationID}
	}
	g := grpcapi.NewAuthenticator(func(key string, _ time.Time) (grpcapi.Client, bool) {
		c, ok := clients[key]
		return c, ok
	})
	at := time.Unix(now, 0)
	g.SetClockForTest(func() time.Time { return at })

	signed := func(scheme, key, secret, ts string) string {
		return scheme + " apikey=" + key + ",signature=" + hmac.Sign(key, secret, ts) + ",timestamp=" + ts
	}
	ts := strconv.FormatInt(now, 10)
	good := signed("ABEDS", "live-key", "live-secret", ts)
	headers := []string{
		good, signed("abeds", "live-key", "live-secret", ts), signed("EAN", "live-key", "live-secret", ts),
		signed("ABEDS", "test-key", "test-secret", ts), signed("ABEDS", "search-key", "search-secret", ts),
		signed("ABEDS", "eq=key", "eq=secret", ts), signed("ABEDS", "eq=key", "eq=secret", "+"+ts), signed("ABEDS", "live-key", "live-secret", "0"+ts),
		signed("ABEDS", "live-key", "wrong", ts), signed("ABEDS", "nobody", "", ts), signed("ABEDS", "nobody", "x", ts),
		signed("ABEDS", "LIVE-KEY", "live-secret", ts),
		strings.ToUpper(good), "  " + good + "\t", strings.Replace(good, " ", "  ", 1), strings.Replace(good, " ", "\t", 1),
		strings.ReplaceAll(good, ",", " , "), strings.ReplaceAll(good, "=", " = "), good + ",", good + ",x=y", "x=y," + good,
		good + ",apikey=test-key", good + ",timestamp=", good + ",signature=", good + ",timestamp=1",
		"", " ", "ABEDS", "ABEDS ", "ABEDS x", "ABEDS apikey=live-key", "ABEDS timestamp=x", "ABEDS apikey=live-key,signature=aa",
		"ABEDS apikey=live-key,timestamp=" + ts, "ABEDS signature=aa,timestamp=" + ts, "Bearer abc", `Be"ar\er abc`, "Basic Zm9vOmJhcg==",
		signed("ABEDS", "live-key", "live-secret", "1.79e9"), signed("ABEDS", "live-key", "live-secret", "-"+ts),
		signed("ABEDS", "live-key", "live-secret", ts+"000"), signed("ABEDS", "live-key", "live-secret", "9223372036854775807"),
		signed("ABEDS", "live-key", "live-secret", "-9223372036854775808"), signed("ABEDS", "live-key", "live-secret", "9223372036854775808"),
		signed("ABEDS", "live-key", "live-secret", "1_790_000_000"),
	}
	for _, d := range []int64{-3600, -301, -300, -299, -1, 1, 299, 300, 301, 3600} {
		headers = append(headers, signed("ABEDS", "live-key", "live-secret", strconv.FormatInt(now+d, 10)))
	}
	// One to three random edits of a good header.
	r := rand.New(rand.NewPCG(1, 2))
	const alphabet = " ,=\tABEDSabedsapikeysignaturetimestamp0123456789+-._x\u00a0ş"
	runes := []rune(alphabet)
	for range 4000 {
		b := []rune(headers[r.IntN(12)])
		for range 1 + r.IntN(3) {
			i := r.IntN(len(b))
			switch r.IntN(3) {
			case 0:
				b[i] = runes[r.IntN(len(runes))]
			case 1:
				b = append(b[:i], b[i+1:]...)
			default:
				b = append(b[:i], append([]rune{runes[r.IntN(len(runes))]}, b[i:]...)...)
			}
		}
		headers = append(headers, string(b))
	}
	// Requests signed the way a partner signs them, around the edges of the allowed time.
	secrets := [][2]string{{"live-key", "live-secret"}, {"live-key", "live-secret"}, {"test-key", "test-secret"}, {"search-key", "search-secret"},
		{"eq=key", "eq=secret"}, {"live-key", "test-secret"}}
	for range 1000 {
		c := secrets[r.IntN(len(secrets))]
		at := strconv.FormatInt(now-330+r.Int64N(661), 10)
		fields := []string{"apikey=" + c[0], "signature=" + hmac.Sign(c[0], c[1], at), "timestamp=" + at}
		r.Shuffle(len(fields), func(i, j int) { fields[i], fields[j] = fields[j], fields[i] })
		scheme := []string{"ABEDS", "EAN", "EAN", "Abeds", "ean"}[r.IntN(5)]
		headers = append(headers, scheme+" "+strings.Join(fields, []string{",", ", "}[r.IntN(2)]))
	}

	cases := make([]m, 0, len(headers))
	for _, h := range headers {
		rest := m{}
		if p, aerr := a.VerifyPartner(h, at); aerr != nil {
			rest["error"] = aerr
		} else {
			rest["key"], rest["organization_id"] = p.ID, p.OrganizationID
		}
		grpc := m{}
		if p, aerr := g.Authenticate(h); aerr != nil {
			grpc["error"] = m{"code": aerr.Code, "message": aerr.Message, "details": aerr.Details}
		} else {
			grpc["key"], grpc["organization_id"] = p.APIKey, p.OrganizationID
		}
		cases = append(cases, m{"header": h, "rest": rest, "grpc": grpc,
			"expedia": auth.VerifyEAN(h, "live-key", "live-secret", at)})
	}
	save(t, "signature.json.gz", m{"api_clients": apiClients, "now": now, "cases": cases})
}

// Tokens of a key whose secret was replaced: "old" ends at graceEnds.
func TestParityAuthTokens(t *testing.T) {
	const graceEnds = now + 600
	at := func(second int64) time.Time { return time.Unix(second, 0) }
	secrets := map[string]string{"derived": "a made-up server secret of the recorder", "other": "another made-up secret of the recorder"}
	signer := func(name string, ttl time.Duration) *accesstoken.Signer {
		return must(accesstoken.NewSigner(accesstoken.DeriveKey([]byte(secrets[name])), ttl))
	}
	hour := signer("derived", time.Hour)
	issue := func(s *accesstoken.Signer, key, secret string, end time.Time) string {
		token, _, err := s.IssueUntil(key, secret, at(now), end)
		return must(token, err)
	}
	good := issue(hour, "live-key", "new-secret", time.Time{})
	signed, mac, _ := strings.Cut(good, ".")
	otherSigned, _, _ := strings.Cut(issue(hour, "test-key", "test-secret", time.Time{}), ".")
	last := map[byte]string{}
	for i, c := range []byte("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_") {
		last[c] = string("BCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_A"[i])
	}
	tokens := []string{
		good, issue(signer("derived", time.Minute), "live-key", "new-secret", time.Time{}),
		issue(hour, "live-key", "old-secret", at(graceEnds)), issue(hour, "live-key", "old-secret", time.Time{}),
		issue(hour, "test-key", "test-secret", time.Time{}), issue(hour, "test-key", "new-secret", time.Time{}),
		issue(hour, "nobody", "", time.Time{}), issue(hour, "", "new-secret", time.Time{}), issue(hour, "li&ve<ş>", "secret", time.Time{}),
		issue(signer("other", time.Hour), "live-key", "new-secret", time.Time{}),
		"", "abeds_at_", signed, signed + ".", "abeds_at_." + mac, "abeds_at_%%%." + mac, "abeds_at_bm9wZQ." + mac, signed + "==." + mac,
		"abeds_int_" + strings.TrimPrefix(good, "abeds_at_"), good[:len(good)-1] + last[good[len(good)-1]],
		good[:len(good)-2] + last[good[len(good)-2]] + good[len(good)-1:], good[:len(good)-4], good + "=", good + ".x", otherSigned + "." + mac,
		"abeds_at_" + strings.Repeat("A", 2048) + "." + mac,
	}
	var cases []m
	for _, token := range tokens {
		for _, second := range []int64{now, now + 59, now + 60, graceEnds - 1, graceEnds, now + 3599, now + 3600} {
			err := hour.Verify(token, at(second), func(key string) (accesstoken.Secrets, bool) {
				switch key {
				case "live-key":
					if second < graceEnds {
						return accesstoken.Secrets{Current: "new-secret", Previous: "old-secret"}, true
					}
					return accesstoken.Secrets{Current: "new-secret"}, true
				case "test-key":
					return accesstoken.Secrets{Current: "test-secret"}, true
				case "li&ve<ş>":
					return accesstoken.Secrets{Current: "secret"}, true
				}
				return accesstoken.Secrets{}, false
			})
			outcome := "accepted"
			if errors.Is(err, accesstoken.ErrExpired) {
				outcome = "expired"
			} else if err != nil {
				outcome = "invalid"
			}
			cases = append(cases, m{"token": token, "now": second, "outcome": outcome})
		}
	}
	var headers []m
	for _, value := range []string{"Bearer abeds_at_x.y", "bearer abeds_at_x.y", "BEARER  abeds_at_x.y ", "  Bearer abeds_at_x.y", "Bearer abeds_at_",
		"", "Bearer", "Bearer ", "abeds_at_x.y", "ABEDS abeds_at_x.y", "Basic abeds_at_x.y", "Bearer\tabeds_at_x.y", "Bearer abeds_int_x",
		"Bearer abeds_a", "Bearer ABEDS_AT_x.y", "Bearer apikey=k,signature=s,timestamp=1", "Bearer eyJhbGciOiJIUzI1NiJ9.e30.x"} {
		token, ok := accesstoken.FromHeader(value)
		if !ok {
			token = ""
		}
		headers = append(headers, m{"header": value, "is_token": ok, "token": token})
	}
	save(t, "tokens.json.gz", m{"secret": secrets["derived"], "now": now, "grace_ends": graceEnds, "cases": cases, "headers": headers})
}

func TestParityAuthConfig(t *testing.T) {
	clients := []string{apiClients, "", ";", " ; ;", "k:s", "k", ":s:live", "k::live", "k:s:prod", "k:s:", "k:s:live;k:t:live",
		"k:s:live:n:search", "k:s:live:n:search|", "k:s:live:n:Search | booking", "k:s:live:n:nope", "k:s:live:n::3", "k:s:live:n::0",
		"k:s:live:n::-4", "k:s:live:n::acme", "k:s:live:n::a:b", "k:s:live:n:: ", "k:s:live:n:all", " k : s : live : n "}
	users := []string{portalUsers, "", ",", "u", "u:", ":p", "u:p:", "u:p:admin", "u:p:Viewer", "u:p:operator:", "u:p:operator: acme ",
		"u:p:operator:acme:x", "u: p ", " u :p,v:q", "u:p::acme"}
	modules := []string{"", ",", " ", "search", "Search, booking,search", "search,,booking", "nope", "search;booking"}

	out := m{}
	var cs, us, ms []m
	for _, raw := range clients {
		parsed, err := config.ParseAPIClients(raw)
		list := []m{}
		for _, c := range parsed {
			list = append(list, clientJSON(c))
		}
		cs = append(cs, m{"raw": raw, "refused": err != nil, "clients": list})
	}
	for _, raw := range users {
		parsed, err := config.ParsePortalUsers(raw)
		list := []m{}
		for _, u := range parsed {
			list = append(list, m{"username": u.Username, "password": u.Password, "role": u.Role, "organization": u.OrganizationSlug})
		}
		us = append(us, m{"raw": raw, "refused": err != nil, "users": list})
	}
	for _, raw := range modules {
		parsed, err := config.ParseEnabledModules(raw)
		if parsed == nil {
			parsed = []string{}
		}
		ms = append(ms, m{"raw": raw, "refused": err != nil, "modules": parsed})
	}
	out["clients"], out["users"], out["modules"] = cs, us, ms
	save(t, "config.json.gz", out)
}

func TestParityAuthSessions(t *testing.T) {
	a := auth.New(newConfig(), nil)
	at := time.Unix(now, 0)
	exp := time.Unix(now+600, 0)
	ctx := context.Background()

	issued := []m{}
	values := []string{"", ".", "..", "op", "op.1", "a.b.c.d"}
	for _, u := range []string{"op", "view.er", "ayşe k", "nobody", "7", "a.5"} {
		for _, org := range []int64{0, 3} {
			v := a.IssueSessionWithOrganization(u, exp, org)
			issued = append(issued, m{"username": u, "expires": exp.Unix(), "organization": org, "value": v})
			values = append(values, v, v+"0", strings.ToUpper(v), "x"+v, a.IssueSessionWithOrganization(u, at, org),
				a.IssueSessionWithOrganization(u, time.Unix(now+1, 0), org))
		}
	}
	// The older form without an organization, and shapes nobody issues.
	sign := func(payload string) string { return payload + "." + sha256Hex(sessionSecret, payload) }
	for _, p := range []string{"op.1790000600", "view.er.1790000600", "view.7.1790000600", "op.x.1790000600", "op.1790000600.-1",
		"op.1790000600.x", ".1790000600", "1790000600", "op.5.1790000600.2", "op.1790000600.+2", "op.99999999999999999999.2"} {
		values = append(values, sign(p))
	}
	read := []m{}
	for _, v := range values {
		c := m{"value": v}
		if s, ok := a.VerifySessionContext(ctx, v, at); ok {
			c["username"], c["expires"], c["organization"] = s.Username, s.ExpiresAt.Unix(), s.SelectedOrganizationID
		} else {
			c["refused"] = true
		}
		read = append(read, c)
	}

	rs := retail.NewSessions([]byte(sessionSecret), false)
	retailIssued := []m{}
	retailValues := []string{"", ".", "1.2.3"}
	for _, id := range []int64{1, 42, 9007199254740993} {
		v := rs.Issue(id, exp)
		retailIssued = append(retailIssued, m{"id": id, "expires": exp.Unix(), "value": v})
		retailValues = append(retailValues, v, v+"0", rs.Issue(-id, exp), rs.Issue(id, at), rs.Issue(id, time.Unix(now+1, 0)))
	}
	retailRead := []m{}
	for _, v := range retailValues {
		id, _, ok := rs.Verify(v, at)
		if !ok {
			id = 0
		}
		retailRead = append(retailRead, m{"value": v, "id": id})
	}

	cookies := []m{}
	for _, u := range []string{"op", "ayşe k", "a;b,c/d?e%20&$+=:@~(é)*'\"\\"} {
		for _, proto := range []string{"", "HTTPS", "http"} {
			req := httptest.NewRequest("GET", "/", nil)
			if proto != "" {
				req.Header.Set("X-Forwarded-Proto", proto)
			}
			set, clear := httptest.NewRecorder(), httptest.NewRecorder()
			a.SetSessionOrganization(set, req, auth.Session{Username: u, ExpiresAt: exp}, 3)
			a.ClearSessionCookie(clear, req)
			cookies = append(cookies, m{"username": u, "proto": proto, "expires": exp.Unix(), "organization": 3,
				"set": set.Header().Get("Set-Cookie"), "clear": clear.Header().Get("Set-Cookie")})
		}
	}
	save(t, "sessions.json.gz", m{"secret": sessionSecret, "now": now, "issued": issued, "read": read,
		"retail_issued": retailIssued, "retail_read": retailRead, "cookies": cookies})
}

func TestParityAuthPasswords(t *testing.T) {
	hash := func(pw string, iterations, length int) string {
		salt := []byte("synthetic-salt-" + pw)[:16]
		return fmt.Sprintf("pbkdf2-sha256$%d$%s$%s", iterations, base64.RawStdEncoding.EncodeToString(salt),
			base64.RawStdEncoding.EncodeToString(must(pbkdf2.Key(sha256.New, pw, salt, iterations, length))))
	}
	full := must(auth.HashPortalPassword("correct horse"))
	low := hash("correct horse", 100, 32)
	stored := []string{full, low, hash("şifre ☃", 7, 32), hash("correct horse", 100, 20), hash("correct horse", 100, 64), "",
		strings.Replace(low, "$100$", "$101$", 1), strings.Replace(low, "$100$", "$0$", 1), strings.Replace(low, "$100$", "$-1$", 1),
		strings.Replace(low, "sha256", "sha512", 1), low + "$", low + "=", low[:len(low)-4], "pbkdf2-sha256$1$$", "$2a$10$abcdefghijklmnopqrstuv"}
	cases := []m{}
	for _, s := range stored {
		for _, pw := range []string{"correct horse", "correct horse ", "", "şifre ☃"} {
			if s == full && pw != "correct horse" && pw != "" {
				continue
			}
			cases = append(cases, m{"stored": s, "password": pw, "match": auth.VerifyPortalPassword(s, pw)})
		}
	}
	save(t, "passwords.json.gz", cases)
}

func answer(rec *httptest.ResponseRecorder) m {
	out := m{"status": rec.Code}
	if l := rec.Header().Get("Location"); l != "" {
		out["location"] = l
	} else if rec.Code != http.StatusOK {
		out["body"] = rec.Body.String()
	}
	return out
}

func TestParityAuthPortal(t *testing.T) {
	// What each role sees.
	views := []m{}
	for _, enabled := range [][]string{nil, {"search"}, {"booking", "supplier_mapping"}} {
		cfg := newConfig()
		cfg.EnabledModules = enabled
		a := auth.New(cfg, nil)
		for _, u := range []string{"op", "view.er", "owner", "dev"} {
			for _, org := range []int64{0, 3} {
				req := httptest.NewRequest("GET", "/", nil)
				req.AddCookie(&http.Cookie{Name: auth.SessionCookieName,
					Value: a.IssueSessionWithOrganization(u, time.Now().Add(time.Hour), org)})
				rec := httptest.NewRecorder()
				a.HandleMe(rec, req)
				modules := enabled
				if modules == nil {
					modules = []string{}
				}
				views = append(views, m{"modules": modules, "organization": org, "me": json.RawMessage(rec.Body.Bytes())})
			}
		}
	}

	a := auth.New(newConfig(), nil)
	// The guard, for a visitor and for a developer.
	guards := []m{}
	ok := a.RequirePortal(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {}))
	headerSets := []map[string]string{{}, {"Accept": "text/html,application/json"}, {"Accept": "Application/JSON"},
		{"X-Requested-With": "XMLHttpRequest"}, {"X-Requested-With": "xmlhttprequest"}, {"Content-Type": "Application/JSON; charset=utf-8"},
		{"Accept": "*/*"}, {"Content-Type": "application/json", "Accept": "text/html"}}
	targets := []string{"/", "/admin", "/admin?a=1&b=%20x", "/dev", "/dev/", "/devx", "/dev/keys?x=1", "//evil.example/x", "/a%5Cb", "/ş",
		"/" + strings.Repeat("a", 511), "/" + strings.Repeat("a", 512), "/x~y-z_.!*'()", "/a+b%2Bc"}
	for _, u := range []string{"", "dev", "op"} {
		for _, hs := range headerSets {
			for _, target := range targets {
				req := httptest.NewRequest("GET", "http://portal.example"+target, nil)
				for k, v := range hs {
					req.Header.Set(k, v)
				}
				if u != "" {
					req.AddCookie(&http.Cookie{Name: auth.SessionCookieName, Value: a.IssueSession(u, time.Now().Add(time.Hour))})
				}
				rec := httptest.NewRecorder()
				ok.ServeHTTP(rec, req)
				guards = append(guards, m{"username": u, "headers": hs, "target": req.URL.RequestURI(), "answer": answer(rec)})
			}
		}
	}

	// Where a browser goes after signing in.
	landings := []m{}
	for _, u := range []string{"op", "owner", "dev"} {
		for _, next := range []string{"", "/", "/admin", "/dev", "/dev/keys", "//evil.example", `/\evil.example`, `/a\b`, "https://evil.example",
			"/a b", "/a\nb", "/a\x7f", "/ş?x=1", "/" + strings.Repeat("a", 511), "/" + strings.Repeat("a", 512), "dev"} {
			req := httptest.NewRequest("POST", "/api/login", strings.NewReader("username="+u+"&password=pw-"+u))
			req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
			q := req.URL.Query()
			q.Set("next", next)
			req.URL.RawQuery = q.Encode()
			rec := httptest.NewRecorder()
			a.HandleLogin(rec, req)
			landings = append(landings, m{"username": u, "next": next, "location": rec.Header().Get("Location")})
		}
	}

	disabled := httptest.NewRecorder()
	auth.New(&config.Config{}, nil).HandleMe(disabled, httptest.NewRequest("GET", "/", nil))
	partnerDisabled := httptest.NewRecorder()
	next := http.HandlerFunc(func(http.ResponseWriter, *http.Request) {})
	req := httptest.NewRequest("GET", "/", nil)
	req.Header.Set("Authorization", "x")
	auth.New(&config.Config{}, nil).RequirePartner(next).ServeHTTP(partnerDisabled, req)
	anonymous := httptest.NewRecorder()
	auth.New(&config.Config{}, nil).RequirePartner(next).ServeHTTP(anonymous, httptest.NewRequest("GET", "/", nil))

	save(t, "portal.json.gz", m{"views": views, "guards": guards, "landings": landings, "disabled": answer(disabled),
		"partner_disabled": answer(partnerDisabled), "partner_anonymous": answer(anonymous)})
}

// orgs holds which modules each organization has; other ids do not exist.
type fakeTokens struct {
	orgs  map[int64][]string
	token *auth.InternalToken
}

func (f *fakeTokens) CreateInternalToken(_ context.Context, t auth.InternalToken) (auth.InternalToken, error) {
	t.ID = 5
	f.token = &t
	return t, nil
}
func (f *fakeTokens) FindInternalTokenByHash(context.Context, []byte) (*auth.InternalToken, error) {
	return f.token, nil
}
func (f *fakeTokens) MarkInternalTokenUsed(context.Context, int64, time.Time) (bool, error) {
	return true, nil
}
func (f *fakeTokens) OrganizationHasModule(_ context.Context, id int64, module string) (bool, error) {
	modules, ok := f.orgs[id]
	if !ok {
		return false, auth.ErrNotFound
	}
	for _, have := range modules {
		if have == module {
			return true, nil
		}
	}
	return false, nil
}

func TestParityAuthInternal(t *testing.T) {
	portal := auth.New(newConfig(), nil)
	cases := []m{}
	for _, modules := range [][]string{{}, {"control_ui"}, {"control_api"}, {"control_api", "client_api"}, {"client_api"}} {
		for _, need := range []string{"control_api", "client_api"} {
			for _, scope := range []string{"", "users:manage", "suppliers:read"} {
				for _, who := range []string{"nobody", "op", "view.er", "dev", "owner", "owner@1", "owner@99", "token", "token+scope",
					"token expired", "token revoked", "token unknown", "token lower scheme", "token two words", "token no prefix"} {
					repo := &fakeTokens{orgs: map[int64][]string{1: modules}}
					ia := auth.NewInternalTokenAuthenticator(repo, portal)
					req := httptest.NewRequest("GET", "/internal/v1/x", nil)
					if strings.HasPrefix(who, "token") {
						scopes := []string{"other:read"}
						if who != "token" {
							scopes = append(scopes, scope)
						}
						minted := must(ia.Mint(context.Background(), 1, "CI", scopes, nil))
						header := "Bearer " + minted.Token
						past := time.Now().Add(-time.Hour)
						switch who {
						case "token expired":
							repo.token.ExpiresAt = &past
						case "token revoked":
							repo.token.RevokedAt = &past
						case "token unknown":
							repo.token = nil
						case "token lower scheme":
							header = " bearer " + minted.Token + " "
						case "token two words":
							header += " x"
						case "token no prefix":
							header = "Bearer " + strings.TrimPrefix(minted.Token, "abeds_int_")
						}
						req.Header.Set("Authorization", header)
					} else if who != "nobody" {
						user, org, _ := strings.Cut(who, "@")
						selected, _ := strconv.ParseInt(org, 10, 64)
						req.AddCookie(&http.Cookie{Name: auth.SessionCookieName,
							Value: portal.IssueSessionWithOrganization(user, time.Now().Add(time.Hour), selected)})
					}
					rec := httptest.NewRecorder()
					var tenant string
					var org int64
					ia.RequireInternal(need, scope, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
						p, _ := auth.FromContext(r)
						tenant = p.CommerceTenant()
						org, _ = p.EffectiveOrganizationID()
					})).ServeHTTP(rec, req)
					cases = append(cases, m{"modules": modules, "need": need, "scope": scope, "who": who, "answer": answer(rec),
						"tenant": tenant, "organization": org})
				}
			}
		}
	}
	save(t, "internal.json.gz", cases)
}

func TestParityAuthRetailRoles(t *testing.T) {
	roles := []m{}
	for _, r := range retail.Roles {
		roles = append(roles, m{"role": r, "permissions": retail.PermissionsOf(r)})
	}
	save(t, "retail_roles.json.gz", roles)
}

func sha256Hex(key, payload string) string {
	h := chmac.New(sha256.New, []byte(key))
	h.Write([]byte(payload))
	return hex.EncodeToString(h.Sum(nil))
}
