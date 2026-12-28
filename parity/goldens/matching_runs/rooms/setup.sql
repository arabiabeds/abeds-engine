-- The rooms of some hotels as they were before the first run: every room of a supplier is a room of ours by itself. Expedia
-- has few rooms that are the same in everything, so all of them are taken apart.
CREATE TEMPORARY TABLE apart AS
SELECT source_room_id, hotel_id, name, 'R9' || lpad(row_number() OVER (ORDER BY source_room_id COLLATE "C")::text, 9, '0') AS room_id
FROM (
    SELECT m.source_room_id, c.hotel_id, r.name, row_number() OVER (PARTITION BY m.room_id ORDER BY m.source_room_id COLLATE "C") AS place
    FROM own_portal.hotel_room_members m
    JOIN own_portal.hotel_rooms c ON c.room_id = m.room_id
    JOIN own_portal.rooms r ON r.room_id = m.source_room_id
    JOIN own_portal.properties p ON p.property_id = r.property_id
    JOIN own_portal.suppliers s ON s.id = p.supplier_id
    WHERE ('x' || substr(md5(c.hotel_id), 1, 6))::bit(24)::int % 12 = 0 OR s.code = 'expedia'
) AS members
WHERE place > 1;
INSERT INTO own_portal.hotel_rooms (room_id, hotel_id, primary_source_room_id, name)
SELECT room_id, hotel_id, source_room_id, name FROM apart;
UPDATE own_portal.hotel_room_members m
SET room_id = a.room_id, method = 'auto_singleton', mapped_by = NULL
FROM apart a
WHERE a.source_room_id = m.source_room_id;

-- What operators have said no to, and a pair that nobody can decide about any more.
UPDATE own_portal.mapping_proposals
SET status = 'rejected', decided_by = 'op', decided_at = now()
WHERE entity_type = 'room' AND status = 'pending' AND id % 10 = 3;
INSERT INTO own_portal.mapping_proposals (entity_type, id_a, id_b, score, signals)
VALUES ('room', 'R-gone-1', 'R-gone-2', 0.8, '["similar_name"]');

-- The journal of the merges starts anew, so that it holds those of the run only.
DELETE FROM own_portal.canonical_merges WHERE entity_type = 'room';
