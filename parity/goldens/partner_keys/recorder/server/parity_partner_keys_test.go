package server

// Operators look after the keys that clients sign in to the partner API with.

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"math/rand"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"abeds/internal/config"
)

func TestParityPartnerKeys(t *testing.T) {
	t.Setenv("SUPPLIER_CREDENTIALS_KEY", base64.StdEncoding.EncodeToString(bytes.Repeat([]byte{7}, 32)))
	d, clean := newOperatorDesk(t)
	defer clean()
	d.exec(d.script("../partner_keys/setup.sql"))
	d.rows = d.script("../partner_keys/rows.sql")
	d.before = d.read()
	// As serve does it, so that a key counts once it is stored. Nothing reads them again by itself here.
	d.server.partnerKeysLive.Store(true)
	if err := d.server.reloadPartnerKeys(context.Background()); err != nil {
		t.Fatal(err)
	}

	c := &chance{t: t, r: rand.New(rand.NewSource(401)), oneIn: 14}
	r, pick, some := c.r, c.pick, c.some
	list := func(values ...any) []any { return values }
	caller := func() map[string]string {
		switch r.Intn(24) {
		case 0:
			return d.somebody(pick("", "parity-gone", "parity-nobody", "token nobody", "token expired", "token revoked"), 0)
		case 1:
			return d.somebody(pick("parity-viewer", "Parity-Dev", "parity-bare", "token searches", "token bare"), 0)
		case 2:
			// Programs may read the keys and nothing else.
			return d.somebody(pick("token reads", "token writes"), 0)
		case 3:
			return d.somebody("parity-other", 0)
		case 4, 5:
			return d.somebody("parity-owner", []int64{9000004, 9000004, 9000001}[r.Intn(3)])
		}
		return d.somebody("parity-operator", 0)
	}
	clients := []any{9000001, 9000002, 9000004, 9000004, 9000005, 9000006, 9000101, 9000102, 9000103, 9000104}
	keys := []string{"parity-one-limit", "parity-own-limit", "parity-free-1", config.PublicSandboxKey}
	key := func() string {
		if r.Intn(20) == 0 {
			return pick("nobody", "parity-others-key", "parity-developer", "%20", "a%2Fb", "PARITY-ONE-LIMIT")
		}
		// Mostly one of the last, whose state is still open.
		from := keys
		if len(from) > 8 && r.Intn(3) > 0 {
			from = from[len(from)-8:]
		}
		return from[r.Intn(len(from))]
	}
	modules := func() any {
		return some(list(nil, []string{}, []string{"search"}, []string{"Booking", " search ", "search"}, config.ModuleNames()),
			[]string{"all"}, []string{"nope"}, []string{""}, "search")
	}
	name := func(at int) any {
		return some(list(fmt.Sprintf("Key <%d> & Ünal", at), fmt.Sprintf("  Key %d ", at), "", strings.Repeat("ş", 200)), strings.Repeat("ş", 201), 7)
	}
	const surface = "/internal/v1/partner-keys"
	body := func(fields map[string]any) []byte {
		if r.Intn(40) == 0 {
			return []byte(pick("", "null", "[]", "{", `"text"`))
		}
		for field := range fields {
			if r.Intn(40) == 0 {
				delete(fields, field)
				break
			}
		}
		raw, err := json.Marshal(fields)
		if err != nil {
			t.Fatal(err)
		}
		return raw
	}
	// A new key is another one each time, so it gets a name that can be written down.
	var before []string
	made := func(answer string) {
		var made struct {
			PartnerKey struct {
				APIKey string `json:"api_key"`
			} `json:"partner_key"`
		}
		if json.Unmarshal([]byte(answer), &made); made.PartnerKey.APIKey == "" {
			return
		}
		var id int64
		if err := d.pool.QueryRow(context.Background(), `SELECT id FROM own_portal.api_credentials WHERE api_key = $1`, made.PartnerKey.APIKey).Scan(&id); err != nil {
			t.Fatal(err)
		}
		short := fmt.Sprintf("parity-made-%d", id)
		before = append(before,
			fmt.Sprintf(`UPDATE own_portal.clients SET api_key = '%s' WHERE api_key = (SELECT api_key FROM own_portal.api_credentials WHERE id = %d)`, short, id),
			fmt.Sprintf(`UPDATE own_portal.api_credentials SET api_key = '%s' WHERE id = %d`, short, id))
		keys = append(keys, short)
	}
	for at := 0; at < 1400; at++ {
		who, first := caller(), before
		before = nil
		switch r.Intn(16) {
		case 0:
			d.send(who, "GET "+surface, nil, first...)
		case 1, 2, 3, 4:
			// Now and then a client gives its key up, or there would be no new ones any more.
			if r.Intn(2) == 0 {
				first = append(first, fmt.Sprintf(`UPDATE own_portal.clients SET api_key = NULL WHERE id = %v`, clients[r.Intn(len(clients))]),
					fmt.Sprintf(`UPDATE own_portal.api_credentials SET client_id = NULL WHERE client_id = %v`, clients[r.Intn(len(clients))]))
			}
			client := some(clients, nil, 0, -1, 8999999, 9000003, "9000001")
			made(d.send(who, "POST "+surface, body(map[string]any{"client_id": client, "mode": some(list("live", "test"), "", "Live", "prod", nil),
				"name": name(at), "modules": modules()}), first...))
		case 5, 6, 7:
			if r.Intn(3) == 0 {
				first = append(first, `UPDATE own_portal.api_credentials SET previous_secret_until = now() - interval '1 minute' WHERE previous_secret_until IS NOT NULL AND organization_id >= 9000000`)
			}
			d.send(who, "POST "+surface+"/"+key()+"/rotate", body(map[string]any{"old_secret_ends": some(list("now", "after_24_hours", "after_24_hours"), "", "Now", nil, 24)}), first...)
		case 8, 9:
			d.send(who, "POST "+surface+"/"+key()+"/disable", nil, first...)
		case 10, 11:
			d.send(who, "POST "+surface+"/"+key()+"/enable", nil, first...)
		case 12, 13:
			client := some(append(slices.Clone(clients), nil, nil, nil, nil, nil), 8999999, 9000003, 0, -1, "9000001")
			d.send(who, "PUT "+surface+"/"+key(), body(map[string]any{"name": name(at), "modules": modules(), "client_id": client}), first...)
		default:
			d.send(who, "GET "+surface+"/"+key()+"/events", nil, first...)
		}
	}
	d.write(filepath.Join(d.dir(), "../partner_keys/requests.jsonl.gz"))
}
