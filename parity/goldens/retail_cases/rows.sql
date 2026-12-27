-- What is known here of the Cases after a round. Of an error only that there was one.
SELECT json_build_object(
    'disputes', (SELECT coalesce(json_agg(json_build_array(id, status, sf_sync_status, sf_case_id, sf_case_number, sf_status, sf_attempts, sf_last_error IS NOT NULL,
        CASE WHEN sf_attempts > 0 AND sf_case_id IS NULL AND sf_next_attempt_at > updated_at THEN round(extract(epoch FROM sf_next_attempt_at - updated_at) / 60) END) ORDER BY id), '[]') FROM own_portal.retail_disputes WHERE agency_id >= 9000000),
    'tickets', (SELECT coalesce(json_agg(json_build_array(id, status, sf_sync_status, sf_case_id, sf_case_number, sf_status, sf_attempts, sf_last_error IS NOT NULL,
        CASE WHEN sf_attempts > 0 AND sf_case_id IS NULL AND sf_next_attempt_at > updated_at THEN round(extract(epoch FROM sf_next_attempt_at - updated_at) / 60) END) ORDER BY id), '[]') FROM own_portal.retail_support_tickets WHERE agency_id >= 9000000),
    'comments', (SELECT coalesce(json_agg(json_build_array(m.dispute_id, author, body, from_operations, sf_comment_id, CASE WHEN from_operations THEN m.created_at AT TIME ZONE 'UTC' END) ORDER BY m.dispute_id, body, sf_comment_id), '[]') FROM own_portal.retail_dispute_messages m WHERE dispute_id >= 9000000),
    'replies', (SELECT coalesce(json_agg(json_build_array(m.ticket_id, author, body, from_operations, sf_comment_id, CASE WHEN from_operations THEN m.created_at AT TIME ZONE 'UTC' END) ORDER BY m.ticket_id, body, sf_comment_id), '[]') FROM own_portal.retail_support_ticket_messages m WHERE ticket_id >= 9000000),
    'files', (SELECT coalesce(json_agg(json_build_array(dispute_id, filename, sf_content_version_id) ORDER BY id), '[]') FROM own_portal.retail_dispute_attachments WHERE dispute_id >= 9000000))::text
