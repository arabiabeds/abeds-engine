package server

// Offers of made-up agents to their customers: made from what a search found, priced, printed, sent, and looked at by
// others. Who may do what is part of every case.

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"image"
	"image/jpeg"
	"image/png"
	"log/slog"
	"math/rand"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/go-pdf/fpdf"

	"abeds/internal/content"
	"abeds/internal/notify"
	"abeds/internal/retail"
)

type offerCase struct {
	Setup []string     `json:"setup,omitempty"`
	User  int64        `json:"user,omitempty"`
	Steps []*offerStep `json:"steps,omitempty"`
}

type offerStep struct {
	Before      []string       `json:"before,omitempty"`
	User        int64          `json:"user"`
	Request     string         `json:"request"`
	Body        string         `json:"body,omitempty"`
	Status      int            `json:"status"`
	Answer      string         `json:"answer,omitempty"`
	Disposition string         `json:"disposition,omitempty"`
	Title       string         `json:"title,omitempty"`
	Sheets      []*drawnSheet  `json:"sheets,omitempty"`
	Letters     []*offerLetter `json:"letters,omitempty"`
}

type offerLetter struct {
	parityLetter
	ReplyTo string `json:"reply_to"`
}

// keptOffers is a mail provider that keeps what it gets, and refuses everything for one address.
type keptOffers struct{ letters []*offerLetter }

func (k *keptOffers) Live() bool { return true }

func (k *keptOffers) Send(_ context.Context, m notify.Message) (string, error) {
	letter := &offerLetter{parityLetter{To: m.To, Subject: m.Subject, Text: m.Text, HTML: m.HTML, Tag: m.Tag, Files: []string{}}, m.ReplyTo}
	for _, file := range m.Attachments {
		letter.Files = append(letter.Files, file.Filename)
	}
	k.letters = append(k.letters, letter)
	if slices.Contains(m.To, "bounce@parity.example") {
		return "", errors.New("mailgun: 400 made up <refusal>")
	}
	return "<made-up@parity.example>", nil
}

// parityPhoto is a photo of a hotel by its address. The test makes the same ones.
func parityPhoto(url string) ([]byte, bool) {
	sum := 0
	for _, b := range []byte(url) {
		sum += int(b)
	}
	drawn := func(width, height int) image.Image { return image.NewNRGBA(image.Rect(0, 0, width, height)) }
	var file bytes.Buffer
	switch sum % 7 {
	case 0:
		return nil, false
	case 1:
		_ = jpeg.Encode(&file, drawn(100, 50), nil)
	case 2:
		_ = png.Encode(&file, drawn(60, 90))
	case 3, 4:
		_ = jpeg.Encode(&file, drawn(400, 280), nil)
	case 5:
		file.WriteString("GIF89a, but no picture")
	case 6:
		_ = jpeg.Encode(&file, drawn(1280, 400), nil)
	}
	return file.Bytes(), true
}

type offeredRate struct {
	retailRate
	Board         string  `json:"board_type"`
	Refundability string  `json:"refundability"`
	Net           float64 `json:"net_total"`
	hotel, key    string
}

func TestParityRetailOffers(t *testing.T) {
	dir, dsn := os.Getenv("RETAIL_OFFERS_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("RETAIL_OFFERS_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	fpdf.SetDefaultCompression(false)
	ctx, r := context.Background(), rand.New(rand.NewSource(149))
	server := newParityServer(t, dsn)
	must, pool := server.must, server.pool
	exec := func(sql string) {
		t.Helper()
		if _, err := pool.Exec(ctx, sql); err != nil {
			t.Fatalf("%v: %s", err, sql)
		}
	}
	script := func(name string) string {
		raw, err := os.ReadFile(filepath.Join(dir, name))
		must(err)
		return string(raw)
	}
	clean := script("../retail_bookings/clean.sql")
	exec(clean)
	defer exec(clean)
	for _, key := range []string{"default_markup_percent", "cancel_buffer_hours", "search_stage_timeouts_ms"} {
		var value string
		must(pool.QueryRow(ctx, `SELECT value FROM own_portal.retail_settings WHERE key = $1`, key).Scan(&value))
		defer func() {
			_, err := pool.Exec(ctx, `UPDATE own_portal.retail_settings SET value = $2 WHERE key = $1`, key, value)
			must(err)
		}()
	}
	exec(script("../retail_cancel/agencies.sql"))

	c := &offerCase{}
	cases := []*offerCase{c}
	setup := func(format string, args ...any) {
		sql := fmt.Sprintf(format, args...)
		exec(sql)
		c.Setup = append(c.Setup, sql)
	}
	setup(`UPDATE own_portal.retail_settings SET value = '12.5' WHERE key = 'default_markup_percent'`)
	// One stage, so that no supplier is asked twice.
	setup(`UPDATE own_portal.retail_settings SET value = '8000' WHERE key = 'search_stage_timeouts_ms'`)
	for _, access := range []string{`9000001, '{expedia,juniper,hyperguest,iol}'`, `9000010, '{juniper,iol}'`} {
		setup(`INSERT INTO own_portal.supplier_access_rules (organization_id, retail_agency_id, supplier_codes, updated_by) VALUES (1, %s, 'setup')`, access)
	}
	setup(`UPDATE own_portal.retail_agencies SET contact_email = 'office@parity.example', contact_phone = '+90 212 555 01 02' WHERE id = 9000002`)
	setup(`UPDATE own_portal.retail_agencies SET contact_phone = '+966 55 555 0102' WHERE id = 9000010`)
	setup(`INSERT INTO own_portal.retail_agency_logos (agency_id, content_type, data) VALUES (9000002, 'image/png', decode('%s', 'base64'))`,
		"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==")

	// Only now: which suppliers an agency has is read at the start.
	server = newParityServer(t, dsn)
	log, kept := slog.New(slog.DiscardHandler), &keptOffers{}
	sessions := retail.NewSessions([]byte("synthetic-session-secret"), false)
	searcher := retail.NewSearcher(completeSearch{server.bookings}, content.New(server.shop.Repo), server.shop.Repo, log)
	booker := retail.NewBooker(searcher, server.bookings, server.shop.Repo, log)
	notifier := retail.NewNotifier(kept, server.shop.Repo, log)
	notifier.ParityAtOnce()
	offers := retail.NewOffers(server.shop.Repo, searcher, notifier, log)
	offers.ParityPhotos(parityPhoto)
	handler := retail.NewHandler(retail.NewService(server.shop.Repo, log), searcher, booker, sessions, log)
	handler.SetOffers(offers)

	var noted int64
	must(pool.QueryRow(ctx, `SELECT coalesce(max(id), 0) FROM own_portal.retail_notifications`).Scan(&noted))
	letters := func() []*offerLetter {
		letters := kept.letters
		kept.letters = nil
		for _, letter := range letters {
			var row string
			must(pool.QueryRow(ctx, `SELECT id, jsonb_build_object('agency_id', agency_id, 'booking_id', booking_id, 'offer_id', offer_id, 'kind', kind, 'recipients', recipients,
				'language', language, 'status', status, 'provider_id', provider_id, 'error', error)::text
				FROM own_portal.retail_notifications WHERE id > $1 ORDER BY id LIMIT 1`, noted).Scan(&noted, &row))
			letter.Noted = json.RawMessage(row)
		}
		return letters
	}
	searchID := regexp.MustCompile(`rs_[0-9a-f]{32}`)
	madeOn := regexp.MustCompile(`^(Date|Tarih): .*`)
	send := func(user int64, request, body string, before ...string) (*offerStep, string) {
		step := &offerStep{Before: before, User: user, Request: request, Body: searchID.ReplaceAllString(named(body), "<search>")}
		c.Steps = append(c.Steps, step)
		for _, sql := range before {
			exec(sql)
		}
		method, target, _ := strings.Cut(request, " ")
		q := httptest.NewRequest(method, target, strings.NewReader(body))
		q.Header.Set("Content-Type", "application/json")
		q.Header.Set("Cookie", retail.SessionCookieName+"="+sessions.Issue(user, time.Now().Add(time.Hour)))
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, q)
		step.Status, step.Letters = w.Code, letters()
		raw := w.Body.String()
		switch {
		case strings.HasSuffix(request, "/searches"):
		case paperPage.MatchString(raw):
			step.Disposition = w.Header().Get("Content-Disposition")
			step.Title, step.Sheets = readPaper(t, []byte(raw))
			for _, sheet := range step.Sheets {
				for i := range sheet.Texts {
					sheet.Texts[i].Text = madeOn.ReplaceAllString(sheet.Texts[i].Text, "$1")
				}
			}
		default:
			step.Answer = named(raw)
		}
		return step, raw
	}
	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	marshal := func(value any) string {
		var text bytes.Buffer
		encoder := json.NewEncoder(&text)
		encoder.SetEscapeHTML(false)
		must(encoder.Encode(value))
		return strings.TrimSpace(text.String())
	}

	agencies := map[int64]int64{9000001: 9000001, 9000002: 9000002, 9000003: 9000003, 9000004: 9000010, 9000005: 9000002}
	sellers := []int64{9000001, 9000002, 9000002, 9000003, 9000004, 9000005}
	long := "The guests arrive late and leave early. Breakfast is included where the hotel says so, and the transfer from the airport can be booked with us for a small charge. "
	header := func() map[string]any {
		text := map[string]any{}
		if r.Intn(5) > 0 {
			text["title"] = pick("Summer in Riyadh", " Yaz tatili <2027> ", "", "   ", "Çeşme & Bodrum, iki otel, dört gece ve her şey dahil bir yaz tatili teklifi", "A title that is so long that it needs a second line on the paper, with the names of every guest of a large family who travels")
		}
		if r.Intn(3) > 0 {
			text["customer_name"] = pick("Jane Doe", " Ömer Yılmaz ", "", "Doe & Sons <Travel>", " ")
		}
		switch r.Intn(6) {
		case 0, 1:
			text["notes"] = pick("Late arrival", "One line\nand another\n\nand a last one  ", strings.Repeat(long, 1+r.Intn(8)), "Çocuklar için ücretsiz <yatak>", "\n")
		case 2:
			text["notes"] = nil
		}
		switch r.Intn(25) {
		case 0:
			text["title"] = strings.Repeat("ç", 199+r.Intn(3))
		case 1:
			text["customer_name"] = strings.Repeat("é", 201)
		case 2:
			text["notes"] = strings.Repeat("ş", 2001)
		case 3:
			text["colour"] = "red"
		case 4:
			text["title"] = 7
		}
		return text
	}
	form := func(request map[string]any) map[string]any {
		in := map[string]any{}
		for _, name := range []string{"checkin", "checkout", "occupancies", "destination", "region_id", "bbox", "nationality"} {
			if value, ok := request[name]; ok {
				in[name] = value
			}
		}
		if ids, ok := request["property_ids"].([]string); ok {
			in["property_id"] = ids[0]
		}
		if in["occupancies"] == nil && r.Intn(2) == 0 {
			in["adults"], in["rooms"] = 1+r.Intn(3), 1+r.Intn(3)
		}
		if r.Intn(2) == 0 {
			in["currency"] = pick("USD", "EUR", "SAR", "TRY")
		}
		if r.Intn(2) == 0 {
			in["markup_percent"] = []float64{5, 12.5, 100}[r.Intn(3)]
		}
		return in
	}
	find := func(user int64, in map[string]any) (string, []offeredRate) {
		_, raw := send(user, "POST /retail/v1/searches", marshal(in))
		var found struct {
			Search string `json:"search_id"`
			Hotels []struct {
				ID    string `json:"property_id"`
				Rooms []struct {
					Name  string        `json:"name"`
					Rates []offeredRate `json:"rates"`
				} `json:"rooms"`
			} `json:"hotels"`
		}
		must(json.Unmarshal([]byte(raw), &found))
		var rates []offeredRate
		for _, hotel := range found.Hotels {
			for _, room := range hotel.Rooms {
				for _, rate := range room.Rates {
					rate.hotel = hotel.ID
					rate.key = fmt.Sprint(hotel.ID, "|", room.Name, "|", rate.Board, "|", rate.Refundability, "|", rate.Net)
					rates = append(rates, rate)
				}
			}
		}
		return found.Search, rates
	}

	last := func(raw string) (id int64, lines []int64) {
		var offer struct {
			ID    int64 `json:"id"`
			Lines []struct {
				ID int64 `json:"id"`
			} `json:"lines"`
		}
		must(json.Unmarshal([]byte(raw), &offer))
		for _, line := range offer.Lines {
			lines = append(lines, line.ID)
		}
		return offer.ID, lines
	}
	terms := func() map[string]any {
		in := map[string]any{}
		if r.Intn(3) > 0 {
			in["commission_percent"] = []float64{0, 5, 7.5, 12.345, 1000, 0.001, 33.3333}[r.Intn(7)]
		}
		if r.Intn(3) > 0 {
			in["markup_mode"] = pick("amount", "percent")
		}
		if r.Intn(3) > 0 {
			in["markup_value"] = []float64{0, 10, 12.345, 99.995, 250, 1000, 0.005}[r.Intn(7)]
		}
		switch r.Intn(15) {
		case 0:
			in["commission_percent"] = []float64{-1, 1000.5}[r.Intn(2)]
		case 1:
			in["markup_mode"] = pick("", "Percent", "both")
		case 2:
			in["markup_value"] = []float64{-0.01, 1000000001, 5000}[r.Intn(3)]
		case 3:
			in["base_amount"] = 1
		}
		return in
	}
	letter := func() map[string]any {
		in := map[string]any{"email": pick("jane@guest.example", " jane@guest.example ", "jane@guest.example", "bounce@parity.example")}
		if r.Intn(2) == 0 {
			in["lang"] = pick("en", "tr", "")
		}
		if r.Intn(2) == 0 {
			in["message"] = pick("  Here it is, as promised.\nAsk me anything & everything <today>. ", "Merhaba, teklifiniz ektedir.", " ")
		}
		switch r.Intn(10) {
		case 0:
			in["email"] = pick("", "jane", "Jane <jane@guest.example>")
		case 1:
			in["lang"] = "de"
		case 2:
			in["message"] = strings.Repeat("ö", 1000+r.Intn(2))
		}
		return in
	}
	everyone := []int64{9000001, 9000002, 9000003, 9000004, 9000005, 9000006, 9000007}
	other := func(user int64) int64 {
		for {
			if other := everyone[r.Intn(len(everyone))]; other != user {
				return other
			}
		}
	}

	requests := slices.DeleteFunc(server.shop.Requests, func(request map[string]any) bool { return request["geo"] != nil })
	papers := 0
	print := func(user int64, one string, before ...string) {
		step, _ := send(user, "GET "+one+"/pdf"+pick("", "?lang=en", "?lang=tr", "?lang=tr&download=1", "?download=0", "?lang=de", "?lang="), "", before...)
		if step.Sheets != nil {
			papers++
		}
	}
	const total = 420
	made := 0
	for at := 0; made < total && at < len(requests); at++ {
		user := sellers[r.Intn(len(sellers))]
		c = &offerCase{User: user}
		cases = append(cases, c)
		// The numbers of a case do not depend on what was refused in the one before it.
		numbers := fmt.Sprintf(`SELECT setval(pg_get_serial_sequence('own_portal.retail_offers', 'id'), %d), setval(pg_get_serial_sequence('own_portal.retail_offer_lines', 'id'), %d)`, 9000000+10*made, 9000000+1000*made)
		sid, rates := find(user, form(requests[at]))
		c.Steps[0].Before = []string{numbers}
		exec(numbers)
		if len(rates) == 0 {
			cases = cases[:len(cases)-1]
			continue
		}
		made++
		step, raw := send(user, "POST /retail/v1/offers", marshal(header()))
		if step.Status != 201 {
			_, raw = send(user, "POST /retail/v1/offers", "{}")
		}
		id, _ := last(raw)
		one := fmt.Sprintf("/retail/v1/offers/%d", id)
		if r.Intn(8) == 0 {
			// There is nothing in it yet.
			send(user, "POST "+one+"/send", marshal(letter()))
			print(user, one)
		}

		// A rate that is in it already is not added again here: the Go service adds it each time.
		had := map[string]bool{}
		add := func(sid string, rates []offeredRate, most int) (string, bool) {
			var ids []string
			adding := map[string]bool{}
			hotel := rates[r.Intn(len(rates))].hotel
			for range 1 + r.Intn(most) {
				rate := rates[r.Intn(len(rates))]
				if rate.hotel != hotel && r.Intn(2) == 0 || had[rate.key] {
					continue
				}
				adding[rate.key] = true
				id := rate.Offer
				if len(rate.Beds) > 0 && r.Intn(2) == 0 {
					id = rate.Beds[r.Intn(len(rate.Beds))].Offer
				}
				ids = append(ids, id)
				if r.Intn(6) == 0 {
					ids = append(ids, rate.Offer)
				}
			}
			if len(ids) == 0 || len(ids) > 20 {
				return "", false
			}
			step, raw := send(user, "POST "+one+"/lines", marshal(map[string]any{"search_id": sid, "offer_ids": ids}))
			if step.Status == 200 {
				for key := range adding {
					had[key] = true
				}
			}
			return raw, step.Status == 200
		}
		var lines []int64
		for range 1 + r.Intn(3) {
			if raw, ok := add(sid, rates, 5); ok {
				_, lines = last(raw)
			}
		}
		switch r.Intn(12) {
		case 0:
			send(user, "POST "+one+"/lines", marshal(map[string]any{"search_id": sid, "offer_ids": []string{rates[0].Offer, "nothing"}}))
		case 1:
			send(user, "POST "+one+"/lines", marshal(map[string]any{"search_id": sid}))
		case 2:
			send(user, "POST "+one+"/lines", marshal(map[string]any{"search_id": pick("rs_unknown", ""), "offer_ids": []string{"nothing"}}))
		case 3:
			send(user, "POST "+one+"/lines", marshal(map[string]any{"search_id": sid, "offer_ids": slices.Repeat([]string{rates[0].Offer}, 21)}))
		case 4:
			// Somebody else's search, and somebody else's offer.
			send(other(user), "POST "+one+"/lines", marshal(map[string]any{"search_id": sid, "offer_ids": []string{rates[0].Offer}}))
		case 5:
			// The same stay in another currency.
			in := form(requests[at])
			in["currency"] = pick("USD", "EUR", "SAR", "TRY")
			if sid, rates := find(user, in); len(rates) > 0 {
				if raw, ok := add(sid, rates, 2); ok {
					_, lines = last(raw)
				}
			}
		}
		for _, line := range lines {
			if r.Intn(4) > 0 {
				who := user
				if r.Intn(12) == 0 {
					who = other(user)
				}
				send(who, fmt.Sprintf("PUT %s/lines/%d", one, line), marshal(terms()))
				if r.Intn(4) == 0 {
					send(user, fmt.Sprintf("PUT %s/lines/%d", one, line), marshal(terms()))
				}
			}
		}
		if r.Intn(4) == 0 {
			who := user
			if r.Intn(3) == 0 {
				who = other(user)
			}
			send(who, "PUT "+one, marshal(header()))
		}
		var before []string
		if at%9 == 0 {
			before = append(before, fmt.Sprintf(`UPDATE own_portal.retail_agencies SET default_language = '%s', contact_email = %s WHERE id = %d`, pick("en", "tr"), pick("NULL", "'office@parity.example'", "' '"), agencies[user]))
		}
		print(user, one, before...)
		if r.Intn(3) == 0 {
			print(other(user), one)
		}
		for range r.Intn(3) {
			who := user
			if r.Intn(5) == 0 {
				who = other(user)
			}
			send(who, "POST "+one+"/send", marshal(letter()))
		}
		send(pick64(r, user, user, other(user)), "GET "+one+"/notifications", "")
		send(pick64(r, user, other(user)), "GET "+one, "")
		if r.Intn(2) == 0 {
			query := pick("", "?limit=3", "?limit=2&offset=1", "?limit=x&offset=-1", "?limit=201", "?q=riyadh&limit=4", "?q=%20Jane%20", "?q=yaz&limit=1", "?q=nobody")
			send(pick64(r, user, other(user)), "GET /retail/v1/offers"+query, "")
		}
		if len(lines) > 0 && r.Intn(3) == 0 {
			line := lines[r.Intn(len(lines))]
			send(pick64(r, user, user, user, other(user)), fmt.Sprintf("DELETE %s/lines/%d", one, line), "")
			send(user, fmt.Sprintf("DELETE %s/lines/%d", one, line), "")
			send(user, fmt.Sprintf("PUT %s/lines/%d", one, line), "{}")
		}
		if r.Intn(4) == 0 {
			hotel := pick(rates[r.Intn(len(rates))].hotel, rates[r.Intn(len(rates))].hotel, "made-up")
			send(pick64(r, user, user, user, other(user)), "DELETE "+one+"/hotels/"+hotel, "")
		}
		if r.Intn(6) == 0 {
			send(pick64(r, user, other(user)), "DELETE "+one, "")
			send(user, "GET "+one, "")
			send(user, "GET "+one+"/notifications", "")
		}
		if at%40 == 0 {
			for _, path := range []string{"/0", "/x", "/8999999", "/x/pdf", "/8999999/pdf", "/x/notifications"} {
				send(user, "GET /retail/v1/offers"+path, "")
			}
			send(user, "PUT "+one+"/lines/x", "{}")
			send(user, "DELETE "+one+"/lines/0", "")
			send(user, "PUT /retail/v1/offers/8999999", "{}")
			send(user, "POST /retail/v1/offers/x/send", "{}")
			send(user, "POST /retail/v1/offers", "[]")
			for _, user := range []int64{9000006, 9000007} {
				send(user, "GET /retail/v1/offers", "")
				send(user, "POST /retail/v1/offers", "{}")
				send(user, "GET "+one, "")
				send(user, "GET "+one+"/pdf", "")
				send(user, "POST "+one+"/send", marshal(letter()))
			}
		}
	}

	// One that is filled to the brim. The refusal comes last, because it leaves other numbers behind.
	user := int64(9000001)
	c = &offerCase{User: user}
	cases = append(cases, c)
	full := false
	_, raw := send(user, "POST /retail/v1/offers", `{"title":"Everything we have"}`,
		`SELECT setval(pg_get_serial_sequence('own_portal.retail_offers', 'id'), 9900000), setval(pg_get_serial_sequence('own_portal.retail_offer_lines', 'id'), 9900000)`)
	id, _ := last(raw)
	one := fmt.Sprintf("/retail/v1/offers/%d", id)
	had := map[string]bool{}
	for at := 0; !full && at < len(requests); at++ {
		in := form(requests[at])
		in["currency"] = "USD"
		before := len(c.Steps)
		sid, rates := find(user, in)
		var ids []string
		for _, rate := range rates {
			if key := fmt.Sprint(in["checkin"], in["checkout"], in["occupancies"], in["adults"], in["rooms"], rate.key); !had[key] && len(ids) < 20 {
				had[key] = true
				ids = append(ids, rate.Offer)
			}
		}
		if len(ids) == 0 {
			c.Steps = c.Steps[:before]
			continue
		}
		if len(ids) == 20 && len(had) > 80 {
			print(user, one)
		}
		step, _ := send(user, "POST "+one+"/lines", marshal(map[string]any{"search_id": sid, "offer_ids": ids}))
		full = step.Status == 409
	}
	if !full {
		t.Fatal("no offer is full")
	}
	print(user, one)

	out, err := os.Create(filepath.Join(dir, "offers.jsonl.gz"))
	must(err)
	zip, err := gzip.NewWriterLevel(out, gzip.BestCompression)
	must(err)
	encoder := json.NewEncoder(zip)
	encoder.SetEscapeHTML(false)
	steps, sent := 0, 0
	statuses := map[string]int{}
	for _, c := range cases {
		must(encoder.Encode(c))
		steps += len(c.Steps)
		for _, step := range c.Steps {
			sent += len(step.Letters)
			method, path, _ := strings.Cut(step.Request, " ")
			path, _, _ = strings.Cut(path, "?")
			statuses[fmt.Sprint(method, " ", regexp.MustCompile(`/hotels/.*`).ReplaceAllString(regexp.MustCompile(`\d{6,}`).ReplaceAllString(path, "N"), "/hotels/H"), " ", step.Status)]++
		}
	}
	must(zip.Close())
	must(out.Close())
	t.Logf("%d cases, %d steps, %d papers, %d e-mails", len(cases), steps, papers, sent)
	for _, name := range slices.Sorted(func(yield func(string) bool) {
		for name := range statuses {
			if !yield(name) {
				return
			}
		}
	}) {
		t.Logf("%6d %s", statuses[name], name)
	}
}

func pick64(r *rand.Rand, numbers ...int64) int64 { return numbers[r.Intn(len(numbers))] }
