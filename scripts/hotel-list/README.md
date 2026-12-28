# The hotel list of a supplier

A supplier sends a file with its hotels, and we want to know which of ours each of them is. `match:hotel-list` answers that
with a workbook. It changes nothing in the database: what to do with the result is decided by the person who reads it.

How it works is told where it happens, in `crates/mapping/src/hotel_list.rs` and the files beside it.

## What the file needs

| value | needed | why |
|---|---|---|
| hotel name | **yes** | the only thing that tells a hotel from a place |
| latitude and longitude | if at all possible | without them a hotel is looked for by its name in its city, and can hardly be accepted without somebody looking |
| the supplier's own id | preferably | the mapping goes by it. Without one the row gets a made-up id such as `row17`, and the `codes` step has nothing to look up |
| city, country | no | the city narrows the search for a hotel without a position; a country of two letters rules out hotels elsewhere |

It is an Excel file, another spreadsheet file, or a text file in UTF-8. Positions may have lost their decimal point: the job
finds that out by itself.

## Settings

Each supplier has a JSON file. `jolly-tur.json` is a complete example.

| key | meaning |
|---|---|
| `supplier` | a short name, which files are called by |
| `input.path` | the file with the list |
| `input.columns` | `name`, and if there are any `external_id`, `lat`, `lon`, `city`, `country`: each is the text of the header, or the position of the column from 0 |
| `input.format` | `csv` or `xlsx`, when the ending of the file does not say it |
| `input.sheet`, `input.has_header`, `input.delimiter` | 1, true and `,` unless you say otherwise |
| `countries` | where the supplier sells, such as `["TR", "CY"]`. Our hotels there are those to choose from. Name the country behind a border as well when it sells near one |
| `code_namespaces`, `code_verify_radius_m` | the numberings of the company catalogue that its ids may belong to, and how close the hotel has to be (500 m) |
| `thresholds` | `algo_min` 62, `accept` 85, `review` 55, `web_review_ceiling` 90 |
| `data.code_hits` | where `export-code-hits.sh` has written its file (`data/<supplier>/code_hits.csv`) |
| `work_dir` | where the job keeps its files (`work/<supplier>`) |
| `display_name`, `notes`, `last_run` | for people; the job does not read them |

Paths count from the folder that the command is started in. A key that nobody knows is refused.

## Running it

```sh
# Once for a country: what the open map knows there. The enrich step is skipped without it.
scripts/overture/export-lodging.sh <release> data/overture TR CY
laravel evidence:import-places data/overture/tr_lodging.csv
laravel evidence:import-places data/overture/cy_lodging.csv

# All steps. The workbook then holds what the algorithm alone thinks.
laravel match:hotel-list suppliers/acme.json

# When the ids of the supplier may be known to the company: only an operator can run this.
scripts/hotel-list/export-code-hits.sh work/acme data/acme/code_hits.csv
laravel match:hotel-list suppliers/acme.json
```

Two steps ask agents, by files:

```sh
# Give each work/acme/arbitration/chunk-NN.txt with llm-arbitration.md to an agent. It writes out/chunk-NN.json. Only then is
# it known what is still uncertain:
laravel match:hotel-list suppliers/acme.json --stage combine,web

# Give each work/acme/web/batch-NN.txt with web-arbitration.md to an agent that can search. Every hotel costs a search. It
# writes out/batch-NN.json. Then:
laravel match:hotel-list suppliers/acme.json --stage finalize
```

Every step can run again alone, and `--file` reads another delivery of the list. A hotel that has an answer is not asked about
again; delete the answer to ask again. Without any answers a hotel is `algo_only`, which is what it says.

## What the numbers do not say

**The confidence is no hit rate.** It says how much it is worth that two or three sources agree, and puts the hotels in an
order: one with 95 deserves more trust than one with 70. Nobody has taken a few hundred of them and counted how many are right,
so do not tell anyone that 90 means "90 % of these are correct".

**A hotel that is not found is mostly one that we do not have.** On the list of the example 803 of 5,862 hotels were not found,
and a check of those found none that we had and had missed. More content raises that share, and other thresholds do not. For the
same reason the shares of two suppliers cannot be compared.

**The web only checks.** It takes wrong hotels away and confirms uncertain ones. In three trials with hotels that were not in
the shortlist it found none of them. So spend its searches on conflicts and on hotels that both opinions agree on with little
confidence, and not on those that nobody has an idea about.

**Not every search may be used.** The terms of Google Places, Brave and Foursquare forbid keeping what they return: keep the id
of the place and our own decision, and nothing else. Those of Gemini Grounding and Exa forbid this use altogether. The open map
(Overture) may be kept, and that is why the `enrich` step uses it.

**Names have to be in Latin letters.** Turkish and accented letters are no problem. Greek, Cyrillic, Arabic and Chinese names
are not turned into Latin ones, so such a list matches badly, and no threshold helps against that.
