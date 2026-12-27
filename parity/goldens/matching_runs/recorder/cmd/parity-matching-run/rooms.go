package main

import (
	"context"
	"slices"

	"abeds/internal/db"
	"abeds/internal/matching"
)

// The suppliers of the folds inside one supplier, as the command line of the Go service has them.
var (
	byRateCode = []string{"hyperguest"}
	identical  = []string{"expedia"}
	byName     = []string{"juniper"}
	byBoard    = []string{matching.DefaultBoardFoldSuppliers}
)

const page = 5000

// group is a line about rooms of one supplier that are the same one.
type group struct {
	Kind       string   `json:"kind"`
	HotelID    string   `json:"hotel_id"`
	PropertyID string   `json:"property_id"`
	Name       string   `json:"name"`
	RoomIDs    []string `json:"room_ids"`
}

// pair is a line about two rooms that may be the same one.
type pair struct {
	Kind string `json:"kind"`
	matching.RoomDecision
}

// rooms does what the command does: first the rooms that one supplier lists several times, then those of several suppliers.
func rooms(ctx context.Context, repository *db.Repository, _ []string, tell func(any)) (any, error) {
	dry := tell != nil
	counted := map[string]any{}
	families := matching.RoomFamilyOptions{DryRun: dry}
	families.Suppliers = byRateCode
	result, err := matching.RunRateCodeRooms(ctx, repository, families)
	check(err)
	counted["rate_code"] = result
	families.Suppliers = identical
	result, err = matching.RunIdenticalRooms(ctx, repository, families)
	check(err)
	counted["identical"] = result

	folds := matching.IntraRoomOptions{Suppliers: byName, DryRun: dry}
	board := matching.IntraRoomOptions{Suppliers: byBoard, DryRun: dry, BoardVariants: true}
	if dry {
		tellFamilies(ctx, "rate_code_group", byRateCode, repository.RateCodeRoomFamiliesPage, tell)
		tellFamilies(ctx, "identical_group", identical, repository.IdenticalRoomFamiliesPage, tell)
		board.OnGroup = func(g matching.IntraRoomGroup) { tell(line("board_group", g)) }
	}
	counted["by_name"], err = matching.RunIntraRooms(ctx, repository, folds)
	check(err)
	if dry {
		tellNames(ctx, repository, tell)
	}
	counted["by_board"], err = matching.RunIntraRooms(ctx, repository, board)
	check(err)

	options := matching.RoomRunOptions{AutoApplyThreshold: matching.AutoApplyDefault, DryRun: dry}
	if dry {
		options.OnDecision = func(d matching.RoomDecision) { tell(pair{"room_proposal", d}) }
	}
	counted["across"], err = matching.RunRooms(ctx, repository, options)
	return counted, err
}

func line(kind string, g matching.IntraRoomGroup) group {
	return group{kind, g.CanonicalHotelID, g.PropertyID, g.NormalizedName, g.RoomIDs}
}

type families func(context.Context, []string, string, int) ([]db.RoomFamily, string, int, error)

func tellFamilies(ctx context.Context, kind string, suppliers []string, next families, tell func(any)) {
	for after := ""; ; {
		found, last, swept, err := next(ctx, suppliers, after, page)
		check(err)
		if swept == 0 {
			return
		}
		for _, f := range found {
			tell(group{kind, f.CanonicalHotelID, f.PropertyID, f.Key, f.RoomIDs})
		}
		after = last
	}
}

// tellNames tells about the rooms with one name and about the pairs with similar names, hotel by hotel of the supplier. The
// Go service only counts the pairs.
func tellNames(ctx context.Context, repository *db.Repository, tell func(any)) {
	for after := ""; ; {
		rows, err := repository.IntraSupplierRoomCandidatesPage(ctx, byName, after, page)
		check(err)
		if len(rows) == 0 {
			return
		}
		after = rows[len(rows)-1].PropertyID
		for len(rows) > 0 {
			end := slices.IndexFunc(rows, func(r db.RoomProposalCandidate) bool { return r.PropertyID != rows[0].PropertyID })
			if end < 0 {
				end = len(rows)
			}
			tellNamesOf(rows[:end], tell)
			rows = rows[end:]
		}
	}
}

func tellNamesOf(rows []db.RoomProposalCandidate, tell func(any)) {
	candidates := make([]matching.RoomProposalCandidate, len(rows))
	for i, r := range rows {
		candidates[i] = matching.RoomProposalCandidate{
			CanonicalHotelID: r.CanonicalHotelID,
			CanonicalRoomID:  r.CanonicalRoomID,
			SourceRoomID:     r.SourceRoomID,
			PropertyID:       r.PropertyID,
			SupplierCode:     r.SupplierCode,
			Name:             r.Name,
		}
	}
	groups, similar := matching.ProposeIntraSupplierRooms(candidates)
	for _, g := range groups {
		tell(line("name_group", g))
	}
	for _, p := range similar {
		auto := p.Score >= matching.IntraSimilarAutoApply
		tell(pair{"room_proposal", matching.RoomDecision{
			Class: matching.RoomClassSimilar, HotelID: p.CanonicalHotelID, IDA: p.IDA, IDB: p.IDB,
			SupplierA: p.SupplierA, SupplierB: p.SupplierB, NameA: p.NameA, NameB: p.NameB,
			Score: p.Score, Signals: p.Signals, Auto: auto, Applied: auto, SameSupplier: true}})
	}
}
