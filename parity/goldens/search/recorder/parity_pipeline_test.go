package search

import (
	"encoding/json"
	"fmt"
	"os"
	"slices"
	"strings"
	"testing"
	"time"

	"abeds/internal/model"
)

// TestParityPipeline records whole searches: the rules, the place, the suppliers and the page. Every
// case is one search, or a kept one and the requests that follow it.
func TestParityPipeline(t *testing.T) {
	dsn := os.Getenv("CATALOGUE_DSN")
	if dsn == "" {
		t.Skip("CATALOGUE_DSN is not set")
	}
	if !strings.Contains(dsn, "@127.0.0.1:5435/abeds_catalogue") {
		t.Fatal("this runs on the clone in the test container and nowhere else")
	}
	out := goldenFile(t, "pipeline.jsonl.gz")
	p := newPipeline(t, dsn)
	r := p.rand
	write(t, out, map[string]any{"today": time.Now().UTC().Format(DateLayout)})

	tenants := []string{"portal:op", "portal:op", "portal:op", "portal:op", "portal:op", "portal:op", "portal:op", "portal:op",
		"key-free", "key-free", "key-some", "key-some", "key-unknown", "key-unknown", "key-nothing", "retail:999999"}
	tenants = append(tenants, p.texts("SELECT 'retail:' || id FROM own_portal.retail_agencies ORDER BY id")...)

	cases, answers, refused, empty := 0, 0, map[string]int{}, 0
	places := p.places()
	r.Shuffle(len(places), func(i, j int) { places[i], places[j] = places[j], places[i] })
	for i, place := range places {
		request := copied(place)
		checkin := time.Date(2027, 6, 1+r.Intn(20), 0, 0, 0, 0, time.UTC)
		request["checkin"], request["checkout"] = checkin.Format(DateLayout), checkin.AddDate(0, 0, 1+r.Intn(4)).Format(DateLayout)
		if i == 0 {
			request["checkin"], request["checkout"] = "2020-01-01", "2020-01-03"
		}
		p.vary(request)

		tenant, organization := pick(r, tenants...), int64(pick(r, 0, 1, 1, 1, 1))
		if r.Intn(30) == 0 {
			organization = 400
		}
		reader := "partner"
		if strings.HasPrefix(tenant, "portal:") {
			reader = pick(r, "operator", "operator", "viewer")
		}
		keeps := reader != "partner" && r.Intn(3) == 0
		steps, run := []any{}, ""
		for n := 0; n == 0 || (keeps && n < 4); n++ {
			if n > 0 {
				request = copied(request)
				p.turn(request)
				if n == 3 {
					request["nationality"] = "FR"
				}
			}
			body, err := json.Marshal(request)
			p.must(err)
			step := map[string]any{"request": string(body)}
			steps = append(steps, step)
			req, aerr := ParseJSON(body)
			if aerr != nil {
				step["refusal"] = aerr
				break
			}
			// What the handlers do before they search.
			req.TenantID, req.OrganizationID = tenant, organization
			req.HoldRun, req.ReuseRunID = keeps, run
			req.CanViewSuppliers = reader == "operator"
			if reader != "operator" {
				req.Filters.Suppliers = nil
			}
			asked := req.ShowBestRateOnly
			if reader == "partner" {
				req.ShowBestRateOnly = true
			}
			if req.Currency == "" && organization != 0 {
				req.Currency = p.texts(fmt.Sprintf("SELECT default_currency FROM own_portal.organizations WHERE id = %d", organization))[0]
			}
			res, aerr := p.search.Search(p.ctx, req)
			if aerr != nil {
				step["refusal"] = aerr
				refused[aerr.Message]++
				break
			}
			if asked || reader != "operator" {
				StripSupplierVisibility(res)
				res.SupplierTimings = nil
			}
			if reader == "partner" {
				UseOfferHandles(res)
				HideMemberProperties(res)
			}
			if res.SearchRun != nil {
				run = res.SearchRun.ID
				step["reused"] = res.SearchRun.Reused
				res.SearchRun = nil
			}
			res.ExecutionTimeMS, res.Timings = 0, model.SearchTimings{}
			for i := range res.SupplierTimings {
				res.SupplierTimings[i].DurationMS = 0
			}
			// The suppliers answer side by side, so the order is that of the moment.
			slices.SortFunc(res.SupplierTimings, func(a, b model.SupplierTiming) int {
				return strings.Compare(a.Supplier+a.Error, b.Supplier+b.Error)
			})
			step["answer"] = res
			answers++
			if res.TotalMatched == 0 {
				empty++
			}
		}
		write(t, out, map[string]any{"tenant": tenant, "organization_id": organization, "reader": reader, "keeps": keeps, "steps": steps})
		cases++
	}
	t.Logf("%d cases, %d answers, %d of them empty, refused: %v", cases, answers, empty, refused)
}
