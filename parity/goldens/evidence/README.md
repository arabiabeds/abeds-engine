# What tells that two properties are one hotel

What the Go service finds out about 1,813 properties: the building that each stands in, the place on a map that it is, and
the numbers of its photos. Most of the properties are hotels of the clone. The buildings and the places around them are made
up, and so are the photos.

| File | What it is |
|---|---|
| `properties.sql`, `properties.jsonl.gz` | the properties. 41 of them bring the list of their photos along. 66 are made up: at the equator, in the far north, nowhere, or with the photos below |
| `setup.sql` | puts them into an empty database, each in a hotel of its own, and lets some of them wait in pairs |
| `buildings.csv.gz` | an export of the open map: buildings around a property, beside it, in the yard of another one, or without an outline |
| `places.sql`, `places.csv.gz` | the other export: what another supplier sells around the properties, written down a little differently |
| `asked.txt`, `google.jsonl.gz` | the properties that Google is asked for, and what the made-up Google was asked and has answered |
| `photos` | JPEG and PNG files of all kinds, one that is broken and one that is none. No other photo can be downloaded |
| `rows.sql`, `rows.jsonl.gz` | what the jobs have left in the five tables |

`tests/evidence.rs` starts our jobs over the same files and compares the rows. The numbers of the photos are the same bit by
bit. Go rounds distances and scores, and takes the earth for a ball, so those may be apart by a little.

`record.sh <copy of the Go repository>` records again, in a database of its own that it drops afterwards. The clone is only
read. The photos in `photos` stay when they are there.

What the two do differently on purpose does not show in the recording:

- Go looks for the places of a property again only after a year, also when there is a new export.
- Go never asks again for a photo that did not come once.
- Go keeps the caption of a photo only for Expedia, and puts the photos of the house first only there.
