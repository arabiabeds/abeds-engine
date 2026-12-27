-- Whom an operator can search as besides those of ../operator/setup.sql, and who cannot buy: their key does not work, they
-- are suspended or somebody above them is, or nobody of them may book on credit. Then which suppliers they have.
INSERT INTO own_portal.clients (id, organization_id, name, api_key, credit_limit_usd, status) OVERRIDING SYSTEM VALUE
    VALUES (9000011, 9000004, 'çınar turizm', 'parity-free-1', NULL, 'active'),
        (9000012, 9000004, 'Client whose key is unknown', 'parity-unknown', NULL, 'active'),
        (9000013, 9000004, 'Suspended with a key', 'parity-free-2', NULL, 'suspended'),
        (9000014, 9000004, 'İzmir & <Sons>', 'parity-free-3', NULL, 'active');
INSERT INTO own_portal.retail_agencies (id, organization_id, parent_id, name, default_language, default_currency, status,
        commission_percent, credit_currency, credit_limit, card_commission_mode, country_code, created_by)
    OVERRIDING SYSTEM VALUE VALUES
    (9000033, 9000004, 9000032, 'Below the suspended', 'en', 'USD', 'active', 3, 'USD', 5000, 'invoice_refund', 'AE', 'setup'),
    (9000034, 9000004, 9000031, '100% of _nothing_\', 'en', 'EUR', 'active', 2.5, 'EUR', 5000, 'invoice_refund', 'DE', 'setup');
INSERT INTO own_portal.retail_agency_closure (ancestor_id, descendant_id, depth) VALUES
    (9000033, 9000033, 0), (9000032, 9000033, 1), (9000034, 9000034, 0), (9000031, 9000034, 1);
INSERT INTO own_portal.retail_users (id, agency_id, email, full_name, password_hash, role, status, created_by)
    OVERRIDING SYSTEM VALUE
    SELECT 9000000 + n, agency, 'user' || n || '@parity.example', 'Jane Doe ' || n, 'pbkdf2-sha256$1$AA$AA', role, status, 'setup'
    FROM (VALUES (31, 9000031, 'accounting', 'active'), (32, 9000031, 'sales_agent', 'active'),
        (33, 9000031, 'sales_agent', 'active'), (34, 9000034, 'viewer', 'active'), (35, 9000034, 'admin', 'disabled'),
        (36, 9000033, 'admin', 'active'), (37, 9000010, 'admin', 'active'), (38, 9000010, 'sales_agent', 'active')
        ) AS users (n, agency, role, status);
INSERT INTO own_portal.supplier_access_rules (organization_id, client_id, retail_agency_id, supplier_codes, updated_by) VALUES
    (9000004, 9000001, NULL, '{expedia,juniper,hyperguest,iol}', 'setup'), (9000004, 9000002, NULL, '{juniper,expedia}', 'setup'),
    (9000004, 9000011, NULL, '{iol,hyperguest}', 'setup'),
    (9000004, NULL, 9000001, '{expedia,juniper,hyperguest,iol}', 'setup'), (9000004, NULL, 9000010, '{juniper,iol}', 'setup'),
    (9000004, NULL, 9000031, '{expedia,juniper,hyperguest,iol}', 'setup');
