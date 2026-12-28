package server

// Operators decide which hotels, rooms and destinations of the suppliers are one and the same.

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"math/rand"
	"net/url"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/jackc/pgx/v5"

	"abeds/internal/config"
	"abeds/internal/db"
)

type mappingDesk struct {
	*operatorDesk
	*chance
}

// text is the first value of a query, or nothing.
func (d *mappingDesk) text(sql string, args ...any) string {
	d.operatorDesk.t.Helper()
	var value *string
	err := d.pool.QueryRow(context.Background(), sql, args...).Scan(&value)
	if err != nil && !errors.Is(err, pgx.ErrNoRows) {
		d.operatorDesk.t.Fatalf("%v: %s", err, sql)
	}
	if value == nil {
		return ""
	}
	return *value
}

func (d *mappingDesk) texts(sql string, args ...any) []string {
	d.operatorDesk.t.Helper()
	rows, err := d.pool.Query(context.Background(), sql, args...)
	if err != nil {
		d.operatorDesk.t.Fatalf("%v: %s", err, sql)
	}
	values, err := pgx.CollectRows(rows, pgx.RowTo[string])
	if err != nil {
		d.operatorDesk.t.Fatalf("%v: %s", err, sql)
	}
	return values
}

// counted writes down how far the mapping of the untouched world has come. The suppliers of the clone are left out.
func (d *mappingDesk) counted() {
	d.operatorDesk.t.Helper()
	counts := map[string]any{}
	for _, entity := range []string{"hotel", "room"} {
		stats, err := d.server.repo.ComputeMappingStats(context.Background(), entity)
		if err != nil {
			d.operatorDesk.t.Fatal(err)
		}
		suppliers := slices.DeleteFunc(stats.Suppliers, func(supplier db.MappingStatsSupplier) bool { return !strings.HasPrefix(supplier.Name, "Parity ") })
		counts[entity] = map[string]any{"mapped": stats.Mapped, "pending_high": stats.PendingHigh, "unmatched": stats.Unmatched, "suppliers": suppliers}
	}
	d.exec("DELETE FROM own_portal.mapping_stats WHERE id NOT IN (9000001, 9000002)")
	raw, err := json.MarshalIndent(counts, "", "  ")
	if err == nil {
		err = os.WriteFile(filepath.Join(d.dir(), "../mapping/counted.json"), append(raw, '\n'), 0o644)
	}
	if err != nil {
		d.operatorDesk.t.Fatal(err)
	}
}

const mappingSurface = "/internal/v1/mapping"

func TestParityMapping(t *testing.T) {
	desk, clean := newOperatorDesk(t)
	defer clean()
	desk.exec(desk.script("../mapping/setup.sql"))
	desk.rows = desk.script("../mapping/rows.sql")
	desk.before = desk.read()
	desk.server.cfg.RunRerunEnvFile = config.DefaultRunRerunEnvFile
	d := &mappingDesk{desk, &chance{t: t, r: rand.New(rand.NewSource(577)), oneIn: 12}}
	d.counted()
	r, pick := d.r, d.pick

	caller := func() map[string]string {
		switch r.Intn(24) {
		case 0:
			return d.somebody(pick("", "parity-gone", "token nobody", "token expired"), 0)
		case 1:
			return d.somebody(pick("parity-viewer", "Parity-Dev", "parity-bare", "token writes", "token reads maps"), 0)
		case 2, 3:
			return d.somebody("parity-owner", []int64{9000004, 0, 9000001}[r.Intn(3)])
		case 4, 5, 6:
			return d.somebody("token maps", 0)
		}
		return d.somebody("parity-operator", 0)
	}
	form := func(fields map[string]any) []byte {
		raw, err := json.Marshal(fields)
		if err != nil {
			t.Fatal(err)
		}
		return raw
	}
	// A body that cannot be read. One that is only empty would be a decision for Go.
	unreadable := func() []byte {
		return []byte(pick("[]", "{", `"text"`, `{"action":7,"property_id":7,"csv":7,"leg":7}`))
	}

	page := func() {
		filter := url.Values{}
		good := [][]string{{"leg", "parity-one/parity-two", "parity-two/parity-one", "parity-three/parity-two", "parity-nobody/x"},
			{"class", "external_code", "source_ref", "giata", "unit_conflict", "no_coordinates", "identical_name_close", "address_corroborated", "phone_corroborated", "conclusive", "blend"},
			{"mutual", "mutual", "not_mutual", "unreached", "unannotated"}, {"members", "veto", "corroborated", "clean", "cluster"},
			{"sort", "score", "score_asc", "margin_asc", "margin_desc"}, {"min_score", "0.95", "0", "1", "0.7", ""}, {"name_below", "0.9", "0.5", "0.3", "0"},
			{"status", "pending", "rejected", "superseded", "accepted", "auto_applied", "nothing"}, {"offset", "1", "3", "40", ""}}
		for range r.Intn(4) {
			field := good[r.Intn(len(good))]
			filter.Set(field[0], field[1+r.Intn(len(field)-1)])
		}
		filter.Set("limit", pick("1", "2", "3", "5", "8"))
		if r.Intn(8) == 0 {
			wrong := [][]string{{"class", "nonsense"}, {"mutual", "MUTUAL"}, {"members", "some"}, {"sort", "margin"}, {"min_score", "1.01", "-0.1", "x"}, {"name_below", "2", "high"}, {"offset", "-1", "x", "1.5"}}
			field := wrong[r.Intn(len(wrong))]
			filter.Set(field[0], field[1+r.Intn(len(field)-1)])
		}
		d.send(caller(), "GET "+mappingSurface+"/proposals?"+filter.Encode(), nil)
	}

	// decide leaves out what the two services do differently on purpose: a decision about a pair that is merged already or does
	// not exist, a second rejection, and a pair of which one or both are gone.
	decide := func(entity, table, column string) {
		target := func(id string) string {
			return "POST " + mappingSurface + "/proposals/" + id + pick("/decide", "/decide", "/decision")
		}
		switch r.Intn(14) {
		case 0:
			d.send(caller(), target(pick("0", "-1", "x", "99999999999999999999")), form(map[string]any{"action": "reject"}))
			return
		case 1:
			d.send(caller(), target("8999999"), form(map[string]any{"action": "accept"}))
			return
		}
		ids := d.texts(`SELECT id::text FROM own_portal.mapping_proposals p WHERE entity_type = $1 AND status IN ('pending', 'rejected', 'superseded')
			AND (SELECT count(*) FROM own_portal.`+table+` WHERE `+column+` IN (p.id_a, p.id_b)) = 2 ORDER BY id`, entity)
		if len(ids) == 0 {
			return
		}
		id := ids[r.Intn(len(ids))]
		if r.Intn(20) == 0 {
			d.send(caller(), target(id), unreadable())
			return
		}
		action := pick("accept", "accept", "accept", "ACCEPT", "reject", "Reject")
		if strings.ToLower(action) == "reject" && d.text("SELECT status FROM own_portal.mapping_proposals WHERE id = $1::bigint", id) == "rejected" {
			action = "accept"
		}
		d.send(caller(), target(id), form(map[string]any{"action": action}))
	}

	// Go takes a pair for accepted although one of the two is gone.
	const withoutTheGone = `UPDATE own_portal.mapping_proposals p SET status = 'superseded', decided_by = 'recorder', decided_at = now()
		WHERE entity_type = 'hotel' AND status = 'pending' AND (SELECT count(*) FROM own_portal.hotels WHERE hotel_id IN (p.id_a, p.id_b)) < 2`

	// acceptAll only where one page holds everything that is selected: Go would count what cannot be merged once for each page.
	acceptAll := func(fields map[string]any) {
		if r.Intn(6) == 0 {
			wrong := []map[string]any{{"min_score": 0.49}, {"min_score": 1.1}, {"class": "nonsense"}, {"mutual": "x"}, {"members": "x"}}
			d.send(caller(), "POST "+mappingSurface+"/proposals/accept-all", form(wrong[r.Intn(len(wrong))]))
			return
		}
		if r.Intn(8) == 0 {
			d.send(caller(), "POST "+mappingSurface+"/proposals/accept-all", unreadable())
			return
		}
		d.send(caller(), "POST "+mappingSurface+"/proposals/accept-all", form(fields), withoutTheGone)
	}

	detach := func() {
		// Mostly one that is not alone.
		held := d.texts(`SELECT property_id FROM own_portal.hotel_members m WHERE property_id LIKE 'parity-p%'
			AND (property_id LIKE '%7' OR (SELECT count(*) FROM own_portal.hotel_members WHERE hotel_id = m.hotel_id) > 1) ORDER BY property_id`)
		property := held[r.Intn(len(held))]
		fields := map[string]any{"property_id": pick(property, property, property, " "+property+" ")}
		if r.Intn(2) == 0 {
			fields["reason"] = pick("Two houses <A> & B", "  ", " Başka bir otel ", strings.Repeat("a", 500))
		}
		switch r.Intn(14) {
		case 0:
			fields["property_id"] = pick("", "  ", "parity-nobody", "PARITY-P1000011")
		case 1:
			fields["reason"] = strings.Repeat("a", 501)
		case 2:
			d.send(caller(), "POST "+mappingSurface+"/detach", unreadable())
			return
		}
		d.send(caller(), "POST "+mappingSurface+"/detach", form(fields))
	}

	runRooms := func() {
		// Go fails on the rooms of a supplier without a code.
		hotel := pick(d.texts(`SELECT hotel_id FROM own_portal.hotel_rooms WHERE hotel_id LIKE 'H9%' AND hotel_id NOT IN (
			SELECT m.hotel_id FROM own_portal.hotel_members m JOIN own_portal.properties p USING (property_id) WHERE p.supplier_id = 9000104)
			GROUP BY hotel_id HAVING count(*) > 3 ORDER BY hotel_id`)...)
		target := "?hotel_id=" + hotel + pick("", "", "&limit=0", "&limit=x", "&limit=20000", "&limit=500")
		if r.Intn(8) == 0 {
			// The two rooms of the hotel that comes before all others.
			target = pick("?limit=2", "?hotel_id=&limit=2", "?hotel_id=H9999999999", "?hotel_id=nobody")
		}
		d.send(caller(), "POST "+mappingSurface+"/rooms/proposals/run"+target, nil)
	}

	const header = "entity_type,supplier_a,code_a,supplier_b,code_b,hotel_code_a,hotel_code_b,action,note\n"
	hotelSide := func() []string {
		sides := d.texts(`SELECT s.code || '|' || p.supplier_code FROM own_portal.properties p JOIN own_portal.suppliers s ON s.id = p.supplier_id
			WHERE p.property_id LIKE 'parity-p%' AND s.code IS NOT NULL ORDER BY p.property_id`)
		return strings.Split(sides[r.Intn(len(sides))], "|")
	}
	// pairs is as many lines as somebody would write by hand. Those that Go skips or fails on at the commit are only checked.
	pairs := func(count int, isOnlyChecked bool) string {
		lines := []string{}
		for range count {
			a, b := hotelSide(), hotelSide()
			line := []string{pick("hotel", "hotel", " Hotel "), a[0], a[1], b[0], b[1], pick("", "ignored"), "", pick("", "link", " LINK "), pick("", "the same house", "Ayşe says so")}
			switch r.Intn(9) {
			case 0:
				line[1+2*r.Intn(2)] = pick("nobody", "PARITY-ONE", "")
			case 1:
				line[2+2*r.Intn(2)] = pick("P1-none", "p1-1", "")
			case 2:
				line[3], line[4] = line[1], line[2]
			case 3, 4, 5:
				room := d.texts(`SELECT concat_ws('|', s.code, r.supplier_code, p.supplier_code, t.code, q.supplier_code, o.supplier_code)
					FROM own_portal.hotel_rooms h JOIN own_portal.hotel_rooms i ON i.hotel_id = h.hotel_id
					JOIN own_portal.hotel_room_members m ON m.room_id = h.room_id JOIN own_portal.rooms r ON r.room_id = m.source_room_id
					JOIN own_portal.hotel_room_members n ON n.room_id = i.room_id JOIN own_portal.rooms q ON q.room_id = n.source_room_id
					JOIN own_portal.properties p ON p.property_id = r.property_id JOIN own_portal.suppliers s ON s.id = p.supplier_id AND s.code IS NOT NULL
					JOIN own_portal.properties o ON o.property_id = q.property_id JOIN own_portal.suppliers t ON t.id = o.supplier_id AND t.code IS NOT NULL
					WHERE h.hotel_id LIKE 'H9%' AND r.supplier_code LIKE '%-%-%' AND q.supplier_code LIKE '%-%-%' AND s.code < t.code
					ORDER BY r.room_id, q.room_id`)
				side := strings.Split(room[r.Intn(len(room))], "|")
				line = []string{"room", side[0], side[1], side[3], side[4], side[2], side[5], "", ""}
			case 6:
				if isOnlyChecked {
					n := r.Intn(62)
					line = []string{pick("region", "destination"), pick("parity-two", "parity-one"), fmt.Sprintf("Z-%d", n), "parity-one", fmt.Sprintf("T-%d", n), "", "", "", ""}
				}
			}
			for at, value := range line {
				if strings.ContainsAny(value, ",\"\n") || r.Intn(12) == 0 {
					line[at] = `"` + strings.ReplaceAll(value, `"`, `""`) + `"`
				}
			}
			lines = append(lines, strings.Join(line, ","))
			if r.Intn(10) == 0 {
				lines = append(lines, lines[r.Intn(len(lines))])
			}
		}
		return header + strings.Join(lines, pick("\n", "\r\n")) + pick("", "\n")
	}
	unreadableLists := []string{"", "  \n", "entity_type,supplier_a\nhotel,x\n", strings.Replace(header, "code_a,s", "code,s", 1) + "hotel,a,1,b,2,,,,\n", header,
		header + "villa,a,1,b,2,,,,\n", header + "room,a,1,b,2,,,,\n", header + "room,a,1,b,2,h,,,\n", header + "hotel,a,1,b,2,,,,a\"b\n", header + "hotel,\"a\"b,1,b,2,,,,\n",
		header + "hotel,a,1,b,2,,,,\"open", header + strings.Repeat("hotel,a,1,b,2,,,,\n", 1001)}
	upload := func() {
		if r.Intn(7) == 0 {
			d.send(caller(), "POST "+mappingSurface+"/imports", form(map[string]any{"filename": "broken.csv", "csv": unreadableLists[r.Intn(len(unreadableLists))]}))
			return
		}
		isOnlyChecked := r.Intn(4) == 0
		fields := map[string]any{"csv": pairs(1+r.Intn(5), isOnlyChecked)}
		if r.Intn(3) > 0 {
			fields["filename"] = pick("pairs.csv", " Oteller <A> & B.csv ", "  ")
		}
		if r.Intn(3) == 0 {
			fields["force"] = r.Intn(2) == 0
		}
		answer := d.send(d.somebody(pick("parity-operator", "parity-operator", "token maps"), 0), "POST "+mappingSurface+"/imports", form(fields))
		var made struct {
			ID int64 `json:"import_id"`
		}
		_ = json.Unmarshal([]byte(answer), &made)
		target := fmt.Sprintf("POST %s/imports/%d", mappingSurface, made.ID)
		commit := func(who map[string]string) {
			var body []byte
			switch r.Intn(6) {
			case 0:
				body = form(map[string]any{"force": true})
			case 1:
				body = form(map[string]any{"force": false})
			case 2:
				body = []byte(pick("{}", "null"))
			case 3:
				body = []byte(pick("", "", "[]", "{", `{"force":7}`))
			}
			d.send(who, target+"/commit", body)
		}
		if !isOnlyChecked {
			for range 1 + r.Intn(5)/3 {
				commit(caller())
			}
		}
		for range r.Intn(5) / 3 {
			d.send(caller(), target+"/rollback", nil)
		}
		if r.Intn(12) == 0 {
			d.send(caller(), "POST "+mappingSurface+"/imports/"+pick("0", "x", "8999999")+pick("/commit", "/rollback"), nil)
		}
	}

	asked := 0
	shown := func() {
		switch r.Intn(4) {
		case 0:
			d.send(caller(), "GET "+mappingSurface+"/audit", nil)
		case 1:
			d.send(caller(), "GET "+mappingSurface+"/stats"+pick("", "?entity=hotel", "?entity=room", "?entity=HOTEL", "?entity=destination"), nil)
		case 2:
			d.send(caller(), "GET "+mappingSurface+"/template", nil)
		case 3:
			// The one is alive and the other one has died, whenever this is sent. By its short name the clock is that of the
			// tests in a replay, and the ages are counted by that one as well. Every other time both have died: the one that
			// is alive looks at all hotels, and no supplier waits as long as it does.
			silence := []string{"10 seconds", "1 hour 30 minutes 10 seconds"}[asked%2]
			asked++
			before := `UPDATE own_portal.batch_runs SET started_at = clock_timestamp() - age, heartbeat_at = clock_timestamp() - silence
				FROM (VALUES (9000001, interval '2 hours 10 seconds', interval '` + silence + `'), (9000002, interval '5 hours 10 seconds', interval '3 hours 10 seconds')) v (run, age, silence) WHERE id = run`
			d.send(caller(), "GET "+mappingSurface+"/runs"+pick("", "?limit=1", "?limit=2", "?limit=0", "?limit=x", "?limit=500"), nil, before)
		}
	}

	d.send(d.somebody("parity-operator", 0), "GET "+mappingSurface+"/proposals", nil)
	d.send(d.somebody("parity-operator", 0), "GET "+mappingSurface+"/proposals?offset=200&limit=x", nil)
	for at := 0; at < 1500; at++ {
		switch n := r.Intn(100); {
		case n < 26:
			page()
		case n < 38:
			decide("hotel", "hotels", "hotel_id")
		case n < 43:
			target := "/rooms/proposals?" + url.Values{"status": {pick("pending", "", "rejected", "superseded", "accepted", "nothing")}, "limit": {pick("1", "3", "6", "20")}}.Encode()
			d.send(caller(), "GET "+mappingSurface+target, nil)
		case n < 53:
			decide("room", "hotel_rooms", "room_id")
		case n < 58:
			filter := url.Values{"status": {pick("pending", "", "rejected", "superseded", "accepted", "auto_applied")}, "limit": {pick("1", "3", "20", "0", "x")}, "offset": {pick("", "2", "0")}}
			if r.Intn(6) == 0 {
				field := pick("status", "offset")
				filter.Set(field, pick("PENDING", "-1", "x"))
			}
			d.send(caller(), "GET "+mappingSurface+"/destinations/proposals?"+filter.Encode(), nil)
		case n < 64:
			decide("destination", "destinations", "destination_id")
		case n < 72:
			detach()
		case n < 80:
			runRooms()
		case n < 92:
			upload()
		case n < 94:
			fields := map[string]any{"leg": pick("parity-one/parity-two", "parity-three/parity-two"), "members": pick("clean", "veto", "corroborated"), "class": pick("external_code", "giata", "blend")}
			if r.Intn(2) == 0 {
				fields["min_score"] = []float64{0.5, 0.9, 1}[r.Intn(3)]
			}
			acceptAll(fields)
		default:
			shown()
		}
	}
	operator := func() map[string]string { return d.somebody("parity-operator", 0) }
	for _, fields := range []map[string]any{{"mutual": "mutual"}, {"class": "conclusive", "min_score": 0.5, "limit": 200}, {}, {}, {"min_score": 0.5, "limit": 500}, {"min_score": 0.5}} {
		d.send(operator(), "POST "+mappingSurface+"/proposals/accept-all", form(fields), withoutTheGone)
	}
	for _, target := range []string{"/proposals", "/rooms/proposals", "/destinations/proposals", "/proposals?status=accepted&limit=5", "/proposals?status=rejected&limit=5"} {
		d.send(operator(), "GET "+mappingSurface+target, nil)
	}
	if left := d.text(`SELECT string_agg(p.id::text, ' ') FROM own_portal.mapping_proposals p WHERE entity_type = 'hotel' AND status = 'accepted' AND id < 9000500
		AND (SELECT count(*) FROM own_portal.hotels WHERE hotel_id IN (p.id_a, p.id_b)) = 2`); left != "" {
		t.Fatalf("accepted and not merged: %s", left)
	}
	desk.write(filepath.Join(desk.dir(), "../mapping/requests.jsonl.gz"))
}
