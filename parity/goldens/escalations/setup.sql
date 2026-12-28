-- Two made-up suppliers. Each is named by its code, because the Go service has names of its own for some codes and does
-- not read the names that our operators gave.
INSERT INTO own_portal.suppliers (id, organization_id, code, name, status) VALUES
    (9000001, 1, 'parity_one', 'parity_one', 'inactive'),
    (9000002, 1, 'parity_two', 'parity_two', 'inactive');
