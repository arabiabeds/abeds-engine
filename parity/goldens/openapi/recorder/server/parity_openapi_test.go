package server

// The OpenAPI document as a partner gets it.

import (
	"compress/gzip"
	"os"
	"path/filepath"
	"testing"
)

func TestParityOpenAPI(t *testing.T) {
	whole, err := os.ReadFile(filepath.Join("../..", openAPIPath))
	if err != nil {
		t.Fatal(err)
	}
	part, err := ClientOpenAPI(whole)
	if err != nil {
		t.Fatal(err)
	}
	file, err := os.Create(filepath.Join(os.Getenv("OPENAPI_GOLDEN_DIR"), "partners.json.gz"))
	if err != nil {
		t.Fatal(err)
	}
	zip, _ := gzip.NewWriterLevel(file, gzip.BestCompression)
	if _, err := zip.Write(part); err != nil {
		t.Fatal(err)
	}
	if err := zip.Close(); err != nil {
		t.Fatal(err)
	}
	if err := file.Close(); err != nil {
		t.Fatal(err)
	}
	t.Logf("%d of %d bytes", len(part), len(whole))
}
