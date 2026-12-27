-- What our journal says of a booking that an operator made for an agency.
SELECT coalesce(jsonb_agg(to_jsonb(o) - ARRAY['id', 'created_at'] ORDER BY o.id), '[]')::text
FROM own_portal.retail_operator_actions o WHERE retail_booking_id = $1
