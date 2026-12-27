"""Export Overture Places lodging records of one country to the CSV that
`evidence:import-places` reads.

    python export_lodging.py <release> <country ISO2> <out.csv> [xmin,ymin,xmax,ymax]

Run through export-lodging.sh, which runs it in a throwaway container. The bbox
lets DuckDB skip the files of other regions (the parquet row groups carry bbox
statistics); the country filter then reads addresses[1].country.

Licensing: Overture Places is Apache 2.0 / CDLA Permissive 2.0 per record; the
license column carries the record's own.
"""

import sys

import duckdb

# Rough bounding boxes (xmin, ymin, xmax, ymax) of the markets we resolve.
BBOXES = {
    "SA": (34.4, 16.3, 55.7, 32.2),
    "AE": (51.5, 22.6, 56.4, 26.1),
    "QA": (50.7, 24.4, 51.7, 26.2),
    "BH": (50.3, 25.5, 50.9, 26.4),
    "KW": (46.5, 28.5, 48.5, 30.1),
    "OM": (52.0, 16.6, 59.9, 26.4),
    "JO": (34.9, 29.1, 39.3, 33.4),
    "EG": (24.7, 22.0, 36.9, 31.7),
    "TR": (25.6, 35.8, 44.8, 42.1),
    "ES": (-18.2, 27.6, 4.4, 43.8),
}

# Overture basic_category values a hotel can be; anything else whose taxonomy
# hierarchy names lodging is exported too. (The `categories` column was
# removed in 2026-09; basic_category and taxonomy replace it.)
LODGING = [
    "hotel", "motel", "resort", "hostel", "lodging", "bed_and_breakfast", "guest_house", "inn",
    "private_lodging", "campground", "accommodation", "serviced_apartment", "vacation_rental",
    "holiday_rental_home", "apartment_hotel", "cottage", "cabin", "chalet", "lodge", "ryokan",
]


def main() -> None:
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    release, country, out = sys.argv[1], sys.argv[2].upper(), sys.argv[3]
    if len(sys.argv) > 4:
        xmin, ymin, xmax, ymax = (float(v) for v in sys.argv[4].split(","))
    elif country in BBOXES:
        xmin, ymin, xmax, ymax = BBOXES[country]
    else:
        sys.exit(f"no built-in bbox for {country}: pass xmin,ymin,xmax,ymax")
    if not release.replace("-", "").replace(".", "").isdigit() or len(country) != 2:
        sys.exit("release must look like 2026-11-18.0 and country like SA")

    con = duckdb.connect()
    con.sql("INSTALL httpfs; LOAD httpfs; INSTALL spatial; LOAD spatial; SET s3_region='us-west-2';")
    cats = ", ".join(f"'{c}'" for c in LODGING)
    con.execute(f"""
    COPY (
      SELECT id,
             names.primary AS name,
             array_to_string(list_distinct(map_values(names.common)), '|') AS names,
             basic_category,
             to_json(taxonomy) AS taxonomy,
             confidence,
             array_to_string(phones, '|') AS phones,
             array_to_string(websites, '|') AS websites,
             brand.names.primary AS brand,
             addresses[1].freeform AS address,
             addresses[1].locality AS locality,
             addresses[1].country AS country,
             ST_Y(geometry) AS lat,
             ST_X(geometry) AS lng,
             sources[1].license AS license
      FROM read_parquet('s3://overturemaps-us-west-2/release/{release}/theme=places/type=place/*',
                        hive_partitioning = 1, union_by_name = true)
      WHERE bbox.xmin BETWEEN ? AND ? AND bbox.ymin BETWEEN ? AND ?
        AND addresses[1].country = ?
        AND (basic_category IN ({cats})
             OR list_contains(taxonomy.hierarchy, 'lodging')
             OR list_contains(taxonomy.hierarchy, 'accommodation'))
    ) TO '{out}' (HEADER)
    """, [xmin, xmax, ymin, ymax, country])
    n = con.execute("SELECT count(*) FROM read_csv_auto(?)", [out]).fetchone()[0]
    print(f"{country}: {n} lodging places -> {out}")


if __name__ == "__main__":
    main()
