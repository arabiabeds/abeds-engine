package server

// The papers of made-up bookings: what stands on every sheet, and where. The files are written without compression, so
// that their text can be read back.

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"image"
	"image/color"
	"image/jpeg"
	"image/png"
	"log/slog"
	"math"
	"math/rand"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"testing"
	"time"
	"unicode/utf16"

	"github.com/go-pdf/fpdf"

	"abeds/internal/content"
	"abeds/internal/payments"
	"abeds/internal/retail"
)

type documentCase struct {
	Setup []string        `json:"setup"`
	Steps []*documentStep `json:"steps"`
}

type documentStep struct {
	User        int64  `json:"user"`
	Request     string `json:"request"`
	Status      int    `json:"status"`
	Type        string `json:"type"`
	Disposition string `json:"disposition,omitempty"`
	// Answer is what is no made paper: a refusal, or an uploaded file.
	Answer string        `json:"answer,omitempty"`
	Title  string        `json:"title,omitempty"`
	Sheets []*drawnSheet `json:"sheets,omitempty"`
}

// drawnSheet is in points from the bottom left corner, as the file has it.
type drawnSheet struct {
	Texts []drawnText  `json:"texts"`
	Rules [][2]float64 `json:"rules,omitempty"`
	// Logo is the first picture of the sheet, and Pictures are those after it.
	Logo     []float64   `json:"logo,omitempty"`
	Pictures [][]float64 `json:"pictures,omitempty"`
}

type drawnText struct {
	X     float64 `json:"x"`
	Y     float64 `json:"y"`
	Bold  bool    `json:"bold,omitempty"`
	Size  float64 `json:"size"`
	Color string  `json:"color"`
	Text  string  `json:"text"`
}

func TestParityRetailDocuments(t *testing.T) {
	dir, dsn := os.Getenv("RETAIL_DOCUMENTS_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("RETAIL_DOCUMENTS_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	fpdf.SetDefaultCompression(false)
	ctx, r := context.Background(), rand.New(rand.NewSource(107))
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
	clean := script("clean.sql") + script("../retail_api/clean.sql") + script("../retail_bookings/clean.sql")
	exec(clean)
	defer exec(clean)
	exec(script("../retail_cancel/agencies.sql"))

	log := slog.New(slog.DiscardHandler)
	sessions := retail.NewSessions([]byte("synthetic-session-secret"), false)
	searcher := retail.NewSearcher(server.bookings, content.New(server.shop.Repo), server.shop.Repo, log)
	booker := retail.NewBooker(searcher, server.bookings, server.shop.Repo, log)
	booker.SetGateway(payments.NewFake())
	booker.SetAPIBookings(server.bookings, parityKeyIsLive)
	handler := retail.NewHandler(retail.NewService(server.shop.Repo, log), searcher, booker, sessions, log)

	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	text := func(v string) string { return "'" + strings.ReplaceAll(v, "'", "''") + "'" }
	document := func(v any) string {
		raw, err := json.Marshal(v)
		must(err)
		return text(string(raw))
	}
	cents := func(v float64) float64 { return math.Round(v*100) / 100 }
	amount := func(most int) float64 { return float64(r.Intn(most*100)) / 100 }

	hotels := func(where string, limit int) []string {
		rows, err := pool.Query(ctx, `SELECT property_id FROM own_portal.properties WHERE `+where+` ORDER BY md5(property_id) LIMIT $1`, limit)
		must(err)
		defer rows.Close()
		var ids []string
		for rows.Next() {
			var id string
			must(rows.Scan(&id))
			ids = append(ids, id)
		}
		must(rows.Err())
		return ids
	}
	expedia, others := hotels(`property_id NOT LIKE '%:%'`, 120), hotels(`property_id LIKE '%:%'`, 40)

	picture := func(width, height int, isJPEG bool) string {
		drawn := image.NewNRGBA(image.Rect(0, 0, width, height))
		for x := range width {
			for y := range height {
				drawn.Set(x, y, color.NRGBA{200, 30, 99, uint8(255 - x%2*100)})
			}
		}
		var file bytes.Buffer
		if isJPEG {
			must(jpeg.Encode(&file, drawn, nil))
		} else {
			must(png.Encode(&file, drawn))
		}
		return `'\x` + hex.EncodeToString(file.Bytes()) + "'"
	}

	var cases []*documentCase
	var c *documentCase
	setup := func(sql string) {
		c.Setup = append(c.Setup, sql)
		exec(sql)
	}
	made := regexp.MustCompile(`(Generated|Oluşturulma): .*`)
	get := func(user int64, target string) {
		q := httptest.NewRequest("GET", target, nil)
		q.Header.Set("Cookie", retail.SessionCookieName+"="+sessions.Issue(user, time.Now().Add(time.Hour)))
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, q)
		step := &documentStep{User: user, Request: "GET " + target, Status: w.Code, Type: w.Header().Get("Content-Type"), Disposition: w.Header().Get("Content-Disposition")}
		if body := w.Body.Bytes(); paperPage.Match(body) {
			step.Title, step.Sheets = readPaper(t, body)
			for _, sheet := range step.Sheets {
				for i := range sheet.Texts {
					sheet.Texts[i].Text = made.ReplaceAllString(sheet.Texts[i].Text, "$1")
				}
			}
		} else {
			step.Answer = string(body)
		}
		c.Steps = append(c.Steps, step)
	}

	long := "Late arrival, about 23:30. A quiet room on a high floor, please; the guest travels with an elderly parent who cannot take the stairs."
	remarks := []string{
		"<p>Check-in from <b>15:00</b>.</p><p>Tourism fee is paid at the hotel &amp; not included.</p>",
		"City tax: 20 AED per room and night.<br/>Deposit required.<br><br>Pool closed until <i>June</i>.",
		"   ", "Guests under 21 cannot check in.\n\nPassport needed.", "Kahvaltı 07:00–10:30 arası, çocuklara ücretsizdir.",
		strings.Repeat("The hotel is being renovated and some of its restaurants are closed during the stay. ", 6),
	}
	taxNames := []string{"sales_tax", "tax_and_service_fee", "mandatory_fee", "resort_fee", "mandatory_tax", "property_fee", "extra_person_fee", "a made-up city tax", "A made-up charge that nobody has mapped to anything yet"}
	taxLine := func(currency string) map[string]any {
		line := map[string]any{"kind": pick("tax", "fee"), "name": pick(taxNames...), "amount": amount(90), "currency": pick(currency, currency, "USD", "SAR", ""), "included": r.Intn(2) == 0}
		if r.Intn(4) == 0 {
			line["description"] = pick("Tourism <levy>", "Belediye vergisi")
		}
		if line["included"] == false && r.Intn(2) == 0 {
			line["local_amount"], line["local_currency"] = amount(400), pick("AED", "TRY", currency)
		}
		return line
	}
	owners := map[int64]int64{9000001: 9000001, 9000002: 9000005, 9000003: 9000003, 9000010: 9000004}
	rates := map[int64][]struct {
		agency   int64
		currency string
		rate     float64
	}{9000001: {{9000001, "USD", 1}}, 9000002: {{9000001, "USD", 1}, {9000002, "TRY", 41.2}}, 9000003: {{9000001, "USD", 1}, {9000002, "TRY", 41.2}, {9000003, "EUR", 0.92}}, 9000010: {{9000010, "SAR", 3.75}}}

	const total = 260
	for at := range total {
		c = &documentCase{}
		cases = append(cases, c)
		id, itinerary := int64(9200000+at), fmt.Sprintf("10779%06d", 7919*at%1000000)
		agency := []int64{9000001, 9000002, 9000003, 9000010}[r.Intn(4)]

		// The agencies change now and then.
		switch r.Intn(8) {
		case 0:
			setup(fmt.Sprintf(`UPDATE own_portal.retail_agencies SET contact_email = %s, contact_phone = %s WHERE id = %d`, pick("NULL", "''", "'help@agency.example'"), pick("NULL", "' '", "'+90 212 000 00 00'"), agency))
		case 1:
			setup(fmt.Sprintf(`UPDATE own_portal.retail_agencies SET default_language = '%s' WHERE id = %d`, pick("en", "tr"), agency))
		case 2:
			setup(fmt.Sprintf(`DELETE FROM own_portal.retail_agency_logos WHERE agency_id = %d`, agency))
		case 3, 4:
			kind, file := "image/png", picture(16+r.Intn(200), 16+r.Intn(60), false)
			switch r.Intn(4) {
			case 0:
				kind, file = "image/jpeg", picture(64, 64, true)
			case 1:
				file = `'\x00'`
			}
			setup(fmt.Sprintf(`INSERT INTO own_portal.retail_agency_logos (agency_id, content_type, data) VALUES (%d, '%s', %s)
				ON CONFLICT (agency_id) DO UPDATE SET content_type = EXCLUDED.content_type, data = EXCLUDED.data`, agency, kind, file))
		case 5:
			setup(fmt.Sprintf(`INSERT INTO own_portal.retail_settings (key, value) VALUES ('proforma_vat_percent', '%s') ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value`, pick("0", "15", "7.5", "x")))
		case 6:
			setup(fmt.Sprintf(`UPDATE own_portal.retail_users SET language = %s WHERE id = %d`, pick("NULL", "'tr'", "'en'"), owners[agency]))
		}

		hotel := pick(expedia...)
		if r.Intn(3) == 0 {
			hotel = pick(append(others, "made-up", "")...)
		}
		status, platform := "confirmed", "CONFIRMED"
		switch r.Intn(12) {
		case 0:
			status, platform = "on_request", "PENDING"
		case 1, 2:
			status, platform = "cancelled", "CANCELLED"
		case 3:
			status = pick("cancelling", "cancel_review", "pending", "failed")
		}
		rooms := []int{0, 1, 1, 1, 2, 2, 3, 5}[r.Intn(8)]
		currency := pick("USD", "USD", "SAR", "TRY", "EUR")
		boards := []string{"RO", "BB", "HB", "FB", "AI", "", "XX"}
		names := []string{"", "", "Bed & Breakfast", "Oda Kahvaltı", "Continental buffet", "room only"}
		roomNames := []string{"Deluxe Double", "Çift kişilik, deniz manzaralı", "", "Suite with a very long name, two bedrooms, a terrace & a private pool in the garden"}
		beds := []string{"", "", "1 King Bed", "2 tek kişilik yatak"}
		var theirs, ours []any
		net, sale, adults, gone := 0.0, 0.0, 0, 0
		isPriced := r.Intn(6) > 0
		for index := range rooms {
			price := amount(2500)
			net, sale = net+price, sale+math.Ceil(price*1.1)
			guests := 1 + r.Intn(3)
			adults += guests
			theirs = append(theirs, map[string]any{"room_index": index, "room_id": "r", "room_name": "R", "adults": guests, "bed_type": pick(beds...)})
			mine := map[string]any{"room_index": index, "room_name": pick(roomNames...), "board_type": pick(boards...), "board_name": pick(names...), "adults": guests}
			if isPriced {
				mine["net_total"], mine["sale_total"] = price, math.Ceil(price*1.1)
			}
			if r.Intn(3) == 0 {
				mine["children_ages"] = []int{r.Intn(17), 4}[:1+r.Intn(2)]
			}
			if rooms > 1 && r.Intn(5) == 0 && (status == "cancelled" || gone < rooms-1) {
				gone++
				mine["status"], mine["cancelled_at"] = "cancelled", "2026-11-05T09:08:07Z"
				if r.Intn(5) > 0 {
					mine["refund_ratio"] = []float64{0, 0.333333, 0.5, 1}[r.Intn(4)]
				}
			} else if rooms > 1 && r.Intn(12) == 0 {
				mine["status"] = "cancel_review"
			}
			ours = append(ours, mine)
		}
		if rooms == 0 {
			net, adults = amount(4000), 1+r.Intn(3)
			sale = math.Ceil(net * 1.1)
		}
		if r.Intn(10) == 0 {
			sale += 0.5
		}
		terms := map[string]any{}
		if r.Intn(2) == 0 {
			terms["remarks"] = []string{pick(remarks...), pick(remarks...)}[:1+r.Intn(2)]
		}
		if r.Intn(2) == 0 {
			var lines []any
			for range 1 + r.Intn(4) {
				lines = append(lines, taxLine(currency))
			}
			terms["tax_lines"] = lines
		}
		theirRooms, ourRooms := "NULL", "NULL"
		if rooms > 0 {
			theirRooms, ourRooms = document(theirs), document(ours)
		}
		if r.Intn(12) > 0 {
			setup(fmt.Sprintf(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, client_reference, property_id, property_name, room_id, room_name, checkin_date, checkout_date, occupancy, room_count, status,
				total_amount, currency, refundable, customer_first_name, customer_last_name, customer_email, hcn, rooms, rate_terms, supplier_code, created_at, updated_at)
				VALUES ('ABD-BKG-PAPER%04d', '%s', 'retail:agency:%d', 'retail-%d', %s, 'Hotel', 'r0', 'Deluxe', '2027-06-01', '2027-06-04', 2, %d, '%s', %.2f, '%s', true, 'Jane', 'Doe', 'jane@guest.example', %s, %s, %s, '%s', '2026-09-01T08:00:00Z', '2026-09-02T08:00:00Z')`,
				at, itinerary, agency, id, text(hotel), max(rooms, 1), platform, math.Min(net, 90000), pick(currency, "USD"), pick("NULL", "''", "' HCN-77 '", "'8812 / 4'"), theirRooms, document(terms), pick("expedia", "expedia", "iol", "hyperguest")))
		}

		method, mode := pick("credit", "credit", "credit", "card"), ""
		var chain []any
		for _, level := range rates[agency] {
			charge := map[string]any{"agency_id": level.agency, "percent": 4, "net_total": cents(net), "credit_currency": level.currency, "credit_amount": cents(net * level.rate)}
			if r.Intn(20) == 0 {
				charge["credit_currency"] = ""
			}
			if method == "card" {
				charge["card_credit"], mode = cents(net*level.rate*float64(r.Intn(3))/2), "invoice_refund"
			}
			chain = append(chain, charge)
		}
		if r.Intn(15) == 0 {
			chain = nil
		}
		charged := "'[]'"
		if chain != nil {
			charged = document(chain)
		}
		_ = mode
		refund, cancelledAt := "NULL", "NULL"
		if status == "cancelled" {
			cancelledAt = "'2026-11-05T09:08:07Z'"
			if r.Intn(4) > 0 {
				refund = fmt.Sprintf("%.2f", cents(net*float64(r.Intn(6))/4))
			}
		}
		itineraryID := text(itinerary)
		if status == "pending" || status == "failed" {
			itineraryID = pick(itineraryID, "NULL")
		}
		setup(fmt.Sprintf(`INSERT INTO own_portal.retail_bookings (id, itinerary_id, agency_id, user_id, status, property_id, hotel_name, room_name, board_type, board_name, checkin, checkout, nights, adults, guest_first_name, guest_last_name, guest_email, special_requests,
			currency, net_total, sale_total, chain, supplier_total, supplier_currency, refundability, supplier_deadline, agency_deadline, payment_method, rooms, cancelled_at, agency_refund, created_at, updated_at)
			OVERRIDING SYSTEM VALUE VALUES (%d, %s, %d, %d, '%s', %s, %s, %s, '%s', %s, '2027-06-01', '2027-06-04', %d, %d, %s, %s, 'jane@guest.example', %s,
			'%s', %.2f, %.2f, %s, 1, 'USD', '%s', %s, %s, '%s', %s, %s, %s, '%s', '2026-09-02T08:00:00Z')`,
			id, itineraryID, agency, owners[agency], status, text(hotel), text(pick("Grand Hotel & Spa", "Çırağan Palace Kempinski İstanbul, Beşiktaş", "A hotel whose name is so long that it needs a second line on every paper it is on")),
			text(pick(roomNames...)), pick(boards...), text(pick(names...)), 1+r.Intn(4), adults, pick("'Jane'", "'Şükrü'", "''"), pick("'Doe'", "'Işıklı Ağaoğlu'"), text(pick("", "", "  ", "Late arrival", long, "Two lines,\nplease")),
			currency, net, sale, charged, pick("refundable", "refundable", "refundable", "partially_refundable", "partially_refundable", "non_refundable"),
			pick("NULL", "'2027-05-20T10:00:00Z'"), pick("NULL", "'2027-05-19T10:30:00Z'", "'2027-05-19T10:30:00Z'"), method, ourRooms, cancelledAt, refund, pick("2026-09-01T08:00:00Z", "2026-09-01T23:30:00Z")))
		if r.Intn(4) == 0 {
			setup(fmt.Sprintf(`INSERT INTO own_portal.retail_booking_invoices (booking_id, invoice_number, invoice_date, amount, currency, filename, source, content_type, data)
				VALUES (%d, 'INV-%d', '2027-06-08', 100, 'USD', 'invoice-%d.pdf', %s)`, id, at, at, pick("'accounting', NULL, NULL", "'manual_upload', 'application/pdf', '%PDF-1.7 made up'")))
		}

		owner := owners[agency]
		base := fmt.Sprintf("/retail/v1/bookings/%d", id)
		query := func(values ...string) string {
			var parts []string
			for _, value := range values {
				if value != "" {
					parts = append(parts, value)
				}
			}
			if parts == nil {
				return ""
			}
			return "?" + strings.Join(parts, "&")
		}
		first := pick("", "lang=en", "lang=tr", "lang=de")
		get(owner, base+"/voucher"+query(first, "price=1", pick("", "download=1")))
		get(owner, base+"/voucher"+query(pick("", "lang=en", "lang=tr"), pick("price=0", "", "price=true")))
		get(owner, base+"/proforma"+query(pick("", "lang=en"), pick("", "download=1")))
		get(owner, base+"/proforma?lang=tr")
		get(owner, base+"/invoice"+query(pick("", "download=1")))
		switch r.Intn(10) {
		case 0:
			get(9000006, base+pick("/voucher", "/proforma", "/invoice"))
		case 1:
			get(9000004, base+pick("/voucher", "/proforma", "/invoice"))
		case 2:
			get(owner, "/retail/v1/bookings/"+pick("0", "x", "8999999")+pick("/voucher", "/proforma", "/invoice"))
		}
	}

	// The vouchers of an API client's bookings, for the agency that is linked to it. They have the agency's logo and
	// contact on them, and never a price.
	for at := range 90 {
		c = &documentCase{}
		cases = append(cases, c)
		if at == 0 {
			for _, sql := range parityAPILinks {
				setup(sql)
			}
		}
		if r.Intn(6) == 0 {
			setup(fmt.Sprintf(`UPDATE own_portal.retail_agencies SET default_language = '%s', contact_phone = %s WHERE id = 9000001`, pick("en", "tr"), pick("NULL", "'+90 212 000 00 00'")))
		}
		itinerary := fmt.Sprintf("10880%06d", 7919*at%1000000)
		var theirs []any
		gone := 0
		rooms := []int{0, 1, 1, 2, 2, 3, 5}[r.Intn(7)]
		status := pick("CONFIRMED", "CONFIRMED", "CONFIRMED", "CONFIRMED", "PENDING", "CANCELLED", "FAILED")
		for index := range rooms {
			room := map[string]any{"room_index": index, "room_id": "r", "room_name": pick("Deluxe Double", "Çift kişilik, deniz manzaralı", ""), "board_type": pick("RO", "BB", "HB", "AI", "", "XX"), "adults": 1 + r.Intn(3), "total_amount": amount(900),
				"bed_type": pick("", "", "1 King Bed", "2 tek kişilik yatak"), "refundable": r.Intn(4) > 0, "refundability": pick("", "", "refundable", "partially_refundable", "non_refundable"), "cancel_deadline": pick("", "2027-05-20T10:00:00Z", "2027-05-19T10:30:00+03:00")}
			if r.Intn(3) == 0 {
				room["children_ages"] = []int{r.Intn(17), 4}[:1+r.Intn(2)]
			}
			if status == "CANCELLED" || rooms > 1 && gone < rooms-1 && r.Intn(5) == 0 {
				gone++
				room["status"], room["cancelled_at"], room["refund_amount"], room["penalty_amount"] = "CANCELLED", "2026-11-05T09:08:07Z", 1.5, 2
			}
			theirs = append(theirs, room)
		}
		sqlRooms := "NULL"
		if rooms > 0 {
			sqlRooms = document(theirs)
		}
		terms := map[string]any{}
		if r.Intn(2) == 0 {
			terms["remarks"] = []string{pick(remarks...), pick(remarks...)}[:1+r.Intn(2)]
		}
		if r.Intn(2) == 0 {
			terms["tax_lines"] = []any{taxLine("USD"), taxLine("USD")}[:1+r.Intn(2)]
		}
		hotel := pick(expedia...)
		if r.Intn(3) == 0 {
			hotel = pick(append(others, "made-up")...)
		}
		setup(fmt.Sprintf(`INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, client_reference, property_id, property_name, room_id, room_name, checkin_date, checkout_date, occupancy, room_count, status,
			total_amount, currency, refundable, customer_first_name, customer_last_name, customer_email, special_instructions, hcn, rooms, rate_terms, supplier_code, created_at, updated_at)
			VALUES ('ABD-BKG-LINKED%04d', '%s', 'key-free', 'REF-%d', %s, %s, 'r0', %s, '2027-06-01', '2027-06-0%d', %d, %d, '%s', 812.5, 'USD', %t, %s, %s, 'jane@guest.example', %s, %s, %s, %s, '%s', %s, '2026-09-02T08:00:00Z')`,
			at, itinerary, at, text(hotel), text(pick("Grand Hotel & Spa", "Çırağan Palace Kempinski İstanbul, Beşiktaş")), text(pick("Deluxe Double", "Çift kişilik, deniz manzaralı")), 2+r.Intn(5), 1+r.Intn(3), max(rooms, 1), status, r.Intn(3) > 0, pick("'Jane'", "'Şükrü'"), pick("'Doe'", "'Işıklı Ağaoğlu'"),
			pick("NULL", "'Late arrival'", text(long)), pick("NULL", "''", "' HCN-77 '"), sqlRooms, document(terms), pick("expedia", "iol", "hyperguest"), pick("'2026-09-01T08:00:00Z'", "'2026-09-01T23:30:00Z'")))
		base := "/retail/v1/api-bookings/" + itinerary + "/voucher"
		get(9000001, base+pick("", "?lang=en", "?lang=de"))
		get(9000001, base+pick("?lang=tr", "?lang=tr&download=1", "?price=0&lang=tr"))
		if r.Intn(6) == 0 {
			get(int64(pick2(r, 9000001, 9000004, 9000005)), base+pick("?price=1", ""))
		}
	}

	out, err := os.Create(filepath.Join(dir, "documents.jsonl.gz"))
	must(err)
	zip, err := gzip.NewWriterLevel(out, gzip.BestCompression)
	must(err)
	encoder := json.NewEncoder(zip)
	encoder.SetEscapeHTML(false)
	papers, sheets := 0, 0
	for _, c := range cases {
		must(encoder.Encode(c))
		for _, step := range c.Steps {
			if step.Sheets != nil {
				papers, sheets = papers+1, sheets+len(step.Sheets)
			}
		}
	}
	must(zip.Close())
	must(out.Close())
	t.Logf("%d bookings, %d papers on %d sheets", len(cases), papers, sheets)
}

var (
	paperStream = regexp.MustCompile(`<</Length (\d+)>>\nstream\n`)
	paperPage   = regexp.MustCompile(`/Type /Page\n`)
	paperTitle  = regexp.MustCompile(`(?s)/Title \((.*?[^\\])\)\n`)
)

// readPaper reads what the Go service has drawn. The first streams of its files are the sheets.
func readPaper(t *testing.T, file []byte) (string, []*drawnSheet) {
	t.Helper()
	pages := len(paperPage.FindAll(file, -1))
	streams := paperStream.FindAllSubmatchIndex(file, pages)
	if pages == 0 || len(streams) != pages {
		t.Fatalf("%d pages with %d streams", pages, len(streams))
	}
	var sheets []*drawnSheet
	bold := ""
	for _, at := range streams {
		length, _ := strconv.Atoi(string(file[at[2]:at[3]]))
		sheet := readSheet(t, file[at[1]:at[1]+length], &bold)
		sheets = append(sheets, sheet)
	}
	title := ""
	if found := paperTitle.FindSubmatch(file); found != nil {
		title = strings.TrimPrefix(wide(unescaped(found[1])), "\ufeff")
	}
	return title, sheets
}

func unescaped(raw []byte) []byte {
	var out []byte
	for i := 0; i < len(raw); i++ {
		if raw[i] == '\\' && i+1 < len(raw) {
			i++
			if raw[i] == 'r' {
				out = append(out, '\r')
				continue
			}
		}
		out = append(out, raw[i])
	}
	return out
}

func wide(raw []byte) string {
	units := make([]uint16, len(raw)/2)
	for i := range units {
		units[i] = uint16(raw[2*i])<<8 | uint16(raw[2*i+1])
	}
	return string(utf16.Decode(units))
}

// readSheet reads the few operators the library writes. bold is the name of the bold font, which every paper begins
// with.
func readSheet(t *testing.T, stream []byte, bold *string) *drawnSheet {
	t.Helper()
	sheet := &drawnSheet{Texts: []drawnText{}}
	var operands []string
	var font string
	var size float64
	fill := "0.000 0.000 0.000"
	saved := []string{}
	var x, y, fromX, fromY float64
	var matrix []float64
	number := func(back int) float64 {
		v, err := strconv.ParseFloat(operands[len(operands)-back], 64)
		if err != nil {
			t.Fatal(err)
		}
		return v
	}
	for i := 0; i < len(stream); {
		switch b := stream[i]; {
		case b == ' ' || b == '\n':
			i++
		case b == '(':
			end := i + 1
			for stream[end] != ')' {
				if stream[end] == '\\' {
					end++
				}
				end++
			}
			operands = append(operands, wide(unescaped(stream[i+1:end])))
			i = end + 1
		default:
			end := i
			for end < len(stream) && stream[end] != ' ' && stream[end] != '\n' && stream[end] != '(' {
				end++
			}
			word := string(stream[i:end])
			i = end
			if (word[0] >= '0' && word[0] <= '9') || word[0] == '-' || word[0] == '.' || word[0] == '/' {
				operands = append(operands, word)
				continue
			}
			switch word {
			case "Tf":
				font, size = operands[len(operands)-2], number(1)
				if *bold == "" {
					*bold = font
				}
			case "q":
				saved = append(saved, fill)
			case "Q":
				fill, saved = saved[len(saved)-1], saved[:len(saved)-1]
			case "rg":
				fill = strings.Join(operands[len(operands)-3:], " ")
			case "g":
				gray := operands[len(operands)-1]
				fill = gray + " " + gray + " " + gray
			case "Td":
				x, y = number(2), number(1)
			case "Tj":
				var parts [3]float64
				if _, err := fmt.Sscan(fill, &parts[0], &parts[1], &parts[2]); err != nil {
					t.Fatal(err)
				}
				shade := func(part float64) int { return int(math.Round(part * 255)) }
				sheet.Texts = append(sheet.Texts, drawnText{X: x, Y: y, Bold: font == *bold, Size: size,
					Color: fmt.Sprintf("%02x%02x%02x", shade(parts[0]), shade(parts[1]), shade(parts[2])), Text: operands[len(operands)-1]})
			case "m":
				fromX, fromY = number(2), number(1)
			case "l":
				sheet.Rules = append(sheet.Rules, [2]float64{fromX, fromY})
			case "cm":
				matrix = []float64{number(2), number(1), number(6), number(3)}
			case "Do":
				if sheet.Logo == nil {
					sheet.Logo = matrix
				} else {
					sheet.Pictures = append(sheet.Pictures, matrix)
				}
			case "BT", "ET", "S", "J", "j", "w", "RG", "d", "G":
			default:
				t.Fatalf("an operator nobody reads: %q", word)
			}
			operands = nil
		}
	}
	return sheet
}
