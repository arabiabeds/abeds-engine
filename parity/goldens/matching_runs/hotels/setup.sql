-- What the clone has nothing of: photos, places and buildings of properties, rejected pairs, and waiting pairs that are good
-- enough to be merged. The evidence is made up from names and positions, so that some properties of two suppliers agree.

CREATE TEMPORARY VIEW coast AS
SELECT property_id, latitude, longitude, ('x' || substr(md5(property_id), 1, 6))::bit(24)::int AS chance,
       lower(split_part(name, ' ', 1) || ' ' || split_part(name, ' ', 2)) || round(latitude, 2) || round(longitude, 2) AS likeness
FROM own_portal.properties
WHERE latitude BETWEEN 27 AND 28.2 AND longitude BETWEEN 33.6 AND 34.6;

-- The last photo of each is one that half the coast has.
INSERT INTO own_portal.property_image_hashes (property_id, url_key, position, url, dhash, status)
SELECT property_id, rpad(md5(property_id || n), 64, '0'), n, 'https://photos.invalid/' || n,
       ('x' || substr(md5(CASE n WHEN 5 THEN (chance % 2)::text ELSE likeness || n END), 1, 16))::bit(64)::bigint,
       CASE (chance + n) % 7 WHEN 0 THEN 'http_error' ELSE 'ok' END
FROM coast, generate_series(1, 5) AS n
WHERE chance % 4 <> 0;

INSERT INTO own_portal.property_places (property_id, source, place_id, rank, status)
SELECT property_id, source, CASE status WHEN 'none' THEN '' ELSE md5(likeness || source || (rank + chance) % 3) END, rank, status
FROM coast,
     unnest(ARRAY['google', 'overture']) AS source,
     generate_series(1, 2) AS rank,
     LATERAL (SELECT (ARRAY['confident', 'confident', 'ambiguous', 'ranked', 'none'])[1 + (chance / 8 + rank) % 5] AS status) AS s
WHERE chance % 3 <> 0;

INSERT INTO own_portal.property_buildings (property_id, source, building_id, method)
SELECT property_id, 'overture', CASE method WHEN 'none' THEN '' ELSE md5(round(latitude, 3)::text || round(longitude, 3)) END, method
FROM coast, LATERAL (SELECT (ARRAY['inside', 'inside', 'nearest', 'none'])[1 + (chance / 64) % 4] AS method) AS m
WHERE chance % 5 <> 0;

UPDATE own_portal.mapping_proposals
SET status = 'rejected', decided_by = 'op', decided_at = now()
WHERE entity_type = 'hotel' AND status = 'pending' AND id % 10 = 3;

-- Of the waiting pairs with a score that is good enough some are held for a reason, and some have a hotel in common.
UPDATE own_portal.mapping_proposals
SET score = 0.95 + (id % 50) / 1000.0,
    signals = signals || (ARRAY['["mutual_best"]', '["mutual_best"]', '["mutual_best", "member_veto"]', '[]'])[1 + (id / 10) % 4]::jsonb
WHERE entity_type = 'hotel' AND status = 'pending' AND id % 10 = 5;

INSERT INTO own_portal.mapping_proposals (entity_type, id_a, id_b, score, signals)
VALUES ('hotel', 'H-gone-1', 'H-gone-2', 0.99, '["mutual_best"]');

-- Pairs that a later look at the queue does not find again: two hotels of one supplier, and two that are nowhere near each
-- other.
INSERT INTO own_portal.mapping_proposals (entity_type, id_a, id_b, score, signals)
SELECT 'hotel', least(a.hotel_id COLLATE "C", b.hotel_id), greatest(a.hotel_id COLLATE "C", b.hotel_id), 0.8, '["cluster"]'
FROM (SELECT hotel_id, row_number() OVER (ORDER BY hotel_id COLLATE "C") AS n
      FROM own_portal.hotel_members WHERE property_id LIKE 'jp:%') a
JOIN (SELECT hotel_id, row_number() OVER (ORDER BY hotel_id COLLATE "C" DESC) AS n
      FROM own_portal.hotel_members WHERE property_id LIKE 'jp:%' OR property_id ~ '^[0-9]+$') b USING (n)
WHERE n <= 20 AND a.hotel_id <> b.hotel_id
ON CONFLICT DO NOTHING;
