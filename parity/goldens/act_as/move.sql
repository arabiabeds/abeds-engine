-- The suppliers of the clone belong to its first organization, so whoever searches has to work there. It comes after the
-- lists of ../act_as, which would name the clients and agencies of that organization.
UPDATE own_portal.retail_agencies SET organization_id = 1 WHERE id >= 9000000 AND organization_id = 9000004;
UPDATE own_portal.clients SET organization_id = 1 WHERE id >= 9000000 AND organization_id = 9000004;
UPDATE own_portal.portal_users SET organization_id = 1 WHERE id >= 9000000 AND organization_id = 9000004;
UPDATE own_portal.internal_api_tokens SET organization_id = 1 WHERE id >= 9000000 AND organization_id = 9000004;
