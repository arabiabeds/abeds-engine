CREATE EXTENSION IF NOT EXISTS postgis WITH SCHEMA public;
CREATE EXTENSION IF NOT EXISTS pg_trgm WITH SCHEMA public;
CREATE EXTENSION IF NOT EXISTS unaccent WITH SCHEMA public;
--
-- PostgreSQL database dump
--


-- Dumped from database version 16.16 (Debian 16.16-1.pgdg13+1)
-- Dumped by pg_dump version 16.16 (Debian 16.16-1.pgdg13+1)

SET statement_timeout = 0;
SET lock_timeout = 0;
SET idle_in_transaction_session_timeout = 0;
SET client_encoding = 'UTF8';
SET standard_conforming_strings = on;
SELECT pg_catalog.set_config('search_path', '', false);
SET check_function_bodies = false;
SET xmloption = content;
SET client_min_messages = warning;
SET row_security = off;

--
-- Name: own_portal; Type: SCHEMA; Schema: -; Owner: -
--

CREATE SCHEMA own_portal;


--
-- Name: amenity_pack(jsonb); Type: FUNCTION; Schema: own_portal; Owner: -
--

CREATE FUNCTION own_portal.amenity_pack(j jsonb) RETURNS integer[]
    LANGUAGE plpgsql
    AS $$
DECLARE
	packed integer[];
	want   integer;
BEGIN
	IF j IS NULL THEN
		RETURN NULL;
	END IF;
	IF jsonb_typeof(j) = 'object' THEN
		SELECT count(*) INTO want FROM jsonb_each(j);
		IF want = 0 OR EXISTS (SELECT 1 FROM jsonb_each(j) e WHERE jsonb_typeof(e.value) <> 'object' OR e.key = '') THEN
			RETURN NULL;
		END IF;
		INSERT INTO own_portal.amenity_defs (key, element)
		SELECT e.key, e.value FROM jsonb_each(j) e
		WHERE NOT EXISTS (SELECT 1 FROM own_portal.amenity_defs d WHERE d.key = e.key AND d.element::text = e.value::text)
		ORDER BY e.key, e.value::text
		ON CONFLICT DO NOTHING;
		SELECT array_agg(d.id ORDER BY d.id) INTO packed
		FROM jsonb_each(j) e
		JOIN own_portal.amenity_defs d ON d.key = e.key AND d.element::text = e.value::text;
	ELSIF jsonb_typeof(j) = 'array' THEN
		want := jsonb_array_length(j);
		IF want = 0 OR EXISTS (SELECT 1 FROM jsonb_array_elements(j) a WHERE jsonb_typeof(a) <> 'object') THEN
			RETURN NULL;
		END IF;
		INSERT INTO own_portal.amenity_defs (key, element)
		SELECT DISTINCT ON (a::text) '', a FROM jsonb_array_elements(j) a
		WHERE NOT EXISTS (SELECT 1 FROM own_portal.amenity_defs d WHERE d.key = '' AND d.element::text = a::text)
		ORDER BY a::text
		ON CONFLICT DO NOTHING;
		SELECT array_agg(d.id ORDER BY a.ord) INTO packed
		FROM jsonb_array_elements(j) WITH ORDINALITY a(el, ord)
		JOIN own_portal.amenity_defs d ON d.key = '' AND d.element::text = a.el::text;
	ELSE
		RETURN NULL;
	END IF;
	-- Every element must have found exactly one def; otherwise keep the jsonb.
	IF packed IS NULL OR cardinality(packed) <> want THEN
		RETURN NULL;
	END IF;
	RETURN packed;
END
$$;


--
-- Name: destination_search_radius(text); Type: FUNCTION; Schema: own_portal; Owner: -
--

CREATE FUNCTION own_portal.destination_search_radius(region_type text) RETURNS integer
    LANGUAGE sql IMMUTABLE
    AS $$
  SELECT CASE region_type
      WHEN 'country'             THEN 150000
      WHEN 'high_level_region'   THEN 80000
      WHEN 'province_state'      THEN 60000
      WHEN 'multi_city_vicinity' THEN 40000
      WHEN 'city'                THEN 15000
      WHEN 'neighborhood'        THEN 4000
      WHEN 'airport'             THEN 12000
      ELSE 5000 END;
$$;


--
-- Name: effective_star(numeric, text); Type: FUNCTION; Schema: own_portal; Owner: -
--

CREATE FUNCTION own_portal.effective_star(star_rating numeric, rating_value text) RETURNS numeric
    LANGUAGE sql IMMUTABLE
    AS $_$
  SELECT COALESCE(star_rating, CASE WHEN rating_value ~ '^[0-9]+(\.[0-9]+)?$'
      THEN rating_value::numeric END);
$_$;


--
-- Name: invalidate_destination_polygon_parts(); Type: FUNCTION; Schema: own_portal; Owner: -
--

CREATE FUNCTION own_portal.invalidate_destination_polygon_parts() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
  DELETE FROM own_portal.destination_polygon_parts WHERE destination_id = NEW.destination_id;
  RETURN NULL;
END;
$$;


--
-- Name: retail_ledger_append_only(); Type: FUNCTION; Schema: own_portal; Owner: -
--

CREATE FUNCTION own_portal.retail_ledger_append_only() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    IF TG_OP = 'DELETE' AND current_setting('own_portal.retail_ledger_maintenance', true) = 'on' THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION 'own_portal.retail_ledger is append-only; add an adjustment row instead';
END $$;


--
-- Name: room_amenities(integer[], jsonb); Type: FUNCTION; Schema: own_portal; Owner: -
--

CREATE FUNCTION own_portal.room_amenities(ids integer[], legacy jsonb) RETURNS jsonb
    LANGUAGE sql STABLE
    AS $$
	SELECT CASE
		WHEN ids IS NULL THEN legacy
		ELSE (SELECT CASE WHEN bool_or(d.key <> '') THEN jsonb_object_agg(d.key, d.element)
		                  ELSE jsonb_agg(d.element ORDER BY u.ord) END
		      FROM unnest(ids) WITH ORDINALITY u(id, ord)
		      JOIN own_portal.amenity_defs d ON d.id = u.id)
	END
$$;


--
-- Name: sync_booking_cancellation_to_lines(); Type: FUNCTION; Schema: own_portal; Owner: -
--

CREATE FUNCTION own_portal.sync_booking_cancellation_to_lines() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    IF NEW.status = 'CANCELLED' AND (OLD.status IS NULL OR OLD.status != 'CANCELLED') THEN
        UPDATE own_portal.booking_lines
           SET status = 'CANCELLED',
               is_active = FALSE,
               updated_at = CURRENT_TIMESTAMP
         WHERE booking_id = NEW.booking_id
           AND (status != 'CANCELLED' OR is_active = TRUE);
    END IF;
    RETURN NEW;
END;
$$;


--
-- Name: sync_destination_from_region(); Type: FUNCTION; Schema: own_portal; Owner: -
--

CREATE FUNCTION own_portal.sync_destination_from_region() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
DECLARE
  g RECORD;
BEGIN
  IF NEW.primary_region_id IS NULL THEN
    RETURN NEW;
  END IF;
  IF NEW.centre IS NOT NULL AND NEW.search_radius_m IS NOT NULL THEN
    RETURN NEW;
  END IF;

  SELECT r.center_latitude, r.center_longitude, r.type
    INTO g
    FROM own_portal.regions r
   WHERE r.region_id = NEW.primary_region_id;
  IF NOT FOUND THEN
    RETURN NEW;
  END IF;

  IF NEW.centre IS NULL AND g.center_latitude IS NOT NULL AND g.center_longitude IS NOT NULL THEN
    NEW.centre := ST_SetSRID(ST_MakePoint(g.center_longitude::float8, g.center_latitude::float8), 4326)::geography;
  END IF;
  IF NEW.search_radius_m IS NULL THEN
    NEW.search_radius_m := own_portal.destination_search_radius(g.type);
  END IF;
  RETURN NEW;
END;
$$;


--
-- Name: sync_hotel_geog(); Type: FUNCTION; Schema: own_portal; Owner: -
--

CREATE FUNCTION own_portal.sync_hotel_geog() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
  IF NEW.latitude IS NULL OR NEW.longitude IS NULL THEN
    NEW.geog := NULL;
  ELSE
    NEW.geog := ST_SetSRID(ST_MakePoint(NEW.longitude::float8, NEW.latitude::float8), 4326)::geography;
  END IF;
  RETURN NEW;
END;
$$;


SET default_tablespace = '';

SET default_table_access_method = heap;

--
-- Name: adapters; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.adapters (
    id bigint NOT NULL,
    code text NOT NULL,
    name text NOT NULL,
    state text NOT NULL,
    driver_key text NOT NULL,
    schema_version integer NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT ck_adapters_schema_version CHECK ((schema_version > 0)),
    CONSTRAINT ck_adapters_state CHECK ((state = ANY (ARRAY['draft'::text, 'ready'::text])))
);


--
-- Name: adapters_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.adapters ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.adapters_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: amenity_defs; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.amenity_defs (
    id integer NOT NULL,
    key text NOT NULL,
    element jsonb NOT NULL
);


--
-- Name: amenity_defs_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.amenity_defs ALTER COLUMN id ADD GENERATED BY DEFAULT AS IDENTITY (
    SEQUENCE NAME own_portal.amenity_defs_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: api_credential_events; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.api_credential_events (
    id bigint NOT NULL,
    credential_id bigint NOT NULL,
    organization_id bigint NOT NULL,
    action text NOT NULL,
    actor text NOT NULL,
    details jsonb DEFAULT '{}'::jsonb NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT api_credential_events_action_check CHECK ((action = ANY (ARRAY['imported'::text, 'created'::text, 'rotated'::text, 'disabled'::text, 'enabled'::text, 'updated'::text])))
);


--
-- Name: api_credential_events_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.api_credential_events ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.api_credential_events_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: api_credentials; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.api_credentials (
    id bigint NOT NULL,
    organization_id bigint NOT NULL,
    portal_user_id bigint,
    name text NOT NULL,
    api_key character varying(128) NOT NULL,
    mode character varying(8) NOT NULL,
    secret_ciphertext bytea NOT NULL,
    secret_nonce bytea NOT NULL,
    secret_key_version smallint DEFAULT 1 NOT NULL,
    status character varying(16) DEFAULT 'active'::character varying NOT NULL,
    created_by text,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    revoked_at timestamp with time zone,
    modules text[],
    client_id bigint,
    secret_rotated_at timestamp with time zone,
    previous_secret_ciphertext bytea,
    previous_secret_nonce bytea,
    previous_secret_until timestamp with time zone,
    updated_by text,
    updated_at timestamp with time zone,
    CONSTRAINT api_credentials_mode_check CHECK (((mode)::text = ANY ((ARRAY['test'::character varying, 'live'::character varying])::text[]))),
    CONSTRAINT api_credentials_status_check CHECK (((status)::text = ANY ((ARRAY['active'::character varying, 'revoked'::character varying])::text[]))),
    CONSTRAINT ck_api_credentials_partner_key CHECK ((((modules IS NULL) OR (cardinality(modules) > 0)) AND ((client_id IS NULL) OR (((mode)::text = 'test'::text) AND (portal_user_id IS NULL))) AND (num_nulls(previous_secret_ciphertext, previous_secret_nonce, previous_secret_until) = ANY (ARRAY[0, 3]))))
);


--
-- Name: api_credentials_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.api_credentials ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.api_credentials_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: batch_runs; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.batch_runs (
    id bigint NOT NULL,
    mode character varying(64) NOT NULL,
    args jsonb DEFAULT '[]'::jsonb NOT NULL,
    dry_run boolean DEFAULT false NOT NULL,
    host text,
    container text,
    image text,
    version text,
    pid integer,
    status character varying(16) DEFAULT 'running'::character varying NOT NULL,
    started_at timestamp with time zone DEFAULT now() NOT NULL,
    heartbeat_at timestamp with time zone DEFAULT now() NOT NULL,
    finished_at timestamp with time zone,
    progress jsonb,
    summary jsonb,
    error text,
    signal character varying(16),
    CONSTRAINT batch_runs_status_check CHECK (((status)::text = ANY ((ARRAY['running'::character varying, 'finished'::character varying, 'failed'::character varying])::text[])))
);


--
-- Name: batch_runs_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.batch_runs_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: batch_runs_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.batch_runs_id_seq OWNED BY own_portal.batch_runs.id;


--
-- Name: booking_change_requests; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.booking_change_requests (
    change_request_id text NOT NULL,
    client_id text DEFAULT ''::text NOT NULL,
    itinerary_id text NOT NULL,
    booking_id text,
    request_type text NOT NULL,
    status text DEFAULT 'in_progress'::text NOT NULL,
    channel text DEFAULT 'email'::text NOT NULL,
    room_index integer,
    guest_first_name text,
    guest_last_name text,
    special_request text,
    message text,
    supplier_code text,
    supplier_error text,
    email_status text,
    email_recipients text[],
    email_message_id text,
    email_error text,
    email_sent_at timestamp with time zone,
    resolution_note text,
    resolved_by text,
    resolved_at timestamp with time zone,
    session_id text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT booking_change_requests_channel_check CHECK ((channel = ANY (ARRAY['supplier_api'::text, 'email'::text]))),
    CONSTRAINT booking_change_requests_email_status_check CHECK (((email_status IS NULL) OR (email_status = ANY (ARRAY['pending'::text, 'sent'::text, 'skipped'::text, 'failed'::text])))),
    CONSTRAINT booking_change_requests_room_index_check CHECK (((room_index IS NULL) OR (room_index >= 0))),
    CONSTRAINT booking_change_requests_status_check CHECK ((status = ANY (ARRAY['in_progress'::text, 'finalized'::text, 'rejected'::text]))),
    CONSTRAINT booking_change_requests_type_check CHECK ((request_type = ANY (ARRAY['guest_name'::text, 'special_request'::text, 'other'::text])))
);


--
-- Name: booking_changes; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.booking_changes (
    change_id text NOT NULL,
    client_id text DEFAULT ''::text NOT NULL,
    kind text DEFAULT 'rebook'::text NOT NULL,
    status text NOT NULL,
    old_itinerary_id text NOT NULL,
    new_itinerary_id text,
    old_total numeric(12,4),
    old_currency text,
    new_total numeric(12,4),
    new_currency text,
    refund_amount numeric(12,4),
    penalty_amount numeric(12,4),
    error_message text,
    session_id text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    completed_at timestamp with time zone,
    CONSTRAINT booking_changes_kind_check CHECK ((kind = ANY (ARRAY['rebook'::text, 'amend'::text]))),
    CONSTRAINT booking_changes_status_check CHECK ((status = ANY (ARRAY['in_progress'::text, 'completed'::text, 'new_booked_old_cancel_unknown'::text, 'failed'::text, 'awaiting_new_confirmation'::text])))
);


--
-- Name: booking_lines; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.booking_lines (
    id bigint NOT NULL,
    booking_id character varying(64) NOT NULL,
    line_number smallint DEFAULT 1 NOT NULL,
    supplier_id bigint,
    supplier_code character varying(128) NOT NULL,
    supplier_ref_id character varying(255),
    status character varying(32) DEFAULT 'CONFIRMED'::character varying NOT NULL,
    is_active boolean DEFAULT true NOT NULL,
    rebook_type character varying(64) DEFAULT 'initial'::character varying NOT NULL,
    rebooked_from_line_id bigint,
    rebooked_by character varying(128),
    rebook_reason text,
    room_id character varying(64),
    room_name text,
    rate_plan_id text,
    board_type character varying(64),
    room_count smallint DEFAULT 1 NOT NULL,
    hcn character varying(255),
    cost numeric(12,4) NOT NULL,
    cost_currency character varying(8) NOT NULL,
    cost_sar numeric(12,2) NOT NULL,
    cost_to_sar_rate numeric(18,8) NOT NULL,
    cost_usd numeric(12,4) NOT NULL,
    cost_to_usd_rate numeric(18,8) NOT NULL,
    cost_eur numeric(12,4) NOT NULL,
    cost_to_eur_rate numeric(18,8) NOT NULL,
    paid_vcc boolean DEFAULT false,
    raw_response jsonb,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    pricing jsonb,
    supplier_reference_context bytea,
    supplier_reference_context_key_version smallint,
    cancellation_claim_id character varying(36),
    cancellation_claimed_at timestamp with time zone,
    supplier_refund numeric(12,4),
    supplier_penalty numeric(12,4),
    supplier_refund_currency character varying(8),
    cancelled_at timestamp with time zone,
    supplier_amount numeric(14,4),
    price_change jsonb,
    supplier_account_id bigint,
    CONSTRAINT booking_lines_rebook_type_check CHECK (((rebook_type)::text = ANY ((ARRAY['initial'::character varying, 'manual'::character varying, 'yield'::character varying, 'smartbook'::character varying])::text[]))),
    CONSTRAINT booking_lines_status_check CHECK (((status)::text = ANY ((ARRAY['CONFIRMED'::character varying, 'CANCELLED'::character varying, 'PENDING'::character varying, 'FAILED'::character varying, 'BOOKING'::character varying])::text[])))
);


--
-- Name: COLUMN booking_lines.room_id; Type: COMMENT; Schema: own_portal; Owner: -
--

COMMENT ON COLUMN own_portal.booking_lines.room_id IS 'No FK to own_portal.rooms by design: a booking line must survive a content resync that removes its room.';


--
-- Name: booking_lines_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.booking_lines ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.booking_lines_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: booking_room_cancellations; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.booking_room_cancellations (
    id bigint NOT NULL,
    booking_id character varying(64) NOT NULL,
    itinerary_id character varying(64) NOT NULL,
    line_id bigint NOT NULL,
    room_index integer NOT NULL,
    status text NOT NULL,
    claim_id character varying(36) NOT NULL,
    channel text DEFAULT ''::text NOT NULL,
    requested_by text DEFAULT ''::text NOT NULL,
    reason text,
    sale_amount numeric(12,4),
    sale_usd numeric(12,4),
    partner_refund numeric(12,4),
    partner_penalty numeric(12,4),
    currency character varying(8),
    supplier_refund numeric(12,4),
    supplier_penalty numeric(12,4),
    supplier_currency character varying(8),
    error_message text,
    session_id text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    settled_at timestamp with time zone,
    settled_by text,
    settle_note text,
    CONSTRAINT booking_room_cancellations_room_index_check CHECK ((room_index >= 0)),
    CONSTRAINT booking_room_cancellations_status_check CHECK ((status = ANY (ARRAY['claimed'::text, 'cancelled'::text, 'unknown'::text, 'released'::text])))
);


--
-- Name: booking_room_cancellations_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.booking_room_cancellations ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.booking_room_cancellations_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: bookings; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.bookings (
    booking_id character varying(64) NOT NULL,
    itinerary_id character varying(64) NOT NULL,
    property_id character varying(64) NOT NULL,
    property_name text,
    room_id character varying(64),
    room_name text,
    rate_plan_id text,
    checkin_date date NOT NULL,
    checkout_date date NOT NULL,
    occupancy integer DEFAULT 2,
    status character varying(32) NOT NULL,
    total_amount numeric(10,2) NOT NULL,
    currency character varying(8) DEFAULT 'USD'::character varying NOT NULL,
    refundable boolean DEFAULT true NOT NULL,
    customer_first_name character varying(128) NOT NULL,
    customer_last_name character varying(128) NOT NULL,
    customer_email character varying(256) NOT NULL,
    customer_phone character varying(64),
    special_instructions text,
    raw_response jsonb,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP,
    hcn character varying(255),
    client_id character varying(128),
    supplier_id bigint,
    supplier_code character varying(128),
    sale_sar numeric(12,2),
    sale_to_sar_rate numeric(18,8),
    sale_usd numeric(12,4),
    sale_to_usd_rate numeric(18,8),
    sale_eur numeric(12,4),
    sale_to_eur_rate numeric(18,8),
    room_count smallint DEFAULT 1,
    request_session_id text,
    rate_terms jsonb,
    rooms jsonb,
    cancel_refund_amount numeric(12,2),
    cancel_penalty_amount numeric(12,2),
    client_reference character varying(64),
    failure_reason text,
    failed_at timestamp with time zone,
    attempted_client_reference character varying(64),
    create_hold_id bigint,
    create_idempotency_key character varying(64),
    supplier_lookup_key character varying(128),
    supplier_check character varying(16),
    supplier_check_attempts integer DEFAULT 0 NOT NULL,
    supplier_check_next_at timestamp with time zone,
    supplier_outcome character varying(16),
    supplier_outcome_status character varying(64),
    create_unknown_at timestamp with time zone,
    create_credit_reservation_id bigint,
    CONSTRAINT bookings_checkout_after_checkin_check CHECK ((checkout_date > checkin_date)),
    CONSTRAINT bookings_status_check CHECK (((status)::text = ANY ((ARRAY['CONFIRMED'::character varying, 'CANCELLED'::character varying, 'HELD'::character varying, 'PENDING'::character varying, 'BOOKING'::character varying, 'FAILED'::character varying])::text[]))),
    CONSTRAINT bookings_total_amount_nonnegative_check CHECK ((total_amount >= (0)::numeric))
);


--
-- Name: COLUMN bookings.itinerary_id; Type: COMMENT; Schema: own_portal; Owner: -
--

COMMENT ON COLUMN own_portal.bookings.itinerary_id IS 'No FK target by design: the itinerary id is the customer-facing booking identity, referenced loosely by property_messages and push_notifications so those survive independently of the booking row.';


--
-- Name: COLUMN bookings.property_id; Type: COMMENT; Schema: own_portal; Owner: -
--

COMMENT ON COLUMN own_portal.bookings.property_id IS 'No FK to own_portal.properties by design: a booking must survive a content resync that removes its property.';


--
-- Name: canonical_merges; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.canonical_merges (
    id bigint NOT NULL,
    entity_type character varying(16) NOT NULL,
    survivor_id text NOT NULL,
    absorbed_id text NOT NULL,
    members_moved integer DEFAULT 0 NOT NULL,
    merged_by character varying(128) NOT NULL,
    merged_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT canonical_merges_distinct_sides_check CHECK ((survivor_id <> absorbed_id)),
    CONSTRAINT canonical_merges_entity_type_check CHECK (((entity_type)::text = ANY ((ARRAY['hotel'::character varying, 'room'::character varying, 'destination'::character varying])::text[])))
);


--
-- Name: canonical_merges_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.canonical_merges_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: canonical_merges_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.canonical_merges_id_seq OWNED BY own_portal.canonical_merges.id;


--
-- Name: canonical_splits; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.canonical_splits (
    id bigint NOT NULL,
    hotel_id text NOT NULL,
    new_hotel_id text NOT NULL,
    property_id character varying(64) NOT NULL,
    rooms_moved integer DEFAULT 0 NOT NULL,
    reason text,
    split_by character varying(128) NOT NULL,
    split_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);


--
-- Name: canonical_splits_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.canonical_splits_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: canonical_splits_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.canonical_splits_id_seq OWNED BY own_portal.canonical_splits.id;


--
-- Name: client_credit_reservations; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.client_credit_reservations (
    id bigint NOT NULL,
    client_id bigint NOT NULL,
    amount_usd numeric(14,4) NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    expires_at timestamp with time zone NOT NULL,
    CONSTRAINT client_credit_reservations_amount_usd_check CHECK ((amount_usd >= (0)::numeric))
);


--
-- Name: client_credit_reservations_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.client_credit_reservations ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.client_credit_reservations_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: client_payments; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.client_payments (
    id bigint NOT NULL,
    client_id bigint NOT NULL,
    amount_usd numeric(14,2) NOT NULL,
    reference text,
    note text,
    recorded_by text NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    channel character varying(8),
    CONSTRAINT client_payments_amount_usd_check CHECK ((amount_usd > (0)::numeric)),
    CONSTRAINT client_payments_channel_check CHECK (((channel)::text = ANY ((ARRAY['api'::character varying, 'website'::character varying])::text[])))
);


--
-- Name: client_payments_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.client_payments ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.client_payments_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: client_retail_link_events; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.client_retail_link_events (
    id bigint NOT NULL,
    organization_id bigint NOT NULL,
    client_id bigint NOT NULL,
    agency_id bigint NOT NULL,
    event character varying(32) NOT NULL,
    credit_source_before character varying(16),
    credit_source_after character varying(16),
    actor text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT client_retail_link_events_event_check CHECK (((event)::text = ANY ((ARRAY['linked'::character varying, 'credit_source_changed'::character varying, 'unlinked'::character varying, 'agency_suspended_by_client'::character varying, 'agency_reactivated_by_client'::character varying])::text[])))
);


--
-- Name: client_retail_link_events_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.client_retail_link_events ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.client_retail_link_events_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: client_retail_links; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.client_retail_links (
    client_id bigint NOT NULL,
    agency_id bigint NOT NULL,
    credit_source character varying(16) NOT NULL,
    agency_suspended_by_client boolean DEFAULT false NOT NULL,
    created_by text DEFAULT ''::text NOT NULL,
    updated_by text DEFAULT ''::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT client_retail_links_credit_source_check CHECK (((credit_source)::text = ANY ((ARRAY['client'::character varying, 'retail_ledger'::character varying])::text[])))
);


--
-- Name: clients; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.clients (
    id bigint NOT NULL,
    organization_id bigint NOT NULL,
    name text NOT NULL,
    api_key character varying(128),
    credit_limit_usd numeric(14,2),
    status character varying(16) DEFAULT 'active'::character varying NOT NULL,
    notes text,
    created_by text,
    updated_by text,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    country_code text,
    CONSTRAINT clients_country_code_check CHECK (((country_code IS NULL) OR (country_code ~ '^[A-Z]{2}$'::text))),
    CONSTRAINT clients_credit_limit_usd_check CHECK (((credit_limit_usd IS NULL) OR (credit_limit_usd >= (0)::numeric))),
    CONSTRAINT clients_status_check CHECK (((status)::text = ANY ((ARRAY['active'::character varying, 'suspended'::character varying])::text[])))
);


--
-- Name: clients_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.clients ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.clients_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: commerce_attempts; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.commerce_attempts (
    id bigint NOT NULL,
    hold_id bigint,
    booking_id character varying(64),
    supplier_code character varying(128) NOT NULL,
    operation character varying(32) NOT NULL,
    status character varying(64) NOT NULL,
    response_reference bytea,
    idempotency_key character varying(255),
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT chk_commerce_attempt_operation CHECK (((operation)::text = ANY ((ARRAY['quote'::character varying, 'create'::character varying, 'retrieve'::character varying, 'cancel_penalty'::character varying, 'cancel'::character varying, 'compensate_cancel'::character varying])::text[])))
);


--
-- Name: commerce_attempts_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.commerce_attempts ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.commerce_attempts_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: destinations; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.destinations (
    destination_id text NOT NULL,
    primary_region_id character varying(64),
    name text,
    name_full text,
    country_code character varying(8),
    notes text,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    geometry public.geography(MultiPolygon,4326),
    geometry_override public.geography(MultiPolygon,4326),
    centre public.geography(Point,4326),
    centre_override public.geography(Point,4326),
    search_radius_m integer,
    geometry_updated_by character varying(128),
    geometry_updated_at timestamp with time zone
);


--
-- Name: regions; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.regions (
    region_id character varying(64) NOT NULL,
    type character varying(64) NOT NULL,
    name text NOT NULL,
    name_full text,
    country_code character varying(8),
    country_subdivision_code character varying(16),
    iata_airport_code character varying(8),
    center_latitude numeric(10,7),
    center_longitude numeric(10,7),
    polygon jsonb,
    ancestors jsonb,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP,
    supplier_id bigint,
    supplier_code character varying(128)
);


--
-- Name: destination_effective; Type: VIEW; Schema: own_portal; Owner: -
--

CREATE VIEW own_portal.destination_effective AS
 SELECT d.destination_id,
    COALESCE(d.name, g.name) AS name,
    COALESCE(d.name_full, g.name_full) AS name_full,
    COALESCE(d.country_code, g.country_code) AS country_code,
    COALESCE(d.geometry_override, d.geometry) AS geom,
    COALESCE(d.centre_override, d.centre) AS centre,
    COALESCE(d.search_radius_m, 5000) AS search_radius_m
   FROM (own_portal.destinations d
     LEFT JOIN own_portal.regions g ON (((g.region_id)::text = (d.primary_region_id)::text)));


--
-- Name: destination_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.destination_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: destination_members; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.destination_members (
    region_id character varying(64) NOT NULL,
    destination_id text NOT NULL,
    method character varying(64) DEFAULT 'auto_singleton'::character varying NOT NULL,
    confidence numeric(5,4),
    import_id bigint,
    mapped_by character varying(128),
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);


--
-- Name: destination_polygon_parts; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.destination_polygon_parts (
    destination_id text NOT NULL,
    part_no integer NOT NULL,
    part public.geometry(Polygon,4326) NOT NULL,
    built_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);


--
-- Name: external_buildings; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.external_buildings (
    source text NOT NULL,
    building_id text NOT NULL,
    geom public.geometry(MultiPolygon,4326) NOT NULL,
    height real,
    floors smallint,
    name text,
    imported_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT external_buildings_source_check CHECK ((source = 'overture'::text))
);


--
-- Name: external_places; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.external_places (
    source text NOT NULL,
    place_id text NOT NULL,
    name text DEFAULT ''::text NOT NULL,
    lat double precision NOT NULL,
    lng double precision NOT NULL,
    phone text,
    website text,
    brand text,
    category text,
    confidence real,
    raw jsonb,
    imported_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT external_places_source_check CHECK ((source = 'overture'::text))
);


--
-- Name: fx_rates; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.fx_rates (
    currency_code character varying(3) NOT NULL,
    rate_per_usd numeric(18,8) NOT NULL,
    source text DEFAULT 'seed'::text NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT fx_rates_rate_per_usd_check CHECK ((rate_per_usd > (0)::numeric))
);


--
-- Name: hotel_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.hotel_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: hotel_members; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.hotel_members (
    property_id character varying(64) NOT NULL,
    hotel_id text NOT NULL,
    method character varying(64) DEFAULT 'auto_singleton'::character varying NOT NULL,
    confidence numeric(5,4),
    import_id bigint,
    mapped_by character varying(128),
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);


--
-- Name: hotel_room_members; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.hotel_room_members (
    source_room_id character varying(64) NOT NULL,
    room_id text NOT NULL,
    method character varying(64) DEFAULT 'auto_singleton'::character varying NOT NULL,
    confidence numeric(5,4),
    import_id bigint,
    mapped_by character varying(128),
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);


--
-- Name: hotel_rooms; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.hotel_rooms (
    room_id text NOT NULL,
    hotel_id text NOT NULL,
    primary_source_room_id character varying(64),
    name text,
    notes text,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);


--
-- Name: hotels; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.hotels (
    hotel_id text NOT NULL,
    primary_property_id character varying(64),
    name text,
    city character varying(256),
    country_code character varying(8),
    latitude numeric(10,7),
    longitude numeric(10,7),
    star_rating numeric(3,1),
    notes text,
    updated_by character varying(128),
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    geog public.geography(Point,4326)
);


--
-- Name: image_cdn_allowlist; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.image_cdn_allowlist (
    id bigint NOT NULL,
    cidr cidr NOT NULL,
    label text NOT NULL,
    client_id text,
    enabled boolean DEFAULT true NOT NULL,
    created_by text DEFAULT ''::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL
);


--
-- Name: image_cdn_allowlist_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.image_cdn_allowlist ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.image_cdn_allowlist_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: image_cdn_usage_daily; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.image_cdn_usage_daily (
    day date NOT NULL,
    client_ip text NOT NULL,
    allowlist_id bigint DEFAULT 0 NOT NULL,
    outcome character varying(16) NOT NULL,
    requests bigint DEFAULT 0 NOT NULL,
    bytes bigint DEFAULT 0 NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL
);


--
-- Name: internal_api_tokens; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.internal_api_tokens (
    id bigint NOT NULL,
    organization_id bigint NOT NULL,
    display_name text NOT NULL,
    token_hash bytea NOT NULL,
    scopes jsonb DEFAULT '[]'::jsonb NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    expires_at timestamp with time zone,
    revoked_at timestamp with time zone,
    last_used_at timestamp with time zone,
    CONSTRAINT internal_api_tokens_display_name_check CHECK ((btrim(display_name) <> ''::text)),
    CONSTRAINT internal_api_tokens_scopes_check CHECK ((jsonb_typeof(scopes) = 'array'::text)),
    CONSTRAINT internal_api_tokens_token_hash_check CHECK ((octet_length(token_hash) = 32))
);


--
-- Name: internal_api_tokens_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.internal_api_tokens ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.internal_api_tokens_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: juniper_catalogue; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.juniper_catalogue (
    kind character varying(32) NOT NULL,
    type_code character varying(64) NOT NULL,
    code character varying(64),
    name text,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT juniper_catalogue_kind_check CHECK (((kind)::text = ANY ((ARRAY['board'::character varying, 'hotel_category'::character varying, 'room_category'::character varying, 'feature'::character varying])::text[])))
);


--
-- Name: juniper_jpcode_synonyms; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.juniper_jpcode_synonyms (
    synonym character varying(32) NOT NULL,
    master character varying(32) NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT juniper_jpcode_synonyms_check CHECK (((synonym)::text <> (master)::text))
);


--
-- Name: juniper_rooms; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.juniper_rooms (
    jr_code character varying(32) NOT NULL,
    code character varying(64),
    name text,
    category_type character varying(64),
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);


--
-- Name: live_offer_holds; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.live_offer_holds (
    id bigint NOT NULL,
    organization_id bigint NOT NULL,
    token_hash bytea NOT NULL,
    client_id character varying(255) NOT NULL,
    supplier_id bigint NOT NULL,
    supplier_code character varying(128) NOT NULL,
    canonical_hotel_id text NOT NULL,
    property_id character varying(64) NOT NULL,
    room_id character varying(64) NOT NULL,
    rate_id text NOT NULL,
    checkin_date date NOT NULL,
    checkout_date date NOT NULL,
    occupancy jsonb NOT NULL,
    currency character varying(8) NOT NULL,
    total_amount numeric(14,4) NOT NULL,
    refundable boolean NOT NULL,
    cancellation_policy jsonb DEFAULT '{}'::jsonb NOT NULL,
    confirmation character varying(32) NOT NULL,
    supplier_context bytea NOT NULL,
    context_key_version smallint NOT NULL,
    expires_at timestamp with time zone NOT NULL,
    claimed_at timestamp with time zone,
    consumed_at timestamp with time zone,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    session_id text,
    selection jsonb,
    searched_total_amount numeric(14,4),
    supplier_total_amount numeric(14,4),
    supplier_account_id bigint,
    CONSTRAINT chk_live_offer_hold_confirmation CHECK (((confirmation)::text = ANY ((ARRAY['instant'::character varying, 'on_request'::character varying])::text[]))),
    CONSTRAINT chk_live_offer_hold_dates CHECK ((checkout_date > checkin_date))
);


--
-- Name: live_offer_holds_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.live_offer_holds ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.live_offer_holds_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: mapping_import_rows; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.mapping_import_rows (
    id bigint NOT NULL,
    import_id bigint NOT NULL,
    line_no integer NOT NULL,
    entity_type character varying(16),
    supplier_a character varying(32),
    code_a character varying(128),
    supplier_b character varying(32),
    code_b character varying(128),
    hotel_code_a character varying(128),
    hotel_code_b character varying(128),
    action character varying(16) DEFAULT 'link'::character varying NOT NULL,
    note text,
    verdict character varying(32),
    detail text
);


--
-- Name: mapping_import_rows_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.mapping_import_rows_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: mapping_import_rows_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.mapping_import_rows_id_seq OWNED BY own_portal.mapping_import_rows.id;


--
-- Name: mapping_imports; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.mapping_imports (
    id bigint NOT NULL,
    filename text NOT NULL,
    uploaded_by character varying(128),
    status character varying(16) DEFAULT 'uploaded'::character varying NOT NULL,
    total_rows integer DEFAULT 0 NOT NULL,
    committed_rows integer DEFAULT 0 NOT NULL,
    force_merge boolean DEFAULT false NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    committed_at timestamp with time zone,
    rolled_back_at timestamp with time zone
);


--
-- Name: mapping_imports_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.mapping_imports_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: mapping_imports_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.mapping_imports_id_seq OWNED BY own_portal.mapping_imports.id;


--
-- Name: mapping_proposal_evidence; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.mapping_proposal_evidence (
    entity_type character varying(16) NOT NULL,
    id_a text NOT NULL,
    id_b text NOT NULL,
    leg text NOT NULL,
    source_id text NOT NULL,
    reached boolean NOT NULL,
    score double precision,
    rev_score double precision,
    evidence_class character varying(32),
    rank integer,
    margin double precision,
    rev_rank integer,
    rev_margin double precision,
    rev_checked boolean DEFAULT false NOT NULL,
    mutual boolean DEFAULT false NOT NULL,
    member_veto character varying(16),
    corroborated integer DEFAULT 0 NOT NULL,
    secondary integer DEFAULT 0 NOT NULL,
    detail jsonb DEFAULT '{}'::jsonb NOT NULL,
    run_id bigint,
    annotated_at timestamp with time zone DEFAULT now() NOT NULL
);


--
-- Name: mapping_proposals; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.mapping_proposals (
    id bigint NOT NULL,
    entity_type character varying(16) NOT NULL,
    id_a text NOT NULL,
    id_b text NOT NULL,
    score numeric(6,5) NOT NULL,
    signals jsonb,
    status character varying(16) DEFAULT 'pending'::character varying NOT NULL,
    decided_by character varying(128),
    decided_at timestamp with time zone,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT mapping_proposals_distinct_sides_check CHECK ((id_a <> id_b)),
    CONSTRAINT mapping_proposals_status_check CHECK (((status)::text = ANY ((ARRAY['pending'::character varying, 'auto_applied'::character varying, 'accepted'::character varying, 'rejected'::character varying, 'superseded'::character varying])::text[])))
);


--
-- Name: COLUMN mapping_proposals.status; Type: COMMENT; Schema: own_portal; Owner: -
--

COMMENT ON COLUMN own_portal.mapping_proposals.status IS 'pending | auto_applied | accepted | rejected | superseded. superseded is written by db.SupersedeStaleProposals for a pending pair an earlier merge made unapplicable; it is a statement about the ids, not about the evidence.';


--
-- Name: mapping_proposals_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.mapping_proposals_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: mapping_proposals_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.mapping_proposals_id_seq OWNED BY own_portal.mapping_proposals.id;


--
-- Name: mapping_stats; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.mapping_stats (
    id bigint NOT NULL,
    entity_type character varying(16) NOT NULL,
    computed_at timestamp with time zone DEFAULT now() NOT NULL,
    threshold numeric(4,3) NOT NULL,
    mapped bigint NOT NULL,
    pending_high bigint NOT NULL,
    unmatched bigint NOT NULL,
    suppliers jsonb NOT NULL,
    CONSTRAINT mapping_stats_entity_type_check CHECK (((entity_type)::text = ANY ((ARRAY['hotel'::character varying, 'room'::character varying])::text[])))
);


--
-- Name: mapping_stats_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.mapping_stats ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.mapping_stats_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: markup_rules; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.markup_rules (
    rule_id text NOT NULL,
    scope character varying(16) NOT NULL,
    target_id text DEFAULT ''::text NOT NULL,
    basis character varying(8) DEFAULT ''::character varying NOT NULL,
    percentage numeric(9,6) DEFAULT 0 NOT NULL,
    fixed_amount numeric(12,4) DEFAULT 0 NOT NULL,
    currency character(3),
    priority integer DEFAULT 0 NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    notes text,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT ck_markup_rules_basis CHECK (((basis)::text = ANY ((ARRAY[''::character varying, 'sale'::character varying])::text[]))),
    CONSTRAINT ck_markup_rules_currency_code CHECK (((currency IS NULL) OR (currency ~ '^[A-Z]{3}$'::text))),
    CONSTRAINT ck_markup_rules_fixed_amount_nonnegative CHECK ((fixed_amount >= (0)::numeric)),
    CONSTRAINT ck_markup_rules_percentage_ceiling CHECK ((percentage <= (1000)::numeric)),
    CONSTRAINT ck_markup_rules_percentage_range CHECK (((percentage >= (0)::numeric) AND (((basis)::text <> 'sale'::text) OR (percentage < (100)::numeric)))),
    CONSTRAINT ck_markup_rules_scope CHECK (((scope)::text = ANY ((ARRAY['global'::character varying, 'supplier'::character varying, 'client'::character varying, 'property'::character varying, 'room'::character varying])::text[])))
);


--
-- Name: matching_audits; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.matching_audits (
    id bigint NOT NULL,
    run_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "precision" numeric(6,5) NOT NULL,
    recall numeric(6,5) NOT NULL,
    achievable integer NOT NULL,
    merged integer NOT NULL,
    agree integer NOT NULL,
    disagree integer NOT NULL,
    report jsonb NOT NULL
);


--
-- Name: matching_audits_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.matching_audits_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: matching_audits_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.matching_audits_id_seq OWNED BY own_portal.matching_audits.id;


--
-- Name: organization_audit_events; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.organization_audit_events (
    id bigint NOT NULL,
    actor_id text NOT NULL,
    event_name text NOT NULL,
    organization_id bigint NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT ck_organization_audit_events_event_name CHECK ((event_name = ANY (ARRAY['organization_context_selected'::text, 'organization_context_cleared'::text])))
);


--
-- Name: organization_audit_events_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.organization_audit_events ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.organization_audit_events_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: organization_modules; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.organization_modules (
    organization_id bigint NOT NULL,
    module text NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT ck_organization_modules_module CHECK ((module = ANY (ARRAY['control_ui'::text, 'control_api'::text, 'client_api'::text, 'extranet_api'::text])))
);


--
-- Name: organizations; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.organizations (
    id bigint NOT NULL,
    slug text NOT NULL,
    slug_normalized text GENERATED ALWAYS AS (lower(btrim(slug))) STORED,
    name text NOT NULL,
    active boolean DEFAULT true NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    default_currency character varying(3) DEFAULT 'USD'::character varying NOT NULL,
    CONSTRAINT organizations_default_currency_check CHECK (((default_currency)::text ~ '^[A-Z]{3}$'::text))
);


--
-- Name: organizations_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.organizations ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.organizations_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: partner_webhook_deliveries; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.partner_webhook_deliveries (
    id bigint NOT NULL,
    event_id text NOT NULL,
    client_id text NOT NULL,
    event_type text NOT NULL,
    itinerary_id text,
    booking_id text,
    payload jsonb NOT NULL,
    status text DEFAULT 'pending'::text NOT NULL,
    attempts integer DEFAULT 0 NOT NULL,
    next_attempt_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    last_attempt_at timestamp with time zone,
    last_status_code integer,
    last_error text,
    delivered_at timestamp with time zone,
    redelivery_of bigint,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT partner_webhook_deliveries_status_check CHECK ((status = ANY (ARRAY['pending'::text, 'delivered'::text, 'failed'::text])))
);


--
-- Name: partner_webhook_deliveries_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.partner_webhook_deliveries_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: partner_webhook_deliveries_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.partner_webhook_deliveries_id_seq OWNED BY own_portal.partner_webhook_deliveries.id;


--
-- Name: partner_webhook_subscriptions; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.partner_webhook_subscriptions (
    client_id text NOT NULL,
    url text NOT NULL,
    events text[],
    test_mode boolean DEFAULT false NOT NULL,
    secret_ciphertext bytea NOT NULL,
    secret_nonce bytea NOT NULL,
    secret_rotated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);


--
-- Name: portal_users; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.portal_users (
    id bigint NOT NULL,
    username character varying(64) NOT NULL,
    username_norm text GENERATED ALWAYS AS (lower(btrim((username)::text))) STORED,
    password_hash text NOT NULL,
    role character varying(16) NOT NULL,
    organization_id bigint,
    status character varying(16) DEFAULT 'active'::character varying NOT NULL,
    created_by text,
    updated_by text,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT portal_users_password_hash_check CHECK ((password_hash ~~ 'pbkdf2-sha256$%'::text)),
    CONSTRAINT portal_users_role_check CHECK (((role)::text = ANY ((ARRAY['viewer'::character varying, 'operator'::character varying, 'platform_owner'::character varying, 'developer'::character varying])::text[]))),
    CONSTRAINT portal_users_scope_matches_role CHECK (((((role)::text = 'platform_owner'::text) AND (organization_id IS NULL)) OR (((role)::text <> 'platform_owner'::text) AND (organization_id IS NOT NULL)))),
    CONSTRAINT portal_users_status_check CHECK (((status)::text = ANY ((ARRAY['active'::character varying, 'disabled'::character varying])::text[])))
);


--
-- Name: portal_users_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.portal_users ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.portal_users_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: price_disputes; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.price_disputes (
    id bigint NOT NULL,
    itinerary_id character varying(64) NOT NULL,
    booking_id character varying(64) NOT NULL,
    booking_line_id bigint,
    supplier_code character varying(128) NOT NULL,
    supplier_ref_id character varying(255),
    expected_amount numeric(14,4) NOT NULL,
    booked_amount numeric(14,4) NOT NULL,
    currency character varying(3) NOT NULL,
    status character varying(16) DEFAULT 'open'::character varying NOT NULL,
    notes text,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    resolved_at timestamp with time zone,
    resolved_by character varying(128),
    sf_state character varying(16) DEFAULT 'pending'::character varying NOT NULL,
    sf_case_id character varying(18),
    sf_case_number character varying(32),
    sf_dispute_id character varying(18),
    sf_attempts integer DEFAULT 0 NOT NULL,
    sf_next_attempt_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    sf_claimed_until timestamp with time zone,
    sf_last_error text,
    sf_synced_at timestamp with time zone,
    CONSTRAINT price_disputes_sf_state_check CHECK (((sf_state)::text = ANY ((ARRAY['pending'::character varying, 'case_open'::character varying, 'disputed'::character varying, 'case_only'::character varying])::text[]))),
    CONSTRAINT price_disputes_status_check CHECK (((status)::text = ANY ((ARRAY['open'::character varying, 'resolved'::character varying, 'rejected'::character varying])::text[])))
);


--
-- Name: price_disputes_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.price_disputes_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: price_disputes_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.price_disputes_id_seq OWNED BY own_portal.price_disputes.id;


--
-- Name: properties; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.properties (
    property_id character varying(64) NOT NULL,
    name text NOT NULL,
    category_id character varying(32),
    category_name character varying(128),
    business_model character varying(64),
    rank integer,
    address_line1 text,
    address_line2 text,
    city character varying(256),
    state_province character varying(256),
    postal_code character varying(64),
    country_code character varying(8),
    latitude numeric(10,7),
    longitude numeric(10,7),
    phone character varying(64),
    rating_type character varying(64),
    rating_value character varying(32),
    star_rating numeric(3,1),
    checkin_begin character varying(32),
    checkin_end character varying(32),
    checkout_time character varying(32),
    chain_id character varying(64),
    chain_name character varying(256),
    brand_id character varying(64),
    brand_name character varying(256),
    spoken_languages text[],
    amenities jsonb,
    policies jsonb,
    fees jsonb,
    attributes jsonb,
    raw_payload jsonb,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP,
    supplier_id bigint,
    supplier_code character varying(128),
    payload_meta jsonb
)
WITH (fillfactor='90');


--
-- Name: property_buildings; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.property_buildings (
    property_id character varying(64) NOT NULL,
    source text NOT NULL,
    building_id text DEFAULT ''::text NOT NULL,
    method text NOT NULL,
    distance_m real,
    block_key text,
    resolved_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT property_buildings_method_check CHECK ((method = ANY (ARRAY['inside'::text, 'nearest'::text, 'none'::text]))),
    CONSTRAINT property_buildings_source_check CHECK ((source = 'overture'::text))
);


--
-- Name: property_image_hashes; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.property_image_hashes (
    property_id character varying(64) NOT NULL,
    url_key character(64) NOT NULL,
    "position" integer NOT NULL,
    url text NOT NULL,
    category text,
    caption text,
    dhash bigint,
    phash bigint,
    width integer,
    height integer,
    status text NOT NULL,
    fetched_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT property_image_hashes_status_check CHECK ((status = ANY (ARRAY['ok'::text, 'http_error'::text, 'decode_error'::text, 'unsupported'::text])))
);


--
-- Name: property_messages; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.property_messages (
    message_id character varying(64) NOT NULL,
    itinerary_id character varying(64) NOT NULL,
    sender_type character varying(32) NOT NULL,
    sender_name character varying(128) NOT NULL,
    message_text text NOT NULL,
    category character varying(64) DEFAULT 'GENERAL'::character varying,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT property_messages_sender_type_check CHECK (((sender_type)::text = ANY ((ARRAY['GUEST'::character varying, 'PROPERTY'::character varying, 'SYSTEM'::character varying])::text[])))
);


--
-- Name: COLUMN property_messages.itinerary_id; Type: COMMENT; Schema: own_portal; Owner: -
--

COMMENT ON COLUMN own_portal.property_messages.itinerary_id IS 'No FK to own_portal.bookings by design: a message must survive a content resync or booking cleanup that removes the booking it was about.';


--
-- Name: property_places; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.property_places (
    property_id character varying(64) NOT NULL,
    source text NOT NULL,
    place_id text DEFAULT ''::text NOT NULL,
    rank smallint NOT NULL,
    match_score real,
    distance_m real,
    query text,
    resolved_at timestamp with time zone DEFAULT now() NOT NULL,
    status text NOT NULL,
    CONSTRAINT property_places_rank_check CHECK ((rank >= 0)),
    CONSTRAINT property_places_source_check CHECK ((source = ANY (ARRAY['overture'::text, 'google'::text]))),
    CONSTRAINT property_places_status_check CHECK ((status = ANY (ARRAY['confident'::text, 'ambiguous'::text, 'ranked'::text, 'none'::text])))
);


--
-- Name: property_translations; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.property_translations (
    property_id character varying(50) NOT NULL,
    language character varying(16) NOT NULL,
    name text,
    payload jsonb NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    payload_meta jsonb
);


--
-- Name: push_notifications; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.push_notifications (
    notification_id character varying(64) NOT NULL,
    itinerary_id character varying(64),
    event_type character varying(128) NOT NULL,
    endpoint character varying(32) DEFAULT 'prod'::character varying,
    status character varying(32) DEFAULT 'PROCESSED'::character varying,
    property_hcn character varying(255),
    raw_payload jsonb NOT NULL,
    headers jsonb,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT push_notifications_status_check CHECK (((status)::text = ANY ((ARRAY['RECEIVED'::character varying, 'PROCESSED'::character varying, 'FAILED'::character varying, 'REJECTED'::character varying])::text[])))
);


--
-- Name: COLUMN push_notifications.itinerary_id; Type: COMMENT; Schema: own_portal; Owner: -
--

COMMENT ON COLUMN own_portal.push_notifications.itinerary_id IS 'No FK to own_portal.bookings by design: a webhook delivery must be journalled even for an itinerary this service never booked or has since removed.';


--
-- Name: region_aliases; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.region_aliases (
    id bigint NOT NULL,
    region_id character varying(64) NOT NULL,
    alias text NOT NULL,
    alias_norm text GENERATED ALWAYS AS (lower(btrim(alias))) STORED,
    created_by character varying(128),
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);


--
-- Name: region_aliases_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.region_aliases_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: region_aliases_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.region_aliases_id_seq OWNED BY own_portal.region_aliases.id;


--
-- Name: region_overrides; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.region_overrides (
    region_id character varying(64) NOT NULL,
    name text,
    name_full text,
    country_code character varying(8),
    center_latitude numeric(10,7),
    center_longitude numeric(10,7),
    notes text,
    updated_by character varying(128),
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);


--
-- Name: region_properties; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.region_properties (
    region_id character varying(64) NOT NULL,
    property_id character varying(64) NOT NULL
);


--
-- Name: retail_agencies; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_agencies (
    id bigint NOT NULL,
    organization_id bigint NOT NULL,
    parent_id bigint,
    name text NOT NULL,
    contact_email text,
    contact_phone text,
    default_language character varying(2) DEFAULT 'en'::character varying NOT NULL,
    default_currency character varying(3) DEFAULT 'USD'::character varying NOT NULL,
    commission_percent numeric(6,3),
    status character varying(16) DEFAULT 'active'::character varying NOT NULL,
    created_by text,
    updated_by text,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    credit_limit numeric(14,2) DEFAULT 0 NOT NULL,
    credit_currency character varying(3) DEFAULT 'USD'::character varying NOT NULL,
    card_commission_mode text DEFAULT 'deduct_at_payment'::text NOT NULL,
    country_code text,
    CONSTRAINT retail_agencies_card_commission_mode_check CHECK ((card_commission_mode = ANY (ARRAY['deduct_at_payment'::text, 'invoice_refund'::text]))),
    CONSTRAINT retail_agencies_child_has_commission CHECK (((parent_id IS NULL) OR (commission_percent IS NOT NULL))),
    CONSTRAINT retail_agencies_commission_percent_check CHECK (((commission_percent IS NULL) OR ((commission_percent >= (0)::numeric) AND (commission_percent <= (100)::numeric)))),
    CONSTRAINT retail_agencies_country_code_check CHECK (((country_code IS NULL) OR (country_code ~ '^[A-Z]{2}$'::text))),
    CONSTRAINT retail_agencies_credit_valid CHECK (((credit_limit >= (0)::numeric) AND ((credit_currency)::text ~ '^[A-Z]{3}$'::text))),
    CONSTRAINT retail_agencies_default_currency_check CHECK (((default_currency)::text ~ '^[A-Z]{3}$'::text)),
    CONSTRAINT retail_agencies_default_language_check CHECK (((default_language)::text = ANY ((ARRAY['en'::character varying, 'tr'::character varying])::text[]))),
    CONSTRAINT retail_agencies_name_check CHECK ((btrim(name) <> ''::text)),
    CONSTRAINT retail_agencies_not_own_parent CHECK (((parent_id IS NULL) OR (parent_id <> id))),
    CONSTRAINT retail_agencies_status_check CHECK (((status)::text = ANY ((ARRAY['active'::character varying, 'suspended'::character varying])::text[])))
);


--
-- Name: retail_agencies_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.retail_agencies ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.retail_agencies_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: retail_agency_closure; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_agency_closure (
    ancestor_id bigint NOT NULL,
    descendant_id bigint NOT NULL,
    depth integer NOT NULL,
    CONSTRAINT retail_agency_closure_depth_check CHECK ((depth >= 0))
);


--
-- Name: retail_agency_logos; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_agency_logos (
    agency_id bigint NOT NULL,
    content_type character varying(16) NOT NULL,
    data bytea NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_by text DEFAULT ''::text NOT NULL,
    CONSTRAINT retail_agency_logos_content_type_check CHECK (((content_type)::text = ANY ((ARRAY['image/png'::character varying, 'image/jpeg'::character varying])::text[]))),
    CONSTRAINT retail_agency_logos_data_check CHECK (((octet_length(data) >= 1) AND (octet_length(data) <= 1048576)))
);


--
-- Name: retail_booking_invoice_events; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_booking_invoice_events (
    id bigint NOT NULL,
    booking_id bigint NOT NULL,
    action character varying(10) NOT NULL,
    invoice_number character varying(64) DEFAULT ''::character varying NOT NULL,
    source text DEFAULT 'manual_upload'::text NOT NULL,
    actor text DEFAULT ''::text NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_booking_invoice_events_action_check CHECK (((action)::text = ANY ((ARRAY['upload'::character varying, 'replace'::character varying, 'delete'::character varying])::text[])))
);


--
-- Name: retail_booking_invoice_events_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.retail_booking_invoice_events_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: retail_booking_invoice_events_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.retail_booking_invoice_events_id_seq OWNED BY own_portal.retail_booking_invoice_events.id;


--
-- Name: retail_booking_invoices; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_booking_invoices (
    booking_id bigint NOT NULL,
    invoice_number character varying(64) NOT NULL,
    invoice_date date NOT NULL,
    amount numeric(14,2) NOT NULL,
    currency character(3) NOT NULL,
    source text DEFAULT 'manual_upload'::text NOT NULL,
    filename character varying(200) DEFAULT ''::character varying NOT NULL,
    content_type character varying(32),
    data bytea,
    uploaded_by text DEFAULT ''::text NOT NULL,
    uploaded_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_booking_invoices_amount_check CHECK ((amount > (0)::numeric)),
    CONSTRAINT retail_booking_invoices_check CHECK (((source <> 'manual_upload'::text) OR ((data IS NOT NULL) AND (content_type IS NOT NULL)))),
    CONSTRAINT retail_booking_invoices_data_check CHECK (((data IS NULL) OR ((octet_length(data) >= 1) AND (octet_length(data) <= 10485760)))),
    CONSTRAINT retail_booking_invoices_invoice_number_check CHECK ((length(btrim((invoice_number)::text)) > 0))
);


--
-- Name: retail_bookings; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_bookings (
    id bigint NOT NULL,
    itinerary_id text,
    agency_id bigint NOT NULL,
    user_id bigint NOT NULL,
    status character varying(16) NOT NULL,
    property_id text NOT NULL,
    hotel_name text NOT NULL,
    room_name text DEFAULT ''::text NOT NULL,
    board_type character varying(2) DEFAULT ''::character varying NOT NULL,
    board_name text DEFAULT ''::text NOT NULL,
    checkin date NOT NULL,
    checkout date NOT NULL,
    nights integer NOT NULL,
    adults integer NOT NULL,
    guest_first_name text NOT NULL,
    guest_last_name text NOT NULL,
    guest_email text NOT NULL,
    guest_phone text DEFAULT ''::text NOT NULL,
    special_requests text DEFAULT ''::text NOT NULL,
    currency character varying(3) NOT NULL,
    net_total numeric(14,2) NOT NULL,
    sale_total numeric(14,2) NOT NULL,
    markup_percent numeric(6,3) DEFAULT 0 NOT NULL,
    chain jsonb NOT NULL,
    supplier_total numeric(14,2) NOT NULL,
    supplier_currency character varying(3) NOT NULL,
    refundability character varying(24) NOT NULL,
    supplier_deadline timestamp with time zone,
    agency_deadline timestamp with time zone,
    buffer_hours integer DEFAULT 0 NOT NULL,
    payment_method character varying(16) NOT NULL,
    error text,
    cancelled_at timestamp with time zone,
    cancelled_by text,
    supplier_refund numeric(14,2),
    agency_refund numeric(14,2),
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    payment_session_id text,
    replaces_booking_id bigint,
    rooms jsonb,
    review_reason text,
    card_amount numeric(14,2),
    card_commission_mode text,
    cancel_replaced_on_confirm boolean DEFAULT false NOT NULL,
    CONSTRAINT retail_bookings_adults_check CHECK ((adults > 0)),
    CONSTRAINT retail_bookings_nights_check CHECK ((nights > 0)),
    CONSTRAINT retail_bookings_payment_method_check CHECK (((payment_method)::text = ANY ((ARRAY['credit'::character varying, 'card'::character varying])::text[]))),
    CONSTRAINT retail_bookings_status_check CHECK (((status)::text = ANY ((ARRAY['pending'::character varying, 'confirmed'::character varying, 'on_request'::character varying, 'failed'::character varying, 'cancelling'::character varying, 'cancel_review'::character varying, 'cancelled'::character varying])::text[])))
);


--
-- Name: retail_bookings_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.retail_bookings ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.retail_bookings_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: retail_commissions_payable; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_commissions_payable (
    id bigint NOT NULL,
    agency_id bigint NOT NULL,
    booking_id bigint NOT NULL,
    amount numeric(14,2) NOT NULL,
    reversed_amount numeric(14,2) DEFAULT 0 NOT NULL,
    currency character varying(3) NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_commissions_payable_amount_check CHECK ((amount > (0)::numeric)),
    CONSTRAINT retail_commissions_payable_reversed_amount_check CHECK ((reversed_amount >= (0)::numeric))
);


--
-- Name: retail_commissions_payable_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.retail_commissions_payable ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.retail_commissions_payable_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: retail_dispute_attachments; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_dispute_attachments (
    id bigint NOT NULL,
    dispute_id bigint NOT NULL,
    filename character varying(200) NOT NULL,
    content_type character varying(24) NOT NULL,
    size_bytes integer NOT NULL,
    data bytea NOT NULL,
    sf_content_version_id character varying(18),
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_dispute_attachments_content_type_check CHECK (((content_type)::text = ANY ((ARRAY['image/jpeg'::character varying, 'image/png'::character varying, 'application/pdf'::character varying])::text[]))),
    CONSTRAINT retail_dispute_attachments_data_check CHECK (((octet_length(data) >= 1) AND (octet_length(data) <= 5242880))),
    CONSTRAINT retail_dispute_attachments_size_bytes_check CHECK (((size_bytes >= 1) AND (size_bytes <= 5242880)))
);


--
-- Name: retail_dispute_attachments_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.retail_dispute_attachments_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: retail_dispute_attachments_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.retail_dispute_attachments_id_seq OWNED BY own_portal.retail_dispute_attachments.id;


--
-- Name: retail_dispute_messages; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_dispute_messages (
    id bigint NOT NULL,
    dispute_id bigint NOT NULL,
    user_id bigint,
    author text DEFAULT ''::text NOT NULL,
    body text NOT NULL,
    from_operations boolean DEFAULT false NOT NULL,
    sf_comment_id character varying(18),
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_dispute_messages_body_check CHECK (((char_length(body) >= 1) AND (char_length(body) <= 10000)))
);


--
-- Name: retail_dispute_messages_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.retail_dispute_messages_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: retail_dispute_messages_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.retail_dispute_messages_id_seq OWNED BY own_portal.retail_dispute_messages.id;


--
-- Name: retail_disputes; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_disputes (
    id bigint NOT NULL,
    booking_id bigint NOT NULL,
    agency_id bigint NOT NULL,
    user_id bigint NOT NULL,
    category character varying(32) NOT NULL,
    complaint_source character varying(16) NOT NULL,
    description text NOT NULL,
    requested_resolution text DEFAULT ''::text NOT NULL,
    requested_amount numeric(14,2),
    currency character varying(3) DEFAULT ''::character varying NOT NULL,
    status character varying(16) DEFAULT 'open'::character varying NOT NULL,
    sf_sync_status character varying(8) DEFAULT 'pending'::character varying NOT NULL,
    sf_case_id character varying(18),
    sf_case_number character varying(32),
    sf_status character varying(64),
    sf_attempts integer DEFAULT 0 NOT NULL,
    sf_last_error text,
    sf_next_attempt_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    sf_synced_at timestamp with time zone,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_disputes_category_check CHECK (((category)::text = ANY ((ARRAY['not_as_booked'::character varying, 'overbooking_walk'::character varying, 'wrong_price'::character varying, 'cancellation_noshow_charge'::character varying, 'other'::character varying])::text[]))),
    CONSTRAINT retail_disputes_complaint_source_check CHECK (((complaint_source)::text = ANY ((ARRAY['hotel'::character varying, 'agency_customer'::character varying])::text[]))),
    CONSTRAINT retail_disputes_description_check CHECK (((char_length(description) >= 1) AND (char_length(description) <= 5000))),
    CONSTRAINT retail_disputes_requested_amount_check CHECK (((requested_amount IS NULL) OR (requested_amount >= (0)::numeric))),
    CONSTRAINT retail_disputes_requested_resolution_check CHECK ((char_length(requested_resolution) <= 1000)),
    CONSTRAINT retail_disputes_sf_sync_status_check CHECK (((sf_sync_status)::text = ANY ((ARRAY['pending'::character varying, 'synced'::character varying])::text[]))),
    CONSTRAINT retail_disputes_status_check CHECK (((status)::text = ANY ((ARRAY['open'::character varying, 'in_review'::character varying, 'awaiting_agency'::character varying, 'resolved'::character varying, 'rejected'::character varying])::text[])))
);


--
-- Name: retail_disputes_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.retail_disputes_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: retail_disputes_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.retail_disputes_id_seq OWNED BY own_portal.retail_disputes.id;


--
-- Name: retail_ledger; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_ledger (
    id bigint NOT NULL,
    agency_id bigint NOT NULL,
    booking_id bigint,
    kind character varying(24) NOT NULL,
    amount numeric(14,2) NOT NULL,
    currency character varying(3) NOT NULL,
    note text DEFAULT ''::text NOT NULL,
    created_by text NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_ledger_kind_check CHECK (((kind)::text = ANY ((ARRAY['booking'::character varying, 'booking_reversal'::character varying, 'cancel_refund'::character varying, 'payment'::character varying, 'adjustment'::character varying, 'card_payment'::character varying, 'card_refund'::character varying])::text[])))
);


--
-- Name: retail_ledger_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.retail_ledger ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.retail_ledger_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: retail_notifications; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_notifications (
    id bigint NOT NULL,
    agency_id bigint NOT NULL,
    booking_id bigint,
    kind character varying(32) NOT NULL,
    recipients text NOT NULL,
    language character varying(2) NOT NULL,
    status character varying(8) NOT NULL,
    provider_id text,
    error text,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    offer_id bigint,
    CONSTRAINT retail_notifications_kind_check CHECK (((kind)::text = ANY ((ARRAY['booking_confirmed'::character varying, 'booking_on_request'::character varying, 'booking_supplier_confirmed'::character varying, 'booking_cancelled'::character varying, 'booking_changed'::character varying, 'credit_low'::character varying, 'voucher_shared'::character varying, 'invoice_uploaded'::character varying, 'offer_sent'::character varying, 'booking_rooms_cancelled'::character varying, 'booking_failed'::character varying])::text[]))),
    CONSTRAINT retail_notifications_status_check CHECK (((status)::text = ANY ((ARRAY['sent'::character varying, 'failed'::character varying, 'skipped'::character varying])::text[])))
);


--
-- Name: retail_notifications_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.retail_notifications ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.retail_notifications_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: retail_offer_lines; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_offer_lines (
    id bigint NOT NULL,
    offer_id bigint NOT NULL,
    property_id character varying(32) NOT NULL,
    hotel_name text NOT NULL,
    hotel_stars numeric(3,1) DEFAULT 0 NOT NULL,
    hotel_address text DEFAULT ''::text NOT NULL,
    hotel_city text DEFAULT ''::text NOT NULL,
    country_code character varying(2) DEFAULT ''::character varying NOT NULL,
    image_url text DEFAULT ''::text NOT NULL,
    room_name text DEFAULT ''::text NOT NULL,
    board_type character varying(8) DEFAULT ''::character varying NOT NULL,
    board_name text DEFAULT ''::text NOT NULL,
    refundability character varying(24) DEFAULT ''::character varying NOT NULL,
    cancel_deadline timestamp with time zone,
    deadline_known boolean DEFAULT false NOT NULL,
    checkin date NOT NULL,
    checkout date NOT NULL,
    nights integer NOT NULL,
    occupancies jsonb DEFAULT '[]'::jsonb NOT NULL,
    room_indexes jsonb,
    currency character varying(3) NOT NULL,
    base_amount numeric(14,2) NOT NULL,
    commission_percent numeric(7,3) DEFAULT 0 NOT NULL,
    markup_mode character varying(8) DEFAULT 'amount'::character varying NOT NULL,
    markup_value numeric(14,3) DEFAULT 0 NOT NULL,
    "position" integer DEFAULT 0 NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_offer_lines_base_amount_check CHECK ((base_amount >= (0)::numeric)),
    CONSTRAINT retail_offer_lines_commission_percent_check CHECK ((commission_percent >= (0)::numeric)),
    CONSTRAINT retail_offer_lines_markup_mode_check CHECK (((markup_mode)::text = ANY ((ARRAY['amount'::character varying, 'percent'::character varying])::text[]))),
    CONSTRAINT retail_offer_lines_markup_value_check CHECK ((markup_value >= (0)::numeric)),
    CONSTRAINT retail_offer_lines_nights_check CHECK ((nights >= 1))
);


--
-- Name: retail_offer_lines_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.retail_offer_lines ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.retail_offer_lines_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: retail_offers; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_offers (
    id bigint NOT NULL,
    agency_id bigint NOT NULL,
    user_id bigint NOT NULL,
    title character varying(200) DEFAULT ''::character varying NOT NULL,
    customer_name character varying(200) DEFAULT ''::character varying NOT NULL,
    notes text DEFAULT ''::text NOT NULL,
    currency character varying(3) DEFAULT ''::character varying NOT NULL,
    status character varying(8) DEFAULT 'draft'::character varying NOT NULL,
    last_sent_at timestamp with time zone,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_offers_status_check CHECK (((status)::text = ANY ((ARRAY['draft'::character varying, 'sent'::character varying])::text[])))
);


--
-- Name: retail_offers_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.retail_offers ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.retail_offers_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: retail_operator_actions; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_operator_actions (
    id bigint NOT NULL,
    action text NOT NULL,
    agency_id bigint NOT NULL,
    retail_booking_id bigint NOT NULL,
    itinerary_id text,
    operator text NOT NULL,
    organization_id bigint NOT NULL,
    room_indexes integer[],
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_operator_actions_action_check CHECK ((action = ANY (ARRAY['book'::text, 'cancel'::text, 'cancel_rooms'::text, 'simulated_cancel'::text, 'settle_room'::text, 'retry_settlement'::text])))
);


--
-- Name: retail_operator_actions_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.retail_operator_actions_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: retail_operator_actions_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.retail_operator_actions_id_seq OWNED BY own_portal.retail_operator_actions.id;


--
-- Name: retail_payment_parts; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_payment_parts (
    id bigint NOT NULL,
    session_id text NOT NULL,
    seq integer NOT NULL,
    gateway_ref text NOT NULL,
    amount numeric(14,2) NOT NULL,
    currency character varying(3) NOT NULL,
    status text NOT NULL,
    captured_amount numeric(14,2) DEFAULT 0 NOT NULL,
    refunded_amount numeric(14,2) DEFAULT 0 NOT NULL,
    card_brand text DEFAULT ''::text NOT NULL,
    card_last4 text DEFAULT ''::text NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    decline_code text DEFAULT ''::text NOT NULL,
    decline_reason text DEFAULT ''::text NOT NULL,
    risk_flagged boolean DEFAULT false NOT NULL,
    CONSTRAINT retail_payment_parts_amount_check CHECK ((amount > (0)::numeric)),
    CONSTRAINT retail_payment_parts_seq_check CHECK ((seq > 0))
);


--
-- Name: retail_payment_parts_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.retail_payment_parts ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.retail_payment_parts_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: retail_payment_sessions; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_payment_sessions (
    id text NOT NULL,
    agency_id bigint NOT NULL,
    user_id bigint NOT NULL,
    quote_id text NOT NULL,
    booking_id bigint,
    gateway text NOT NULL,
    status character varying(16) NOT NULL,
    currency character varying(3) NOT NULL,
    total numeric(14,2) NOT NULL,
    error text,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_payment_sessions_status_check CHECK (((status)::text = ANY ((ARRAY['open'::character varying, 'completing'::character varying, 'completed'::character varying, 'failed'::character varying, 'aborted'::character varying, 'capture_failed'::character varying])::text[]))),
    CONSTRAINT retail_payment_sessions_total_check CHECK ((total > (0)::numeric))
);


--
-- Name: retail_settings; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_settings (
    key text NOT NULL,
    value text NOT NULL,
    updated_by text,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_settings_key_check CHECK ((key = ANY (ARRAY['default_markup_percent'::text, 'cancel_buffer_hours'::text, 'search_stage_timeouts_ms'::text, 'proforma_vat_percent'::text])))
);


--
-- Name: retail_support_conversations; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_support_conversations (
    id bigint NOT NULL,
    user_id bigint NOT NULL,
    agency_id bigint NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);


--
-- Name: retail_support_conversations_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.retail_support_conversations_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: retail_support_conversations_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.retail_support_conversations_id_seq OWNED BY own_portal.retail_support_conversations.id;


--
-- Name: retail_support_messages; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_support_messages (
    id bigint NOT NULL,
    conversation_id bigint NOT NULL,
    user_id bigint NOT NULL,
    role character varying(10) NOT NULL,
    body text NOT NULL,
    actions jsonb,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_support_messages_body_check CHECK (((char_length(body) >= 1) AND (char_length(body) <= 10000))),
    CONSTRAINT retail_support_messages_role_check CHECK (((role)::text = ANY ((ARRAY['user'::character varying, 'assistant'::character varying])::text[])))
);


--
-- Name: retail_support_messages_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.retail_support_messages_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: retail_support_messages_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.retail_support_messages_id_seq OWNED BY own_portal.retail_support_messages.id;


--
-- Name: retail_support_ticket_messages; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_support_ticket_messages (
    id bigint NOT NULL,
    ticket_id bigint NOT NULL,
    user_id bigint,
    author text DEFAULT ''::text NOT NULL,
    body text NOT NULL,
    from_operations boolean DEFAULT false NOT NULL,
    sf_comment_id character varying(18),
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_support_ticket_messages_body_check CHECK (((char_length(body) >= 1) AND (char_length(body) <= 10000)))
);


--
-- Name: retail_support_ticket_messages_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.retail_support_ticket_messages_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: retail_support_ticket_messages_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.retail_support_ticket_messages_id_seq OWNED BY own_portal.retail_support_ticket_messages.id;


--
-- Name: retail_support_tickets; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_support_tickets (
    id bigint NOT NULL,
    conversation_id bigint,
    agency_id bigint NOT NULL,
    user_id bigint NOT NULL,
    booking_id bigint,
    subject character varying(200) NOT NULL,
    message text NOT NULL,
    transcript text DEFAULT ''::text NOT NULL,
    status character varying(16) DEFAULT 'open'::character varying NOT NULL,
    sf_sync_status character varying(8) DEFAULT 'pending'::character varying NOT NULL,
    sf_case_id character varying(18),
    sf_case_number character varying(32),
    sf_status character varying(64),
    sf_attempts integer DEFAULT 0 NOT NULL,
    sf_last_error text,
    sf_next_attempt_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    sf_synced_at timestamp with time zone,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_support_tickets_message_check CHECK (((char_length(message) >= 1) AND (char_length(message) <= 5000))),
    CONSTRAINT retail_support_tickets_sf_sync_status_check CHECK (((sf_sync_status)::text = ANY ((ARRAY['pending'::character varying, 'synced'::character varying])::text[]))),
    CONSTRAINT retail_support_tickets_status_check CHECK (((status)::text = ANY ((ARRAY['open'::character varying, 'in_review'::character varying, 'awaiting_agency'::character varying, 'resolved'::character varying, 'rejected'::character varying])::text[]))),
    CONSTRAINT retail_support_tickets_subject_check CHECK ((char_length((subject)::text) >= 1))
);


--
-- Name: retail_support_tickets_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.retail_support_tickets_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: retail_support_tickets_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.retail_support_tickets_id_seq OWNED BY own_portal.retail_support_tickets.id;


--
-- Name: retail_users; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.retail_users (
    id bigint NOT NULL,
    agency_id bigint NOT NULL,
    email text NOT NULL,
    email_norm text GENERATED ALWAYS AS (lower(btrim(email))) STORED,
    full_name text NOT NULL,
    password_hash text NOT NULL,
    role character varying(16) NOT NULL,
    language character varying(2),
    status character varying(16) DEFAULT 'active'::character varying NOT NULL,
    last_login_at timestamp with time zone,
    created_by text,
    updated_by text,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT retail_users_email_check CHECK ((POSITION(('@'::text) IN (email)) > 1)),
    CONSTRAINT retail_users_full_name_check CHECK ((btrim(full_name) <> ''::text)),
    CONSTRAINT retail_users_language_check CHECK (((language IS NULL) OR ((language)::text = ANY ((ARRAY['en'::character varying, 'tr'::character varying])::text[])))),
    CONSTRAINT retail_users_password_hash_check CHECK ((password_hash ~~ 'pbkdf2-sha256$%'::text)),
    CONSTRAINT retail_users_role_check CHECK (((role)::text = ANY ((ARRAY['admin'::character varying, 'operations'::character varying, 'accounting'::character varying, 'viewer'::character varying, 'sales_agent'::character varying])::text[]))),
    CONSTRAINT retail_users_status_check CHECK (((status)::text = ANY ((ARRAY['active'::character varying, 'disabled'::character varying])::text[])))
);


--
-- Name: retail_users_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.retail_users ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.retail_users_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: room_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.room_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: room_tags; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.room_tags (
    room_id character varying(64) NOT NULL,
    property_id character varying(64) NOT NULL,
    room_name text,
    room_category character varying(64),
    bed_count integer DEFAULT 0,
    bed_summary text,
    max_occupancy integer DEFAULT 0,
    max_adults integer DEFAULT 0,
    max_children integer DEFAULT 0,
    has_balcony boolean DEFAULT false,
    has_kitchen boolean DEFAULT false,
    has_wifi boolean DEFAULT false,
    has_air_conditioning boolean DEFAULT false,
    is_non_smoking boolean DEFAULT true,
    view_type character varying(64),
    bathroom_type character varying(64),
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP,
    room_class character varying(64),
    bed_type character varying(64)
);


--
-- Name: rooms; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.rooms (
    room_id character varying(64) NOT NULL,
    property_id character varying(64) NOT NULL,
    name text NOT NULL,
    descriptions jsonb,
    amenities jsonb,
    bed_groups jsonb,
    occupancy jsonb,
    area_sq_m numeric,
    area_sq_ft numeric,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP,
    supplier_id bigint,
    supplier_code character varying(128),
    amenity_ids integer[]
);
ALTER TABLE ONLY own_portal.rooms ALTER COLUMN property_id SET (n_distinct=-0.15);


--
-- Name: schema_migrations; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.schema_migrations (
    file text NOT NULL,
    checksum text NOT NULL,
    applied_at timestamp with time zone DEFAULT now() NOT NULL
);


--
-- Name: supplier_access_rule_events; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.supplier_access_rule_events (
    id bigint NOT NULL,
    organization_id bigint NOT NULL,
    subject_kind character varying(16) NOT NULL,
    subject_id bigint NOT NULL,
    before_codes text[],
    after_codes text[],
    actor text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT supplier_access_rule_events_subject_kind_check CHECK (((subject_kind)::text = ANY ((ARRAY['client'::character varying, 'retail_agency'::character varying])::text[])))
);


--
-- Name: supplier_access_rule_events_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.supplier_access_rule_events ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.supplier_access_rule_events_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: supplier_access_rules; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.supplier_access_rules (
    id bigint NOT NULL,
    organization_id bigint NOT NULL,
    client_id bigint,
    retail_agency_id bigint,
    supplier_codes text[] DEFAULT '{}'::text[] NOT NULL,
    created_by text DEFAULT ''::text NOT NULL,
    updated_by text DEFAULT ''::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT supplier_access_rules_one_subject CHECK ((num_nonnulls(client_id, retail_agency_id) = 1))
);


--
-- Name: supplier_access_rules_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.supplier_access_rules ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.supplier_access_rules_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: supplier_accounts; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.supplier_accounts (
    id bigint NOT NULL,
    supplier_id bigint NOT NULL,
    adapter_id bigint NOT NULL,
    code text NOT NULL,
    name text NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    client_id bigint,
    retail_agency_id bigint,
    secret_ciphertext bytea NOT NULL,
    secret_nonce bytea NOT NULL,
    secret_key_version integer NOT NULL,
    created_by text DEFAULT ''::text NOT NULL,
    updated_by text DEFAULT ''::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT ck_supplier_accounts_code CHECK ((code ~ '^[a-z0-9_-]{1,64}$'::text)),
    CONSTRAINT ck_supplier_accounts_name CHECK ((btrim(name) <> ''::text)),
    CONSTRAINT ck_supplier_accounts_secret CHECK (((octet_length(secret_ciphertext) > 0) AND (octet_length(secret_nonce) = 12) AND (secret_key_version > 0)))
);


--
-- Name: supplier_accounts_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.supplier_accounts ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.supplier_accounts_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: supplier_adapter_profiles; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.supplier_adapter_profiles (
    id bigint NOT NULL,
    supplier_id bigint NOT NULL,
    adapter_id bigint NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    endpoint text,
    configuration jsonb DEFAULT '{}'::jsonb NOT NULL,
    secret_ciphertext bytea,
    secret_nonce bytea,
    secret_key_version integer,
    created_by text,
    updated_by text,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT ck_supplier_adapter_profiles_secret_material CHECK ((((secret_ciphertext IS NULL) AND (secret_nonce IS NULL) AND (secret_key_version IS NULL)) OR ((secret_ciphertext IS NOT NULL) AND (octet_length(secret_ciphertext) > 0) AND (secret_nonce IS NOT NULL) AND (octet_length(secret_nonce) = 12) AND (secret_key_version IS NOT NULL) AND (secret_key_version > 0))))
);


--
-- Name: supplier_adapter_profiles_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.supplier_adapter_profiles ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.supplier_adapter_profiles_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: supplier_booking_incidents; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.supplier_booking_incidents (
    id bigint NOT NULL,
    booking_id character varying(64) NOT NULL,
    itinerary_id character varying(64) NOT NULL,
    client_id text DEFAULT ''::text NOT NULL,
    kind character varying(32) NOT NULL,
    supplier_code character varying(128) NOT NULL,
    supplier_ref_id text,
    supplier_lookup_key character varying(128),
    idempotency_key character varying(64),
    supplier_status character varying(64),
    hold_id bigint,
    guest_name text,
    property_id text,
    property_name text,
    checkin_date date,
    checkout_date date,
    total_amount numeric(12,4),
    currency character varying(8),
    failure_reason text,
    sf_case_id character varying(32),
    sf_case_number character varying(32),
    sf_attempts integer DEFAULT 0 NOT NULL,
    sf_last_error text,
    sf_next_attempt_at timestamp with time zone DEFAULT now() NOT NULL,
    sf_claimed_until timestamp with time zone,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    synced_at timestamp with time zone,
    CONSTRAINT supplier_booking_incidents_kind_check CHECK (((kind)::text = ANY ((ARRAY['exists_at_supplier'::character varying, 'outcome_unknown'::character varying, 'change_old_not_cancelled'::character varying])::text[])))
);


--
-- Name: supplier_booking_incidents_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.supplier_booking_incidents ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.supplier_booking_incidents_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: supplier_commercial_terms; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.supplier_commercial_terms (
    supplier_id bigint NOT NULL,
    payment_type text NOT NULL,
    payment_period text NOT NULL,
    invoice_period text NOT NULL,
    currency character(3) NOT NULL,
    credit_limit numeric(18,2) DEFAULT 0,
    custom_period_explanation text,
    internal_note text,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT ck_supplier_terms_credit_limit CHECK ((credit_limit >= (0)::numeric)),
    CONSTRAINT ck_supplier_terms_currency CHECK ((currency ~ '^[A-Z]{3}$'::text)),
    CONSTRAINT ck_supplier_terms_custom_explanation CHECK ((((payment_period <> 'custom'::text) AND (invoice_period <> 'custom'::text)) OR (NULLIF(btrim(custom_period_explanation), ''::text) IS NOT NULL))),
    CONSTRAINT ck_supplier_terms_invoice_period CHECK ((invoice_period = ANY (ARRAY['daily'::text, 'weekly'::text, 'biweekly'::text, 'monthly'::text, 'custom'::text]))),
    CONSTRAINT ck_supplier_terms_payment_period CHECK ((payment_period = ANY (ARRAY['daily'::text, 'weekly'::text, 'biweekly'::text, 'monthly'::text, 'custom'::text]))),
    CONSTRAINT ck_supplier_terms_payment_type CHECK ((payment_type = ANY (ARRAY['bank_transfer'::text, 'credit_card'::text, 'virtual_card'::text, 'direct_debit'::text, 'prepaid'::text, 'postpaid'::text])))
);


--
-- Name: supplier_credential_read_audit; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.supplier_credential_read_audit (
    id bigint NOT NULL,
    actor_id text NOT NULL,
    organization_id bigint NOT NULL,
    supplier_id bigint NOT NULL,
    profile_id bigint NOT NULL,
    field_names text[] NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT ck_supplier_credential_read_audit_fields CHECK ((cardinality(field_names) > 0))
);


--
-- Name: supplier_credential_read_audit_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

ALTER TABLE own_portal.supplier_credential_read_audit ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME own_portal.supplier_credential_read_audit_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: supplier_sync_state; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.supplier_sync_state (
    supplier_id bigint NOT NULL,
    entity character varying(32) NOT NULL,
    cursor_token text,
    cursor_scope text,
    watermark timestamp with time zone,
    run_started_at timestamp with time zone,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);


--
-- Name: suppliers; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.suppliers (
    id bigint NOT NULL,
    name text NOT NULL,
    name_norm text GENERATED ALWAYS AS (lower(btrim(name))) STORED,
    status character varying(16) DEFAULT 'active'::character varying NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    code character varying(32),
    endpoint text,
    notes text,
    capabilities jsonb,
    priority integer DEFAULT 100 NOT NULL,
    organization_id bigint NOT NULL
);


--
-- Name: suppliers_id_seq; Type: SEQUENCE; Schema: own_portal; Owner: -
--

CREATE SEQUENCE own_portal.suppliers_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: suppliers_id_seq; Type: SEQUENCE OWNED BY; Schema: own_portal; Owner: -
--

ALTER SEQUENCE own_portal.suppliers_id_seq OWNED BY own_portal.suppliers.id;


--
-- Name: sync_state; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.sync_state (
    key text NOT NULL,
    value text,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);


--
-- Name: tax_name_mappings; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.tax_name_mappings (
    supplier_code text NOT NULL,
    name text NOT NULL,
    tax_type text NOT NULL,
    updated_by text DEFAULT ''::text NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT tax_name_mappings_name_check CHECK (((name = lower(btrim(name))) AND (name <> ''::text))),
    CONSTRAINT tax_name_mappings_supplier_code_check CHECK (((supplier_code = lower(btrim(supplier_code))) AND (supplier_code <> ''::text)))
);


--
-- Name: tax_supplier_notices; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.tax_supplier_notices (
    supplier_code text NOT NULL,
    notice text NOT NULL,
    updated_by text DEFAULT ''::text NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT tax_supplier_notices_notice_check CHECK ((notice = 'tax_recovery'::text)),
    CONSTRAINT tax_supplier_notices_supplier_code_check CHECK (((supplier_code = lower(btrim(supplier_code))) AND (supplier_code <> ''::text)))
);


--
-- Name: tax_types; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.tax_types (
    code text NOT NULL,
    category text NOT NULL,
    label_en text NOT NULL,
    label_tr text NOT NULL,
    updated_by text DEFAULT ''::text NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT tax_types_category_check CHECK ((category = ANY (ARRAY['tax'::text, 'service_fee'::text, 'property_fee'::text, 'resort_fee'::text, 'other'::text]))),
    CONSTRAINT tax_types_code_check CHECK ((code ~ '^[a-z0-9_]{1,64}$'::text)),
    CONSTRAINT tax_types_label_en_check CHECK ((btrim(label_en) <> ''::text)),
    CONSTRAINT tax_types_label_tr_check CHECK ((btrim(label_tr) <> ''::text))
);


--
-- Name: tax_unmapped; Type: TABLE; Schema: own_portal; Owner: -
--

CREATE TABLE own_portal.tax_unmapped (
    supplier_code text NOT NULL,
    name text NOT NULL,
    first_seen_at timestamp with time zone DEFAULT now() NOT NULL,
    last_seen_at timestamp with time zone DEFAULT now() NOT NULL,
    seen_count bigint DEFAULT 1 NOT NULL
);


--
-- Name: batch_runs id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.batch_runs ALTER COLUMN id SET DEFAULT nextval('own_portal.batch_runs_id_seq'::regclass);


--
-- Name: canonical_merges id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.canonical_merges ALTER COLUMN id SET DEFAULT nextval('own_portal.canonical_merges_id_seq'::regclass);


--
-- Name: canonical_splits id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.canonical_splits ALTER COLUMN id SET DEFAULT nextval('own_portal.canonical_splits_id_seq'::regclass);


--
-- Name: mapping_import_rows id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.mapping_import_rows ALTER COLUMN id SET DEFAULT nextval('own_portal.mapping_import_rows_id_seq'::regclass);


--
-- Name: mapping_imports id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.mapping_imports ALTER COLUMN id SET DEFAULT nextval('own_portal.mapping_imports_id_seq'::regclass);


--
-- Name: mapping_proposals id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.mapping_proposals ALTER COLUMN id SET DEFAULT nextval('own_portal.mapping_proposals_id_seq'::regclass);


--
-- Name: matching_audits id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.matching_audits ALTER COLUMN id SET DEFAULT nextval('own_portal.matching_audits_id_seq'::regclass);


--
-- Name: partner_webhook_deliveries id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.partner_webhook_deliveries ALTER COLUMN id SET DEFAULT nextval('own_portal.partner_webhook_deliveries_id_seq'::regclass);


--
-- Name: price_disputes id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.price_disputes ALTER COLUMN id SET DEFAULT nextval('own_portal.price_disputes_id_seq'::regclass);


--
-- Name: region_aliases id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.region_aliases ALTER COLUMN id SET DEFAULT nextval('own_portal.region_aliases_id_seq'::regclass);


--
-- Name: retail_booking_invoice_events id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_booking_invoice_events ALTER COLUMN id SET DEFAULT nextval('own_portal.retail_booking_invoice_events_id_seq'::regclass);


--
-- Name: retail_dispute_attachments id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_dispute_attachments ALTER COLUMN id SET DEFAULT nextval('own_portal.retail_dispute_attachments_id_seq'::regclass);


--
-- Name: retail_dispute_messages id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_dispute_messages ALTER COLUMN id SET DEFAULT nextval('own_portal.retail_dispute_messages_id_seq'::regclass);


--
-- Name: retail_disputes id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_disputes ALTER COLUMN id SET DEFAULT nextval('own_portal.retail_disputes_id_seq'::regclass);


--
-- Name: retail_operator_actions id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_operator_actions ALTER COLUMN id SET DEFAULT nextval('own_portal.retail_operator_actions_id_seq'::regclass);


--
-- Name: retail_support_conversations id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_conversations ALTER COLUMN id SET DEFAULT nextval('own_portal.retail_support_conversations_id_seq'::regclass);


--
-- Name: retail_support_messages id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_messages ALTER COLUMN id SET DEFAULT nextval('own_portal.retail_support_messages_id_seq'::regclass);


--
-- Name: retail_support_ticket_messages id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_ticket_messages ALTER COLUMN id SET DEFAULT nextval('own_portal.retail_support_ticket_messages_id_seq'::regclass);


--
-- Name: retail_support_tickets id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_tickets ALTER COLUMN id SET DEFAULT nextval('own_portal.retail_support_tickets_id_seq'::regclass);


--
-- Name: suppliers id; Type: DEFAULT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.suppliers ALTER COLUMN id SET DEFAULT nextval('own_portal.suppliers_id_seq'::regclass);


--
-- Name: adapters adapters_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.adapters
    ADD CONSTRAINT adapters_pkey PRIMARY KEY (id);


--
-- Name: amenity_defs amenity_defs_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.amenity_defs
    ADD CONSTRAINT amenity_defs_pkey PRIMARY KEY (id);


--
-- Name: api_credential_events api_credential_events_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.api_credential_events
    ADD CONSTRAINT api_credential_events_pkey PRIMARY KEY (id);


--
-- Name: api_credentials api_credentials_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.api_credentials
    ADD CONSTRAINT api_credentials_pkey PRIMARY KEY (id);


--
-- Name: batch_runs batch_runs_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.batch_runs
    ADD CONSTRAINT batch_runs_pkey PRIMARY KEY (id);


--
-- Name: booking_change_requests booking_change_requests_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.booking_change_requests
    ADD CONSTRAINT booking_change_requests_pkey PRIMARY KEY (change_request_id);


--
-- Name: booking_changes booking_changes_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.booking_changes
    ADD CONSTRAINT booking_changes_pkey PRIMARY KEY (change_id);


--
-- Name: booking_lines booking_lines_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.booking_lines
    ADD CONSTRAINT booking_lines_pkey PRIMARY KEY (id);


--
-- Name: booking_room_cancellations booking_room_cancellations_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.booking_room_cancellations
    ADD CONSTRAINT booking_room_cancellations_pkey PRIMARY KEY (id);


--
-- Name: bookings bookings_itinerary_id_key; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.bookings
    ADD CONSTRAINT bookings_itinerary_id_key UNIQUE (itinerary_id);


--
-- Name: bookings bookings_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.bookings
    ADD CONSTRAINT bookings_pkey PRIMARY KEY (booking_id);


--
-- Name: canonical_merges canonical_merges_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.canonical_merges
    ADD CONSTRAINT canonical_merges_pkey PRIMARY KEY (id);


--
-- Name: canonical_splits canonical_splits_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.canonical_splits
    ADD CONSTRAINT canonical_splits_pkey PRIMARY KEY (id);


--
-- Name: client_credit_reservations client_credit_reservations_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.client_credit_reservations
    ADD CONSTRAINT client_credit_reservations_pkey PRIMARY KEY (id);


--
-- Name: client_payments client_payments_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.client_payments
    ADD CONSTRAINT client_payments_pkey PRIMARY KEY (id);


--
-- Name: client_retail_link_events client_retail_link_events_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.client_retail_link_events
    ADD CONSTRAINT client_retail_link_events_pkey PRIMARY KEY (id);


--
-- Name: client_retail_links client_retail_links_agency_id_key; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.client_retail_links
    ADD CONSTRAINT client_retail_links_agency_id_key UNIQUE (agency_id);


--
-- Name: client_retail_links client_retail_links_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.client_retail_links
    ADD CONSTRAINT client_retail_links_pkey PRIMARY KEY (client_id);


--
-- Name: clients clients_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.clients
    ADD CONSTRAINT clients_pkey PRIMARY KEY (id);


--
-- Name: commerce_attempts commerce_attempts_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.commerce_attempts
    ADD CONSTRAINT commerce_attempts_pkey PRIMARY KEY (id);


--
-- Name: destination_members destination_members_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.destination_members
    ADD CONSTRAINT destination_members_pkey PRIMARY KEY (region_id);


--
-- Name: destination_polygon_parts destination_polygon_parts_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.destination_polygon_parts
    ADD CONSTRAINT destination_polygon_parts_pkey PRIMARY KEY (destination_id, part_no);


--
-- Name: destinations destinations_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.destinations
    ADD CONSTRAINT destinations_pkey PRIMARY KEY (destination_id);


--
-- Name: external_buildings external_buildings_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.external_buildings
    ADD CONSTRAINT external_buildings_pkey PRIMARY KEY (source, building_id);


--
-- Name: external_places external_places_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.external_places
    ADD CONSTRAINT external_places_pkey PRIMARY KEY (source, place_id);


--
-- Name: fx_rates fx_rates_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.fx_rates
    ADD CONSTRAINT fx_rates_pkey PRIMARY KEY (currency_code);


--
-- Name: hotel_members hotel_members_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.hotel_members
    ADD CONSTRAINT hotel_members_pkey PRIMARY KEY (property_id);


--
-- Name: hotel_room_members hotel_room_members_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.hotel_room_members
    ADD CONSTRAINT hotel_room_members_pkey PRIMARY KEY (source_room_id);


--
-- Name: hotel_rooms hotel_rooms_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.hotel_rooms
    ADD CONSTRAINT hotel_rooms_pkey PRIMARY KEY (room_id);


--
-- Name: hotels hotels_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.hotels
    ADD CONSTRAINT hotels_pkey PRIMARY KEY (hotel_id);


--
-- Name: image_cdn_allowlist image_cdn_allowlist_cidr_key; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.image_cdn_allowlist
    ADD CONSTRAINT image_cdn_allowlist_cidr_key UNIQUE (cidr);


--
-- Name: image_cdn_allowlist image_cdn_allowlist_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.image_cdn_allowlist
    ADD CONSTRAINT image_cdn_allowlist_pkey PRIMARY KEY (id);


--
-- Name: image_cdn_usage_daily image_cdn_usage_daily_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.image_cdn_usage_daily
    ADD CONSTRAINT image_cdn_usage_daily_pkey PRIMARY KEY (day, client_ip, allowlist_id, outcome);


--
-- Name: internal_api_tokens internal_api_tokens_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.internal_api_tokens
    ADD CONSTRAINT internal_api_tokens_pkey PRIMARY KEY (id);


--
-- Name: juniper_catalogue juniper_catalogue_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.juniper_catalogue
    ADD CONSTRAINT juniper_catalogue_pkey PRIMARY KEY (kind, type_code);


--
-- Name: juniper_jpcode_synonyms juniper_jpcode_synonyms_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.juniper_jpcode_synonyms
    ADD CONSTRAINT juniper_jpcode_synonyms_pkey PRIMARY KEY (synonym);


--
-- Name: juniper_rooms juniper_rooms_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.juniper_rooms
    ADD CONSTRAINT juniper_rooms_pkey PRIMARY KEY (jr_code);


--
-- Name: live_offer_holds live_offer_holds_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.live_offer_holds
    ADD CONSTRAINT live_offer_holds_pkey PRIMARY KEY (id);


--
-- Name: live_offer_holds live_offer_holds_token_hash_key; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.live_offer_holds
    ADD CONSTRAINT live_offer_holds_token_hash_key UNIQUE (token_hash);


--
-- Name: mapping_import_rows mapping_import_rows_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.mapping_import_rows
    ADD CONSTRAINT mapping_import_rows_pkey PRIMARY KEY (id);


--
-- Name: mapping_imports mapping_imports_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.mapping_imports
    ADD CONSTRAINT mapping_imports_pkey PRIMARY KEY (id);


--
-- Name: mapping_proposal_evidence mapping_proposal_evidence_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.mapping_proposal_evidence
    ADD CONSTRAINT mapping_proposal_evidence_pkey PRIMARY KEY (entity_type, id_a, id_b);


--
-- Name: mapping_proposals mapping_proposals_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.mapping_proposals
    ADD CONSTRAINT mapping_proposals_pkey PRIMARY KEY (id);


--
-- Name: mapping_stats mapping_stats_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.mapping_stats
    ADD CONSTRAINT mapping_stats_pkey PRIMARY KEY (id);


--
-- Name: markup_rules markup_rules_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.markup_rules
    ADD CONSTRAINT markup_rules_pkey PRIMARY KEY (rule_id);


--
-- Name: matching_audits matching_audits_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.matching_audits
    ADD CONSTRAINT matching_audits_pkey PRIMARY KEY (id);


--
-- Name: organization_audit_events organization_audit_events_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.organization_audit_events
    ADD CONSTRAINT organization_audit_events_pkey PRIMARY KEY (id);


--
-- Name: organizations organizations_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.organizations
    ADD CONSTRAINT organizations_pkey PRIMARY KEY (id);


--
-- Name: partner_webhook_deliveries partner_webhook_deliveries_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.partner_webhook_deliveries
    ADD CONSTRAINT partner_webhook_deliveries_pkey PRIMARY KEY (id);


--
-- Name: partner_webhook_subscriptions partner_webhook_subscriptions_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.partner_webhook_subscriptions
    ADD CONSTRAINT partner_webhook_subscriptions_pkey PRIMARY KEY (client_id);


--
-- Name: portal_users portal_users_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.portal_users
    ADD CONSTRAINT portal_users_pkey PRIMARY KEY (id);


--
-- Name: price_disputes price_disputes_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.price_disputes
    ADD CONSTRAINT price_disputes_pkey PRIMARY KEY (id);


--
-- Name: properties properties_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.properties
    ADD CONSTRAINT properties_pkey PRIMARY KEY (property_id);


--
-- Name: property_buildings property_buildings_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.property_buildings
    ADD CONSTRAINT property_buildings_pkey PRIMARY KEY (property_id, source);


--
-- Name: property_image_hashes property_image_hashes_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.property_image_hashes
    ADD CONSTRAINT property_image_hashes_pkey PRIMARY KEY (property_id, url_key);


--
-- Name: property_messages property_messages_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.property_messages
    ADD CONSTRAINT property_messages_pkey PRIMARY KEY (message_id);


--
-- Name: property_places property_places_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.property_places
    ADD CONSTRAINT property_places_pkey PRIMARY KEY (property_id, source, rank);


--
-- Name: property_translations property_translations_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.property_translations
    ADD CONSTRAINT property_translations_pkey PRIMARY KEY (property_id, language);


--
-- Name: push_notifications push_notifications_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.push_notifications
    ADD CONSTRAINT push_notifications_pkey PRIMARY KEY (notification_id);


--
-- Name: region_aliases region_aliases_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.region_aliases
    ADD CONSTRAINT region_aliases_pkey PRIMARY KEY (id);


--
-- Name: region_overrides region_overrides_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.region_overrides
    ADD CONSTRAINT region_overrides_pkey PRIMARY KEY (region_id);


--
-- Name: region_properties region_properties_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.region_properties
    ADD CONSTRAINT region_properties_pkey PRIMARY KEY (region_id, property_id);


--
-- Name: regions regions_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.regions
    ADD CONSTRAINT regions_pkey PRIMARY KEY (region_id);


--
-- Name: retail_agencies retail_agencies_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_agencies
    ADD CONSTRAINT retail_agencies_pkey PRIMARY KEY (id);


--
-- Name: retail_agency_closure retail_agency_closure_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_agency_closure
    ADD CONSTRAINT retail_agency_closure_pkey PRIMARY KEY (ancestor_id, descendant_id);


--
-- Name: retail_agency_logos retail_agency_logos_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_agency_logos
    ADD CONSTRAINT retail_agency_logos_pkey PRIMARY KEY (agency_id);


--
-- Name: retail_booking_invoice_events retail_booking_invoice_events_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_booking_invoice_events
    ADD CONSTRAINT retail_booking_invoice_events_pkey PRIMARY KEY (id);


--
-- Name: retail_booking_invoices retail_booking_invoices_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_booking_invoices
    ADD CONSTRAINT retail_booking_invoices_pkey PRIMARY KEY (booking_id);


--
-- Name: retail_bookings retail_bookings_itinerary_id_key; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_bookings
    ADD CONSTRAINT retail_bookings_itinerary_id_key UNIQUE (itinerary_id);


--
-- Name: retail_bookings retail_bookings_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_bookings
    ADD CONSTRAINT retail_bookings_pkey PRIMARY KEY (id);


--
-- Name: retail_commissions_payable retail_commissions_payable_booking_id_key; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_commissions_payable
    ADD CONSTRAINT retail_commissions_payable_booking_id_key UNIQUE (booking_id);


--
-- Name: retail_commissions_payable retail_commissions_payable_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_commissions_payable
    ADD CONSTRAINT retail_commissions_payable_pkey PRIMARY KEY (id);


--
-- Name: retail_dispute_attachments retail_dispute_attachments_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_dispute_attachments
    ADD CONSTRAINT retail_dispute_attachments_pkey PRIMARY KEY (id);


--
-- Name: retail_dispute_messages retail_dispute_messages_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_dispute_messages
    ADD CONSTRAINT retail_dispute_messages_pkey PRIMARY KEY (id);


--
-- Name: retail_disputes retail_disputes_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_disputes
    ADD CONSTRAINT retail_disputes_pkey PRIMARY KEY (id);


--
-- Name: retail_ledger retail_ledger_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_ledger
    ADD CONSTRAINT retail_ledger_pkey PRIMARY KEY (id);


--
-- Name: retail_notifications retail_notifications_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_notifications
    ADD CONSTRAINT retail_notifications_pkey PRIMARY KEY (id);


--
-- Name: retail_offer_lines retail_offer_lines_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_offer_lines
    ADD CONSTRAINT retail_offer_lines_pkey PRIMARY KEY (id);


--
-- Name: retail_offers retail_offers_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_offers
    ADD CONSTRAINT retail_offers_pkey PRIMARY KEY (id);


--
-- Name: retail_operator_actions retail_operator_actions_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_operator_actions
    ADD CONSTRAINT retail_operator_actions_pkey PRIMARY KEY (id);


--
-- Name: retail_payment_parts retail_payment_parts_gateway_ref_key; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_payment_parts
    ADD CONSTRAINT retail_payment_parts_gateway_ref_key UNIQUE (gateway_ref);


--
-- Name: retail_payment_parts retail_payment_parts_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_payment_parts
    ADD CONSTRAINT retail_payment_parts_pkey PRIMARY KEY (id);


--
-- Name: retail_payment_parts retail_payment_parts_session_id_seq_key; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_payment_parts
    ADD CONSTRAINT retail_payment_parts_session_id_seq_key UNIQUE (session_id, seq);


--
-- Name: retail_payment_sessions retail_payment_sessions_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_payment_sessions
    ADD CONSTRAINT retail_payment_sessions_pkey PRIMARY KEY (id);


--
-- Name: retail_settings retail_settings_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_settings
    ADD CONSTRAINT retail_settings_pkey PRIMARY KEY (key);


--
-- Name: retail_support_conversations retail_support_conversations_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_conversations
    ADD CONSTRAINT retail_support_conversations_pkey PRIMARY KEY (id);


--
-- Name: retail_support_messages retail_support_messages_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_messages
    ADD CONSTRAINT retail_support_messages_pkey PRIMARY KEY (id);


--
-- Name: retail_support_ticket_messages retail_support_ticket_messages_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_ticket_messages
    ADD CONSTRAINT retail_support_ticket_messages_pkey PRIMARY KEY (id);


--
-- Name: retail_support_tickets retail_support_tickets_conversation_id_key; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_tickets
    ADD CONSTRAINT retail_support_tickets_conversation_id_key UNIQUE (conversation_id);


--
-- Name: retail_support_tickets retail_support_tickets_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_tickets
    ADD CONSTRAINT retail_support_tickets_pkey PRIMARY KEY (id);


--
-- Name: retail_users retail_users_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_users
    ADD CONSTRAINT retail_users_pkey PRIMARY KEY (id);


--
-- Name: room_tags room_tags_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.room_tags
    ADD CONSTRAINT room_tags_pkey PRIMARY KEY (room_id);


--
-- Name: rooms rooms_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.rooms
    ADD CONSTRAINT rooms_pkey PRIMARY KEY (room_id) INCLUDE (property_id);


--
-- Name: schema_migrations schema_migrations_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.schema_migrations
    ADD CONSTRAINT schema_migrations_pkey PRIMARY KEY (file);


--
-- Name: supplier_access_rule_events supplier_access_rule_events_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_access_rule_events
    ADD CONSTRAINT supplier_access_rule_events_pkey PRIMARY KEY (id);


--
-- Name: supplier_access_rules supplier_access_rules_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_access_rules
    ADD CONSTRAINT supplier_access_rules_pkey PRIMARY KEY (id);


--
-- Name: supplier_accounts supplier_accounts_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_accounts
    ADD CONSTRAINT supplier_accounts_pkey PRIMARY KEY (id);


--
-- Name: supplier_adapter_profiles supplier_adapter_profiles_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_adapter_profiles
    ADD CONSTRAINT supplier_adapter_profiles_pkey PRIMARY KEY (id);


--
-- Name: supplier_booking_incidents supplier_booking_incidents_booking_id_key; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_booking_incidents
    ADD CONSTRAINT supplier_booking_incidents_booking_id_key UNIQUE (booking_id);


--
-- Name: supplier_booking_incidents supplier_booking_incidents_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_booking_incidents
    ADD CONSTRAINT supplier_booking_incidents_pkey PRIMARY KEY (id);


--
-- Name: supplier_commercial_terms supplier_commercial_terms_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_commercial_terms
    ADD CONSTRAINT supplier_commercial_terms_pkey PRIMARY KEY (supplier_id);


--
-- Name: supplier_credential_read_audit supplier_credential_read_audit_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_credential_read_audit
    ADD CONSTRAINT supplier_credential_read_audit_pkey PRIMARY KEY (id);


--
-- Name: supplier_sync_state supplier_sync_state_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_sync_state
    ADD CONSTRAINT supplier_sync_state_pkey PRIMARY KEY (supplier_id, entity);


--
-- Name: suppliers suppliers_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.suppliers
    ADD CONSTRAINT suppliers_pkey PRIMARY KEY (id);


--
-- Name: sync_state sync_state_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.sync_state
    ADD CONSTRAINT sync_state_pkey PRIMARY KEY (key);


--
-- Name: tax_name_mappings tax_name_mappings_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.tax_name_mappings
    ADD CONSTRAINT tax_name_mappings_pkey PRIMARY KEY (supplier_code, name);


--
-- Name: tax_supplier_notices tax_supplier_notices_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.tax_supplier_notices
    ADD CONSTRAINT tax_supplier_notices_pkey PRIMARY KEY (supplier_code);


--
-- Name: tax_types tax_types_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.tax_types
    ADD CONSTRAINT tax_types_pkey PRIMARY KEY (code);


--
-- Name: tax_unmapped tax_unmapped_pkey; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.tax_unmapped
    ADD CONSTRAINT tax_unmapped_pkey PRIMARY KEY (supplier_code, name);


--
-- Name: adapters uq_adapters_code; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.adapters
    ADD CONSTRAINT uq_adapters_code UNIQUE (code);


--
-- Name: booking_lines uq_booking_lines_booking_line_num; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.booking_lines
    ADD CONSTRAINT uq_booking_lines_booking_line_num UNIQUE (booking_id, line_number);


--
-- Name: internal_api_tokens uq_internal_api_tokens_hash; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.internal_api_tokens
    ADD CONSTRAINT uq_internal_api_tokens_hash UNIQUE (token_hash);


--
-- Name: organization_modules uq_organization_modules_organization_module; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.organization_modules
    ADD CONSTRAINT uq_organization_modules_organization_module UNIQUE (organization_id, module);


--
-- Name: organizations uq_organizations_slug_normalized; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.organizations
    ADD CONSTRAINT uq_organizations_slug_normalized UNIQUE (slug_normalized);


--
-- Name: supplier_accounts uq_supplier_accounts_code; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_accounts
    ADD CONSTRAINT uq_supplier_accounts_code UNIQUE (supplier_id, code);


--
-- Name: supplier_adapter_profiles uq_supplier_adapter_profiles_supplier_adapter; Type: CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_adapter_profiles
    ADD CONSTRAINT uq_supplier_adapter_profiles_supplier_adapter UNIQUE (supplier_id, adapter_id);


--
-- Name: amenity_defs_key_element; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX amenity_defs_key_element ON own_portal.amenity_defs USING btree (key, ((element)::text));


--
-- Name: booking_changes_one_per_old; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX booking_changes_one_per_old ON own_portal.booking_changes USING btree (old_itinerary_id) WHERE (status = ANY (ARRAY['in_progress'::text, 'completed'::text, 'new_booked_old_cancel_unknown'::text, 'awaiting_new_confirmation'::text]));


--
-- Name: booking_room_cancellations_one_active_per_room; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX booking_room_cancellations_one_active_per_room ON own_portal.booking_room_cancellations USING btree (booking_id, room_index) WHERE (status = ANY (ARRAY['claimed'::text, 'cancelled'::text, 'unknown'::text]));


--
-- Name: external_buildings_geom_idx; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX external_buildings_geom_idx ON own_portal.external_buildings USING gist (geom);


--
-- Name: external_places_geo_idx; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX external_places_geo_idx ON own_portal.external_places USING btree (source, lat, lng);


--
-- Name: idx_booking_change_requests_itinerary; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_booking_change_requests_itinerary ON own_portal.booking_change_requests USING btree (itinerary_id, created_at);


--
-- Name: idx_booking_change_requests_open; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_booking_change_requests_open ON own_portal.booking_change_requests USING btree (created_at) WHERE (status = 'in_progress'::text);


--
-- Name: idx_booking_changes_awaiting; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_booking_changes_awaiting ON own_portal.booking_changes USING btree (created_at) WHERE (status = 'awaiting_new_confirmation'::text);


--
-- Name: idx_booking_changes_new_itinerary; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_booking_changes_new_itinerary ON own_portal.booking_changes USING btree (new_itinerary_id) WHERE (new_itinerary_id IS NOT NULL);


--
-- Name: idx_booking_changes_review; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_booking_changes_review ON own_portal.booking_changes USING btree (created_at) WHERE (status = ANY (ARRAY['in_progress'::text, 'new_booked_old_cancel_unknown'::text]));


--
-- Name: idx_booking_lines_active; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_booking_lines_active ON own_portal.booking_lines USING btree (booking_id, is_active);


--
-- Name: idx_booking_lines_supplier_id; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_booking_lines_supplier_id ON own_portal.booking_lines USING btree (supplier_id);


--
-- Name: idx_booking_lines_supplier_ref; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_booking_lines_supplier_ref ON own_portal.booking_lines USING btree (supplier_ref_id);


--
-- Name: idx_booking_room_cancellations_booking; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_booking_room_cancellations_booking ON own_portal.booking_room_cancellations USING btree (booking_id, created_at);


--
-- Name: idx_booking_room_cancellations_claim; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_booking_room_cancellations_claim ON own_portal.booking_room_cancellations USING btree (claim_id);


--
-- Name: idx_booking_room_cancellations_review; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_booking_room_cancellations_review ON own_portal.booking_room_cancellations USING btree (created_at) WHERE (status = ANY (ARRAY['claimed'::text, 'unknown'::text]));


--
-- Name: idx_bookings_create_in_flight; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_bookings_create_in_flight ON own_portal.bookings USING btree (created_at) WHERE ((status)::text = 'BOOKING'::text);


--
-- Name: idx_bookings_request_session_id; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_bookings_request_session_id ON own_portal.bookings USING btree (request_session_id);


--
-- Name: idx_bookings_supplier_check_pending; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_bookings_supplier_check_pending ON own_portal.bookings USING btree (supplier_check_next_at) WHERE ((supplier_check)::text = 'pending'::text);


--
-- Name: idx_client_credit_reservations_client; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_client_credit_reservations_client ON own_portal.client_credit_reservations USING btree (client_id, expires_at);


--
-- Name: idx_client_retail_link_events_client; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_client_retail_link_events_client ON own_portal.client_retail_link_events USING btree (client_id, created_at DESC);


--
-- Name: idx_commerce_attempts_hold_created; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_commerce_attempts_hold_created ON own_portal.commerce_attempts USING btree (hold_id, created_at DESC);


--
-- Name: idx_expedia_bookings_checkin; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_bookings_checkin ON own_portal.bookings USING btree (checkin_date);


--
-- Name: idx_expedia_bookings_client; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_bookings_client ON own_portal.bookings USING btree (client_id, created_at DESC);


--
-- Name: idx_expedia_bookings_created; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_bookings_created ON own_portal.bookings USING btree (created_at DESC);


--
-- Name: idx_expedia_bookings_email; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_bookings_email ON own_portal.bookings USING btree (customer_email);


--
-- Name: idx_expedia_bookings_prop; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_bookings_prop ON own_portal.bookings USING btree (property_id);


--
-- Name: idx_expedia_bookings_status; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_bookings_status ON own_portal.bookings USING btree (status);


--
-- Name: idx_expedia_messages_created; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_messages_created ON own_portal.property_messages USING btree (created_at);


--
-- Name: idx_expedia_messages_itin; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_messages_itin ON own_portal.property_messages USING btree (itinerary_id);


--
-- Name: idx_expedia_properties_city_lower; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_properties_city_lower ON own_portal.properties USING btree (lower((city)::text));


--
-- Name: idx_expedia_properties_city_trgm; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_properties_city_trgm ON own_portal.properties USING gin (city public.gin_trgm_ops);


--
-- Name: idx_expedia_properties_country; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_properties_country ON own_portal.properties USING btree (country_code);


--
-- Name: idx_expedia_properties_name_trgm; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_properties_name_trgm ON own_portal.properties USING gin (name public.gin_trgm_ops);


--
-- Name: idx_expedia_push_notif_created; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_push_notif_created ON own_portal.push_notifications USING btree (created_at DESC);


--
-- Name: idx_expedia_push_notif_event; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_push_notif_event ON own_portal.push_notifications USING btree (event_type);


--
-- Name: idx_expedia_push_notif_itin; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_push_notif_itin ON own_portal.push_notifications USING btree (itinerary_id);


--
-- Name: idx_expedia_region_aliases_region; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_region_aliases_region ON own_portal.region_aliases USING btree (region_id);


--
-- Name: idx_expedia_region_aliases_trgm; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_region_aliases_trgm ON own_portal.region_aliases USING gin (alias_norm public.gin_trgm_ops);


--
-- Name: idx_expedia_region_properties_prop; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_region_properties_prop ON own_portal.region_properties USING btree (property_id);


--
-- Name: idx_expedia_regions_country; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_regions_country ON own_portal.regions USING btree (country_code);


--
-- Name: idx_expedia_regions_type; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_regions_type ON own_portal.regions USING btree (type);


--
-- Name: idx_expedia_room_tags_property_id; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_room_tags_property_id ON own_portal.room_tags USING btree (property_id);


--
-- Name: idx_expedia_rooms_property_id; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_expedia_rooms_property_id ON own_portal.rooms USING btree (property_id);


--
-- Name: idx_live_offer_holds_claim; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_live_offer_holds_claim ON own_portal.live_offer_holds USING btree (client_id, expires_at) WHERE (consumed_at IS NULL);


--
-- Name: idx_organization_audit_events_actor_created; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_organization_audit_events_actor_created ON own_portal.organization_audit_events USING btree (actor_id, created_at DESC);


--
-- Name: idx_own_portal_api_credential_events_credential; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_api_credential_events_credential ON own_portal.api_credential_events USING btree (credential_id, id DESC);


--
-- Name: idx_own_portal_batch_runs_running; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_batch_runs_running ON own_portal.batch_runs USING btree (heartbeat_at) WHERE ((status)::text = 'running'::text);


--
-- Name: idx_own_portal_batch_runs_started; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_batch_runs_started ON own_portal.batch_runs USING btree (started_at DESC);


--
-- Name: idx_own_portal_bookings_client_status; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_bookings_client_status ON own_portal.bookings USING btree (client_id, status) WHERE (client_id IS NOT NULL);


--
-- Name: idx_own_portal_canonical_splits_hotel; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_canonical_splits_hotel ON own_portal.canonical_splits USING btree (hotel_id);


--
-- Name: idx_own_portal_canonical_splits_property; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_canonical_splits_property ON own_portal.canonical_splits USING btree (property_id);


--
-- Name: idx_own_portal_client_payments_client; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_client_payments_client ON own_portal.client_payments USING btree (client_id, created_at DESC);


--
-- Name: idx_own_portal_destination_members_dest; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_destination_members_dest ON own_portal.destination_members USING btree (destination_id);


--
-- Name: idx_own_portal_destinations_geom; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_destinations_geom ON own_portal.destinations USING gist (geometry);


--
-- Name: idx_own_portal_destinations_geom_override; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_destinations_geom_override ON own_portal.destinations USING gist (geometry_override) WHERE (geometry_override IS NOT NULL);


--
-- Name: idx_own_portal_destinations_primary_region; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_destinations_primary_region ON own_portal.destinations USING btree (primary_region_id);


--
-- Name: idx_own_portal_hotel_members_hotel; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_hotel_members_hotel ON own_portal.hotel_members USING btree (hotel_id);


--
-- Name: idx_own_portal_hotel_members_import; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_hotel_members_import ON own_portal.hotel_members USING btree (import_id) WHERE (import_id IS NOT NULL);


--
-- Name: idx_own_portal_hotel_room_members_room; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_hotel_room_members_room ON own_portal.hotel_room_members USING btree (room_id);


--
-- Name: idx_own_portal_hotel_rooms_hotel; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_hotel_rooms_hotel ON own_portal.hotel_rooms USING btree (hotel_id);


--
-- Name: idx_own_portal_hotels_city; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_hotels_city ON own_portal.hotels USING btree (city);


--
-- Name: idx_own_portal_hotels_geog; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_hotels_geog ON own_portal.hotels USING gist (geog);


--
-- Name: idx_own_portal_hotels_geog_geometry; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_hotels_geog_geometry ON own_portal.hotels USING gist (((geog)::public.geometry));


--
-- Name: idx_own_portal_hotels_geog_pending; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_hotels_geog_pending ON own_portal.hotels USING btree (hotel_id) WHERE ((geog IS NULL) AND (latitude IS NOT NULL));


--
-- Name: idx_own_portal_hotels_name_trgm; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_hotels_name_trgm ON own_portal.hotels USING gin (name public.gin_trgm_ops);


--
-- Name: idx_own_portal_jpcode_synonyms_master; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_jpcode_synonyms_master ON own_portal.juniper_jpcode_synonyms USING btree (master);


--
-- Name: idx_own_portal_juniper_rooms_category; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_juniper_rooms_category ON own_portal.juniper_rooms USING btree (category_type) WHERE (category_type IS NOT NULL);


--
-- Name: idx_own_portal_mapping_import_rows_import; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_mapping_import_rows_import ON own_portal.mapping_import_rows USING btree (import_id, verdict);


--
-- Name: idx_own_portal_mapping_proposals_status; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_mapping_proposals_status ON own_portal.mapping_proposals USING btree (status, score DESC);


--
-- Name: idx_own_portal_mapping_stats_latest; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_mapping_stats_latest ON own_portal.mapping_stats USING btree (entity_type, computed_at DESC);


--
-- Name: idx_own_portal_markup_rules_precedence; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_markup_rules_precedence ON own_portal.markup_rules USING btree (enabled, priority DESC, scope, rule_id);


--
-- Name: idx_own_portal_matching_audits_run_at; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_matching_audits_run_at ON own_portal.matching_audits USING btree (run_at DESC);


--
-- Name: idx_own_portal_partner_webhook_deliveries_client; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_partner_webhook_deliveries_client ON own_portal.partner_webhook_deliveries USING btree (client_id, id DESC);


--
-- Name: idx_own_portal_partner_webhook_deliveries_due; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_partner_webhook_deliveries_due ON own_portal.partner_webhook_deliveries USING btree (next_attempt_at) WHERE (status = 'pending'::text);


--
-- Name: idx_own_portal_price_disputes_itinerary; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_price_disputes_itinerary ON own_portal.price_disputes USING btree (itinerary_id);


--
-- Name: idx_own_portal_price_disputes_sf_due; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_price_disputes_sf_due ON own_portal.price_disputes USING btree (sf_next_attempt_at) WHERE ((sf_state)::text = ANY ((ARRAY['pending'::character varying, 'case_open'::character varying])::text[]));


--
-- Name: idx_own_portal_price_disputes_status; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_price_disputes_status ON own_portal.price_disputes USING btree (status, created_at DESC);


--
-- Name: idx_own_portal_properties_effective_star; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_properties_effective_star ON own_portal.properties USING btree (own_portal.effective_star(star_rating, (rating_value)::text));


--
-- Name: idx_own_portal_properties_property_id_trgm; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_properties_property_id_trgm ON own_portal.properties USING gin (property_id public.gin_trgm_ops);


--
-- Name: idx_own_portal_property_translations_language; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_property_translations_language ON own_portal.property_translations USING btree (language);


--
-- Name: idx_own_portal_regions_country_type_name; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_regions_country_type_name ON own_portal.regions USING btree (upper((COALESCE(country_code, ''::character varying))::text), lower((type)::text), length(name), name, region_id);


--
-- Name: idx_own_portal_regions_name_full_lower_pattern; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_regions_name_full_lower_pattern ON own_portal.regions USING btree (lower(name_full) text_pattern_ops);


--
-- Name: idx_own_portal_regions_name_full_trgm; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_regions_name_full_trgm ON own_portal.regions USING gin (name_full public.gin_trgm_ops);


--
-- Name: idx_own_portal_regions_name_len; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_regions_name_len ON own_portal.regions USING btree (length(name), name, region_id);


--
-- Name: idx_own_portal_regions_name_lower; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_regions_name_lower ON own_portal.regions USING btree (lower(name));


--
-- Name: idx_own_portal_regions_name_lower_pattern; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_regions_name_lower_pattern ON own_portal.regions USING btree (lower(name) text_pattern_ops);


--
-- Name: idx_own_portal_regions_name_trgm; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_regions_name_trgm ON own_portal.regions USING gin (name public.gin_trgm_ops);


--
-- Name: idx_own_portal_retail_agencies_parent; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_agencies_parent ON own_portal.retail_agencies USING btree (parent_id);


--
-- Name: idx_own_portal_retail_agency_closure_descendant; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_agency_closure_descendant ON own_portal.retail_agency_closure USING btree (descendant_id, depth);


--
-- Name: idx_own_portal_retail_bookings_agency; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_bookings_agency ON own_portal.retail_bookings USING btree (agency_id, created_at DESC);


--
-- Name: idx_own_portal_retail_bookings_on_request; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_bookings_on_request ON own_portal.retail_bookings USING btree (itinerary_id) WHERE ((status)::text = 'on_request'::text);


--
-- Name: idx_own_portal_retail_bookings_user; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_bookings_user ON own_portal.retail_bookings USING btree (user_id, created_at DESC);


--
-- Name: idx_own_portal_retail_commissions_payable_agency; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_commissions_payable_agency ON own_portal.retail_commissions_payable USING btree (agency_id, created_at DESC);


--
-- Name: idx_own_portal_retail_ledger_agency; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_ledger_agency ON own_portal.retail_ledger USING btree (agency_id, created_at DESC);


--
-- Name: idx_own_portal_retail_ledger_agency_amount; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_ledger_agency_amount ON own_portal.retail_ledger USING btree (agency_id) INCLUDE (amount);


--
-- Name: idx_own_portal_retail_ledger_booking; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_ledger_booking ON own_portal.retail_ledger USING btree (booking_id) WHERE (booking_id IS NOT NULL);


--
-- Name: idx_own_portal_retail_notifications_agency; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_notifications_agency ON own_portal.retail_notifications USING btree (agency_id, created_at DESC);


--
-- Name: idx_own_portal_retail_notifications_booking; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_notifications_booking ON own_portal.retail_notifications USING btree (booking_id) WHERE (booking_id IS NOT NULL);


--
-- Name: idx_own_portal_retail_offer_lines_offer; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_offer_lines_offer ON own_portal.retail_offer_lines USING btree (offer_id, "position", id);


--
-- Name: idx_own_portal_retail_offers_agency; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_offers_agency ON own_portal.retail_offers USING btree (agency_id, updated_at DESC);


--
-- Name: idx_own_portal_retail_offers_user; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_offers_user ON own_portal.retail_offers USING btree (user_id, updated_at DESC);


--
-- Name: idx_own_portal_retail_payment_sessions_open; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_payment_sessions_open ON own_portal.retail_payment_sessions USING btree (created_at) WHERE ((status)::text = ANY ((ARRAY['open'::character varying, 'completing'::character varying])::text[]));


--
-- Name: idx_own_portal_retail_users_agency; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_retail_users_agency ON own_portal.retail_users USING btree (agency_id);


--
-- Name: idx_own_portal_suppliers_organization; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_own_portal_suppliers_organization ON own_portal.suppliers USING btree (organization_id);


--
-- Name: idx_retail_bookings_cancel_replaced_on_confirm; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_bookings_cancel_replaced_on_confirm ON own_portal.retail_bookings USING btree (id) WHERE cancel_replaced_on_confirm;


--
-- Name: idx_retail_bookings_confirmed_checkout; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_bookings_confirmed_checkout ON own_portal.retail_bookings USING btree (checkout) WHERE ((status)::text = 'confirmed'::text);


--
-- Name: idx_retail_dispute_attachments; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_dispute_attachments ON own_portal.retail_dispute_attachments USING btree (dispute_id, id);


--
-- Name: idx_retail_dispute_messages; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_dispute_messages ON own_portal.retail_dispute_messages USING btree (dispute_id, id);


--
-- Name: idx_retail_disputes_agency; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_disputes_agency ON own_portal.retail_disputes USING btree (agency_id, created_at DESC);


--
-- Name: idx_retail_disputes_booking; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_disputes_booking ON own_portal.retail_disputes USING btree (booking_id);


--
-- Name: idx_retail_disputes_open_case; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_disputes_open_case ON own_portal.retail_disputes USING btree (id) WHERE ((sf_case_id IS NOT NULL) AND ((status)::text <> ALL ((ARRAY['resolved'::character varying, 'rejected'::character varying])::text[])));


--
-- Name: idx_retail_disputes_pending; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_disputes_pending ON own_portal.retail_disputes USING btree (sf_next_attempt_at) WHERE ((sf_sync_status)::text = 'pending'::text);


--
-- Name: idx_retail_invoice_events_booking; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_invoice_events_booking ON own_portal.retail_booking_invoice_events USING btree (booking_id, id);


--
-- Name: idx_retail_support_conversations_user; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_support_conversations_user ON own_portal.retail_support_conversations USING btree (user_id, id DESC);


--
-- Name: idx_retail_support_messages_conversation; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_support_messages_conversation ON own_portal.retail_support_messages USING btree (conversation_id, id);


--
-- Name: idx_retail_support_messages_rate; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_support_messages_rate ON own_portal.retail_support_messages USING btree (user_id, created_at) WHERE ((role)::text = 'user'::text);


--
-- Name: idx_retail_support_ticket_messages; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_support_ticket_messages ON own_portal.retail_support_ticket_messages USING btree (ticket_id, id);


--
-- Name: idx_retail_support_tickets_open_case; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_support_tickets_open_case ON own_portal.retail_support_tickets USING btree (id) WHERE ((sf_case_id IS NOT NULL) AND ((status)::text <> ALL ((ARRAY['resolved'::character varying, 'rejected'::character varying])::text[])));


--
-- Name: idx_retail_support_tickets_pending; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_support_tickets_pending ON own_portal.retail_support_tickets USING btree (sf_next_attempt_at) WHERE ((sf_sync_status)::text = 'pending'::text);


--
-- Name: idx_retail_support_tickets_user; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_retail_support_tickets_user ON own_portal.retail_support_tickets USING btree (user_id, id DESC);


--
-- Name: idx_supplier_access_rule_events_subject; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_supplier_access_rule_events_subject ON own_portal.supplier_access_rule_events USING btree (subject_kind, subject_id, created_at DESC);


--
-- Name: idx_supplier_adapter_profiles_supplier; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_supplier_adapter_profiles_supplier ON own_portal.supplier_adapter_profiles USING btree (supplier_id);


--
-- Name: idx_supplier_booking_incidents_unsynced; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_supplier_booking_incidents_unsynced ON own_portal.supplier_booking_incidents USING btree (sf_next_attempt_at) WHERE (sf_case_id IS NULL);


--
-- Name: idx_supplier_credential_read_audit_supplier_created; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_supplier_credential_read_audit_supplier_created ON own_portal.supplier_credential_read_audit USING btree (supplier_id, created_at DESC);


--
-- Name: idx_tax_name_mappings_type; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX idx_tax_name_mappings_type ON own_portal.tax_name_mappings USING btree (tax_type);


--
-- Name: ix_internal_api_tokens_organization; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX ix_internal_api_tokens_organization ON own_portal.internal_api_tokens USING btree (organization_id);


--
-- Name: property_buildings_building_idx; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX property_buildings_building_idx ON own_portal.property_buildings USING btree (source, building_id) WHERE (building_id <> ''::text);


--
-- Name: property_image_hashes_dhash_idx; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX property_image_hashes_dhash_idx ON own_portal.property_image_hashes USING btree (dhash) WHERE (status = 'ok'::text);


--
-- Name: property_places_place_idx; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX property_places_place_idx ON own_portal.property_places USING btree (source, place_id) WHERE (place_id <> ''::text);


--
-- Name: retail_operator_actions_booking; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE INDEX retail_operator_actions_booking ON own_portal.retail_operator_actions USING btree (retail_booking_id, created_at);


--
-- Name: retail_operator_actions_one_book; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX retail_operator_actions_one_book ON own_portal.retail_operator_actions USING btree (retail_booking_id) WHERE (action = 'book'::text);


--
-- Name: uq_bookings_client_reference; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_bookings_client_reference ON own_portal.bookings USING btree (client_id, client_reference) WHERE (client_reference IS NOT NULL);


--
-- Name: uq_commerce_attempts_supplier_idempotency_operation; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_commerce_attempts_supplier_idempotency_operation ON own_portal.commerce_attempts USING btree (supplier_code, idempotency_key, operation) WHERE (((operation)::text = ANY ((ARRAY['create'::character varying, 'cancel'::character varying])::text[])) AND (idempotency_key IS NOT NULL) AND (btrim((idempotency_key)::text) <> ''::text));


--
-- Name: uq_expedia_region_aliases_norm; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_expedia_region_aliases_norm ON own_portal.region_aliases USING btree (alias_norm);


--
-- Name: uq_expedia_suppliers_name; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_expedia_suppliers_name ON own_portal.suppliers USING btree (name_norm);


--
-- Name: uq_own_portal_api_credentials_client; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_own_portal_api_credentials_client ON own_portal.api_credentials USING btree (client_id) WHERE (client_id IS NOT NULL);


--
-- Name: uq_own_portal_api_credentials_key; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_own_portal_api_credentials_key ON own_portal.api_credentials USING btree (api_key);


--
-- Name: uq_own_portal_api_credentials_user_mode; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_own_portal_api_credentials_user_mode ON own_portal.api_credentials USING btree (portal_user_id, mode) WHERE ((status)::text = 'active'::text);


--
-- Name: uq_own_portal_clients_api_key; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_own_portal_clients_api_key ON own_portal.clients USING btree (api_key) WHERE (api_key IS NOT NULL);


--
-- Name: uq_own_portal_clients_org_name; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_own_portal_clients_org_name ON own_portal.clients USING btree (organization_id, lower(btrim(name)));


--
-- Name: uq_own_portal_mapping_proposals_pair; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_own_portal_mapping_proposals_pair ON own_portal.mapping_proposals USING btree (entity_type, id_a, id_b);


--
-- Name: uq_own_portal_portal_users_username; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_own_portal_portal_users_username ON own_portal.portal_users USING btree (username_norm);


--
-- Name: uq_own_portal_properties_supplier_code; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_own_portal_properties_supplier_code ON own_portal.properties USING btree (supplier_id, supplier_code);


--
-- Name: uq_own_portal_regions_supplier_code; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_own_portal_regions_supplier_code ON own_portal.regions USING btree (supplier_id, supplier_code);


--
-- Name: uq_own_portal_retail_agencies_sibling_name; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_own_portal_retail_agencies_sibling_name ON own_portal.retail_agencies USING btree (organization_id, COALESCE(parent_id, (0)::bigint), lower(btrim(name)));


--
-- Name: uq_own_portal_retail_users_email; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_own_portal_retail_users_email ON own_portal.retail_users USING btree (email_norm);


--
-- Name: uq_own_portal_rooms_property_supplier_code; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_own_portal_rooms_property_supplier_code ON own_portal.rooms USING btree (supplier_id, property_id, supplier_code);


--
-- Name: uq_own_portal_suppliers_organization_code; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_own_portal_suppliers_organization_code ON own_portal.suppliers USING btree (organization_id, code) WHERE (code IS NOT NULL);


--
-- Name: uq_retail_dispute_messages_sf_comment; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_retail_dispute_messages_sf_comment ON own_portal.retail_dispute_messages USING btree (sf_comment_id) WHERE (sf_comment_id IS NOT NULL);


--
-- Name: uq_retail_support_ticket_messages_sf_comment; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_retail_support_ticket_messages_sf_comment ON own_portal.retail_support_ticket_messages USING btree (sf_comment_id) WHERE (sf_comment_id IS NOT NULL);


--
-- Name: uq_supplier_access_rules_agency; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_supplier_access_rules_agency ON own_portal.supplier_access_rules USING btree (retail_agency_id) WHERE (retail_agency_id IS NOT NULL);


--
-- Name: uq_supplier_access_rules_client; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_supplier_access_rules_client ON own_portal.supplier_access_rules USING btree (client_id) WHERE (client_id IS NOT NULL);


--
-- Name: uq_supplier_accounts_agency; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_supplier_accounts_agency ON own_portal.supplier_accounts USING btree (supplier_id, retail_agency_id) WHERE (retail_agency_id IS NOT NULL);


--
-- Name: uq_supplier_accounts_client; Type: INDEX; Schema: own_portal; Owner: -
--

CREATE UNIQUE INDEX uq_supplier_accounts_client ON own_portal.supplier_accounts USING btree (supplier_id, client_id) WHERE (client_id IS NOT NULL);


--
-- Name: destinations destinations_invalidate_polygon_parts; Type: TRIGGER; Schema: own_portal; Owner: -
--

CREATE TRIGGER destinations_invalidate_polygon_parts AFTER UPDATE OF geometry, geometry_override ON own_portal.destinations FOR EACH ROW WHEN (((new.geometry IS DISTINCT FROM old.geometry) OR (new.geometry_override IS DISTINCT FROM old.geometry_override))) EXECUTE FUNCTION own_portal.invalidate_destination_polygon_parts();


--
-- Name: destinations destinations_sync_from_region; Type: TRIGGER; Schema: own_portal; Owner: -
--

CREATE TRIGGER destinations_sync_from_region BEFORE INSERT ON own_portal.destinations FOR EACH ROW EXECUTE FUNCTION own_portal.sync_destination_from_region();


--
-- Name: hotels hotels_sync_geog; Type: TRIGGER; Schema: own_portal; Owner: -
--

CREATE TRIGGER hotels_sync_geog BEFORE INSERT OR UPDATE OF latitude, longitude ON own_portal.hotels FOR EACH ROW EXECUTE FUNCTION own_portal.sync_hotel_geog();


--
-- Name: retail_ledger retail_ledger_append_only; Type: TRIGGER; Schema: own_portal; Owner: -
--

CREATE TRIGGER retail_ledger_append_only BEFORE DELETE OR UPDATE ON own_portal.retail_ledger FOR EACH ROW EXECUTE FUNCTION own_portal.retail_ledger_append_only();


--
-- Name: bookings trg_sync_booking_cancellation; Type: TRIGGER; Schema: own_portal; Owner: -
--

CREATE TRIGGER trg_sync_booking_cancellation AFTER UPDATE OF status ON own_portal.bookings FOR EACH ROW EXECUTE FUNCTION own_portal.sync_booking_cancellation_to_lines();


--
-- Name: api_credential_events api_credential_events_credential_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.api_credential_events
    ADD CONSTRAINT api_credential_events_credential_id_fkey FOREIGN KEY (credential_id) REFERENCES own_portal.api_credentials(id) ON DELETE CASCADE;


--
-- Name: api_credential_events api_credential_events_organization_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.api_credential_events
    ADD CONSTRAINT api_credential_events_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES own_portal.organizations(id);


--
-- Name: api_credentials api_credentials_client_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.api_credentials
    ADD CONSTRAINT api_credentials_client_id_fkey FOREIGN KEY (client_id) REFERENCES own_portal.clients(id) ON DELETE SET NULL;


--
-- Name: api_credentials api_credentials_organization_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.api_credentials
    ADD CONSTRAINT api_credentials_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES own_portal.organizations(id);


--
-- Name: api_credentials api_credentials_portal_user_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.api_credentials
    ADD CONSTRAINT api_credentials_portal_user_id_fkey FOREIGN KEY (portal_user_id) REFERENCES own_portal.portal_users(id) ON DELETE CASCADE;


--
-- Name: booking_lines booking_lines_booking_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.booking_lines
    ADD CONSTRAINT booking_lines_booking_id_fkey FOREIGN KEY (booking_id) REFERENCES own_portal.bookings(booking_id) ON DELETE CASCADE;


--
-- Name: booking_lines booking_lines_rebooked_from_line_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.booking_lines
    ADD CONSTRAINT booking_lines_rebooked_from_line_id_fkey FOREIGN KEY (rebooked_from_line_id) REFERENCES own_portal.booking_lines(id);


--
-- Name: booking_lines booking_lines_supplier_account_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.booking_lines
    ADD CONSTRAINT booking_lines_supplier_account_id_fkey FOREIGN KEY (supplier_account_id) REFERENCES own_portal.supplier_accounts(id);


--
-- Name: booking_lines booking_lines_supplier_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.booking_lines
    ADD CONSTRAINT booking_lines_supplier_id_fkey FOREIGN KEY (supplier_id) REFERENCES own_portal.suppliers(id);


--
-- Name: booking_room_cancellations booking_room_cancellations_booking_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.booking_room_cancellations
    ADD CONSTRAINT booking_room_cancellations_booking_id_fkey FOREIGN KEY (booking_id) REFERENCES own_portal.bookings(booking_id) ON DELETE CASCADE;


--
-- Name: booking_room_cancellations booking_room_cancellations_line_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.booking_room_cancellations
    ADD CONSTRAINT booking_room_cancellations_line_id_fkey FOREIGN KEY (line_id) REFERENCES own_portal.booking_lines(id) ON DELETE CASCADE;


--
-- Name: bookings bookings_supplier_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.bookings
    ADD CONSTRAINT bookings_supplier_id_fkey FOREIGN KEY (supplier_id) REFERENCES own_portal.suppliers(id);


--
-- Name: client_credit_reservations client_credit_reservations_client_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.client_credit_reservations
    ADD CONSTRAINT client_credit_reservations_client_id_fkey FOREIGN KEY (client_id) REFERENCES own_portal.clients(id) ON DELETE CASCADE;


--
-- Name: client_payments client_payments_client_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.client_payments
    ADD CONSTRAINT client_payments_client_id_fkey FOREIGN KEY (client_id) REFERENCES own_portal.clients(id) ON DELETE CASCADE;


--
-- Name: client_retail_links client_retail_links_agency_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.client_retail_links
    ADD CONSTRAINT client_retail_links_agency_id_fkey FOREIGN KEY (agency_id) REFERENCES own_portal.retail_agencies(id);


--
-- Name: client_retail_links client_retail_links_client_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.client_retail_links
    ADD CONSTRAINT client_retail_links_client_id_fkey FOREIGN KEY (client_id) REFERENCES own_portal.clients(id);


--
-- Name: clients clients_organization_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.clients
    ADD CONSTRAINT clients_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES own_portal.organizations(id);


--
-- Name: commerce_attempts commerce_attempts_booking_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.commerce_attempts
    ADD CONSTRAINT commerce_attempts_booking_id_fkey FOREIGN KEY (booking_id) REFERENCES own_portal.bookings(booking_id);


--
-- Name: commerce_attempts commerce_attempts_hold_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.commerce_attempts
    ADD CONSTRAINT commerce_attempts_hold_id_fkey FOREIGN KEY (hold_id) REFERENCES own_portal.live_offer_holds(id);


--
-- Name: destination_members destination_members_destination_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.destination_members
    ADD CONSTRAINT destination_members_destination_id_fkey FOREIGN KEY (destination_id) REFERENCES own_portal.destinations(destination_id) ON DELETE CASCADE;


--
-- Name: destination_members destination_members_region_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.destination_members
    ADD CONSTRAINT destination_members_region_id_fkey FOREIGN KEY (region_id) REFERENCES own_portal.regions(region_id) ON DELETE CASCADE;


--
-- Name: destination_polygon_parts destination_polygon_parts_destination_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.destination_polygon_parts
    ADD CONSTRAINT destination_polygon_parts_destination_id_fkey FOREIGN KEY (destination_id) REFERENCES own_portal.destinations(destination_id) ON DELETE CASCADE;


--
-- Name: supplier_accounts fk_supplier_accounts_profile; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_accounts
    ADD CONSTRAINT fk_supplier_accounts_profile FOREIGN KEY (supplier_id, adapter_id) REFERENCES own_portal.supplier_adapter_profiles(supplier_id, adapter_id);


--
-- Name: hotel_members hotel_members_hotel_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.hotel_members
    ADD CONSTRAINT hotel_members_hotel_id_fkey FOREIGN KEY (hotel_id) REFERENCES own_portal.hotels(hotel_id) ON DELETE CASCADE;


--
-- Name: hotel_members hotel_members_property_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.hotel_members
    ADD CONSTRAINT hotel_members_property_id_fkey FOREIGN KEY (property_id) REFERENCES own_portal.properties(property_id) ON DELETE CASCADE;


--
-- Name: hotel_room_members hotel_room_members_room_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.hotel_room_members
    ADD CONSTRAINT hotel_room_members_room_id_fkey FOREIGN KEY (room_id) REFERENCES own_portal.hotel_rooms(room_id) ON DELETE CASCADE;


--
-- Name: hotel_room_members hotel_room_members_source_room_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.hotel_room_members
    ADD CONSTRAINT hotel_room_members_source_room_id_fkey FOREIGN KEY (source_room_id) REFERENCES own_portal.rooms(room_id) ON DELETE CASCADE;


--
-- Name: hotel_rooms hotel_rooms_hotel_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.hotel_rooms
    ADD CONSTRAINT hotel_rooms_hotel_id_fkey FOREIGN KEY (hotel_id) REFERENCES own_portal.hotels(hotel_id) ON DELETE CASCADE;


--
-- Name: internal_api_tokens internal_api_tokens_organization_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.internal_api_tokens
    ADD CONSTRAINT internal_api_tokens_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES own_portal.organizations(id);


--
-- Name: live_offer_holds live_offer_holds_canonical_hotel_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.live_offer_holds
    ADD CONSTRAINT live_offer_holds_canonical_hotel_id_fkey FOREIGN KEY (canonical_hotel_id) REFERENCES own_portal.hotels(hotel_id);


--
-- Name: live_offer_holds live_offer_holds_organization_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.live_offer_holds
    ADD CONSTRAINT live_offer_holds_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES own_portal.organizations(id);


--
-- Name: live_offer_holds live_offer_holds_property_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.live_offer_holds
    ADD CONSTRAINT live_offer_holds_property_id_fkey FOREIGN KEY (property_id) REFERENCES own_portal.properties(property_id);


--
-- Name: live_offer_holds live_offer_holds_supplier_account_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.live_offer_holds
    ADD CONSTRAINT live_offer_holds_supplier_account_id_fkey FOREIGN KEY (supplier_account_id) REFERENCES own_portal.supplier_accounts(id);


--
-- Name: live_offer_holds live_offer_holds_supplier_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.live_offer_holds
    ADD CONSTRAINT live_offer_holds_supplier_id_fkey FOREIGN KEY (supplier_id) REFERENCES own_portal.suppliers(id);


--
-- Name: mapping_import_rows mapping_import_rows_import_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.mapping_import_rows
    ADD CONSTRAINT mapping_import_rows_import_id_fkey FOREIGN KEY (import_id) REFERENCES own_portal.mapping_imports(id) ON DELETE CASCADE;


--
-- Name: organization_modules organization_modules_organization_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.organization_modules
    ADD CONSTRAINT organization_modules_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES own_portal.organizations(id);


--
-- Name: portal_users portal_users_organization_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.portal_users
    ADD CONSTRAINT portal_users_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES own_portal.organizations(id);


--
-- Name: price_disputes price_disputes_booking_line_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.price_disputes
    ADD CONSTRAINT price_disputes_booking_line_id_fkey FOREIGN KEY (booking_line_id) REFERENCES own_portal.booking_lines(id) ON DELETE SET NULL;


--
-- Name: properties properties_supplier_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.properties
    ADD CONSTRAINT properties_supplier_id_fkey FOREIGN KEY (supplier_id) REFERENCES own_portal.suppliers(id);


--
-- Name: region_aliases region_aliases_region_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.region_aliases
    ADD CONSTRAINT region_aliases_region_id_fkey FOREIGN KEY (region_id) REFERENCES own_portal.regions(region_id) ON DELETE CASCADE;


--
-- Name: region_overrides region_overrides_region_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.region_overrides
    ADD CONSTRAINT region_overrides_region_id_fkey FOREIGN KEY (region_id) REFERENCES own_portal.regions(region_id) ON DELETE CASCADE;


--
-- Name: region_properties region_properties_property_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.region_properties
    ADD CONSTRAINT region_properties_property_id_fkey FOREIGN KEY (property_id) REFERENCES own_portal.properties(property_id) ON DELETE CASCADE;


--
-- Name: region_properties region_properties_region_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.region_properties
    ADD CONSTRAINT region_properties_region_id_fkey FOREIGN KEY (region_id) REFERENCES own_portal.regions(region_id) ON DELETE CASCADE;


--
-- Name: regions regions_supplier_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.regions
    ADD CONSTRAINT regions_supplier_id_fkey FOREIGN KEY (supplier_id) REFERENCES own_portal.suppliers(id);


--
-- Name: retail_agencies retail_agencies_organization_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_agencies
    ADD CONSTRAINT retail_agencies_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES own_portal.organizations(id);


--
-- Name: retail_agencies retail_agencies_parent_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_agencies
    ADD CONSTRAINT retail_agencies_parent_id_fkey FOREIGN KEY (parent_id) REFERENCES own_portal.retail_agencies(id);


--
-- Name: retail_agency_closure retail_agency_closure_ancestor_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_agency_closure
    ADD CONSTRAINT retail_agency_closure_ancestor_id_fkey FOREIGN KEY (ancestor_id) REFERENCES own_portal.retail_agencies(id) ON DELETE CASCADE;


--
-- Name: retail_agency_closure retail_agency_closure_descendant_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_agency_closure
    ADD CONSTRAINT retail_agency_closure_descendant_id_fkey FOREIGN KEY (descendant_id) REFERENCES own_portal.retail_agencies(id) ON DELETE CASCADE;


--
-- Name: retail_agency_logos retail_agency_logos_agency_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_agency_logos
    ADD CONSTRAINT retail_agency_logos_agency_id_fkey FOREIGN KEY (agency_id) REFERENCES own_portal.retail_agencies(id) ON DELETE CASCADE;


--
-- Name: retail_booking_invoice_events retail_booking_invoice_events_booking_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_booking_invoice_events
    ADD CONSTRAINT retail_booking_invoice_events_booking_id_fkey FOREIGN KEY (booking_id) REFERENCES own_portal.retail_bookings(id) ON DELETE CASCADE;


--
-- Name: retail_booking_invoices retail_booking_invoices_booking_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_booking_invoices
    ADD CONSTRAINT retail_booking_invoices_booking_id_fkey FOREIGN KEY (booking_id) REFERENCES own_portal.retail_bookings(id) ON DELETE CASCADE;


--
-- Name: retail_bookings retail_bookings_agency_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_bookings
    ADD CONSTRAINT retail_bookings_agency_id_fkey FOREIGN KEY (agency_id) REFERENCES own_portal.retail_agencies(id);


--
-- Name: retail_bookings retail_bookings_payment_session_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_bookings
    ADD CONSTRAINT retail_bookings_payment_session_id_fkey FOREIGN KEY (payment_session_id) REFERENCES own_portal.retail_payment_sessions(id);


--
-- Name: retail_bookings retail_bookings_replaces_booking_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_bookings
    ADD CONSTRAINT retail_bookings_replaces_booking_id_fkey FOREIGN KEY (replaces_booking_id) REFERENCES own_portal.retail_bookings(id);


--
-- Name: retail_bookings retail_bookings_user_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_bookings
    ADD CONSTRAINT retail_bookings_user_id_fkey FOREIGN KEY (user_id) REFERENCES own_portal.retail_users(id);


--
-- Name: retail_commissions_payable retail_commissions_payable_agency_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_commissions_payable
    ADD CONSTRAINT retail_commissions_payable_agency_id_fkey FOREIGN KEY (agency_id) REFERENCES own_portal.retail_agencies(id);


--
-- Name: retail_commissions_payable retail_commissions_payable_booking_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_commissions_payable
    ADD CONSTRAINT retail_commissions_payable_booking_id_fkey FOREIGN KEY (booking_id) REFERENCES own_portal.retail_bookings(id);


--
-- Name: retail_dispute_attachments retail_dispute_attachments_dispute_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_dispute_attachments
    ADD CONSTRAINT retail_dispute_attachments_dispute_id_fkey FOREIGN KEY (dispute_id) REFERENCES own_portal.retail_disputes(id) ON DELETE CASCADE;


--
-- Name: retail_dispute_messages retail_dispute_messages_dispute_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_dispute_messages
    ADD CONSTRAINT retail_dispute_messages_dispute_id_fkey FOREIGN KEY (dispute_id) REFERENCES own_portal.retail_disputes(id) ON DELETE CASCADE;


--
-- Name: retail_dispute_messages retail_dispute_messages_user_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_dispute_messages
    ADD CONSTRAINT retail_dispute_messages_user_id_fkey FOREIGN KEY (user_id) REFERENCES own_portal.retail_users(id);


--
-- Name: retail_disputes retail_disputes_agency_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_disputes
    ADD CONSTRAINT retail_disputes_agency_id_fkey FOREIGN KEY (agency_id) REFERENCES own_portal.retail_agencies(id);


--
-- Name: retail_disputes retail_disputes_booking_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_disputes
    ADD CONSTRAINT retail_disputes_booking_id_fkey FOREIGN KEY (booking_id) REFERENCES own_portal.retail_bookings(id);


--
-- Name: retail_disputes retail_disputes_user_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_disputes
    ADD CONSTRAINT retail_disputes_user_id_fkey FOREIGN KEY (user_id) REFERENCES own_portal.retail_users(id);


--
-- Name: retail_ledger retail_ledger_agency_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_ledger
    ADD CONSTRAINT retail_ledger_agency_id_fkey FOREIGN KEY (agency_id) REFERENCES own_portal.retail_agencies(id);


--
-- Name: retail_ledger retail_ledger_booking_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_ledger
    ADD CONSTRAINT retail_ledger_booking_id_fkey FOREIGN KEY (booking_id) REFERENCES own_portal.retail_bookings(id);


--
-- Name: retail_notifications retail_notifications_agency_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_notifications
    ADD CONSTRAINT retail_notifications_agency_id_fkey FOREIGN KEY (agency_id) REFERENCES own_portal.retail_agencies(id);


--
-- Name: retail_notifications retail_notifications_booking_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_notifications
    ADD CONSTRAINT retail_notifications_booking_id_fkey FOREIGN KEY (booking_id) REFERENCES own_portal.retail_bookings(id);


--
-- Name: retail_notifications retail_notifications_offer_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_notifications
    ADD CONSTRAINT retail_notifications_offer_id_fkey FOREIGN KEY (offer_id) REFERENCES own_portal.retail_offers(id);


--
-- Name: retail_offer_lines retail_offer_lines_offer_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_offer_lines
    ADD CONSTRAINT retail_offer_lines_offer_id_fkey FOREIGN KEY (offer_id) REFERENCES own_portal.retail_offers(id) ON DELETE CASCADE;


--
-- Name: retail_offers retail_offers_agency_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_offers
    ADD CONSTRAINT retail_offers_agency_id_fkey FOREIGN KEY (agency_id) REFERENCES own_portal.retail_agencies(id);


--
-- Name: retail_offers retail_offers_user_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_offers
    ADD CONSTRAINT retail_offers_user_id_fkey FOREIGN KEY (user_id) REFERENCES own_portal.retail_users(id);


--
-- Name: retail_operator_actions retail_operator_actions_agency_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_operator_actions
    ADD CONSTRAINT retail_operator_actions_agency_id_fkey FOREIGN KEY (agency_id) REFERENCES own_portal.retail_agencies(id);


--
-- Name: retail_operator_actions retail_operator_actions_organization_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_operator_actions
    ADD CONSTRAINT retail_operator_actions_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES own_portal.organizations(id);


--
-- Name: retail_operator_actions retail_operator_actions_retail_booking_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_operator_actions
    ADD CONSTRAINT retail_operator_actions_retail_booking_id_fkey FOREIGN KEY (retail_booking_id) REFERENCES own_portal.retail_bookings(id);


--
-- Name: retail_payment_parts retail_payment_parts_session_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_payment_parts
    ADD CONSTRAINT retail_payment_parts_session_id_fkey FOREIGN KEY (session_id) REFERENCES own_portal.retail_payment_sessions(id) ON DELETE CASCADE;


--
-- Name: retail_payment_sessions retail_payment_sessions_agency_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_payment_sessions
    ADD CONSTRAINT retail_payment_sessions_agency_id_fkey FOREIGN KEY (agency_id) REFERENCES own_portal.retail_agencies(id);


--
-- Name: retail_payment_sessions retail_payment_sessions_booking_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_payment_sessions
    ADD CONSTRAINT retail_payment_sessions_booking_id_fkey FOREIGN KEY (booking_id) REFERENCES own_portal.retail_bookings(id);


--
-- Name: retail_payment_sessions retail_payment_sessions_user_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_payment_sessions
    ADD CONSTRAINT retail_payment_sessions_user_id_fkey FOREIGN KEY (user_id) REFERENCES own_portal.retail_users(id);


--
-- Name: retail_support_conversations retail_support_conversations_agency_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_conversations
    ADD CONSTRAINT retail_support_conversations_agency_id_fkey FOREIGN KEY (agency_id) REFERENCES own_portal.retail_agencies(id);


--
-- Name: retail_support_conversations retail_support_conversations_user_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_conversations
    ADD CONSTRAINT retail_support_conversations_user_id_fkey FOREIGN KEY (user_id) REFERENCES own_portal.retail_users(id);


--
-- Name: retail_support_messages retail_support_messages_conversation_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_messages
    ADD CONSTRAINT retail_support_messages_conversation_id_fkey FOREIGN KEY (conversation_id) REFERENCES own_portal.retail_support_conversations(id) ON DELETE CASCADE;


--
-- Name: retail_support_messages retail_support_messages_user_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_messages
    ADD CONSTRAINT retail_support_messages_user_id_fkey FOREIGN KEY (user_id) REFERENCES own_portal.retail_users(id);


--
-- Name: retail_support_ticket_messages retail_support_ticket_messages_ticket_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_ticket_messages
    ADD CONSTRAINT retail_support_ticket_messages_ticket_id_fkey FOREIGN KEY (ticket_id) REFERENCES own_portal.retail_support_tickets(id) ON DELETE CASCADE;


--
-- Name: retail_support_ticket_messages retail_support_ticket_messages_user_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_ticket_messages
    ADD CONSTRAINT retail_support_ticket_messages_user_id_fkey FOREIGN KEY (user_id) REFERENCES own_portal.retail_users(id);


--
-- Name: retail_support_tickets retail_support_tickets_agency_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_tickets
    ADD CONSTRAINT retail_support_tickets_agency_id_fkey FOREIGN KEY (agency_id) REFERENCES own_portal.retail_agencies(id);


--
-- Name: retail_support_tickets retail_support_tickets_booking_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_tickets
    ADD CONSTRAINT retail_support_tickets_booking_id_fkey FOREIGN KEY (booking_id) REFERENCES own_portal.retail_bookings(id);


--
-- Name: retail_support_tickets retail_support_tickets_conversation_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_tickets
    ADD CONSTRAINT retail_support_tickets_conversation_id_fkey FOREIGN KEY (conversation_id) REFERENCES own_portal.retail_support_conversations(id);


--
-- Name: retail_support_tickets retail_support_tickets_user_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_support_tickets
    ADD CONSTRAINT retail_support_tickets_user_id_fkey FOREIGN KEY (user_id) REFERENCES own_portal.retail_users(id);


--
-- Name: retail_users retail_users_agency_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.retail_users
    ADD CONSTRAINT retail_users_agency_id_fkey FOREIGN KEY (agency_id) REFERENCES own_portal.retail_agencies(id);


--
-- Name: room_tags room_tags_room_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.room_tags
    ADD CONSTRAINT room_tags_room_id_fkey FOREIGN KEY (room_id) REFERENCES own_portal.rooms(room_id) ON DELETE CASCADE;


--
-- Name: rooms rooms_property_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.rooms
    ADD CONSTRAINT rooms_property_id_fkey FOREIGN KEY (property_id) REFERENCES own_portal.properties(property_id) ON DELETE CASCADE;


--
-- Name: rooms rooms_supplier_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.rooms
    ADD CONSTRAINT rooms_supplier_id_fkey FOREIGN KEY (supplier_id) REFERENCES own_portal.suppliers(id);


--
-- Name: supplier_access_rules supplier_access_rules_client_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_access_rules
    ADD CONSTRAINT supplier_access_rules_client_id_fkey FOREIGN KEY (client_id) REFERENCES own_portal.clients(id) ON DELETE CASCADE;


--
-- Name: supplier_access_rules supplier_access_rules_organization_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_access_rules
    ADD CONSTRAINT supplier_access_rules_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES own_portal.organizations(id);


--
-- Name: supplier_access_rules supplier_access_rules_retail_agency_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_access_rules
    ADD CONSTRAINT supplier_access_rules_retail_agency_id_fkey FOREIGN KEY (retail_agency_id) REFERENCES own_portal.retail_agencies(id) ON DELETE CASCADE;


--
-- Name: supplier_accounts supplier_accounts_client_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_accounts
    ADD CONSTRAINT supplier_accounts_client_id_fkey FOREIGN KEY (client_id) REFERENCES own_portal.clients(id) ON DELETE SET NULL;


--
-- Name: supplier_accounts supplier_accounts_retail_agency_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_accounts
    ADD CONSTRAINT supplier_accounts_retail_agency_id_fkey FOREIGN KEY (retail_agency_id) REFERENCES own_portal.retail_agencies(id) ON DELETE SET NULL;


--
-- Name: supplier_accounts supplier_accounts_supplier_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_accounts
    ADD CONSTRAINT supplier_accounts_supplier_id_fkey FOREIGN KEY (supplier_id) REFERENCES own_portal.suppliers(id);


--
-- Name: supplier_adapter_profiles supplier_adapter_profiles_adapter_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_adapter_profiles
    ADD CONSTRAINT supplier_adapter_profiles_adapter_id_fkey FOREIGN KEY (adapter_id) REFERENCES own_portal.adapters(id);


--
-- Name: supplier_adapter_profiles supplier_adapter_profiles_supplier_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_adapter_profiles
    ADD CONSTRAINT supplier_adapter_profiles_supplier_id_fkey FOREIGN KEY (supplier_id) REFERENCES own_portal.suppliers(id) ON DELETE CASCADE;


--
-- Name: supplier_booking_incidents supplier_booking_incidents_booking_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_booking_incidents
    ADD CONSTRAINT supplier_booking_incidents_booking_id_fkey FOREIGN KEY (booking_id) REFERENCES own_portal.bookings(booking_id);


--
-- Name: supplier_commercial_terms supplier_commercial_terms_supplier_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_commercial_terms
    ADD CONSTRAINT supplier_commercial_terms_supplier_id_fkey FOREIGN KEY (supplier_id) REFERENCES own_portal.suppliers(id) ON DELETE CASCADE;


--
-- Name: supplier_credential_read_audit supplier_credential_read_audit_organization_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_credential_read_audit
    ADD CONSTRAINT supplier_credential_read_audit_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES own_portal.organizations(id);


--
-- Name: supplier_credential_read_audit supplier_credential_read_audit_profile_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_credential_read_audit
    ADD CONSTRAINT supplier_credential_read_audit_profile_id_fkey FOREIGN KEY (profile_id) REFERENCES own_portal.supplier_adapter_profiles(id) ON DELETE CASCADE;


--
-- Name: supplier_credential_read_audit supplier_credential_read_audit_supplier_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_credential_read_audit
    ADD CONSTRAINT supplier_credential_read_audit_supplier_id_fkey FOREIGN KEY (supplier_id) REFERENCES own_portal.suppliers(id) ON DELETE CASCADE;


--
-- Name: supplier_sync_state supplier_sync_state_supplier_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.supplier_sync_state
    ADD CONSTRAINT supplier_sync_state_supplier_id_fkey FOREIGN KEY (supplier_id) REFERENCES own_portal.suppliers(id) ON DELETE CASCADE;


--
-- Name: suppliers suppliers_organization_id_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.suppliers
    ADD CONSTRAINT suppliers_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES own_portal.organizations(id);


--
-- Name: tax_name_mappings tax_name_mappings_tax_type_fkey; Type: FK CONSTRAINT; Schema: own_portal; Owner: -
--

ALTER TABLE ONLY own_portal.tax_name_mappings
    ADD CONSTRAINT tax_name_mappings_tax_type_fkey FOREIGN KEY (tax_type) REFERENCES own_portal.tax_types(code) ON DELETE RESTRICT;


--
-- PostgreSQL database dump complete
--


--
-- PostgreSQL database dump
--


-- Dumped from database version 16.16 (Debian 16.16-1.pgdg13+1)
-- Dumped by pg_dump version 16.16 (Debian 16.16-1.pgdg13+1)

SET statement_timeout = 0;
SET lock_timeout = 0;
SET idle_in_transaction_session_timeout = 0;
SET client_encoding = 'UTF8';
SET standard_conforming_strings = on;
SELECT pg_catalog.set_config('search_path', '', false);
SET check_function_bodies = false;
SET xmloption = content;
SET client_min_messages = warning;
SET row_security = off;

--
-- Data for Name: adapters; Type: TABLE DATA; Schema: own_portal; Owner: -
--

COPY own_portal.adapters (id, code, name, state, driver_key, schema_version, created_at, updated_at) FROM stdin;
1	expedia	Expedia	ready	expedia	1	2026-12-23 14:48:22.808496+00	2026-12-23 14:48:24.551807+00
2	juniper	Juniper	ready	juniper	1	2026-12-23 14:48:22.808496+00	2026-12-23 14:48:24.551807+00
3	juniper_dm	Juniper (DM API) — Own Integration	ready	juniper_dm	1	2026-12-23 14:48:22.808496+00	2026-12-23 14:48:24.551807+00
4	hyperguest	HyperGuest	ready	hyperguest	1	2026-12-23 14:48:23.293181+00	2026-12-23 14:48:24.680964+00
5	iol	iOL X (Illusions Online)	ready	iol	1	2026-12-23 14:48:23.886976+00	2026-12-23 14:48:24.961909+00
\.


--
-- Data for Name: fx_rates; Type: TABLE DATA; Schema: own_portal; Owner: -
--

COPY own_portal.fx_rates (currency_code, rate_per_usd, source, updated_at) FROM stdin;
USD	1.00000000	seed	2026-12-23 14:48:22.605798+00
SAR	3.75000000	seed	2026-12-23 14:48:22.605798+00
EUR	0.92000000	seed	2026-12-23 14:48:22.605798+00
GBP	0.79000000	seed	2026-12-23 14:48:22.605798+00
AED	3.67300000	seed	2026-12-23 14:48:22.605798+00
QAR	3.64000000	seed	2026-12-23 14:48:22.605798+00
KWD	0.30700000	seed	2026-12-23 14:48:22.605798+00
BHD	0.37700000	seed	2026-12-23 14:48:22.605798+00
OMR	0.38500000	seed	2026-12-23 14:48:22.605798+00
EGP	48.50000000	seed	2026-12-23 14:48:22.605798+00
JOD	0.70900000	seed	2026-12-23 14:48:22.605798+00
TRY	34.20000000	seed	2026-12-23 14:48:22.605798+00
CHF	0.88000000	seed	2026-12-23 14:48:22.605798+00
CAD	1.36000000	seed	2026-12-23 14:48:22.605798+00
AUD	1.51000000	seed	2026-12-23 14:48:22.605798+00
JPY	150.00000000	seed	2026-12-23 14:48:22.605798+00
INR	83.50000000	seed	2026-12-23 14:48:22.605798+00
ZAR	18.20000000	seed	2026-12-23 14:48:22.605798+00
CNY	7.24000000	seed	2026-12-23 14:48:22.605798+00
SEK	10.60000000	seed	2026-12-23 14:48:22.605798+00
NOK	10.80000000	seed	2026-12-23 14:48:22.605798+00
DKK	6.86000000	seed	2026-12-23 14:48:22.605798+00
PLN	3.95000000	seed	2026-12-23 14:48:22.605798+00
RUB	92.00000000	seed	2026-12-23 14:48:22.605798+00
\.


--
-- Data for Name: markup_rules; Type: TABLE DATA; Schema: own_portal; Owner: -
--

COPY own_portal.markup_rules (rule_id, scope, target_id, basis, percentage, fixed_amount, currency, priority, enabled, notes, created_at, updated_at) FROM stdin;
global-default-margin	global		sale	15.000000	0.0000	\N	0	t	House margin. Seeded by migration 0022 to reproduce the pre-Task-45 literal cost = total_amount * 0.85 exactly. See internal/pricing (DefaultGlobalRuleID, DefaultSaleMarginPercent).	2026-12-23 14:48:22.719482+00	2026-12-23 14:48:22.719482+00
\.


--
-- Data for Name: organizations; Type: TABLE DATA; Schema: own_portal; Owner: -
--

COPY own_portal.organizations (id, slug, name, active, created_at, updated_at, default_currency) FROM stdin;
1	abeds	Abeds	t	2026-12-23 14:48:22.745684+00	2026-12-23 14:48:24.563019+00	USD
\.


--
-- Data for Name: organization_modules; Type: TABLE DATA; Schema: own_portal; Owner: -
--

COPY own_portal.organization_modules (organization_id, module, created_at, updated_at) FROM stdin;
1	control_ui	2026-12-23 14:48:22.747305+00	2026-12-23 14:48:22.747305+00
1	control_api	2026-12-23 14:48:22.747305+00	2026-12-23 14:48:22.747305+00
1	client_api	2026-12-23 14:48:22.747305+00	2026-12-23 14:48:22.747305+00
1	extranet_api	2026-12-23 14:48:22.747305+00	2026-12-23 14:48:22.747305+00
\.


--
-- Data for Name: retail_settings; Type: TABLE DATA; Schema: own_portal; Owner: -
--

COPY own_portal.retail_settings (key, value, updated_by, updated_at) FROM stdin;
default_markup_percent	0	migration 0046	2026-12-23 14:48:23.170243+00
cancel_buffer_hours	24	migration 0046	2026-12-23 14:48:23.170243+00
search_stage_timeouts_ms	2000,4000,8000	migration 0046	2026-12-23 14:48:23.170243+00
\.


--
-- Data for Name: schema_migrations; Type: TABLE DATA; Schema: own_portal; Owner: -
--

COPY own_portal.schema_migrations (file, checksum, applied_at) FROM stdin;
0002_expedia_bookings.sql	7acb744a33634637081e195ee5d16c64c1e10ce932c796b9ad250689a71f7fb8	2026-12-23 14:48:24.244525+00
0003_expedia_property_messages.sql	716556a1aa3407969ff33ee7dadb72740bfa7dd1a30e8a11f0aadcba45f0cff9	2026-12-23 14:48:24.247375+00
0004_expedia_push_notifications.sql	0490e556ee58f46b318dd4e5e6377c2e8061a60cc7d47e0a14c3480f8c989bdb	2026-12-23 14:48:24.251115+00
0005_search_indexes.sql	fe65f483289b69d20a35332fa7cb39c88609bbd3153899fa4b607685e67e606a	2026-12-23 14:48:24.255395+00
0006_booking_ownership.sql	24a04c53f27375774e27c2a9736496e5d3285e035e5ec74d6194a11b5b34f7c8	2026-12-23 14:48:24.260237+00
0007_admin_mapping.sql	7ff735ec1102b3ea5761bd49829a9067e562fa1ab6e00fbcf16031f6187012db	2026-12-23 14:48:24.264625+00
0008_supplier_columns.sql	b14968629c97e26cf3e0f15c18100fe615a4283b3f2c2c3af78bfb3bab34efed	2026-12-23 14:48:24.297239+00
0009_canonical_entities.sql	f0fb63bbd8521fdd5a5465279dab4616bdb4ac20e67578b29039735319ea1e79	2026-12-23 14:48:24.311592+00
0009b_drop_prototypes.sql	af2a0e6598feda7a0c694c7a45107841f986a582b17beb28003e6aa770fa4803	2026-12-23 14:48:24.317627+00
0010_geometry.sql	24da2f607b7ff5913b102836026d310adc250fd9b94f92f9a2668723fbc8f14d	2026-12-23 14:48:24.354972+00
0010b_hotel_geog_trigger.sql	0eafeaad4705193fc221f0d19294d2feb9617ce87dfeebd0870be042f9b0e931	2026-12-23 14:48:24.377609+00
0010c_geo_sweep_state.sql	55bf2637fb3d902129d08d0f149895e5a03d24a3db30ecd70221323c5712f32e	2026-12-23 14:48:24.385455+00
0010d_destination_region_defaults.sql	ab599b99278a18077e1adcee45d5fe0837dfb1f698ade9caec5d22dc50e429d3	2026-12-23 14:48:24.396462+00
0010e_destination_polygon_parts.sql	30c67f73fbc0212030f28ddc0d5331d0cdb9d62f47fda57e066bdd7d39ba0028	2026-12-23 14:48:24.410028+00
0011_juniper_sync_state.sql	c373089d30ba267fc13beacf83bfa608002f61ce8de98f9b204d382fe476723f	2026-12-23 14:48:24.414851+00
0011b_juniper_dictionaries.sql	be225409553f03d88d4497809c6ee00dfcbe9d3db8db3a5c55f2d082c3380e20	2026-12-23 14:48:24.418886+00
0012_matching_and_import.sql	0044a1228cc905e5434d96e1848ed6f6299f168e8a8279d11afd631fdc3d3605	2026-12-23 14:48:24.424863+00
0014_booking_lines_multi_currency.sql	5eb40e5ce3011e72e895afa158120f339d8b3eefc877dcda444dc76022cf9acd	2026-12-23 14:48:24.445445+00
0015_fx_rates.sql	8a3982d9906af6299f6ca82d87b2dbae55dea7fb63470d49214b894a82eaf074	2026-12-23 14:48:24.448871+00
0016_index_corrections.sql	b87ef77cb8fde97b59b6e4a2097b53dfa8d5451c2a4e7eab3c722479fd23e7d9	2026-12-23 14:48:24.460592+00
0017_star_expr.sql	fff0b934a880d45f888677b3a1f12e50bebc3f6da27fa9bb23a4dd76102f787f	2026-12-23 14:48:24.464867+00
0017b_region_list_index.sql	112e6170bc8a9727843cccdd2168a722c61b132e70998074eab38b1646e2e4bb	2026-12-23 14:48:24.47071+00
0018_integrity.sql	130c614d8cbe77703c95980634bd16e93488d1d60681e101d4d74fc405c1db86	2026-12-23 14:48:24.495828+00
0019_canonical_merges.sql	0775e28acfb8a62f8606e55baf254a3a41ac6ee43010f39d36add332ed3ee139	2026-12-23 14:48:24.515976+00
0020_proposal_distinct_sides.sql	f6e4fa68157f6b1be8b4aef319c87a4e99043dd99077851a08ac781a2bf9b8e4	2026-12-23 14:48:24.51884+00
0021_supplier_priority.sql	7556b804a687373cee0c2f74a42287f73c0e22524bfe07d384c084f4ce7aec03	2026-12-23 14:48:24.521512+00
0022_markup_rules.sql	622263cfb445af125156734b3159cee4fcffa404a39734a69869a7207f83faad	2026-12-23 14:48:24.527336+00
0023_organizations.sql	9787a2f023fc9f66b0300a37a920e04428bf6b1e9e7a94da74ee18446173a632	2026-12-23 14:48:24.531403+00
0024_organization_audit.sql	7f45882918a6e88ff7d4e3e9d6497502ac9b6b7399a3d647f11e8d24dd4f4395	2026-12-23 14:48:24.534591+00
0025_internal_api_tokens.sql	9e7b77caf49d5376db09150963e9a99c00b6993ee6f264a89b633953a97c8165	2026-12-23 14:48:24.537219+00
0026_organization_suppliers.sql	7eed3cb402de363a63db0a8e4700e3f41dfff5cd5039420ca605bb2c06d75d29	2026-12-23 14:48:24.553087+00
0027_supplier_profiles.sql	168cab8c5bc6f1b24f5f0c5b0342acf3bf9ee1e40e4476cea089c267546c9b9d	2026-12-23 14:48:24.556281+00
0028_request_sessions.sql	14e39b114b91aa198978f5514a6871c9b22999fd3c52ba31c03750f96a555ee5	2026-12-23 14:48:24.559678+00
0029_abeds_organization.sql	6cce6f8094cfb8630de770042b5606287257de92adab28a351985f156d35db44	2026-12-23 14:48:24.565404+00
0030_matching_audits.sql	80de2f4817fa919c758ad6ddbf5d7871d475cd7ca10eb52253ca59a50cec644a	2026-12-23 14:48:24.567984+00
0031_proposal_superseded.sql	6848607a195ae7f64dbfb99a4059659b7c1bc4c0a37bbf03cc55001d4e9e137f	2026-12-23 14:48:24.571374+00
0032_rooms_supplier_code_per_property.sql	4fc473cde969d8ae4a3c872739a1329bada8908f1f0834611ea9dd601311abb1	2026-12-23 14:48:24.574056+00
0033_live_commerce.sql	f75c63e5f57b1a0550162d314423aac0d18cc34855789d185671bd9ab54742e4	2026-12-23 14:48:24.580108+00
0034_live_commerce_corrections.sql	118d3b67c201034d3fb6401a421cf9c067c4e701434984ebeeef677468eb761b	2026-12-23 14:48:24.588397+00
0035_autocomplete_pattern_indexes.sql	cfe233d5b1bc2ac9e28a50f92427982df5f19edcbc994e7bbd11361b11d926cc	2026-12-23 14:48:24.591648+00
0036_portal_users.sql	e51bc949982efcc765ec3ee151de4b0212296af64f81f612f575d2397ba3b971	2026-12-23 14:48:24.59445+00
0037_client_credit.sql	8a7a5c60a875d0f6edbae7a32cf6491e80979e138d66e990aadcd5ce8a275fc4	2026-12-23 14:48:24.602724+00
0038_retire_same_supplier_room_proposals.sql	b74d821231fc7650ff6f13f8973fa3240bc9f5a2cea00499df17816e6d2bd911	2026-12-23 14:48:24.606782+00
0039_drop_memberless_canonical_hotels.sql	e77ebb8ff1091823ca7bbcdbf6dea1a9a6bea02898dfa68d485d85eb58dbc92e	2026-12-23 14:48:24.609604+00
0040_room_tags_facets.sql	0afcade0b65c77e74bdb7c4d8258dfc4776f91dc830ef5a75e7341822b7e1e0e	2026-12-23 14:48:24.615655+00
0041_organization_default_currency.sql	0c526b5925a47442cd32d70ad0fd15461e8378a68e24412dcd5f59b30ab7b609	2026-12-23 14:48:24.619555+00
0042_mapping_stats.sql	41c767ba25ee8e0038ce3ffd4ab5f8edf35af38188b27fd36b66c9c71b3bd61c	2026-12-23 14:48:24.62276+00
0043_widen_rate_plan_id.sql	7fa489ff180194a410ba14ccd0db369ce2190dc280c6d98afe19c52af4f16a75	2026-12-23 14:48:24.629322+00
0044_session_log.sql	3428a8f47933742b91999d3b2e12e8e31d947c0170f57843811faa552a98e788	2026-12-23 14:48:24.636233+00
0046_retail_settings.sql	4a393bea7758d7700a242a9fd0f8ccd5a9be5ebcb53ba0485adff18c3b5d8e6f	2026-12-23 14:48:24.644765+00
0047_retail_bookings.sql	993505d4c868f7a206fe81a9cfabf94e9e6a234272f8bfddb2d04b07f219795a	2026-12-23 14:48:24.658096+00
0048_hold_room_without_catalogue.sql	52a2f92679ae94ab646e6106df84ea987d87ced4b119e93a92c59efb95e3da84	2026-12-23 14:48:24.661528+00
0049_retail_card_payments.sql	ffaee31ee4c9ab4085c9a372be2ccf68d800f366331282775f0b49ecd443bb6b	2026-12-23 14:48:24.66744+00
0050_retail_notifications.sql	6143d26ee30ed8d43abd1ea3d05eecc49c14badcbe8fdff81187e76be9a4ca98	2026-12-23 14:48:24.672879+00
0051_rooms_property_ndistinct.sql	3fc927fa3010006b2d81a749d9e9e5f013fc9106d6a09c612c75a9c1c2ae04e6	2026-12-23 14:48:24.67593+00
0052_retail_perf_indexes.sql	dd37248fdadc636c346c64867b0c8debb257cea6a2ee7089cf65a7aa48dbea07	2026-12-23 14:48:24.678338+00
0053_hyperguest_supplier.sql	a74f26f3307a41a311e6f377e2e7617ee24573377016e1373429c8f35772c42e	2026-12-23 14:48:24.682446+00
0054_developer_accounts.sql	f06004ff6ec1b563a845778700bea674362975c63f1ebb11d2a9d7554bf8a7b8	2026-12-23 14:48:24.685744+00
0000_own_portal_rename.sql	47d8cbcc071874923ea15456b306c43053a5b13696f7d6f92e7460f3e7af84c3	2026-12-23 14:48:24.229833+00
0001_expedia_schema.sql	1a33e907abd9b9a165f4bbde6363deaf12220965d77230d21474c8f6afb11c93	2026-12-23 14:48:24.240277+00
0013_supplier_capabilities.sql	80e552ada989ce0e74d37fbd36869d04550cfb23831b9e99dae6cbfc5fcae758	2026-12-23 14:48:24.436457+00
0045_retail_foundation.sql	8513dfc9cb4c5d53708891f77880f3dbf9bd81bb5d954281aa215f7889c57ae9	2026-12-23 14:48:24.640642+00
0055_booking_rate_terms.sql	3dc18673316d8618fc252459cadf1e3deb34b4a90e561244b5735f7c063379ec	2026-12-23 14:48:24.689381+00
0056_multi_room_bookings.sql	a583d94d87928e59940ba2b7366fc17927a99e793bd642b5a5690db357657e5f	2026-12-23 14:48:24.694007+00
0057_retail_booking_rooms.sql	f19d0a28262d7f8ad4443bee2ee912e70fc5cd2cc138b873c6b26c6d796b7a4f	2026-12-23 14:48:24.696887+00
0058_property_translations.sql	3b306ec22d66314763b9352136e97913ae50467d2f48ce233a7a0fec744f0cb7	2026-12-23 14:48:24.698722+00
0059_batch_runs.sql	6f25ae3e8045b2a0337d80122fe258f224912d1dafc90b36ea197b09af8d57cb	2026-12-23 14:48:24.701192+00
0060_mapping_proposal_evidence.sql	b548b757a40f84ea21ef865d55cedaad9baff1093f51869d873e57f4888ce0ed	2026-12-23 14:48:24.70287+00
0061_cancel_refund_accounting.sql	2e7a4f733842edc2d918a70c42be8367685d73a26fff04fd636dc6c73b3c79c9	2026-12-23 14:48:24.712759+00
0062_client_credit_reservations.sql	4b4111893b021d8a656deee9a2e0e570a97f3ff214a93802f1daa9302516fa0b	2026-12-23 14:48:24.71556+00
0063_canonical_splits.sql	e1203b3d27d9f898a88dc0e3b4f9e295b692303a2c78a6552185b4848e3345d3	2026-12-23 14:48:24.722999+00
0064_destination_merges.sql	702ee5ec77736252e35d2ab20e8a580d58cf242afb9017ab7ab042d56870e229	2026-12-23 14:48:24.72744+00
0065_price_change_policy.sql	75fce79973a4eef166b41596063d0f624d74e5334cf8ec9745dae81b1b213507	2026-12-23 14:48:24.738213+00
0066_partner_webhooks.sql	f090fb7fd53a711febb9be47be72156db95ad17903b17cb3fda5ea58e433a332	2026-12-23 14:48:24.742123+00
0067_booking_changes.sql	96c9df7cc5ead890b08478949a6c7328b6f00bce1774509c3be3507fa65fee18	2026-12-23 14:48:24.747739+00
0068_booking_change_requests.sql	a9663e6ddbd28c6a9739c0ff928c2fdb0e22f1b42e279ac1e670e280866ce80e	2026-12-23 14:48:24.759626+00
0069_booking_client_reference.sql	c9cb11cb783d2d074091227d64e9a0327f6f35897d41876267c861bc77c0a4bc	2026-12-23 14:48:24.771336+00
0070_retail_agency_logos.sql	38aa0c8140fb03ae1235a1ecb61d1f78ce3b8f607a2c40246e47f5cb66521e00	2026-12-23 14:48:24.804184+00
0071_retail_invoices.sql	097b378e5721832c085b76312f5e7831aa80412ed54ed56d9b63d4423ce3e70a	2026-12-23 14:48:24.855686+00
0072_retail_disputes.sql	a9d6c56d9cc53c710834a8db171c18c1cfed22e3de5eeb5cc72631b69ada06d0	2026-12-23 14:48:24.863731+00
0073_retail_checkout_commission.sql	2a07ce2ca782d07415c069bb8c620275e133c89798d0cecea22a4ef190eeef82	2026-12-23 14:48:24.873518+00
0074_retail_offers.sql	e1142049558dc808542f3a1ee0aafc2cc3693fde386d59ce450ffbd90e8765dd	2026-12-23 14:48:24.884365+00
0075_retail_support.sql	bd99a710c6ba0d0207ca5a79e34c5442e531e4d3287e0bd2fb49538032b141e6	2026-12-23 14:48:24.896481+00
0076_drop_canonical_merges_indexes.sql	fad9975b9f5bb39593d54bb91952ce0e8382e7c8c5e5c5496990c9707f9fa899	2026-12-23 14:48:24.917345+00
0077_book_attempt_records.sql	c2f6f3341a7e4817f5f06097a49a5103f286669caa38006b6583a5a5319aa355	2026-12-23 14:48:24.94189+00
0078_image_cdn.sql	8245af1d1c6a21bc26b3a4e0f71fb8fc5f0fb19b4417c75abd447bc1fc93b5f9	2026-12-23 14:48:24.946982+00
0079_price_dispute_sf.sql	db6990cd24801cf5f37df970f2d5effb9f61333dcd6340ba82d34c5c445693a2	2026-12-23 14:48:24.952868+00
0080_change_incidents.sql	3bff47242894bd04cc342740b205f95e04a8bdc485807cce8c23647e16553eba	2026-12-23 14:48:24.955668+00
0081_tax_mapping.sql	fc907074545719d4f564526117c6a5c95da332feb21a9c6c142cb8a61b04f994	2026-12-23 14:48:24.959577+00
0082_iol_supplier.sql	2a4602b536d34ec5ab89b3a6bba398ca359000ceaa890d84c7442642fe449094	2026-12-23 14:48:24.963809+00
0083_supplier_access_rules.sql	9482d8d323033bae280875e1b161de8892ebf8fcfe193fecd2144dffec4560c7	2026-12-23 14:48:24.967458+00
0084_partial_cancellation.sql	2c743282142c840b1877e98f63c099c223def98370f2a15e7d684b6fe1d947a2	2026-12-23 14:48:24.971681+00
0085_retail_rooms_cancelled_mail.sql	151b071b6bac32fda2c13f30c4e98716d86666f9455f261614405e5aa72af081	2026-12-23 14:48:24.976584+00
0086_client_retail_links.sql	3a653c4645002a40717e88915d462c21e881183615c4e223db1c750bbe844b5d	2026-12-23 14:48:24.979053+00
0087_client_payment_channel.sql	9ffbbb620fa2366af8924410fcd010560b5c3100cc0717863d461b68fb9ea439	2026-12-23 14:48:24.981874+00
0088_properties_payload_meta.sql	f0f14148e8d05d307a2ed783104ff2923966557596c2f0fd05d118ba036045b2	2026-12-23 14:48:24.983746+00
0089_rooms_pkey_include.sql	5e8e7ca1f2689c82c8f196f675a89029aeda230c6b717e836a99dd473aba45d7	2026-12-23 14:48:24.988303+00
0090_drop_room_tags_json.sql	d445a5c7dfcb21cca0faea34f067395f5c85d6b77016d343fc7c06f04954efd8	2026-12-23 14:48:24.992235+00
0091_property_translations_payload_meta.sql	5a6792d3267dd84452cdaceb6239cafa2c3ea3ab17cb98a98a3c020b4605133d	2026-12-23 14:48:24.99557+00
0092_room_amenity_dictionary.sql	03aa677abf571974ca1f89022411f0b57d1947a61bebed9e42027ab3452a3ba6	2026-12-23 14:48:25.00142+00
0093_supplier_accounts.sql	159f5643cfdc6f3a1e5f9eecd6dfe019503acfc5d9a5fc0e8b19d9088e1afe01	2026-12-23 14:48:25.006868+00
0094_region_list_country_type_index.sql	9b2b97153b5673260e6fb2bd754b7e751f65f3befec95442257a79544e8024f1	2026-12-23 14:48:25.009352+00
0095_drop_redundant_indexes.sql	b5fce44276305032c6219b9610649c5ec0d458d923c34a159cb0c1abc8d4a8b7	2026-12-23 14:48:25.020379+00
0096_legacy_autocomplete_trigram_indexes.sql	16713a28041d1c13cd07fdf9145aa720818857e19a46d8f84c4cdebe4c2a0eed	2026-12-23 14:48:25.023755+00
0097_point_of_sale_country.sql	5ab2e861604a8512c2f079f70cd5b2125b5df1912a7801911a0c9f0178130acd	2026-12-23 14:48:25.034122+00
0098_property_image_hashes.sql	0b08c78349ed5d8ed3c1adc11e3b57e8b78ae70e849b93634ee375254e7e80cb	2026-12-23 14:48:25.03795+00
0099_property_places.sql	23e94c71eb3303b52ae1d6dd2e7bb4aea7c2e9aaae8c5408c81c57117a9cdb69	2026-12-23 14:48:25.040347+00
0100_retail_operator_actions.sql	1e61918b0891ea29f13caa560c742e261f845f746eaec442e3b6d3440185c8e0	2026-12-23 14:48:25.043024+00
0101_external_buildings.sql	8ba2c3a89bf28cbd4cffab625b2e3ffebc5f17a09febefd5bfab2d3e233e811b	2026-12-23 14:48:25.0457+00
0102_create_unknown_outcome.sql	12600af669d5b6140a916e026bed8302e5daca09cdd680bbb5f326771a46eda3	2026-12-23 14:48:25.050405+00
0103_partner_keys.sql	8f004818d30b852b0eda6dcea61d7a2d60b1cc2bc9a85212788b46850804af75	2026-12-28 17:13:03.81292+00
\.


--
-- Data for Name: suppliers; Type: TABLE DATA; Schema: own_portal; Owner: -
--

COPY own_portal.suppliers (id, name, status, created_at, updated_at, code, endpoint, notes, capabilities, priority, organization_id) FROM stdin;
4	iOL X	inactive	2026-12-23 14:48:23.889701+00	2026-12-23 14:48:23.889701+00	iol	\N	\N	{"guest_editing": false, "hcn_management": false, "hotel_messaging": false, "price_hold_quote": true, "webhook_telemetry": false, "webhook_simulation": false, "cancel_penalty_quote": true, "partial_cancellation": true, "property_notifications": false}	40	1
1	Expedia	active	2026-12-23 14:48:22.33588+00	2026-12-23 14:48:22.33588+00	expedia	\N	\N	{"guest_editing": true, "hcn_management": true, "hotel_messaging": true, "price_hold_quote": true, "webhook_telemetry": true, "webhook_simulation": true, "cancel_penalty_quote": true, "partial_cancellation": false, "property_notifications": true}	100	1
2	Juniper	active	2026-12-23 14:48:22.33588+00	2026-12-23 14:48:22.33588+00	juniper	\N	\N	{"guest_editing": false, "hcn_management": true, "hotel_messaging": false, "price_hold_quote": true, "webhook_telemetry": false, "webhook_simulation": false, "cancel_penalty_quote": true, "partial_cancellation": false, "property_notifications": false}	100	1
3	HyperGuest	active	2026-12-23 14:48:23.294564+00	2026-12-23 14:48:23.294564+00	hyperguest	\N	\N	{"guest_editing": false, "hcn_management": false, "hotel_messaging": false, "price_hold_quote": true, "webhook_telemetry": false, "webhook_simulation": false, "cancel_penalty_quote": true, "partial_cancellation": false, "property_notifications": false}	30	1
\.


--
-- Data for Name: tax_types; Type: TABLE DATA; Schema: own_portal; Owner: -
--

COPY own_portal.tax_types (code, category, label_en, label_tr, updated_by, updated_at) FROM stdin;
local_tax	tax	Local tax	Yerel vergi	migration:0081	2026-12-23 14:48:23.883045+00
mandatory_fee	property_fee	Mandatory fee	Zorunlu ücret	migration:0081	2026-12-23 14:48:23.883045+00
property_fee	property_fee	Property fee	Tesis ücreti	migration:0081	2026-12-23 14:48:23.883045+00
resort_fee	resort_fee	Resort fee	Resort ücreti	migration:0081	2026-12-23 14:48:23.883045+00
taxes	tax	Taxes	Vergiler	migration:0081	2026-12-23 14:48:23.883045+00
taxes_and_fees	tax	Taxes and Fees	Vergiler ve ücretler	migration:0081	2026-12-23 14:48:23.883045+00
traveler_service_fee	service_fee	Traveler Service Fee	Yolcu hizmet bedeli	migration:0081	2026-12-23 14:48:23.883045+00
\.


--
-- Data for Name: tax_name_mappings; Type: TABLE DATA; Schema: own_portal; Owner: -
--

COPY own_portal.tax_name_mappings (supplier_code, name, tax_type, updated_by, updated_at) FROM stdin;
expedia	mandatory_fee	mandatory_fee	migration:0081	2026-12-23 14:48:23.883045+00
expedia	mandatory_tax	local_tax	migration:0081	2026-12-23 14:48:23.883045+00
expedia	property_fee	property_fee	migration:0081	2026-12-23 14:48:23.883045+00
expedia	recovery_charges_and_fees	taxes_and_fees	migration:0081	2026-12-23 14:48:23.883045+00
expedia	resort_fee	resort_fee	migration:0081	2026-12-23 14:48:23.883045+00
expedia	sales_tax	taxes	migration:0081	2026-12-23 14:48:23.883045+00
expedia	tax_and_service_fee	taxes_and_fees	migration:0081	2026-12-23 14:48:23.883045+00
expedia	traveler_service_fee	traveler_service_fee	migration:0081	2026-12-23 14:48:23.883045+00
\.


--
-- Data for Name: tax_supplier_notices; Type: TABLE DATA; Schema: own_portal; Owner: -
--

COPY own_portal.tax_supplier_notices (supplier_code, notice, updated_by, updated_at) FROM stdin;
expedia	tax_recovery	migration:0081	2026-12-23 14:48:23.883045+00
\.


--
-- Name: adapters_id_seq; Type: SEQUENCE SET; Schema: own_portal; Owner: -
--

SELECT pg_catalog.setval('own_portal.adapters_id_seq', 10, true);


--
-- Name: organizations_id_seq; Type: SEQUENCE SET; Schema: own_portal; Owner: -
--

SELECT pg_catalog.setval('own_portal.organizations_id_seq', 4, true);


--
-- Name: suppliers_id_seq; Type: SEQUENCE SET; Schema: own_portal; Owner: -
--

SELECT pg_catalog.setval('own_portal.suppliers_id_seq', 4, true);


--
-- PostgreSQL database dump complete
--


SET search_path = own_portal, public;
DROP TRIGGER destinations_invalidate_polygon_parts ON own_portal.destinations;
CREATE TRIGGER destinations_invalidate_polygon_parts AFTER UPDATE OF geometry, geometry_override ON own_portal.destinations FOR EACH ROW WHEN (((new.geometry IS DISTINCT FROM old.geometry) OR (new.geometry_override IS DISTINCT FROM old.geometry_override))) EXECUTE FUNCTION own_portal.invalidate_destination_polygon_parts();
CREATE TABLE own_portal.migrations (
    id serial PRIMARY KEY, migration varchar(255) NOT NULL UNIQUE, batch integer NOT NULL);
INSERT INTO own_portal.migrations (migration, batch) VALUES ('0000_00_00_000000_own_portal_baseline', 1);
