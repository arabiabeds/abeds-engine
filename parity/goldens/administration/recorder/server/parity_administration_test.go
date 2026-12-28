package server

// Operators look after the accounts of the portal, the tokens of programs and the addresses that may load photos, and read
// the session log.

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"math/rand"
	"net/url"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"

	"abeds/internal/sessionlog/sqlitestore"
)

// openSessions gives the server the log directory of ../sessionlog, and answers with the sessions in it.
func (d *operatorDesk) openSessions() []string {
	d.t.Helper()
	raw, err := os.ReadFile(filepath.Join(d.dir(), "../sessionlog/store.json.gz"))
	if err != nil {
		d.t.Fatal(err)
	}
	zip, err := gzip.NewReader(bytes.NewReader(raw))
	if err != nil {
		d.t.Fatal(err)
	}
	var kept struct {
		Files    map[string][]byte
		Now      time.Time
		Sessions []struct{ Session struct{ ID string } }
	}
	if err := json.NewDecoder(zip).Decode(&kept); err != nil {
		d.t.Fatal(err)
	}
	dir := d.t.TempDir()
	for name, content := range kept.Files {
		path := filepath.Join(dir, name)
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			d.t.Fatal(err)
		}
		if err := os.WriteFile(path, content, 0o644); err != nil {
			d.t.Fatal(err)
		}
	}
	store, err := sqlitestore.Open(sqlitestore.Config{Dir: dir, Key: bytes.Repeat([]byte{7}, 32), RetentionDays: 30,
		Now: func() time.Time { return kept.Now }})
	if err != nil {
		d.t.Fatal(err)
	}
	d.t.Cleanup(func() { store.Close(context.Background()) })
	d.server.SetSessionStore(store)
	ids := []string{}
	for _, session := range kept.Sessions {
		ids = append(ids, session.Session.ID)
	}
	return ids
}

func TestParityAdministration(t *testing.T) {
	t.Setenv("SUPPLIER_CREDENTIALS_KEY", base64.StdEncoding.EncodeToString(bytes.Repeat([]byte{7}, 32)))
	d, clean := newOperatorDesk(t)
	defer clean()
	d.exec(d.script("../administration/setup.sql"))
	d.rows = d.script("../administration/rows.sql")
	d.before = d.read()
	d.server.cfg.ImageCDNMode = "off"
	sessions := d.openSessions()

	c := &chance{t: t, r: rand.New(rand.NewSource(227)), oneIn: 12}
	r, pick := c.r, c.pick
	list := func(values ...any) []any { return values }
	// Somebody who may do it is mostly the one who asks.
	caller := func() map[string]string {
		switch r.Intn(20) {
		case 0:
			return d.somebody(pick("", "parity-gone", "parity-nobody", "token nobody", "token expired", "token revoked"), 0)
		case 1:
			return d.somebody(pick("parity-viewer", "Parity-Dev", "parity-bare", "token reads", "token searches", "token bare"), 0)
		case 2:
			return d.somebody(pick("parity-other", "token manages others"), 0)
		case 3, 4, 5:
			return d.somebody("parity-owner", []int64{9000004, 9000004, 9000001, 9000003}[r.Intn(4)])
		case 6, 7:
			return d.somebody("token manages", 0)
		case 8:
			return d.somebody("token writes", 0)
		}
		return d.somebody("parity-operator", 0)
	}
	// At most one thing is wrong, because the two services need not look at the mistakes in the same order.
	form := func(fields map[string]any, wrong map[string][]any) []byte {
		if r.Intn(30) == 0 {
			return []byte(pick("", "null", "[]", "{", `"text"`))
		}
		if len(wrong) > 0 && r.Intn(4) == 0 {
			names := []string{}
			for name := range wrong {
				names = append(names, name)
			}
			slices.Sort(names)
			name := names[r.Intn(len(names))]
			fields[name] = wrong[name][r.Intn(len(wrong[name]))]
		}
		raw, err := json.Marshal(fields)
		if err != nil {
			t.Fatal(err)
		}
		return raw
	}
	made := func(answer string) int64 {
		var made struct{ ID, TokenID int64 }
		_ = json.Unmarshal([]byte(answer), &made)
		return max(made.ID, made.TokenID)
	}
	id := func(from []int64) string {
		if r.Intn(25) == 0 {
			return pick("0", "-1", "x", "8999999", "99999999999999999999")
		}
		// Mostly one of the last, which are still there.
		if len(from) > 6 && r.Intn(4) > 0 {
			from = from[len(from)-6:]
		}
		return fmt.Sprint(from[r.Intn(len(from))])
	}
	const surface = "/internal/v1"
	accounts := []int64{9000002, 9000007, 9000011, 9000012, 9000013, 9000014, 9000015, 9000016}
	tokens, ranges := []int64{9000003, 9000006, 9000007}, []int64{9000001, 9000002, 9000003}
	count := 0

	for at := 0; at < 1500; at++ {
		who := caller()
		switch r.Intn(20) {
		case 0:
			d.send(who, "GET "+surface+"/portal-users", nil)
		case 1, 2, 3, 4:
			count++
			fields := map[string]any{"username": c.some(list(fmt.Sprintf("parity-new-%d", count), fmt.Sprintf(" Parity-Ünew %d ", count))),
				"password": "made-up-password", "role": c.some(list("viewer", "operator", " developer ", "developer"))}
			if r.Intn(3) == 0 {
				fields["organization_id"] = c.some(list(9000004, nil, 9000001))
			}
			if r.Intn(8) == 0 {
				fields["role"] = "platform_owner"
			}
			wrong := map[string][]any{"username": list("", "  ", strings.Repeat("n", 65), "parity-operator", " PARITY-Viewer ", 7),
				"password": list("", "eleven char", "ünter zwöl"), "role": list("", "owner", nil), "organization_id": list("9000004")}
			if made := made(d.send(who, "POST "+surface+"/portal-users", form(fields, wrong))); made > 0 {
				accounts = append(accounts, made)
			}
		case 5, 6, 7, 8:
			fields := map[string]any{}
			if r.Intn(2) == 0 {
				fields["role"] = c.some(list("viewer", "operator", "developer", "platform_owner", nil))
			}
			if r.Intn(3) == 0 {
				fields["organization_id"] = c.some(list(9000004, 9000004, 9000001, nil))
			}
			if r.Intn(2) == 0 {
				fields["status"] = c.some(list("active", "disabled", nil))
			}
			wrong := map[string][]any{"role": list("", " viewer", "owner"), "status": list("", "gone", " active"), "organization_id": list("x")}
			d.send(who, "PUT "+surface+"/portal-users/"+id(accounts), form(fields, wrong))
		case 9:
			d.send(who, "POST "+surface+"/portal-users/"+id(accounts)+"/password",
				form(map[string]any{"password": "another made-up one"}, map[string][]any{"password": list("", "eleven char", nil, 7)}))
		case 10:
			d.send(who, "DELETE "+surface+"/portal-users/"+id(accounts), nil)
		case 11:
			d.send(who, "GET "+surface+"/tokens", nil)
		case 12, 13:
			fields := map[string]any{"display_name": c.some(list(fmt.Sprintf("Program %d", at), " <Ü> & Co ", strings.Repeat("n", 200)))}
			if r.Intn(5) > 0 {
				fields["scopes"] = c.some(list(list(), list("suppliers:read"), list(" users:manage ", "suppliers:read", "suppliers:read", ""),
					list("tokens:manage"), list("clients:write", "suppliers:read"), nil))
			}
			switch r.Intn(4) {
			case 0:
				fields["expires_in_days"] = c.some(list(1, 30, 0, -5, nil))
			case 1:
				fields["expires_at"] = c.some(list("2099-01-01T00:00:00Z", "2098-07-01T10:00:00.5+03:00", nil))
			}
			wrong := map[string][]any{"display_name": list("", " ", strings.Repeat("n", 201), nil), "scopes": list("suppliers:read", list(7)),
				"expires_in_days": list("1", 1.5)}
			if made := made(d.send(who, "POST "+surface+"/tokens", form(fields, wrong))); made > 0 {
				tokens = append(tokens, made)
			}
		case 14:
			d.send(who, "DELETE "+surface+"/tokens/"+id(tokens), nil)
		case 15:
			d.send(who, "GET "+surface+"/cdn/allowlist", nil)
		case 16, 17:
			good := list(fmt.Sprintf("10.%d.%d.7", r.Intn(200), r.Intn(200)), fmt.Sprintf(" 10.%d.77.99/16 ", r.Intn(200)),
				fmt.Sprintf("2001:DB8:%x::1", r.Intn(60000)), fmt.Sprintf("2001:db8:%x::/48", r.Intn(60000)), fmt.Sprintf("::ffff:172.16.%d.1", r.Intn(200)))
			fields := map[string]any{"cidr": c.some(good), "label": c.some(list("Client", " <Ü> & Co ", strings.Repeat("l", 200)))}
			if r.Intn(2) == 0 {
				fields["client_id"] = c.some(list("parity-own-limit", " ", nil))
			}
			wrong := map[string][]any{"cidr": list("", "10.0.0", "10.0.0.1/33", "photos.example", "203.0.113.200/24", "198.51.100.7", nil),
				"label": list("", " ", strings.Repeat("l", 201), 7)}
			if made := made(d.send(who, "POST "+surface+"/cdn/allowlist", form(fields, wrong))); made > 0 {
				ranges = append(ranges, made)
			}
		case 18:
			d.send(who, "PUT "+surface+"/cdn/allowlist/"+id(ranges), form(map[string]any{"enabled": r.Intn(2) == 0}, map[string][]any{"enabled": list(nil, "true")}))
		case 19:
			if r.Intn(2) == 0 {
				d.send(who, "DELETE "+surface+"/cdn/allowlist/"+id(ranges), nil)
			} else {
				d.send(who, "GET "+surface+"/cdn/usage"+pick("", "?days=1", "?days=30", "?days=31", "?days=0", "?days=-3", "?days=x", "?days=366", "?days=9999"), nil)
			}
		}
	}

	for at := 0; at < 500; at++ {
		who := caller()
		session := sessions[r.Intn(len(sessions))]
		if r.Intn(20) == 0 {
			session = pick("ses_20261130_00000000000000000000000000000000", "ses_x", "%20"+session+"%20", strings.ToUpper(session))
		}
		target := surface + "/sessions/" + session
		switch r.Intn(10) {
		case 0:
			d.send(who, "GET "+surface+"/sessions/stats", nil)
		case 1, 2, 3, 4:
			fields := [][]string{{"kind", "booking", " cancellation ", "shopping"}, {"status", "ok", "error", "open", "nothing"},
				{"itinerary_id", "IT-1", "IT-2", " IT-3 ", "IT-404"}, {"principal", "portal:op", "partner"}, {"client_id", "partner", "nobody"},
				{"q", "IT", "ses_2026", "%", "o", "Ü"}, {"from", "2026-11-19", "2026-11-30", "2026-11-30T10:00:00Z", "2026-11-19T00:00:00+03:00"},
				{"to", "2026-11-19", "2026-11-30", "2026-11-30T10:00:00Z", "2020-02-29"}, {"limit", "1", "2", "0", "-1", "501", "x"}, {"offset", "1", "2", "x", "10000"}}
			filter := url.Values{}
			for range r.Intn(4) {
				field := fields[r.Intn(len(fields))]
				filter.Set(field[0], field[1+r.Intn(len(field)-1)])
			}
			if r.Intn(10) == 0 {
				wrong := [][2]string{{"kind", "nothing"}, {"offset", "10001"}, {"from", "yesterday"}, {"to", "2026-02-30"}, {"to", "2026-11-30 10:00"}}[r.Intn(5)]
				filter.Set(wrong[0], wrong[1])
			}
			target := surface + "/sessions"
			if len(filter) > 0 {
				target += "?" + filter.Encode()
			}
			d.send(who, "GET "+target, nil)
		case 5, 6:
			d.send(who, "GET "+target, nil)
		case 7, 8:
			d.send(who, "GET "+target+"/entries/"+pick("1", "2", "3", "5", "9", "0", "-1", "x", "99"), nil)
		case 9:
			d.send(who, "GET "+target+"/export"+pick("", "", "?entries=1", "?entries=2,%203", "?entries=99", "?entries=", "?entries=x", "?entries=1,,2", "?entries=0"), nil)
		}
	}
	d.write(filepath.Join(d.dir(), "../administration/requests.jsonl.gz"))
}
