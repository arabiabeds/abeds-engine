-- The made-up agencies that pay by card, with somebody of every role. Agency 9000003 belongs to 9000002, and that one to
-- 9000001. Agency 9000010 has nothing to do with them. They have nearly no credit, because a card needs none.
UPDATE own_portal.retail_settings SET value = '24' WHERE key = 'cancel_buffer_hours';
UPDATE own_portal.retail_settings SET value = '12.5' WHERE key = 'default_markup_percent';
UPDATE own_portal.retail_settings SET value = '8000' WHERE key = 'search_stage_timeouts_ms';
INSERT INTO own_portal.retail_agencies (id, organization_id, parent_id, name, default_language, default_currency, status,
        commission_percent, credit_currency, credit_limit, card_commission_mode, created_by)
    OVERRIDING SYSTEM VALUE VALUES
    (9000001, 1, NULL, 'Root <A> & Co', 'en', 'USD', 'active', NULL, 'USD', 10, 'invoice_refund', 'setup'),
    (9000002, 1, 9000001, 'Çınar Turizm', 'tr', 'TRY', 'active', 4, 'TRY', 10, 'deduct_at_payment', 'setup'),
    (9000003, 1, 9000002, 'Third', 'en', 'SAR', 'active', 0, 'EUR', 10, 'invoice_refund', 'setup'),
    (9000010, 1, NULL, 'Other Root', 'en', 'EUR', 'active', 7.25, 'SAR', 10, 'deduct_at_payment', 'setup');
INSERT INTO own_portal.retail_agency_closure (ancestor_id, descendant_id, depth) VALUES
    (9000001, 9000001, 0), (9000002, 9000002, 0), (9000003, 9000003, 0), (9000010, 9000010, 0),
    (9000001, 9000002, 1), (9000002, 9000003, 1), (9000001, 9000003, 2);
INSERT INTO own_portal.retail_users (id, agency_id, email, full_name, password_hash, role, status, created_by)
    OVERRIDING SYSTEM VALUE
    SELECT 9000000 + n, agency, 'user' || n || '@parity.example', 'Jane Doe ' || n, 'pbkdf2-sha256$1$AA$AA', role, 'active', 'setup'
    FROM (VALUES (1, 9000001, 'admin'), (2, 9000002, 'sales_agent'), (3, 9000003, 'admin'), (4, 9000010, 'admin'),
                 (5, 9000002, 'operations'), (6, 9000001, 'accounting'), (7, 9000003, 'viewer')) AS users (n, agency, role);
INSERT INTO own_portal.supplier_access_rules (organization_id, retail_agency_id, supplier_codes, updated_by) VALUES
    (1, 9000001, '{expedia,juniper,hyperguest,iol}', 'setup'), (1, 9000010, '{juniper,iol}', 'setup');
