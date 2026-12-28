// Writes down what a job of the Go matching does with the catalogue of a database: first on paper, then for real.
//
//	go run ./cmd/parity-matching-run <job> <directory to write into> [<file with a query for the hotels to look at>]
package main

import (
	"compress/gzip"
	"context"
	"encoding/json"
	"log"
	"os"
	"path/filepath"

	"abeds/internal/db"
	"abeds/internal/matching"

	"github.com/jackc/pgx/v5"
)

// A job runs once and returns what it has counted. When somebody wants to be told what it decides, it only decides.
type job func(ctx context.Context, repository *db.Repository, among []string, tell func(any)) (any, error)

var jobs = map[string]job{"hotels": hotels, "destinations": destinations, "rooms": rooms}

func main() {
	ctx := context.Background()
	dsn := os.Getenv("MATCHING_RUN_DSN")
	settings := db.DefaultPoolSettings()
	settings.MaxConns, settings.MinConns = 6, 1
	settings.StatementTimeoutMS = db.BatchStatementTimeoutMS
	database, err := db.ConnectWithSettings(ctx, dsn, settings)
	check(err)
	defer database.Close()
	conn, err := pgx.Connect(ctx, dsn)
	check(err)

	run := jobs[os.Args[1]]
	var among []string
	if len(os.Args) > 3 {
		among = lines[string](ctx, conn, os.Args[3])
	}
	counted := map[string]any{}
	if os.Args[1] == "hotels" {
		waiting := create("waiting.jsonl.gz")
		counted["waiting"], err = annotate(ctx, database.Repository(), waiting.write)
		check(err)
		waiting.close()
	}
	decisions := create("decisions.jsonl.gz")
	counted["dry"], err = run(ctx, database.Repository(), among, decisions.write)
	check(err)
	decisions.close()

	counted["real"], err = run(ctx, database.Repository(), among, nil)
	check(err)
	rows := create("rows.jsonl.gz")
	for _, line := range lines[json.RawMessage](ctx, conn, "rows.sql") {
		rows.write(line)
	}
	rows.close()

	text, err := json.MarshalIndent(counted, "", "  ")
	check(err)
	check(os.WriteFile(path("counted.json"), append(text, '\n'), 0o644))
}

func hotels(ctx context.Context, repository *db.Repository, among []string, tell func(any)) (any, error) {
	options := matching.RunOptions{
		Threshold:          0.75,
		AutoApplyThreshold: matching.AutoApplyDefault,
		Limit:              matching.FullSweepLimit,
		RequireMutual:      true,
		Annotate:           true,
		LookupWorkers:      4,
		SourceHotelIDs:     among,
	}
	if tell != nil {
		options.DryRun, options.OnDecision = true, func(d matching.Decision) { tell(d) }
	}
	return matching.NewRunner(repository, matching.DefaultWeights()).RunUntilSettled(ctx, options)
}

// annotate tells what is written beside the waiting pairs when somebody looks at them again. It changes nothing.
func annotate(ctx context.Context, repository *db.Repository, tell func(any)) (any, error) {
	return matching.NewRunner(repository, matching.DefaultWeights()).AnnotatePending(ctx, matching.AnnotateOptions{
		LookupWorkers: 4,
		DryRun:        true,
		OnEvidence:    func(e matching.Evidence) { tell(e) },
	})
}

func destinations(ctx context.Context, repository *db.Repository, _ []string, tell func(any)) (any, error) {
	options := matching.DestinationRunOptions{AutoApplyThreshold: matching.AutoApplyDefault}
	if tell != nil {
		options.DryRun, options.Emit = true, func(d matching.DestinationDecision) { tell(d) }
	}
	return matching.RunDestinations(ctx, repository, options)
}

func path(name string) string { return filepath.Join(os.Args[2], name) }

// lines runs a query from the folder of the job and returns its only column.
func lines[T any](ctx context.Context, conn *pgx.Conn, file string) []T {
	query, err := os.ReadFile(filepath.Join(os.Getenv("MATCHING_RUN_QUERIES"), file))
	check(err)
	rows, err := conn.Query(ctx, string(query))
	check(err)
	all, err := pgx.CollectRows(rows, pgx.RowTo[T])
	check(err)
	return all
}

type recording struct {
	file *os.File
	zip  *gzip.Writer
	json *json.Encoder
}

func create(name string) recording {
	file, err := os.Create(path(name))
	check(err)
	zip := gzip.NewWriter(file)
	lines := json.NewEncoder(zip)
	lines.SetEscapeHTML(false)
	return recording{file, zip, lines}
}

func (r recording) write(line any) { check(r.json.Encode(line)) }

func (r recording) close() {
	check(r.zip.Close())
	check(r.file.Close())
}

func check(err error) {
	if err != nil {
		log.Fatal(err)
	}
}
