-- What a run has left behind, a line for every row. The times are those of the run, so they are left out.
SELECT line
FROM (
    SELECT jsonb_build_array('proposal', id_a, id_b, score, signals, status, decided_by) AS line
    FROM own_portal.mapping_proposals
    WHERE entity_type = 'destination'
    UNION ALL
    SELECT jsonb_build_array('merge', survivor_id, absorbed_id, members_moved, merged_by)
    FROM own_portal.canonical_merges
    WHERE entity_type = 'destination'
    UNION ALL
    SELECT jsonb_build_array('member', m.region_id, m.destination_id, m.method, m.confidence, m.mapped_by)
    FROM own_portal.destination_members m
    JOIN own_portal.regions r USING (region_id)
    WHERE r.supplier_id = (SELECT id FROM own_portal.suppliers WHERE code = 'juniper')
    UNION ALL
    SELECT jsonb_build_array('destination', d.destination_id, d.primary_region_id, d.name, d.country_code)
    FROM own_portal.destinations d
    WHERE EXISTS (SELECT 1 FROM own_portal.canonical_merges g WHERE g.entity_type = 'destination' AND g.survivor_id = d.destination_id)
) AS lines
ORDER BY line::text COLLATE "C"
