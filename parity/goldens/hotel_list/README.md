# The hotel list of a supplier

What the Go service makes of a list with 1,363 hotels, from the file to the workbook. The market is that of the clone: about
19,000 hotels in Turkey and Cyprus.

| File | What it is |
|---|---|
| `reference.tsv.gz` | 5,862 hotels of a real list, taken over from the Go service. An algorithm and a model have each said which hotel every one of them is, without knowing of each other, and the web has settled 180. It is the only list that anybody has labelled |
| `settings.json` | what the supplier's file looks like |
| `list.csv.gz` | the list: every fifth hotel of the reference, whose positions have lost their decimal points; hotels of the clone under a slightly different name and without a position; and a few broken rows |
| `places.csv.gz`, `code_hits.csv.gz` | made up: what the open map and the company know about them. Some of it is right |
| `answers.json.gz`, `findings.json.gz` | made up: what the two agents have answered. The first one is wrong now and then, and both leave some hotels out |
| `asked.txt.gz` | the hotels that the web was asked about, in their order |
| `01_codes.json.gz`, `02_enrichment.json.gz` | what two of the steps have found, to look at when something differs |
| `workbook.xlsx` | the result |

`crates/mapping/tests/hotel_list.rs` runs our job over the same files and compares every cell of the workbook. It also counts
how often the first choice is the hotel that the reference names, among the hotels that the clone has: 97 of 100. Once somebody
changes how hotels are scored, the comparison with Go ends, and that number is what is left to go by.

`record.sh <copy of the Go repository>` records again. The clone is only read.

The whole reference list gives 6,780 rows, and no difference either. That recording is too large to keep:

```sh
mkdir /tmp/whole && cp settings.json /tmp/whole
HOTEL_LIST_EVERY=1 HOTEL_LIST_GOLDEN_DIR=/tmp/whole ./record.sh <copy of the Go repository>
HOTEL_LIST=/tmp/whole cargo test -p abeds-mapping --test hotel_list -- --ignored
```

What the two do differently on purpose, and how the recording goes around it:

- Go offers hotels without a name, and counts them when it says how rare a word is. The recorder leaves them out.
- Go takes a hotel for confirmed by its number when the web has found any number. The made-up web finds ours or none.
- Go does not see a phone number of the open map that has dots in it. The made-up ones have none.
- Where an id has led to the hotel, Go tells only its id and name. What we tell on top is not compared.
- The questions name a candidate by its hotel id and not by `c1`, so the packets themselves are not compared.
