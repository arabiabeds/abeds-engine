-- A mapping of its own besides ../operator/setup.sql: 240 pairs of hotels of four suppliers that do not exist, with rooms,
-- 60 pairs of destinations, and what the workbench shows beside them. The queue, the numbers and the jobs of the clone are
-- put aside until ../operator/clean.sql brings them back.
--
-- Pair n is of the hotels H9..(2n-1) and H9..(2n). What a pair is like comes from remainders of n, so that everything
-- happens together with everything else.
CREATE TABLE parity.kept_mapping_proposals AS TABLE own_portal.mapping_proposals;
CREATE TABLE parity.kept_mapping_stats AS TABLE own_portal.mapping_stats;
CREATE TABLE parity.kept_matching_audits AS TABLE own_portal.matching_audits;
CREATE TABLE parity.kept_batch_runs AS TABLE own_portal.batch_runs;
DROP TABLE IF EXISTS parity.made_up_members, parity.made_up_rooms;
DELETE FROM own_portal.mapping_proposals;
DELETE FROM own_portal.mapping_stats;
DELETE FROM own_portal.matching_audits;
DELETE FROM own_portal.batch_runs;

SELECT setval('own_portal.hotel_id_seq', 9000100000), setval('own_portal.room_id_seq', 9000100000),
    setval('own_portal.mapping_proposals_id_seq', 9100000), setval('own_portal.mapping_imports_id_seq', 9100000),
    setval('own_portal.canonical_merges_id_seq', 9100000), setval('own_portal.canonical_splits_id_seq', 9100000);

INSERT INTO own_portal.internal_api_tokens (id, organization_id, display_name, token_hash, scopes)
    OVERRIDING SYSTEM VALUE
    SELECT 9000020 + n, 9000004, name, sha256(convert_to('abeds_int_made-up-' || name, 'UTF8')), scopes::jsonb
    FROM (VALUES (1, 'maps', '["mapping:read","mapping:write"]'), (2, 'reads maps', '["mapping:read"]')) AS tokens (n, name, scopes);
INSERT INTO own_portal.suppliers (id, organization_id, name, code) VALUES
    (9000101, 9000004, 'Parity One', 'parity-one'), (9000102, 9000004, 'Parity Two', 'parity-two'),
    (9000103, 9000004, 'Parity Three', 'parity-three'), (9000104, 9000004, 'Parity without a code', NULL);

-- The cities: one that is there once, one that is there twice, one that an operator renamed, and one without a centre.
INSERT INTO own_portal.regions (region_id, type, name, name_full, country_code, center_latitude, center_longitude) VALUES
    ('parity-city', 'city', 'Parity Makkah', 'Parity Makkah, Made-up Province', 'XP', 21.4, 39.8),
    ('parity-city-north', 'neighborhood', 'Parity Makkah', 'Parity Makkah', 'XP', 21.5, 39.9),
    ('parity-same-1', 'city', 'Parity Same', 'Parity Same', 'XP', 1, 1),
    ('parity-same-2', 'city', 'Parity Same', 'Parity Same', 'XP', 2, 2),
    ('parity-renamed', 'city', 'Parity Old Name', 'Parity Old Name', 'XP', 24.4, 39.6),
    ('parity-bare', 'city', 'Parity Nowhere', 'Parity Nowhere', 'XP', NULL, NULL);
INSERT INTO own_portal.region_overrides (region_id, name, center_latitude, center_longitude, updated_by)
    VALUES ('parity-renamed', 'Parity New Name', 24.5, 39.7, 'setup');

-- The suppliers' hotels. Every pair has one of the first supplier in A and one of the second in B; some hotels have more,
-- and in every ninth pair B has one of the first supplier too, so that the two cannot become one.
CREATE TABLE parity.made_up_members AS
    SELECT n, side, supplier, 'H9' || lpad((2 * n - 2 + side)::text, 9, '0') AS hotel_id,
        'parity-p' || supplier || lpad((10 * n + side)::text, 6, '0') AS property_id,
        CASE supplier WHEN 1 THEN 'P1-' WHEN 2 THEN 'P2-' WHEN 3 THEN 'P3-' ELSE 'P4-' END || n || CASE side WHEN 1 THEN '' ELSE 'b' END AS code
    FROM generate_series(1, 240) n
    CROSS JOIN LATERAL (VALUES (1, 1, TRUE), (2, 2, TRUE), (1, 3, n % 4 = 1), (2, 4, n % 8 = 5), (2, 1, n % 9 = 0), (2, 3, n % 16 = 2)) AS m (side, supplier, there)
    WHERE there;
INSERT INTO own_portal.properties (property_id, supplier_id, supplier_code, name, address_line1, city, postal_code, country_code,
        latitude, longitude, phone, star_rating, rating_value)
    SELECT property_id, 9000100 + supplier, code,
        CASE WHEN n % 23 = 0 AND supplier = 3 THEN '' WHEN side = 1 OR n % 3 = 0 THEN name ELSE 'The ' || lower(name) END,
        CASE WHEN (n + supplier) % 3 > 0 THEN n || ' Made-up Street' END,
        CASE WHEN n % 13 = supplier THEN NULL ELSE (ARRAY['Parity Makkah', 'Parity Same', ' parity makkah ', 'Parity Nowhere', 'Parity New Name', 'Parity Old Name'])[1 + n % 6] END,
        CASE WHEN n % 5 = supplier THEN '0' || n END,
        CASE WHEN n % 19 = 0 THEN NULL ELSE (ARRAY['XP', 'xp', 'XP', 'XQ'])[1 + (n / 6) % 4] END,
        CASE WHEN (n + side) % 6 = 0 THEN NULL WHEN (n + side) % 7 = 0 THEN 0 ELSE 21 + n / 1000.0 + supplier / 10000.0 END,
        CASE WHEN (n + side) % 6 = 0 THEN NULL WHEN (n + side) % 7 = 0 THEN 0 ELSE 39 + n / 1000.0 + (n % 50) * supplier / 100000.0 END,
        CASE WHEN n % 4 = supplier THEN '+966 12 000 00' || n END,
        CASE WHEN (n + supplier) % 3 = 0 THEN (n % 11) / 2.0 END, (ARRAY['4.0', '3', 'unrated', NULL])[1 + n % 4]
    FROM parity.made_up_members
    CROSS JOIN LATERAL (SELECT (ARRAY['Grand Parity Hotel', 'Parity Suites <A> & Co', 'PARITY INN', 'Çeşme Parity Palas', 'فندق مختلق'])[1 + n % 5] || ' ' || n AS name) names;
INSERT INTO own_portal.hotels (hotel_id, primary_property_id, name, city, country_code, latitude, longitude, star_rating, updated_by)
    SELECT DISTINCT ON (hotel_id) hotel_id, property_id, CASE WHEN n % 29 = 0 THEN p.name || ' (corrected)' ELSE p.name END, city, country_code,
        latitude, longitude, own_portal.effective_star(star_rating, rating_value::text), CASE WHEN n % 29 = 0 THEN 'setup' END
    FROM parity.made_up_members JOIN own_portal.properties p USING (property_id)
    ORDER BY hotel_id, property_id DESC;
INSERT INTO own_portal.hotel_members (property_id, hotel_id, method, confidence, mapped_by)
    SELECT property_id, hotel_id, CASE WHEN supplier > 2 THEN 'merge' ELSE 'auto_singleton' END, CASE WHEN supplier > 2 THEN 0.99 END, CASE WHEN supplier > 2 THEN 'setup' END
    FROM parity.made_up_members;

-- Rooms of the first 60 pairs, each a room of its own, and in every fifth pair one that two suppliers share already.
CREATE TABLE parity.made_up_rooms AS
    SELECT n, supplier, side, k, hotel_id, property_id, 'parity-r' || supplier || lpad((100 * n + 10 * side + k)::text, 6, '0') AS source_room_id,
        'R9' || lpad((n * 1000 + side * 100 + supplier * 10 + k)::text, 9, '0') AS room_id,
        code || '-' || k AS code,
        (ARRAY['Deluxe Room, 1 King Bed', 'Deluxe Room, 2 Twin Beds', 'Standard Double Room', 'Family Suite', 'Standard Double Room', 'Royal Suite <Sea> & Co'])[1 + (n + k) % 6] AS first_name,
        (ARRAY['DELUXE ROOM 1 KING BED', 'Deluxe Twin Room', 'Standard Double Room - Breakfast', 'Family Suite', 'Standard Room Double', 'Royal Suite Sea View'])[1 + (n + k) % 6] AS other_name
    FROM parity.made_up_members CROSS JOIN generate_series(1, 4) k
    WHERE n <= 60 AND (n + k) % 11 > 0;
INSERT INTO own_portal.rooms (room_id, property_id, supplier_id, supplier_code, name)
    SELECT source_room_id, property_id, 9000100 + supplier, code, CASE supplier WHEN 1 THEN first_name ELSE other_name END FROM parity.made_up_rooms;
INSERT INTO own_portal.hotel_rooms (room_id, hotel_id, primary_source_room_id, name)
    SELECT m.room_id, m.hotel_id, m.source_room_id, r.name FROM parity.made_up_rooms m JOIN own_portal.rooms r ON r.room_id = m.source_room_id;
INSERT INTO own_portal.hotel_room_members (source_room_id, room_id)
    SELECT source_room_id, room_id FROM parity.made_up_rooms;
UPDATE own_portal.hotel_room_members m SET room_id = first.room_id, method = 'merge', mapped_by = 'setup'
    FROM parity.made_up_rooms other JOIN parity.made_up_rooms first USING (n, side, k)
    WHERE m.source_room_id = other.source_room_id AND other.supplier = 3 AND first.supplier = 1 AND k = 1 AND n % 5 = 0;
DELETE FROM own_portal.hotel_rooms h WHERE room_id LIKE 'R9%' AND NOT EXISTS (SELECT 1 FROM own_portal.hotel_room_members m WHERE m.room_id = h.room_id);

-- A hotel whose id comes before all others, for a run that names no hotel.
INSERT INTO own_portal.properties (property_id, supplier_id, supplier_code, name)
    VALUES ('parity-p1-first', 9000101, 'P1-first', 'Parity First'), ('parity-p2-first', 9000102, 'P2-first', 'Parity First');
INSERT INTO own_portal.hotels (hotel_id, primary_property_id, name) VALUES ('H0000000000', 'parity-p1-first', 'Parity First');
INSERT INTO own_portal.hotel_members (property_id, hotel_id) VALUES ('parity-p1-first', 'H0000000000'), ('parity-p2-first', 'H0000000000');
INSERT INTO own_portal.rooms (room_id, property_id, supplier_id, supplier_code, name) VALUES
    ('parity-r1-first', 'parity-p1-first', 9000101, 'first', 'Superior Room, Sea View'), ('parity-r2-first', 'parity-p2-first', 9000102, 'first', 'Superior Sea View Room');
INSERT INTO own_portal.hotel_rooms (room_id, hotel_id, primary_source_room_id, name) VALUES
    ('R9999999991', 'H0000000000', 'parity-r1-first', 'Superior Room, Sea View'), ('R9999999992', 'H0000000000', 'parity-r2-first', 'Superior Sea View Room');
INSERT INTO own_portal.hotel_room_members (source_room_id, room_id) VALUES ('parity-r1-first', 'R9999999991'), ('parity-r2-first', 'R9999999992');

-- The queue of the hotels.
INSERT INTO own_portal.mapping_proposals (id, entity_type, id_a, id_b, score, signals, status, decided_by, decided_at, created_at)
    OVERRIDING SYSTEM VALUE
    SELECT 9000000 + n, 'hotel', 'H9' || lpad((2 * n - 1)::text, 9, '0'), 'H9' || lpad((2 * n)::text, 9, '0'),
        (ARRAY[1, 0.99123, 0.975, 0.95, 0.94999, 0.9, 0.85, 0.8, 0.7, 0.55, 0.5])[1 + n % 11],
        CASE WHEN n = 200 THEN NULL ELSE (ARRAY['["name_similarity","giata"]', '["external_code"]', '["source_ref","member_veto"]', '["identical_name_close","cluster"]',
            '["name_similarity"]', '["address_corroborated","phone_corroborated"]', '["phone_corroborated","cluster"]', '["conclusive"]', '["unit_conflict","giata"]',
            '["no_coordinates","member_veto","cluster"]', '["mutual_best","conclusive"]', '[]', '["identical_name_close","address_corroborated"]'])[1 + n % 13]::jsonb END,
        status, CASE WHEN status <> 'pending' THEN 'setup' END, CASE WHEN status <> 'pending' THEN '2026-02-01Z'::timestamptz END, '2026-01-01Z'::timestamptz + n * interval '1 hour'
    FROM generate_series(1, 240) n
    CROSS JOIN LATERAL (SELECT CASE WHEN n % 12 > 0 THEN 'pending' ELSE (ARRAY['rejected', 'superseded'])[1 + n / 12 % 2] END AS status) s;
INSERT INTO own_portal.mapping_proposals (id, entity_type, id_a, id_b, score, signals, status, decided_by, decided_at, created_at)
    OVERRIDING SYSTEM VALUE VALUES
    (9000501, 'hotel', 'H9900000001', 'H9900000002', 0.98, '["external_code"]', 'accepted', 'setup', '2026-02-01Z', '2026-01-01Z'),
    (9000502, 'hotel', 'H9900000003', 'H9900000004', 0.96, NULL, 'auto_applied', 'abeds-matching', '2026-02-02Z', '2026-01-01Z'),
    (9000503, 'chain', 'H9000000001', 'H9000000004', 0.96, '[]', 'pending', NULL, NULL, '2026-01-01Z');

-- What the runs found out about four of five pairs.
INSERT INTO own_portal.mapping_proposal_evidence (entity_type, id_a, id_b, leg, source_id, reached, score, rank, margin, rev_rank, rev_margin, mutual,
        member_veto, corroborated, detail, annotated_at)
    SELECT 'hotel', id_a, id_b, (ARRAY['parity-one/parity-two', 'parity-two/parity-one', 'parity-three/parity-two'])[1 + n % 3], CASE n % 2 WHEN 0 THEN id_a ELSE id_b END,
        n % 7 > 0, score, CASE WHEN n % 7 > 0 THEN 1 + n % 3 END, CASE WHEN n % 7 > 0 THEN (n % 17) / 100.0 - 0.03 END,
        CASE WHEN n % 4 > 0 THEN 1 + n % 2 END, CASE WHEN n % 4 > 0 THEN (n % 13) / 50.0 END, n % 7 > 0 AND n % 3 = 0,
        CASE WHEN n % 6 = 4 THEN (ARRAY['distance', 'stars', 'brand'])[1 + n % 3] END, CASE WHEN n % 4 = 1 THEN 1 + n % 3 ELSE 0 END,
        jsonb_build_object('leg', 'made up', 'source_id', CASE n % 2 WHEN 0 THEN id_a ELSE id_b END, 'score', score, 'members', members), '2026-03-01Z'::timestamptz + n * interval '1 minute'
    FROM own_portal.mapping_proposals
    CROSS JOIN LATERAL (SELECT id - 9000000 AS n) pair
    CROSS JOIN LATERAL (
        SELECT jsonb_agg(jsonb_build_object('source_property', s.property_id, 'target_property', t.property_id, 'source_member', 's' || s.supplier || ':' || s.code,
                'target_member', 's' || t.supplier || ':' || t.code, 'anchor', s.supplier <= 2 AND t.supplier <= 2, 'score', round(0.5 + (pair.n % 47) / 100.0 + s.supplier / 1000.0, 3))
            || CASE WHEN pair.n % 3 > 0 THEN jsonb_build_object('distance_m', pair.n * 1.5) ELSE '{}' END
            || CASE WHEN pair.n % 6 = 4 AND t.supplier = 3 THEN '{"veto": "stars"}' ELSE '{}'::jsonb END
            || CASE WHEN pair.n % 4 = 1 THEN '{"corroborated": true}' ELSE '{}'::jsonb END ORDER BY s.supplier + t.supplier, s.supplier) AS members
        FROM parity.made_up_members s JOIN parity.made_up_members t ON t.n = s.n AND s.side = 2 - (pair.n + 1) % 2 AND t.side = 3 - s.side
        WHERE s.n = pair.n) found
    WHERE id <= 9000240 AND n % 5 > 0;

-- The queue of the rooms: two rooms of one hotel, some that a supplier has twice under one name, and some of two hotels.
INSERT INTO own_portal.mapping_proposals (id, entity_type, id_a, id_b, score, signals, status, decided_by, decided_at, created_at)
    OVERRIDING SYSTEM VALUE
    SELECT 9001000 + row_number() OVER (ORDER BY a.room_id, b.room_id), 'room', least(a.room_id, b.room_id), greatest(a.room_id, b.room_id),
        CASE WHEN (a.n + a.k) % 7 = 0 THEN 0 ELSE round(0.8 + ((a.n * 7 + a.k * 3 + b.k) % 20) / 100.0, 5) END,
        CASE WHEN (a.n + a.k) % 7 = 0 THEN '["ambiguous","ambiguous_duplicate"]' ELSE '["name_similarity","bed_type"]' END::jsonb,
        status, CASE WHEN status <> 'pending' THEN 'setup' END, CASE WHEN status <> 'pending' THEN '2026-02-01Z'::timestamptz END, '2026-01-02Z'::timestamptz + a.n * interval '1 hour'
    FROM parity.made_up_rooms a JOIN parity.made_up_rooms b ON b.n = a.n AND (b.hotel_id = a.hotel_id AND a.supplier < b.supplier AND (a.k = b.k OR (a.n + a.k) % 7 = 0 AND b.k = 1)
        OR a.supplier = 1 AND a.side = 1 AND b.side = 2 AND a.k = 2 AND b.k = 2 AND a.n % 10 = 3)
    CROSS JOIN LATERAL (SELECT CASE WHEN (a.n + a.k) % 5 = 0 THEN (ARRAY['rejected', 'superseded'])[1 + a.n % 2] ELSE 'pending' END AS status) s
    WHERE EXISTS (SELECT 1 FROM own_portal.hotel_rooms WHERE room_id = a.room_id) AND EXISTS (SELECT 1 FROM own_portal.hotel_rooms WHERE room_id = b.room_id);

-- 60 zones of the second supplier, each beside a place of the first one. In every tenth pair both are the first one's.
INSERT INTO own_portal.regions (region_id, type, name, name_full, country_code, center_latitude, center_longitude, supplier_id, supplier_code)
    SELECT 'parity-z' || lpad(n::text, 3, '0'), CASE WHEN n % 3 = 0 THEN 'zone' ELSE 'city' END, 'Zone ' || n, CASE WHEN n % 4 > 0 THEN 'Zone ' || n || ', Parity' END, 'XP',
        CASE WHEN n % 5 = 0 THEN 21 + n / 100.0 END, CASE WHEN n % 5 = 0 THEN 39 + n / 100.0 END, CASE WHEN n % 10 = 0 THEN 9000101 ELSE 9000102 END, 'Z-' || n
    FROM generate_series(1, 60) n
    UNION ALL
    SELECT 'parity-t' || lpad(n::text, 3, '0'), 'city', 'Place ' || n, 'Place ' || n || ', Parity', CASE WHEN n % 6 > 0 THEN 'XP' END,
        CASE WHEN n % 2 = 0 THEN 21 + n / 100.0 END, CASE WHEN n % 2 = 0 THEN 39 + n / 100.0 END, 9000101, 'T-' || n
    FROM generate_series(1, 60) n
    UNION ALL
    SELECT 'parity-u' || lpad(n::text, 3, '0'), 'city', 'Spelling ' || n, NULL, 'XP', NULL, NULL, 9000103, 'U-' || n
    FROM generate_series(7, 60, 7) n;
INSERT INTO own_portal.destinations (destination_id, primary_region_id, name, name_full, country_code)
    SELECT 'parity-d-' || substr(region_id, 8), region_id, CASE WHEN name LIKE '%5' THEN 'Corrected ' || name ELSE name END, CASE WHEN name LIKE '%8' THEN NULL ELSE name_full END, country_code
    FROM own_portal.regions WHERE region_id ~ '^parity-[zt]\d';
INSERT INTO own_portal.destination_members (region_id, destination_id)
    SELECT region_id, 'parity-d-' || CASE WHEN region_id LIKE 'parity-u%' THEN 't' || substr(region_id, 9) ELSE substr(region_id, 8) END
    FROM own_portal.regions WHERE region_id ~ '^parity-[ztu]\d';
UPDATE own_portal.destinations SET geometry = ST_Multi(ST_MakeEnvelope(39.7, 21.3, 39.9, 21.5, 4326))::geography WHERE destination_id ~ '^parity-d-[zt]..[37]$';
INSERT INTO own_portal.mapping_proposals (id, entity_type, id_a, id_b, score, signals, status, decided_by, decided_at, created_at)
    OVERRIDING SYSTEM VALUE
    SELECT 9003000 + n, 'destination', 'parity-d-z' || lpad(n::text, 3, '0'), 'parity-d-t' || lpad(n::text, 3, '0'), round(0.7 + (n % 30) / 100.0, 5), '["name","inside"]',
        status, CASE WHEN status <> 'pending' THEN 'setup' END, CASE WHEN status <> 'pending' THEN '2026-02-01Z'::timestamptz END, '2026-01-03Z'::timestamptz + n * interval '1 hour'
    FROM generate_series(1, 60) n
    CROSS JOIN LATERAL (SELECT CASE WHEN n % 9 = 0 THEN (ARRAY['rejected', 'superseded'])[1 + n % 2] ELSE 'pending' END AS status) s;

INSERT INTO own_portal.mapping_stats (id, entity_type, computed_at, threshold, mapped, pending_high, unmatched, suppliers) OVERRIDING SYSTEM VALUE VALUES
    (9000001, 'hotel', '2026-05-01Z', 0.8, 1, 1, 1, '[]'),
    (9000002, 'hotel', '2026-05-02Z', 0.8, 1234, 56, 7890, '[{"code": "parity-one", "name": "Parity One", "total": 100, "mapped": 25, "share": 0.25}, {"code": "", "name": "Parity <without> a code", "total": 3, "mapped": 1, "share": 0.3333333333333333}]');
INSERT INTO own_portal.matching_audits (id, run_at, precision, recall, achievable, merged, agree, disagree, report) OVERRIDING SYSTEM VALUE VALUES
    (9000001, '2026-05-01Z', 0.5, 0.5, 1, 1, 1, 1, '{}'),
    (9000002, '2026-05-02Z', 0.99871, 0.91234, 4321, 4000, 3995, 5, '{"missed": {"buckets": [{"name": "far apart", "count": 3}]}, "note": "<made up> & so on"}');
INSERT INTO own_portal.batch_runs (id, mode, args, dry_run, host, container, image, version, pid, status, started_at, heartbeat_at, finished_at, progress, summary, error, signal)
    OVERRIDING SYSTEM VALUE VALUES
    (9000001, 'match', '["-mode", "match", "-supplier", "parity one", "-match-auto-apply=0.95"]', FALSE, 'made-up-host', '0123456789ab', 'engine:made-up', 'v1', 7, 'running',
        '2026-05-01Z', '2026-05-01Z', NULL, '{"done": 5, "total": 10}', NULL, NULL, NULL),
    (9000002, 'match', '["-mode", "match", "-only", "it''s"]', FALSE, NULL, NULL, NULL, NULL, 0, 'running', '2026-04-01Z', '2026-04-01 01:00:00Z', NULL, NULL, NULL, '', NULL),
    (9000003, 'match', '["-mode", "match", "-match-dry-run", "/work/x.jsonl"]', TRUE, 'made-up-host', NULL, 'engine:made-up', NULL, 8, 'finished', '2026-04-30Z', '2026-04-30 00:59:00Z',
        '2026-04-30 01:00:00.123456Z', NULL, '{"merged": 0, "proposed": [1, 2.5]}', NULL, NULL),
    (9000004, 'map-supplier-file', '["-mode", "map-supplier-file", "-file", "/work/a b.csv"]', FALSE, NULL, NULL, NULL, NULL, NULL, 'finished', '2026-04-29Z', '2026-04-29Z', '2026-04-29 00:00:01Z', NULL, NULL, NULL, NULL),
    (9000005, 'content', '[]', FALSE, NULL, NULL, NULL, NULL, NULL, 'failed', '2026-04-28Z', '2026-04-28 00:10:00Z', '2026-04-28 00:10:05Z', NULL, NULL, 'made up: <broken> pipe', 'SIGTERM'),
    (9000006, 'match', '["-mode", "match", "--match-dry-run=/work/y.jsonl", ""]', FALSE, NULL, NULL, NULL, NULL, NULL, 'finished', '2026-04-27Z', '2026-04-27Z', '2026-04-27 02:00:00Z', NULL, NULL, NULL, NULL),
    -- Whose hotels have come in, and which of them a run has seen since. Two of these are no reason to wait for a run.
    (9000007, 'sync-iol-content', '["-mode", "sync-iol-content"]', FALSE, NULL, NULL, NULL, NULL, NULL, 'finished', '2026-04-27 03:00:00Z', '2026-04-27 04:00:00Z', '2026-04-27 04:00:00Z', NULL,
        '{"iOL content sync completed": {"supplier": "iol", "reached_end": true, "hotels": 300}}', NULL, NULL),
    (9000008, 'sync-juniper-content', '["-mode", "sync-juniper-content", "-juniper-codes", "1,2"]', FALSE, NULL, NULL, NULL, NULL, NULL, 'finished', '2026-04-27 02:50:00Z', '2026-04-27 04:00:00Z',
        '2026-04-27 04:00:00Z', NULL, NULL, NULL, NULL),
    (9000009, 'sync-hyperguest-content', '[]', FALSE, NULL, NULL, NULL, NULL, NULL, 'finished', '2026-04-27 02:40:00Z', '2026-04-27 04:00:00Z', '2026-04-27 04:00:00Z', NULL,
        '{"HyperGuest content sync completed": {"reached_end": false}, "made up": 5}', NULL, NULL),
    (9000010, 'match', '["-mode", "match", "-match-supplier", "parity-one"]', FALSE, NULL, NULL, NULL, NULL, NULL, 'finished', '2026-04-27 05:00:00Z', '2026-04-27 06:00:00Z', '2026-04-27 06:00:00Z', NULL,
        '{"Matching run complete": {"legs": "parity-one/expedia,parity-one/juniper,parity-one/hyperguest,parity-one/iol,parity-one/juniper_uat"}}', NULL, NULL);
DROP TABLE parity.made_up_members, parity.made_up_rooms;
