-- What a run has left behind, a line for every row. The times are those of the run, so they are left out.
SELECT line
FROM (
    SELECT jsonb_build_array('proposal', id_a, id_b, score, signals, status, decided_by) AS line
    FROM own_portal.mapping_proposals
    WHERE entity_type = 'room'
    UNION ALL
    SELECT jsonb_build_array('merge', survivor_id, absorbed_id, members_moved, merged_by)
    FROM own_portal.canonical_merges
    WHERE entity_type = 'room'
    UNION ALL
    SELECT jsonb_build_array('room', c.room_id, c.hotel_id, c.primary_source_room_id, c.name,
                             (SELECT jsonb_agg(jsonb_build_array(m.source_room_id, m.method, m.confidence, m.mapped_by)
                                               ORDER BY m.source_room_id COLLATE "C")
                              FROM own_portal.hotel_room_members m
                              WHERE m.room_id = c.room_id))
    FROM own_portal.hotel_rooms c
    WHERE EXISTS (SELECT 1 FROM own_portal.canonical_merges g WHERE g.entity_type = 'room' AND g.survivor_id = c.room_id)
) AS lines
ORDER BY line::text COLLATE "C"
