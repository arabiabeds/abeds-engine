-- What a run has left behind, a line for every row. The times are those of the run, so they are left out.
SELECT line
FROM (
    SELECT jsonb_build_array('proposal', id_a, id_b, score, signals, status, decided_by) AS line
    FROM own_portal.mapping_proposals
    WHERE entity_type = 'hotel'
    UNION ALL
    SELECT jsonb_build_array('evidence', to_jsonb(e) - ARRAY['entity_type', 'run_id', 'annotated_at'])
    FROM own_portal.mapping_proposal_evidence e
    UNION ALL
    SELECT jsonb_build_array('merge', survivor_id, absorbed_id, members_moved, merged_by)
    FROM own_portal.canonical_merges
    WHERE entity_type = 'hotel'
    UNION ALL
    SELECT jsonb_build_array('member', m.property_id, m.hotel_id, m.method, m.confidence, m.mapped_by)
    FROM own_portal.hotel_members m
    WHERE EXISTS (SELECT 1 FROM own_portal.canonical_merges g WHERE g.entity_type = 'hotel' AND g.survivor_id = m.hotel_id)
) AS lines
ORDER BY line::text COLLATE "C"
