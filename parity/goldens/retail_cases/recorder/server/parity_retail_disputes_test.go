package server

// Disputes of made-up agencies: raised, looked at by others, commented on, proved with files, and answered by our staff,
// whose part the statements before a step play.

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/base64"
	"encoding/json"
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

	"abeds/internal/retail"
)

type caseStep struct {
	Before      []string `json:"before,omitempty"`
	User        int64    `json:"user"`
	Request     string   `json:"request"`
	Body        string   `json:"body,omitempty"`
	Status      int      `json:"status"`
	Answer      string   `json:"answer,omitempty"`
	Type        string   `json:"type,omitempty"`
	Disposition string   `json:"disposition,omitempty"`
	File        []byte   `json:"file,omitempty"`
	// What the model answered, one text for each time it was asked, and what it was told then. An answer that begins
	// with "!" is a failure of the gateway.
	Replies []string          `json:"replies,omitempty"`
	Asked   []json.RawMessage `json:"asked,omitempty"`
	// The conversation as our staff gets it with a ticket.
	Transcript string `json:"transcript,omitempty"`
}

// caseDesk sends requests of made-up agents and writes down what comes of them.
type caseDesk struct {
	handler  *retail.Handler
	sessions *retail.Sessions
	exec     func(sql string)
	steps    []*caseStep
}

func (d *caseDesk) send(user int64, request, body string, before ...string) (*caseStep, string) {
	step := &caseStep{Before: before, User: user, Request: request, Body: body}
	d.steps = append(d.steps, step)
	for _, sql := range before {
		d.exec(sql)
	}
	method, target, _ := strings.Cut(request, " ")
	q := httptest.NewRequest(method, target, strings.NewReader(body))
	q.Header.Set("Content-Type", "application/json")
	q.Header.Set("Cookie", retail.SessionCookieName+"="+d.sessions.Issue(user, time.Now().Add(time.Hour)))
	w := httptest.NewRecorder()
	d.handler.ServeHTTP(w, q)
	step.Status = w.Code
	if step.Disposition = w.Header().Get("Content-Disposition"); step.Disposition != "" {
		step.Type, step.File = w.Header().Get("Content-Type"), w.Body.Bytes()
		return step, ""
	}
	step.Answer = w.Body.String()
	return step, step.Answer
}

func (d *caseDesk) write(t *testing.T, path string) {
	t.Helper()
	out, err := os.Create(path)
	if err != nil {
		t.Fatal(err)
	}
	zip, _ := gzip.NewWriterLevel(out, gzip.BestCompression)
	encoder := json.NewEncoder(zip)
	encoder.SetEscapeHTML(false)
	statuses := map[string]int{}
	for _, step := range d.steps {
		if err := encoder.Encode(step); err != nil {
			t.Fatal(err)
		}
		request, _, _ := strings.Cut(step.Request, "?")
		statuses[fmt.Sprint(regexp.MustCompile(`\d{6,}`).ReplaceAllString(request, "N"), " ", step.Status)]++
	}
	if err := zip.Close(); err != nil {
		t.Fatal(err)
	}
	if err := out.Close(); err != nil {
		t.Fatal(err)
	}
	t.Logf("%d steps", len(d.steps))
	names := []string{}
	for name := range statuses {
		names = append(names, name)
	}
	slices.Sort(names)
	for _, name := range names {
		t.Logf("%6d %s", statuses[name], name)
	}
}

// newCaseDesk is a desk with the made-up agencies and their bookings, and what takes them out again.
func newCaseDesk(t *testing.T, serve func(*retail.Handler, *parityServer)) (*caseDesk, *rand.Rand, func()) {
	t.Helper()
	dir, dsn := os.Getenv("RETAIL_CASES_GOLDEN_DIR"), os.Getenv("CATALOGUE_DSN")
	if dir == "" || dsn == "" {
		t.Skip("RETAIL_CASES_GOLDEN_DIR or CATALOGUE_DSN is not set")
	}
	server := newParityServer(t, dsn)
	exec := func(sql string) {
		t.Helper()
		if _, err := server.pool.Exec(context.Background(), sql); err != nil {
			t.Fatalf("%v: %s", err, sql)
		}
	}
	script := func(name string) string {
		raw, err := os.ReadFile(filepath.Join(dir, name))
		if err != nil {
			t.Fatal(err)
		}
		return string(raw)
	}
	clean := script("../retail_bookings/clean.sql")
	exec(clean)
	exec(script("../retail_cancel/agencies.sql"))
	exec(script("setup.sql"))
	log := slog.New(slog.DiscardHandler)
	sessions := retail.NewSessions([]byte("synthetic-session-secret"), false)
	handler := retail.NewHandler(retail.NewService(server.shop.Repo, log), nil, nil, sessions, log)
	serve(handler, server)
	return &caseDesk{handler: handler, sessions: sessions, exec: exec}, rand.New(rand.NewSource(151)), func() { exec(clean) }
}

func TestParityRetailDisputes(t *testing.T) {
	desk, r, clean := newCaseDesk(t, func(h *retail.Handler, server *parityServer) {
		h.SetDisputes(retail.NewDisputes(server.shop.Repo, slog.New(slog.DiscardHandler)))
	})
	defer clean()
	pick := func(texts ...string) string { return texts[r.Intn(len(texts))] }
	marshal := func(value any) string {
		var text bytes.Buffer
		encoder := json.NewEncoder(&text)
		encoder.SetEscapeHTML(false)
		if err := encoder.Encode(value); err != nil {
			t.Fatal(err)
		}
		return strings.TrimSpace(text.String())
	}
	users := []int64{9000001, 9000001, 9000002, 9000002, 9000003, 9000004, 9000005, 9000006, 9000007}
	complaint := func() map[string]any {
		in := map[string]any{
			"booking_id":       9000101 + r.Intn(12),
			"category":         pick("not_as_booked", "overbooking_walk", "wrong_price", "cancellation_noshow_charge", "other"),
			"complaint_source": pick("hotel", "agency_customer"),
			"description":      pick("The room had no window.", "  Otel yanlış odayı verdi <deniz> & \"manzara\" yok.\nİki gece böyle geçti.  ", strings.Repeat("ğ", 5000), "0123456789"),
		}
		if r.Intn(2) == 0 {
			in["requested_resolution"] = pick("A refund", " ", strings.Repeat("ü", 1000), "Yarısını geri verin ")
		}
		if r.Intn(2) == 0 {
			in["requested_amount"] = []any{1, 0.01, 99.995, 12.345, 10000000, nil}[r.Intn(6)]
		}
		switch r.Intn(24) {
		case 0:
			in["booking_id"] = []any{0, -1, nil, 8999999}[r.Intn(4)]
		case 1:
			in["category"] = pick("", "Other", "wrong price")
		case 2:
			in["complaint_source"] = pick("", "guest")
		case 3:
			in["description"] = pick("", "         short ", strings.Repeat("ğ", 5001), "  123456789  ")
		case 4:
			in["requested_resolution"] = strings.Repeat("ü", 1001)
		case 5:
			in["requested_amount"] = []any{0, -5, 10000000.01, 1e300}[r.Intn(4)]
		case 6:
			in["status"] = "resolved"
		case 7:
			in["booking_id"] = "9000101"
		case 8:
			delete(in, pick("booking_id", "category", "complaint_source", "description"))
		}
		return in
	}
	picture := func(jpg bool) []byte {
		var file bytes.Buffer
		drawn := image.NewNRGBA(image.Rect(0, 0, 1+r.Intn(20), 1+r.Intn(20)))
		if jpg {
			_ = jpeg.Encode(&file, drawn, nil)
		} else {
			_ = png.Encode(&file, drawn)
		}
		return file.Bytes()
	}
	large := 0
	evidence := func() map[string]any {
		in := map[string]any{"filename": pick("photo.jpg", "oda fotoğrafı.PNG", `C:\Users\guest\bill.pdf`, "../../etc/passwd", "", ".hidden", "a\"b\r\nc.jpeg", "no ending", "two.dots.pdf ", "...", strings.Repeat("ş", 130)+".pdf", "dir/", "semi;colon=1.png")}
		var file []byte
		switch r.Intn(14) {
		case 0, 1, 2, 3:
			file = picture(false)
		case 4, 5, 6:
			file = picture(true)
		case 7, 8, 9:
			file = []byte("%PDF-1.4 made up " + pick("one", "two", "three"))
		case 10:
			file = []byte(pick("GIF89a, but no evidence", "%PDF", "\x89PNG", "<svg></svg>", "PK\x03\x04"))
		case 11:
			// It begins like a picture and is none.
			file = []byte(pick("\x89PNG\r\n\x1a\nnothing else", "\xff\xd8\xff\xe0nothing else"))
		case 12:
			if large++; large < 4 {
				file = append([]byte("%PDF-"), make([]byte, 5<<20-6+large)...)
			}
		case 13:
			in["data"] = []any{"", nil, "no base64!", "AAA", 5}[r.Intn(5)]
			return in
		}
		text := base64.StdEncoding.EncodeToString(file)
		if len(text) > 40 && r.Intn(4) == 0 {
			text = text[:20] + "\r\n" + text[20:]
		}
		in["data"] = text
		if r.Intn(20) == 0 {
			in["content_type"] = "image/png"
		}
		return in
	}
	disputes, files := []int64{}, map[int64][]int64{}
	note := func(raw string) {
		var answer struct {
			ID    int64 `json:"id"`
			Files []struct {
				ID int64 `json:"id"`
			} `json:"attachments"`
		}
		if json.Unmarshal([]byte(raw), &answer) != nil || answer.ID == 0 {
			return
		}
		if !slices.Contains(disputes, answer.ID) {
			disputes = append(disputes, answer.ID)
		}
		files[answer.ID] = nil
		for _, file := range answer.Files {
			files[answer.ID] = append(files[answer.ID], file.ID)
		}
	}
	user := func() int64 { return users[r.Intn(len(users))] }
	for range 40 {
		_, raw := desk.send(user(), "POST /retail/v1/disputes", marshal(complaint()))
		note(raw)
	}
	for at := range 1600 {
		who, id := user(), disputes[r.Intn(len(disputes))]
		one := fmt.Sprintf("/retail/v1/disputes/%d", id)
		switch r.Intn(14) {
		case 0, 1:
			_, raw := desk.send(who, "POST /retail/v1/disputes", marshal(complaint()))
			note(raw)
		case 2, 3:
			query := pick("", "?limit=3", "?limit=5&offset=2", "?limit=x&offset=-1", "?limit=201", "?limit=-1", "?status=open", "?status=resolved&limit=4", "?status=nothing",
				"?booking_id=9000103", "?booking_id=x", "?booking_id=9000199", "?agency_id=9000002", "?agency_id=9000003&status=open", "?agency_id=9000010", "?agency_id=-3", "?agency_id=8999999", "?booking_id=9000108&agency_id=9000003")
			desk.send(who, "GET /retail/v1/disputes"+query, "")
		case 4, 5:
			desk.send(who, "GET "+one, "")
		case 6, 7, 8:
			body := pick("One more thing.", " Müşteri \"iade\" bekliyor <bugün> & yarın \n", strings.Repeat("ö", 5000), strings.Repeat("ö", 5001), "", "  \n", "x")
			in := map[string]any{"body": body}
			if r.Intn(20) == 0 {
				in["from_operations"] = true
			}
			desk.send(who, "POST "+one+"/comments", marshal(in))
		case 9, 10, 11:
			_, raw := desk.send(who, "POST "+one+"/attachments", marshal(evidence()))
			note(raw)
		case 12:
			file := int64(8999999)
			if len(files[id]) > 0 {
				file = files[id][r.Intn(len(files[id]))]
			}
			desk.send(who, fmt.Sprintf("GET %s/attachments/%d", one, file), "")
			if other := disputes[r.Intn(len(disputes))]; other != id {
				desk.send(who, fmt.Sprintf("GET /retail/v1/disputes/%d/attachments/%d", other, file), "")
			}
		case 13:
			// What comes back from the Case of our staff.
			status := pick("open", "in_review", "in_review", "awaiting_agency", "awaiting_agency", "resolved", "rejected")
			before := []string{fmt.Sprintf(`UPDATE own_portal.retail_disputes SET status = '%s', sf_sync_status = 'synced', sf_case_id = '500MADEUP%d', sf_case_number = '%08d', sf_status = 'Made up', sf_attempts = 2, sf_last_error = 'made up', sf_synced_at = now() WHERE id = %d`, status, id, at, id)}
			if r.Intn(2) == 0 {
				before = append(before, fmt.Sprintf(`INSERT INTO own_portal.retail_dispute_messages (dispute_id, author, body, from_operations, sf_comment_id) VALUES (%d, 'ArabiaBeds', 'We ask the hotel <today>.', TRUE, '00a%d')`, id, at))
			}
			desk.send(who, "GET "+one, "", before...)
		}
	}
	for _, path := range []string{"/0", "/x", "/8999999", "/x/attachments/1", fmt.Sprintf("/%d/attachments/x", disputes[0]), fmt.Sprintf("/%d/attachments/0", disputes[0])} {
		desk.send(9000001, "GET /retail/v1/disputes"+path, "")
	}
	for _, path := range []string{"/x/comments", "/8999999/comments", "/0/attachments", "/8999999/attachments"} {
		desk.send(9000001, "POST /retail/v1/disputes"+path, `{"body":"nobody hears this"}`)
	}
	desk.send(9000001, "POST /retail/v1/disputes", "[]")
	desk.write(t, filepath.Join(os.Getenv("RETAIL_CASES_GOLDEN_DIR"), "disputes.jsonl.gz"))
}
