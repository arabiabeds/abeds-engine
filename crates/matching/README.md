# matching

Finds which supplier properties are the same hotel, and which of their rooms are the same room.

- Scores are bit-deterministic and held to the Go goldens.
- A merge cannot be undone; the only way back is detaching one member.
- One rule for every supplier: score ≥ 0.95, mutual best, no veto. Everything else waits for an
  operator, whose rejection is final.

Everything here is a pure function. [`mapping`](../mapping/) reads the candidates, writes the proposals and
runs the merges.

## What is here

- **Hotels:** `Scorer` gives a pair its score and names what speaks for it: names, rarity, transliteration,
  chain names, distance, address, phone, codes, photos, outside places, buildings and room lists.
- **What a run does with a pair:** `Shortlist` proposes the pairs of a hotel, `Cluster` asks every other
  property that the two hotels hold, and `HotelPolicy` says which pairs are merged without an operator.
- **Rooms of several suppliers:** `room::RoomDecision` says what a page merges, what it leaves to an operator
  and what it only counts.
- **Rooms of one supplier** that it lists several times: `room::same_names`, `board_variants` and
  `similar_names`.
- **Evidence:** `room_list::parse_rooms` reads a room list as a hint about the building, `find_lodging` finds the
  place on an open map that a property is.

Destinations are not here: they are matched by the hotels that two suppliers both sell, which is a question to the
database. See `crates/mapping/src/destination_run.rs`.

## Bit for bit

The scores are those of Go on **amd64**. On arm64 Go fuses `x*y + z` and gets other last bits, so its
own score golden fails there. `math.rs` ports Go's `ln`, `sin`, `cos` and `atan2`; nothing may use
`mul_add`, and the order of a sum is part of the result.

One difference is deliberate: for two opposite points of the earth Go can get NaN for the distance,
which passes its "within 100 m" tests. Here such a pair is 20,015 km apart.

`tests/goldens` compares every line with [`parity/goldens/matching`](../../parity/goldens/matching/).
