package server

import (
	"math"
	"net/http/httptest"
	"testing"

	"abeds/internal/model"
)

// TestParityNaN prints what an answer with a price that is not a number becomes.
func TestParityNaN(t *testing.T) {
	rec := httptest.NewRecorder()
	writeJSON(rec, 200, model.TaxLine{Amount: math.NaN()})
	t.Logf("status %d headers %v body %q", rec.Code, rec.Header(), rec.Body.String())
}
