"""Export the Overture building footprints around a set of property points to
the CSV that `evidence:import-buildings` reads.

    python export_buildings.py <release> <points.csv> <out.csv> [radius_m]

points.csv has a header and the columns property_id, lat, lng (any other
column is ignored). A building is exported when its bounding box comes within
radius_m (default 300) of a point. Run through export-buildings.sh, which runs
it in a throwaway container.

The points are grouped into clusters (connected 0.05 degree cells). The row
groups' bbox statistics are read once (parquet_metadata), so each cluster's
bounding-box read opens only the files that can hold it and DuckDB skips the
row groups of other regions (the release is spatially sorted). Inside a
cluster a building is kept when its bbox meets a point's buffer, joined on a
0.005 degree grid both sides are exploded onto.

Licensing: Overture buildings are ODbL (OpenStreetMap-derived) or CDLA
Permissive 2.0 per record; the sources column names each record's datasets.
"""

import math
import sys

import duckdb

CLUSTER_DEG = 0.05
GRID_DEG = 0.005
M_PER_DEG = 111_320.0


def clusters(points, pad_deg):
    """Bounding boxes (xmin, ymin, xmax, ymax) of the connected occupied
    CLUSTER_DEG cells, padded by pad_deg."""
    cells = {}
    for _, lat, lng in points:
        cells.setdefault((math.floor(lng / CLUSTER_DEG), math.floor(lat / CLUSTER_DEG)), []).append((lat, lng))
    seen, out = set(), []
    for start in cells:
        if start in seen:
            continue
        stack, members = [start], []
        seen.add(start)
        while stack:
            cx, cy = stack.pop()
            members.extend(cells[(cx, cy)])
            for dx in (-1, 0, 1):
                for dy in (-1, 0, 1):
                    n = (cx + dx, cy + dy)
                    if n in cells and n not in seen:
                        seen.add(n)
                        stack.append(n)
        lats = [p[0] for p in members]
        lngs = [p[1] for p in members]
        lat_pad = pad_deg
        lng_pad = pad_deg / max(math.cos(math.radians(max(abs(min(lats)), abs(max(lats))))), 0.2)
        out.append((min(lngs) - lng_pad, min(lats) - lat_pad, max(lngs) + lng_pad, max(lats) + lat_pad, len(members)))
    return out


def row_group_boxes(con, src):
    """(file, xmin, ymin, xmax, ymax) of every row group, from the footers'
    bbox statistics: read once, so each cluster reads only the files whose row
    groups can hold it instead of every footer of the release again."""
    rows = con.execute(f"""
      SELECT file_name, row_group_id, path_in_schema, stats_min_value, stats_max_value
      FROM parquet_metadata('{src}')
      WHERE path_in_schema IN ('bbox, xmin', 'bbox, xmax', 'bbox, ymin', 'bbox, ymax')
    """).fetchall()
    boxes = {}
    for f, rg, path, lo, hi in rows:
        b = boxes.setdefault((f, rg), {})
        key = path.split(", ")[1]
        b[key] = float(lo) if key.endswith("min") else float(hi)
    return [(f, b["xmin"], b["ymin"], b["xmax"], b["ymax"]) for (f, _), b in boxes.items() if len(b) == 4]


def main() -> None:
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    release, points_csv, out = sys.argv[1], sys.argv[2], sys.argv[3]
    radius = float(sys.argv[4]) if len(sys.argv) > 4 else 300.0
    if not release.replace("-", "").replace(".", "").isdigit():
        sys.exit("release must look like 2026-12-16.0")

    con = duckdb.connect()
    con.sql("INSTALL httpfs; LOAD httpfs; INSTALL spatial; LOAD spatial; SET s3_region='us-west-2';")
    con.sql("SET parquet_metadata_cache = true;")
    con.execute("""
      CREATE TABLE pts AS
      SELECT CAST(property_id AS VARCHAR) AS property_id, CAST(lat AS DOUBLE) AS lat, CAST(lng AS DOUBLE) AS lng
      FROM read_csv_auto(?, header = true)
      WHERE lat IS NOT NULL AND lng IS NOT NULL AND NOT (lat = 0 AND lng = 0)
    """, [points_csv])
    # Each point's buffer as a bbox, exploded onto the grid.
    con.execute(f"""
      CREATE TABLE pbuf AS
      WITH b AS (
        SELECT property_id,
               lng - ? / ({M_PER_DEG} * greatest(cos(radians(lat)), 0.2)) AS xmin,
               lng + ? / ({M_PER_DEG} * greatest(cos(radians(lat)), 0.2)) AS xmax,
               lat - ? / {M_PER_DEG} AS ymin, lat + ? / {M_PER_DEG} AS ymax
        FROM pts)
      SELECT b.*, gx, gy
      FROM b, unnest(range(CAST(floor(xmin / {GRID_DEG}) AS BIGINT), CAST(floor(xmax / {GRID_DEG}) AS BIGINT) + 1)) AS tx(gx),
              unnest(range(CAST(floor(ymin / {GRID_DEG}) AS BIGINT), CAST(floor(ymax / {GRID_DEG}) AS BIGINT) + 1)) AS ty(gy)
    """, [radius, radius, radius, radius])
    points = con.execute("SELECT property_id, lat, lng FROM pts").fetchall()
    boxes = clusters(points, radius / M_PER_DEG)
    print(f"{len(points)} points in {len(boxes)} clusters", flush=True)

    con.sql("""
      CREATE TABLE out_buildings (id VARCHAR PRIMARY KEY, wkt VARCHAR, height DOUBLE, num_floors INTEGER,
                                  name VARCHAR, class VARCHAR, subtype VARCHAR, sources VARCHAR)
    """)
    src = f"s3://overturemaps-us-west-2/release/{release}/theme=buildings/type=building/*"
    groups = row_group_boxes(con, src)
    print(f"{len(groups)} row groups indexed", flush=True)
    for i, (xmin, ymin, xmax, ymax, n) in enumerate(boxes, 1):
        files = sorted({f for f, gx0, gy0, gx1, gy1 in groups if gx1 >= xmin and gx0 <= xmax and gy1 >= ymin and gy0 <= ymax})
        if not files:
            continue
        file_list = "[" + ", ".join("'" + f.replace("'", "''") + "'" for f in files) + "]"
        con.execute(f"""
          INSERT OR IGNORE INTO out_buildings
          WITH cand AS (
            SELECT id, geometry, height, num_floors, names.primary AS name, class, subtype, sources,
                   bbox.xmin AS bxmin, bbox.xmax AS bxmax, bbox.ymin AS bymin, bbox.ymax AS bymax
            FROM read_parquet({file_list}, union_by_name = true)
            WHERE bbox.xmax >= ? AND bbox.xmin <= ? AND bbox.ymax >= ? AND bbox.ymin <= ?),
          cells AS (
            SELECT c.id, gx, gy, c.bxmin, c.bxmax, c.bymin, c.bymax
            FROM cand c,
                 unnest(range(CAST(floor(c.bxmin / {GRID_DEG}) AS BIGINT), CAST(floor(c.bxmax / {GRID_DEG}) AS BIGINT) + 1)) AS tx(gx),
                 unnest(range(CAST(floor(c.bymin / {GRID_DEG}) AS BIGINT), CAST(floor(c.bymax / {GRID_DEG}) AS BIGINT) + 1)) AS ty(gy)),
          hit AS (
            SELECT DISTINCT cells.id
            FROM cells JOIN pbuf p ON p.gx = cells.gx AND p.gy = cells.gy
            WHERE cells.bxmax >= p.xmin AND cells.bxmin <= p.xmax AND cells.bymax >= p.ymin AND cells.bymin <= p.ymax)
          SELECT c.id, ST_AsText(c.geometry), c.height, c.num_floors, c.name, c.class, c.subtype,
                 array_to_string(list_distinct([s.dataset FOR s IN c.sources]), '|')
          FROM cand c JOIN hit USING (id)
        """, [xmin, xmax, ymin, ymax])
        total = con.execute("SELECT count(*) FROM out_buildings").fetchone()[0]
        print(f"cluster {i}/{len(boxes)} ({n} points): {total} buildings so far", flush=True)

    con.execute(f"COPY (SELECT * FROM out_buildings ORDER BY id) TO '{out}' (HEADER)")
    n = con.execute("SELECT count(*) FROM out_buildings").fetchone()[0]
    print(f"{n} buildings -> {out}")


if __name__ == "__main__":
    main()
