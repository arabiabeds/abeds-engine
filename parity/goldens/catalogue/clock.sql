-- A clock that a test sets back to the moment its answers were recorded at. It counts only on a connection
-- whose search path begins with `parity`, and only for SQL that says now() or clock_timestamp().
CREATE SCHEMA parity;
CREATE FUNCTION parity.back() RETURNS interval LANGUAGE sql STABLE
    AS $$ SELECT coalesce(nullif(current_setting('parity.back', true), ''), '0')::interval $$;
CREATE FUNCTION parity.now() RETURNS timestamptz LANGUAGE sql STABLE
    AS $$ SELECT pg_catalog.now() - parity.back() $$;
CREATE FUNCTION parity.clock_timestamp() RETURNS timestamptz LANGUAGE sql VOLATILE
    AS $$ SELECT pg_catalog.clock_timestamp() - parity.back() $$;
-- The defaults of the columns take it too. Money can hang on them: a room is refunded by the terms of the moment at which
-- its cancellation was asked for. With the real clock the tests would begin to fail as the terms in the recordings pass.
DO $$ DECLARE c record; BEGIN
    FOR c IN SELECT table_name, column_name FROM information_schema.columns
             WHERE table_schema = 'own_portal' AND column_default IN ('now()', 'CURRENT_TIMESTAMP')
    LOOP
        EXECUTE format('ALTER TABLE own_portal.%I ALTER COLUMN %I SET DEFAULT parity.now()', c.table_name, c.column_name);
    END LOOP;
END $$;
