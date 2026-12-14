--
-- PostgreSQL database dump
--

\restrict commercerack

-- Dumped from database version 18.7
-- Dumped by pg_dump version 18.7

SET statement_timeout = 0;
SET lock_timeout = 0;
SET idle_in_transaction_session_timeout = 0;
SET transaction_timeout = 0;
SET client_encoding = 'UTF8';
SET standard_conforming_strings = on;
SELECT pg_catalog.set_config('search_path', '', false);
SET check_function_bodies = false;
SET xmloption = content;
SET client_min_messages = warning;
SET row_security = off;

--
-- Name: on_update_current_timestamp_amazon_document_contents(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_amazon_document_contents() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_batch_parameters(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_batch_parameters() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_campaigns(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_campaigns() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_ciengine_agents(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_ciengine_agents() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_domain_hosts(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_domain_hosts() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_domain_logs(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_domain_logs() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_ebay_power_queue(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_ebay_power_queue() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_kpi_user_collections(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_kpi_user_collections() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_nagios_status(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_nagios_status() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.lastrun_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_oauth_sessions(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_oauth_sessions() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_order_ship_notifications(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_order_ship_notifications() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_projects(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_projects() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_reprice_strategies(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_reprice_strategies() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_sessions(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_sessions() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_site_emails(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_site_emails() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_store_optiongroups(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_store_optiongroups() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.modified_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_supplier_sessions(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_supplier_sessions() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_templates(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_templates() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


--
-- Name: on_update_current_timestamp_wholesale_schedules(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.on_update_current_timestamp_wholesale_schedules() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
   NEW.created_ts = now();
   RETURN NEW;
END;
$$;


SET default_tablespace = '';

SET default_table_access_method = heap;

--
-- Name: amazon_docs; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.amazon_docs (
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt integer DEFAULT 0 NOT NULL,
    doctype character varying(40) DEFAULT ''::character varying NOT NULL,
    docid numeric DEFAULT '0'::numeric NOT NULL,
    docbody text NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    retrieved_gmt bigint DEFAULT '0'::bigint NOT NULL,
    response_docid numeric DEFAULT '0'::numeric NOT NULL,
    response_body text,
    resent_docid numeric,
    attempts smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: amazon_document_contents; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.amazon_document_contents (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    docid bigint DEFAULT '0'::bigint NOT NULL,
    msgid bigint DEFAULT '0'::bigint NOT NULL,
    feed text,
    sku character varying(35) DEFAULT ''::character varying NOT NULL,
    created_ts timestamp with time zone,
    debug text,
    ack_gmt bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: amazon_order_events; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.amazon_order_events (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    created timestamp with time zone,
    type text DEFAULT ''::text NOT NULL,
    orderid character varying(30) DEFAULT ''::character varying NOT NULL,
    data text,
    lock_gmt bigint DEFAULT '0'::bigint NOT NULL,
    processed_gmt bigint DEFAULT '0'::bigint NOT NULL,
    processed_docid bigint DEFAULT '0'::bigint NOT NULL,
    attempts smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: amazon_order_events_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.amazon_order_events_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: amazon_order_events_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.amazon_order_events_id_seq OWNED BY public.amazon_order_events.id;


--
-- Name: amazon_orders; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.amazon_orders (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt integer DEFAULT 0 NOT NULL,
    docid bigint,
    amazon_orderid character varying(20) DEFAULT ''::character varying NOT NULL,
    our_orderid character varying(30) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    ack_gmt bigint DEFAULT '0'::bigint NOT NULL,
    track_gmt bigint DEFAULT '0'::bigint,
    has_tracking smallint DEFAULT '0'::smallint NOT NULL,
    order_total numeric(10,2) DEFAULT NULL::numeric,
    dirty smallint DEFAULT '0'::smallint NOT NULL,
    posted_gmt bigint DEFAULT '0'::bigint NOT NULL,
    shipping_method text DEFAULT 'Unknown'::text,
    neworder_ack_processed_gmt bigint DEFAULT '0'::bigint NOT NULL,
    neworder_ack_docid numeric DEFAULT '0'::numeric NOT NULL,
    fulfillment_ack_requested_gmt bigint DEFAULT '0'::bigint NOT NULL,
    fulfillment_ack_processed_gmt bigint DEFAULT '0'::bigint NOT NULL,
    fulfillment_ack_docid numeric DEFAULT '0'::numeric NOT NULL
);


--
-- Name: amazon_orders_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.amazon_orders_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: amazon_orders_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.amazon_orders_id_seq OWNED BY public.amazon_orders.id;


--
-- Name: amazon_overrides; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.amazon_overrides (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt integer DEFAULT 0 NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    updated_gmt bigint DEFAULT '0'::bigint NOT NULL,
    pid character varying(50) DEFAULT ''::character varying NOT NULL,
    service_level text DEFAULT ''::text NOT NULL,
    locale text,
    donotship integer DEFAULT 0 NOT NULL,
    type text,
    ship_amount numeric(10,2) DEFAULT NULL::numeric
);


--
-- Name: amazon_overrides_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.amazon_overrides_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: amazon_overrides_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.amazon_overrides_id_seq OWNED BY public.amazon_overrides.id;


--
-- Name: amazon_reports; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.amazon_reports (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt integer DEFAULT 0 NOT NULL,
    type character varying(50) DEFAULT 'Settlement'::character varying NOT NULL,
    docid bigint,
    reportid bigint,
    start_date bigint DEFAULT '0'::bigint NOT NULL,
    end_date bigint DEFAULT '0'::bigint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    ack_gmt bigint DEFAULT '0'::bigint NOT NULL,
    rows bigint DEFAULT '0'::bigint
);


--
-- Name: amazon_reports_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.amazon_reports_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: amazon_reports_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.amazon_reports_id_seq OWNED BY public.amazon_reports.id;


--
-- Name: amazon_thesaurus; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.amazon_thesaurus (
    id bigint NOT NULL,
    guid character varying(36) DEFAULT ''::character varying NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    name character varying(20) DEFAULT ''::character varying NOT NULL,
    itemtype character varying(100) DEFAULT NULL::character varying,
    usedfor character varying(255) DEFAULT ''::character varying NOT NULL,
    subjectcontent character varying(255) DEFAULT ''::character varying NOT NULL,
    otheritem character varying(255) DEFAULT ''::character varying NOT NULL,
    targetaudience character varying(255) DEFAULT ''::character varying NOT NULL,
    additionalattribs character varying(255) DEFAULT ''::character varying NOT NULL,
    search_terms_1 character varying(100) DEFAULT NULL::character varying,
    search_terms_2 character varying(100) DEFAULT NULL::character varying,
    search_terms_3 character varying(100) DEFAULT NULL::character varying,
    search_terms_4 character varying(100) DEFAULT NULL::character varying,
    search_terms_5 character varying(100) DEFAULT NULL::character varying,
    isgiftwrapavailable bigint DEFAULT '0'::bigint NOT NULL,
    isgiftmessageavailable bigint DEFAULT '0'::bigint NOT NULL,
    search_terms character varying(250) DEFAULT NULL::character varying
);


--
-- Name: amazon_thesaurus_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.amazon_thesaurus_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: amazon_thesaurus_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.amazon_thesaurus_id_seq OWNED BY public.amazon_thesaurus.id;


--
-- Name: amzpay_order_lookup; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.amzpay_order_lookup (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    created timestamp with time zone,
    cartid character varying(30) DEFAULT ''::character varying NOT NULL,
    orderid character varying(30) DEFAULT ''::character varying NOT NULL,
    amz_payid character varying(24) DEFAULT ''::character varying NOT NULL,
    amz_reqid character varying(60) DEFAULT ''::character varying NOT NULL,
    cart text NOT NULL,
    processed_gmt bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: amzpay_order_lookup_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.amzpay_order_lookup_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: amzpay_order_lookup_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.amzpay_order_lookup_id_seq OWNED BY public.amzpay_order_lookup.id;


--
-- Name: amzreprice_profiles; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.amzreprice_profiles (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    code character varying(8) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    modified_gmt bigint DEFAULT '0'::bigint NOT NULL,
    data text NOT NULL
);


--
-- Name: amzreprice_profiles_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.amzreprice_profiles_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: amzreprice_profiles_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.amzreprice_profiles_id_seq OWNED BY public.amzreprice_profiles.id;


--
-- Name: batch_jobs; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.batch_jobs (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    lusername character varying(10) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    guid character varying(36) DEFAULT ''::character varying NOT NULL,
    job_type character varying(3) DEFAULT ''::character varying NOT NULL,
    version numeric(6,0) DEFAULT '0'::numeric NOT NULL,
    batch_exec character varying(45) DEFAULT ''::character varying NOT NULL,
    parameters_uuid character varying(36) DEFAULT ''::character varying NOT NULL,
    batch_vars text NOT NULL,
    created_ts timestamp with time zone,
    queued_ts timestamp with time zone,
    start_ts timestamp with time zone,
    estdone_ts timestamp with time zone,
    end_ts timestamp with time zone,
    archived_ts timestamp with time zone,
    aborted_ts timestamp with time zone,
    title character varying(65) DEFAULT ''::character varying NOT NULL,
    status text,
    status_msg character varying(100) DEFAULT ''::character varying NOT NULL,
    records_done bigint DEFAULT '0'::bigint NOT NULL,
    records_total bigint DEFAULT '0'::bigint NOT NULL,
    records_warn bigint DEFAULT '0'::bigint NOT NULL,
    records_error bigint DEFAULT '0'::bigint NOT NULL,
    has_slog smallint DEFAULT '0'::smallint NOT NULL,
    output_file character varying(50) DEFAULT ''::character varying NOT NULL,
    is_running bigint DEFAULT '0'::bigint NOT NULL,
    is_crashed bigint DEFAULT '0'::bigint NOT NULL,
    is_abortable bigint DEFAULT '0'::bigint NOT NULL,
    job_cost_cycles bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: batch_jobs_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.batch_jobs_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: batch_jobs_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.batch_jobs_id_seq OWNED BY public.batch_jobs.id;


--
-- Name: batch_parameters; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.batch_parameters (
    id bigint NOT NULL,
    uuid character varying(36) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    luser character varying(10) DEFAULT ''::character varying NOT NULL,
    title character varying(80) DEFAULT NULL::character varying,
    created_ts timestamp with time zone,
    created_by character varying(10) DEFAULT ''::character varying NOT NULL,
    lastrun_ts timestamp with time zone,
    lastjob_id bigint DEFAULT '0'::bigint NOT NULL,
    batch_exec character varying(45) DEFAULT ''::character varying NOT NULL,
    apiversion bigint DEFAULT '0'::bigint NOT NULL,
    yaml text NOT NULL
);


--
-- Name: batch_parameters_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.batch_parameters_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: batch_parameters_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.batch_parameters_id_seq OWNED BY public.batch_parameters.id;


--
-- Name: blast_macros; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.blast_macros (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    macroid character varying(15) DEFAULT ''::character varying NOT NULL,
    title character varying(50) DEFAULT ''::character varying NOT NULL,
    body text NOT NULL,
    created_ts timestamp with time zone,
    luser character varying(10) DEFAULT ''::character varying NOT NULL
);


--
-- Name: buycom_dbmaps; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.buycom_dbmaps (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    mapid character varying(10) DEFAULT ''::character varying NOT NULL,
    storeid bigint DEFAULT '0'::bigint NOT NULL,
    catid character varying(6) DEFAULT ''::character varying NOT NULL,
    maptxt text NOT NULL
);


--
-- Name: buycom_dbmaps_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.buycom_dbmaps_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: buycom_dbmaps_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.buycom_dbmaps_id_seq OWNED BY public.buycom_dbmaps.id;


--
-- Name: buycom_files_processed; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.buycom_files_processed (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    filename character varying(50) DEFAULT ''::character varying NOT NULL,
    created timestamp with time zone
);


--
-- Name: buycom_files_processed_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.buycom_files_processed_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: buycom_files_processed_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.buycom_files_processed_id_seq OWNED BY public.buycom_files_processed.id;


--
-- Name: campaign_recipients; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.campaign_recipients (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    cid numeric DEFAULT '0'::numeric NOT NULL,
    cpg bigint DEFAULT '0'::bigint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    sent_gmt bigint DEFAULT '0'::bigint NOT NULL,
    opened smallint DEFAULT '0'::smallint NOT NULL,
    clicked_gmt bigint DEFAULT '0'::bigint NOT NULL,
    opened_gmt bigint DEFAULT '0'::bigint NOT NULL,
    unsubscribed smallint DEFAULT '0'::smallint NOT NULL,
    bounced smallint DEFAULT '0'::smallint NOT NULL,
    locked_gmt bigint DEFAULT '0'::bigint NOT NULL,
    locked_pid bigint DEFAULT '0'::bigint NOT NULL,
    clicked bigint DEFAULT '0'::bigint NOT NULL,
    purchased bigint DEFAULT '0'::bigint NOT NULL,
    total_sales bigint DEFAULT '0'::bigint NOT NULL,
    purchased_gmt bigint DEFAULT '0'::bigint
);


--
-- Name: campaign_recipients_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.campaign_recipients_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: campaign_recipients_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.campaign_recipients_id_seq OWNED BY public.campaign_recipients.id;


--
-- Name: campaigns; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.campaigns (
    campaignid character varying(20) DEFAULT ''::character varying NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    subject character varying(70) DEFAULT ''::character varying NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    created_ts timestamp with time zone,
    template_origin character varying(36) DEFAULT ''::character varying NOT NULL,
    recipients text,
    send_email smallint DEFAULT '0'::smallint NOT NULL,
    send_appleios smallint DEFAULT '0'::smallint NOT NULL,
    send_android smallint DEFAULT '0'::smallint NOT NULL,
    send_facebook smallint DEFAULT '0'::smallint NOT NULL,
    send_twitter smallint DEFAULT '0'::smallint NOT NULL,
    send_sms smallint DEFAULT '0'::smallint NOT NULL,
    queue_mode text DEFAULT 'FRONT'::text,
    expires timestamp with time zone,
    coupon character varying(10) DEFAULT ''::character varying NOT NULL,
    rss_data text NOT NULL,
    status text DEFAULT 'NEW'::text,
    starttime timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    jobid bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: checkouts; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.checkouts (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    sdomain character varying(50) DEFAULT ''::character varying NOT NULL,
    assist text DEFAULT ''::text NOT NULL,
    cartid character varying(36) DEFAULT ''::character varying NOT NULL,
    cid bigint DEFAULT '0'::bigint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    handled_gmt bigint DEFAULT '0'::bigint NOT NULL,
    closed_gmt bigint DEFAULT '0'::bigint NOT NULL,
    assistid character varying(5) DEFAULT ''::character varying NOT NULL,
    checkout_stage character varying(8) DEFAULT ''::character varying NOT NULL
);


--
-- Name: checkouts_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.checkouts_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: checkouts_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.checkouts_id_seq OWNED BY public.checkouts.id;


--
-- Name: checkup; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.checkup (
    id bigint DEFAULT '0'::bigint NOT NULL,
    "timestamp" bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: ciengine_agents; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.ciengine_agents (
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    guid character varying(36) DEFAULT ''::character varying NOT NULL,
    created_ts timestamp with time zone,
    updated_ts timestamp with time zone,
    agentid character varying(20) DEFAULT ''::character varying NOT NULL,
    script text NOT NULL,
    revision bigint DEFAULT '0'::bigint NOT NULL,
    interface numeric(6,0) DEFAULT '0'::numeric NOT NULL,
    line_count bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: crm_setup; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.crm_setup (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    email_address character varying(65) DEFAULT ''::character varying NOT NULL,
    email_pass character varying(15) DEFAULT ''::character varying NOT NULL,
    email_lastpoll_gmt bigint DEFAULT '0'::bigint NOT NULL,
    ticket_count bigint DEFAULT '0'::bigint NOT NULL,
    ticket_seq text DEFAULT 'ALPHA'::text NOT NULL,
    ticket_last_gmt bigint DEFAULT '0'::bigint NOT NULL,
    ticket_lock_pid character varying(10) DEFAULT ''::character varying NOT NULL,
    email_cleanup smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: currencies; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.currencies (
    currency character varying(3) DEFAULT ''::character varying NOT NULL,
    rate numeric(10,5) DEFAULT 0.00000 NOT NULL,
    updated_gmt bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: customer; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.customer (
    cid bigint NOT NULL,
    orgid bigint DEFAULT '0'::bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt integer DEFAULT 0 NOT NULL,
    email character varying(65) DEFAULT ''::character varying NOT NULL,
    password_encode character varying(20) DEFAULT ''::character varying,
    password character varying(36) DEFAULT ''::character varying NOT NULL,
    firstname character varying(50) DEFAULT ''::character varying NOT NULL,
    lastname character varying(50) DEFAULT ''::character varying NOT NULL,
    phone character varying(10) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    modified_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lastlogin_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lastorder_gmt bigint DEFAULT '0'::bigint NOT NULL,
    order_count integer DEFAULT 0 NOT NULL,
    newsletter bigint DEFAULT '1'::bigint,
    optin_gmt bigint DEFAULT '0'::bigint NOT NULL,
    hint_num smallint DEFAULT '0'::smallint NOT NULL,
    hint_answer character varying(10) DEFAULT ''::character varying NOT NULL,
    hint_attempts smallint DEFAULT '0'::smallint NOT NULL,
    ip bigint DEFAULT '0'::bigint NOT NULL,
    origin smallint DEFAULT '0'::smallint NOT NULL,
    schedule character varying(4) DEFAULT ''::character varying NOT NULL,
    has_notes smallint DEFAULT '0'::smallint NOT NULL,
    reward_balance bigint,
    is_affiliate smallint DEFAULT '0'::smallint NOT NULL,
    is_locked smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: customer_addr; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.customer_addr (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    type text DEFAULT ''::text NOT NULL,
    parent bigint DEFAULT '0'::bigint NOT NULL,
    code character varying(10) DEFAULT ''::character varying NOT NULL,
    info text,
    is_default smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: customer_addr_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.customer_addr_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: customer_addr_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.customer_addr_id_seq OWNED BY public.customer_addr.id;


--
-- Name: customer_addrs; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.customer_addrs (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    type text DEFAULT ''::text NOT NULL,
    parent bigint DEFAULT '0'::bigint NOT NULL,
    code character varying(10) DEFAULT ''::character varying NOT NULL,
    info text,
    is_default smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: customer_addrs_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.customer_addrs_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: customer_addrs_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.customer_addrs_id_seq OWNED BY public.customer_addrs.id;


--
-- Name: customer_cid_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.customer_cid_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: customer_cid_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.customer_cid_seq OWNED BY public.customer.cid;


--
-- Name: customer_counter; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.customer_counter (
    id bigint NOT NULL,
    merchant character varying(20) DEFAULT ''::character varying
);


--
-- Name: customer_counter_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.customer_counter_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: customer_counter_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.customer_counter_id_seq OWNED BY public.customer_counter.id;


--
-- Name: customer_lists; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.customer_lists (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    cid bigint DEFAULT '0'::bigint NOT NULL,
    listid character varying(15) DEFAULT ''::character varying NOT NULL,
    sku character varying(35) DEFAULT ''::character varying NOT NULL,
    qty bigint DEFAULT '0'::bigint NOT NULL,
    modified_ts timestamp with time zone,
    note text,
    priority smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: customer_lists_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.customer_lists_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: customer_lists_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.customer_lists_id_seq OWNED BY public.customer_lists.id;


--
-- Name: customer_notes; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.customer_notes (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    cid bigint DEFAULT '0'::bigint NOT NULL,
    merchant character varying(20) DEFAULT ''::character varying NOT NULL,
    luser character varying(20) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    note character varying(80) DEFAULT ''::character varying NOT NULL
);


--
-- Name: customer_notes_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.customer_notes_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: customer_notes_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.customer_notes_id_seq OWNED BY public.customer_notes.id;


--
-- Name: customer_po_transactions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.customer_po_transactions (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    cid bigint DEFAULT '0'::bigint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    created_by character varying(10) DEFAULT ''::character varying NOT NULL,
    entry_type text,
    entry_note character varying(80) DEFAULT ''::character varying NOT NULL,
    orderid character varying(30) DEFAULT ''::character varying NOT NULL,
    payment_uuid character varying(24) DEFAULT ''::character varying NOT NULL,
    po_number character varying(20) DEFAULT ''::character varying NOT NULL,
    amount numeric(10,2) DEFAULT NULL::numeric
);


--
-- Name: customer_po_transactions_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.customer_po_transactions_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: customer_po_transactions_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.customer_po_transactions_id_seq OWNED BY public.customer_po_transactions.id;


--
-- Name: customer_returned_item; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.customer_returned_item (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    cid bigint DEFAULT '0'::bigint NOT NULL,
    tktcode character varying(12) DEFAULT ''::character varying NOT NULL,
    orderid character varying(30) DEFAULT ''::character varying NOT NULL,
    stid character varying(65) DEFAULT ''::character varying NOT NULL,
    stid_serial character varying(20) DEFAULT ''::character varying NOT NULL,
    stage character varying(3) DEFAULT ''::character varying NOT NULL,
    created_ts timestamp with time zone,
    created_by character varying(10) DEFAULT ''::character varying NOT NULL,
    approved_ts timestamp with time zone,
    approved_by character varying(10) DEFAULT ''::character varying NOT NULL,
    approved_notes text NOT NULL,
    approved_restock_fee numeric(10,2) DEFAULT 0.00 NOT NULL,
    expected_ts timestamp with time zone,
    expected_condition character varying(4) DEFAULT ''::character varying NOT NULL,
    xship_approved_ts timestamp with time zone,
    xship_approved_by character varying(10) DEFAULT ''::character varying NOT NULL,
    xship_orderid character varying(10) DEFAULT ''::character varying NOT NULL,
    xship_paid text,
    xship_tender character varying(10) DEFAULT ''::character varying NOT NULL,
    xship_txnid character varying(25) DEFAULT '0'::character varying NOT NULL,
    xship_notes text NOT NULL,
    received_ts timestamp with time zone,
    received_by character varying(10) DEFAULT ''::character varying NOT NULL,
    received_condition character varying(4) DEFAULT ''::character varying NOT NULL,
    received_notes text NOT NULL,
    inspection_ts timestamp with time zone,
    inspection_by character varying(10) DEFAULT ''::character varying NOT NULL,
    inspection_notes text NOT NULL,
    inspection_condition character varying(4) DEFAULT ''::character varying NOT NULL,
    inspection_damaged smallint NOT NULL,
    returned_inv_rec bigint DEFAULT '0'::bigint NOT NULL,
    returned_by character varying(10) DEFAULT ''::character varying NOT NULL,
    refund_by character varying(10) DEFAULT ''::character varying NOT NULL,
    refund_ts timestamp with time zone,
    refund_amount numeric(10,2) DEFAULT 0.00 NOT NULL,
    refund_taxes numeric(5,2) DEFAULT 0.00 NOT NULL,
    refund_shipping numeric(5,2) DEFAULT 0.00 NOT NULL,
    refund_total numeric(10,2) DEFAULT 0.00 NOT NULL,
    refund_tender character varying(10) DEFAULT ''::character varying NOT NULL,
    refund_txnid character varying(25) DEFAULT ''::character varying NOT NULL,
    refund_notes text NOT NULL,
    closed_ts bigint DEFAULT '0'::bigint NOT NULL,
    notes text NOT NULL
);


--
-- Name: customer_returned_item_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.customer_returned_item_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: customer_returned_item_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.customer_returned_item_id_seq OWNED BY public.customer_returned_item.id;


--
-- Name: customer_reviews; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.customer_reviews (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    customer character varying(65) DEFAULT ''::character varying NOT NULL,
    cid bigint DEFAULT '0'::bigint NOT NULL,
    customer_name character varying(30) DEFAULT ''::character varying NOT NULL,
    location character varying(30) DEFAULT ''::character varying NOT NULL,
    pid character varying(20) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    subject character varying(60) DEFAULT ''::character varying NOT NULL,
    message text NOT NULL,
    useful_yes integer DEFAULT 0 NOT NULL,
    useful_no integer DEFAULT 0 NOT NULL,
    rating smallint DEFAULT '0'::smallint NOT NULL,
    blog_url character varying(128) DEFAULT ''::character varying NOT NULL,
    ipaddress bigint DEFAULT '0'::bigint NOT NULL,
    approved_gmt bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: customer_reviews_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.customer_reviews_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: customer_reviews_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.customer_reviews_id_seq OWNED BY public.customer_reviews.id;


--
-- Name: customer_secure; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.customer_secure (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    cid bigint DEFAULT '0'::bigint NOT NULL,
    created timestamp with time zone,
    expires timestamp with time zone,
    is_default smallint DEFAULT '0'::smallint NOT NULL,
    description character varying(20) DEFAULT ''::character varying NOT NULL,
    secure text NOT NULL,
    attempts bigint DEFAULT '0'::bigint NOT NULL,
    failures bigint DEFAULT '0'::bigint NOT NULL,
    synced_gmt bigint DEFAULT '0'::bigint NOT NULL,
    is_deleted smallint DEFAULT '0'::smallint NOT NULL,
    keyref character varying(3) DEFAULT ''::character varying NOT NULL
);


--
-- Name: customer_secure_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.customer_secure_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: customer_secure_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.customer_secure_id_seq OWNED BY public.customer_secure.id;


--
-- Name: customer_wholesale; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.customer_wholesale (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    cid bigint DEFAULT '0'::bigint NOT NULL,
    email character varying(65) DEFAULT ''::character varying NOT NULL,
    domain character varying(65) DEFAULT NULL::character varying,
    firstname character varying(25) DEFAULT ''::character varying NOT NULL,
    lastname character varying(25) DEFAULT ''::character varying NOT NULL,
    company character varying(100) DEFAULT ''::character varying NOT NULL,
    address1 character varying(60) DEFAULT ''::character varying NOT NULL,
    address2 character varying(60) DEFAULT ''::character varying NOT NULL,
    city character varying(30) DEFAULT ''::character varying NOT NULL,
    region character varying(10) DEFAULT ''::character varying NOT NULL,
    postal character varying(9) DEFAULT ''::character varying NOT NULL,
    countrycode character varying(9) DEFAULT ''::character varying NOT NULL,
    phone character varying(12) DEFAULT ''::character varying NOT NULL,
    logo character varying(60) DEFAULT ''::character varying NOT NULL,
    billing_contact character varying(60) DEFAULT ''::character varying NOT NULL,
    billing_phone character varying(60) DEFAULT ''::character varying NOT NULL,
    allow_po smallint DEFAULT '0'::smallint NOT NULL,
    resale smallint DEFAULT '0'::smallint NOT NULL,
    resale_permit character varying(20) DEFAULT ''::character varying NOT NULL,
    credit_limit numeric(10,2) NOT NULL,
    credit_balance numeric(10,2) NOT NULL,
    credit_terms character varying(25) DEFAULT ''::character varying NOT NULL,
    account_manager character varying(10) DEFAULT ''::character varying NOT NULL,
    account_type character varying(20) DEFAULT ''::character varying NOT NULL,
    account_refid character varying(36) DEFAULT ''::character varying NOT NULL,
    jedi_mid bigint DEFAULT '0'::bigint NOT NULL,
    buyer_password character varying(10) DEFAULT ''::character varying NOT NULL,
    is_locked smallint DEFAULT '0'::smallint NOT NULL,
    schedule character varying(10) DEFAULT ''::character varying NOT NULL
);


--
-- Name: customer_wholesale_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.customer_wholesale_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: customer_wholesale_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.customer_wholesale_id_seq OWNED BY public.customer_wholesale.id;


--
-- Name: customers; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.customers (
    cid bigint NOT NULL,
    orgid bigint DEFAULT '0'::bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt integer DEFAULT 0 NOT NULL,
    email character varying(65) DEFAULT ''::character varying NOT NULL,
    password character varying(36) DEFAULT ''::character varying NOT NULL,
    passhash character varying(30) DEFAULT ''::character varying NOT NULL,
    passsalt character varying(10) DEFAULT ''::character varying NOT NULL,
    firstname character varying(50) DEFAULT ''::character varying NOT NULL,
    lastname character varying(50) DEFAULT ''::character varying NOT NULL,
    phone character varying(10) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    modified_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lastlogin_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lastorder_gmt bigint DEFAULT '0'::bigint NOT NULL,
    order_count integer DEFAULT 0 NOT NULL,
    newsletter bigint DEFAULT '1'::bigint,
    optin_gmt bigint DEFAULT '0'::bigint NOT NULL,
    hint_num smallint DEFAULT '0'::smallint NOT NULL,
    hint_answer character varying(10) DEFAULT ''::character varying NOT NULL,
    hint_attempts smallint DEFAULT '0'::smallint NOT NULL,
    ip bigint DEFAULT '0'::bigint NOT NULL,
    origin smallint DEFAULT '0'::smallint NOT NULL,
    schedule character varying(4) DEFAULT ''::character varying NOT NULL,
    has_notes smallint DEFAULT '0'::smallint NOT NULL,
    reward_balance bigint,
    is_affiliate smallint DEFAULT '0'::smallint NOT NULL,
    is_locked smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: customers_authenticator; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.customers_authenticator (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    src text,
    cid bigint DEFAULT '0'::bigint NOT NULL,
    authkey character varying(20) DEFAULT ''::character varying NOT NULL,
    expires timestamp with time zone
);


--
-- Name: customers_authenticator_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.customers_authenticator_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: customers_authenticator_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.customers_authenticator_id_seq OWNED BY public.customers_authenticator.id;


--
-- Name: customers_cid_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.customers_cid_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: customers_cid_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.customers_cid_seq OWNED BY public.customers.cid;


--
-- Name: devices; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.devices (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    created_ts timestamp with time zone,
    lastused_ts timestamp with time zone,
    lastip character varying(32) DEFAULT ''::character varying NOT NULL,
    device_note character varying(32) DEFAULT ''::character varying NOT NULL,
    deviceid character varying(32) DEFAULT ''::character varying NOT NULL,
    history text NOT NULL
);


--
-- Name: domain_hosts; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.domain_hosts (
    created_ts timestamp with time zone,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    domainname character varying(50) DEFAULT ''::character varying NOT NULL,
    hostname character varying(10) DEFAULT ''::character varying NOT NULL,
    hosttype text DEFAULT ''::text NOT NULL,
    config text,
    chkout character varying(65) DEFAULT ''::character varying NOT NULL
);


--
-- Name: domain_logs; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.domain_logs (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    domain character varying(50) DEFAULT ''::character varying NOT NULL,
    created_ts timestamp with time zone,
    luser character varying(10) DEFAULT ''::character varying NOT NULL,
    host character varying(10) DEFAULT ''::character varying NOT NULL,
    msgtype character varying(10) DEFAULT ''::character varying NOT NULL,
    msg text NOT NULL
);


--
-- Name: domain_logs_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.domain_logs_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: domain_logs_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.domain_logs_id_seq OWNED BY public.domain_logs.id;


--
-- Name: domains; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.domains (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    is_prt_primary smallint DEFAULT '0'::smallint NOT NULL,
    is_favorite smallint,
    profile character varying(10) DEFAULT ''::character varying NOT NULL,
    domain character varying(50) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    verified_gmt bigint DEFAULT '0'::bigint NOT NULL,
    modified_gmt bigint DEFAULT '0'::bigint NOT NULL,
    reg_type text DEFAULT ''::text NOT NULL,
    reg_state text DEFAULT ''::text NOT NULL,
    reg_orderid bigint DEFAULT '0'::bigint NOT NULL,
    reg_renewal_gmt bigint DEFAULT '0'::bigint NOT NULL,
    reg_status character varying(60) DEFAULT ''::character varying NOT NULL,
    email_type text,
    email_config text,
    google_sitemap character varying(100) DEFAULT ''::character varying NOT NULL,
    dkim_privkey text NOT NULL,
    dkim_pubkey text NOT NULL,
    bing_sitemap character varying(100) DEFAULT ''::character varying NOT NULL,
    yahoo_sitemap character varying(100) DEFAULT ''::character varying NOT NULL,
    is_deleted_gmt bigint DEFAULT '0'::bigint NOT NULL,
    newsletter_enable smallint DEFAULT '1'::smallint NOT NULL,
    syndication_enable smallint DEFAULT '0'::smallint NOT NULL,
    yaml text NOT NULL
);


--
-- Name: domains_email_alias; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.domains_email_alias (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    domain character varying(64) DEFAULT ''::character varying NOT NULL,
    alias character varying(50) DEFAULT ''::character varying NOT NULL,
    target_email character varying(129) DEFAULT ''::character varying NOT NULL,
    autoresponder smallint DEFAULT '0'::smallint NOT NULL,
    autoresponder_msg text NOT NULL,
    is_newsletter smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: domains_email_alias_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.domains_email_alias_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: domains_email_alias_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.domains_email_alias_id_seq OWNED BY public.domains_email_alias.id;


--
-- Name: domains_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.domains_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: domains_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.domains_id_seq OWNED BY public.domains.id;


--
-- Name: domains_log; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.domains_log (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    domain character varying(50) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    class smallint DEFAULT '0'::smallint NOT NULL,
    txt character varying(100) DEFAULT ''::character varying NOT NULL
);


--
-- Name: domains_log_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.domains_log_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: domains_log_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.domains_log_id_seq OWNED BY public.domains_log.id;


--
-- Name: domains_parked; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.domains_parked (
    id bigint NOT NULL,
    domain character varying(65) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    hits bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: domains_parked_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.domains_parked_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: domains_parked_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.domains_parked_id_seq OWNED BY public.domains_parked.id;


--
-- Name: domains_pool; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.domains_pool (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    domain character varying(65) DEFAULT ''::character varying NOT NULL
);


--
-- Name: domains_pool_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.domains_pool_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: domains_pool_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.domains_pool_id_seq OWNED BY public.domains_pool.id;


--
-- Name: domains_url_map; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.domains_url_map (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    domain character varying(50) DEFAULT ''::character varying NOT NULL,
    path character varying(100) DEFAULT ''::character varying NOT NULL,
    targeturl character varying(200) DEFAULT ''::character varying NOT NULL,
    created timestamp with time zone
);


--
-- Name: domains_url_map_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.domains_url_map_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: domains_url_map_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.domains_url_map_id_seq OWNED BY public.domains_url_map.id;


--
-- Name: dss_competitors; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.dss_competitors (
    id bigint DEFAULT '0'::bigint NOT NULL,
    created_ts timestamp with time zone,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    mkt text,
    mktid character varying(30) DEFAULT ''::character varying NOT NULL,
    mktname character varying(50) DEFAULT ''::character varying NOT NULL,
    logo_height smallint,
    logo_width smallint,
    logoformat text,
    logoblob bytea
);


--
-- Name: ebay_jobs; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.ebay_jobs (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    created_ts timestamp with time zone,
    job_id character varying(32) DEFAULT ''::character varying NOT NULL,
    job_type character varying(25) DEFAULT ''::character varying NOT NULL,
    job_fileid bigint DEFAULT '0'::bigint NOT NULL,
    downloaded_ts timestamp with time zone,
    filename character varying(64) DEFAULT ''::character varying NOT NULL,
    errors bigint DEFAULT '0'::bigint NOT NULL,
    warnings bigint DEFAULT '0'::bigint NOT NULL,
    downloaded_app character varying(6) DEFAULT ''::character varying NOT NULL
);


--
-- Name: ebay_jobs_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.ebay_jobs_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: ebay_jobs_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.ebay_jobs_id_seq OWNED BY public.ebay_jobs.id;


--
-- Name: ebay_listings; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.ebay_listings (
    id bigint NOT NULL,
    merchant character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    profile character varying(10) DEFAULT ''::character varying NOT NULL,
    profile_version smallint DEFAULT '0'::smallint NOT NULL,
    product character varying(45) DEFAULT ''::character varying NOT NULL,
    channel bigint DEFAULT '0'::bigint NOT NULL,
    ebay_id bigint,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lastsave_gmt bigint DEFAULT '0'::bigint NOT NULL,
    launched_gmt bigint DEFAULT '0'::bigint NOT NULL,
    last_processed_gmt bigint DEFAULT '0'::bigint NOT NULL,
    last_transactions_gmt bigint DEFAULT '0'::bigint NOT NULL,
    ends_gmt bigint DEFAULT '0'::bigint NOT NULL,
    expires_gmt bigint DEFAULT '0'::bigint NOT NULL,
    quantity bigint DEFAULT '0'::bigint NOT NULL,
    items_sold bigint DEFAULT '0'::bigint NOT NULL,
    items_remain bigint DEFAULT '0'::bigint NOT NULL,
    orig_ebayid bigint DEFAULT '0'::bigint NOT NULL,
    dest_user character varying(60) DEFAULT ''::character varying NOT NULL,
    trigger_price numeric(10,2) DEFAULT 0.00 NOT NULL,
    recycled_id bigint DEFAULT '0'::bigint NOT NULL,
    bidprice numeric(10,2) DEFAULT 0.00 NOT NULL,
    bidcount smallint DEFAULT '0'::smallint NOT NULL,
    buyitnow numeric(10,2) DEFAULT 0.00 NOT NULL,
    title character varying(55) DEFAULT ''::character varying NOT NULL,
    category bigint DEFAULT '0'::bigint NOT NULL,
    storecat bigint DEFAULT '0'::bigint NOT NULL,
    class text DEFAULT 'OTHER'::text,
    visitors bigint DEFAULT '0'::bigint NOT NULL,
    is_gtc smallint DEFAULT '0'::smallint NOT NULL,
    is_powerlister bigint DEFAULT '0'::bigint NOT NULL,
    is_relist smallint DEFAULT '0'::smallint NOT NULL,
    is_recyclable smallint DEFAULT '0'::smallint NOT NULL,
    is_syndicated smallint DEFAULT '0'::smallint NOT NULL,
    has_options smallint DEFAULT '0'::smallint NOT NULL,
    is_motors smallint DEFAULT '0'::smallint NOT NULL,
    is_reserve numeric(10,2) DEFAULT 0.00 NOT NULL,
    is_scok numeric(8,2) DEFAULT 0.00 NOT NULL,
    result character varying(60) DEFAULT ''::character varying NOT NULL,
    relists smallint DEFAULT '0'::smallint NOT NULL,
    thumb character varying(60) DEFAULT ''::character varying NOT NULL,
    lock_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lock_pid bigint DEFAULT '0'::bigint NOT NULL,
    gallery_updates bigint DEFAULT '0'::bigint NOT NULL,
    dispatchid bigint,
    prodts bigint DEFAULT '0'::bigint NOT NULL,
    is_sandbox smallint DEFAULT '0'::smallint NOT NULL,
    is_ended bigint DEFAULT '0'::bigint NOT NULL,
    inv_reservation_id bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: ebay_listings_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.ebay_listings_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: ebay_listings_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.ebay_listings_id_seq OWNED BY public.ebay_listings.id;


--
-- Name: ebay_orders; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.ebay_orders (
    id bigint NOT NULL,
    created timestamp with time zone,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    ebay_eias character varying(64) DEFAULT ''::character varying NOT NULL,
    ebay_jobid bigint DEFAULT '0'::bigint NOT NULL,
    ebay_orderid character varying(50) DEFAULT ''::character varying NOT NULL,
    ebay_status text DEFAULT ''::text NOT NULL,
    our_orderid character varying(30) DEFAULT ''::character varying NOT NULL,
    pay_method character varying(10) DEFAULT ''::character varying NOT NULL,
    pay_refid character varying(20) DEFAULT ''::character varying NOT NULL,
    appver character varying(4) DEFAULT ''::character varying NOT NULL
);


--
-- Name: ebay_orders_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.ebay_orders_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: ebay_orders_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.ebay_orders_id_seq OWNED BY public.ebay_orders.id;


--
-- Name: ebay_power_queue; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.ebay_power_queue (
    id bigint NOT NULL,
    mid integer DEFAULT 0 NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    product character varying(45) DEFAULT ''::character varying NOT NULL,
    class text DEFAULT ''::text NOT NULL,
    status text DEFAULT 'NEW'::text,
    status_reason text NOT NULL,
    created_ts timestamp with time zone,
    expires_ts timestamp with time zone,
    quantity_reserved bigint DEFAULT '0'::bigint NOT NULL,
    quantity_sold bigint DEFAULT '0'::bigint NOT NULL,
    listings_allowed bigint DEFAULT '0'::bigint NOT NULL,
    listings_launched bigint DEFAULT '0'::bigint NOT NULL,
    concurrent_listings bigint DEFAULT '0'::bigint NOT NULL,
    last_poll_ts timestamp with time zone,
    next_poll_ts timestamp with time zone,
    start_hour bigint,
    end_hour bigint,
    launch_dow bigint DEFAULT '0'::bigint NOT NULL,
    launch_delay bigint DEFAULT '0'::bigint NOT NULL,
    fill_bin_asap text DEFAULT 'N'::text NOT NULL,
    last_launch_ts timestamp with time zone,
    last_sale_ts timestamp with time zone,
    bin_events bigint,
    dirty bigint,
    trigger_price numeric(10,2) DEFAULT 0.00 NOT NULL,
    concurrent_listing_max bigint DEFAULT '0'::bigint NOT NULL,
    title character varying(80) DEFAULT ''::character varying NOT NULL,
    errors bigint DEFAULT '0'::bigint NOT NULL,
    locked bigint DEFAULT '0'::bigint NOT NULL,
    lock_pid bigint DEFAULT '0'::bigint NOT NULL,
    data text NOT NULL,
    txlog text NOT NULL
);


--
-- Name: ebay_power_queue_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.ebay_power_queue_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: ebay_power_queue_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.ebay_power_queue_id_seq OWNED BY public.ebay_power_queue.id;


--
-- Name: ebay_profiles; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.ebay_profiles (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    code character varying(8) DEFAULT ''::character varying NOT NULL,
    v numeric(6,0) DEFAULT '0'::numeric NOT NULL,
    data text NOT NULL,
    created_ts timestamp with time zone,
    modified_ts timestamp with time zone,
    lastused_ts timestamp with time zone,
    has_errors bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: ebay_profiles_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.ebay_profiles_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: ebay_profiles_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.ebay_profiles_id_seq OWNED BY public.ebay_profiles.id;


--
-- Name: ebay_tokens; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.ebay_tokens (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt bigint DEFAULT '0'::bigint NOT NULL,
    ebay_username character varying(40) DEFAULT ''::character varying NOT NULL,
    ebay_token text,
    ebay_token_exp timestamp with time zone,
    verified timestamp with time zone,
    is_sandbox smallint DEFAULT '0'::smallint NOT NULL,
    is_epu smallint DEFAULT '0'::smallint NOT NULL,
    last_poll_gmt bigint DEFAULT '0'::bigint NOT NULL,
    next_poll_gmt bigint DEFAULT '0'::bigint NOT NULL,
    errors bigint DEFAULT '0'::bigint NOT NULL,
    last_transactions_gmt bigint DEFAULT '0'::bigint NOT NULL,
    last_account_gmt bigint DEFAULT '0'::bigint NOT NULL,
    next_account_gmt bigint DEFAULT '0'::bigint NOT NULL,
    cached_flags character varying(45) DEFAULT ''::character varying NOT NULL,
    gallery_last_poll_gmt bigint DEFAULT '0'::bigint NOT NULL,
    gallery_next_poll_gmt bigint DEFAULT '0'::bigint NOT NULL,
    gallery_poll_interval bigint DEFAULT '0'::bigint NOT NULL,
    upi_oldest_open_dispute_gmt bigint DEFAULT '0'::bigint NOT NULL,
    upi_nextpoll_gmt bigint DEFAULT '0'::bigint NOT NULL,
    upi_autodispute bigint DEFAULT '0'::bigint NOT NULL,
    has_store smallint DEFAULT '0'::smallint NOT NULL,
    ebay_eias character varying(64) DEFAULT NULL::character varying,
    ebay_subscription character varying(20) DEFAULT ''::character varying NOT NULL,
    ebay_feedbackscore bigint DEFAULT '0'::bigint NOT NULL,
    chkout_profile character varying(10) DEFAULT 'DEFAULT'::character varying NOT NULL,
    gallery_vars text NOT NULL,
    gallery_style smallint DEFAULT '0'::smallint NOT NULL,
    monitor_lock_gmt bigint DEFAULT '0'::bigint NOT NULL,
    monitor_lock_id bigint DEFAULT '0'::bigint NOT NULL,
    monitor_lock_attempts bigint DEFAULT '0'::bigint NOT NULL,
    fb_mode smallint DEFAULT '1'::smallint NOT NULL,
    fb_polled_gmt bigint DEFAULT '0'::bigint NOT NULL,
    fb_message character varying(55) DEFAULT ''::character varying NOT NULL,
    orders_polled_gmt bigint DEFAULT '0'::bigint NOT NULL,
    chkout_style text DEFAULT 'COR'::text,
    do_import_listings smallint DEFAULT '0'::smallint NOT NULL,
    do_create_orders smallint DEFAULT '1'::smallint NOT NULL,
    ignore_orders_before_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lms_sold_docid bigint DEFAULT '0'::bigint NOT NULL,
    lms_sold_uuid character varying(32) DEFAULT ''::character varying NOT NULL,
    lms_sold_reqgmt bigint DEFAULT '0'::bigint NOT NULL,
    lms_sold_pending smallint DEFAULT '0'::smallint NOT NULL,
    lms_processed_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lms_lock_id bigint DEFAULT '0'::bigint NOT NULL,
    lms_lock_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lms_active_docid numeric DEFAULT '0'::numeric NOT NULL,
    lms_active_uuid character varying(20) DEFAULT ''::character varying NOT NULL,
    lms_active_reqgmt bigint DEFAULT '0'::bigint NOT NULL,
    lms_inventory_docid bigint DEFAULT '0'::bigint NOT NULL,
    lms_inventory_ts timestamp with time zone
);


--
-- Name: ebay_tokens_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.ebay_tokens_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: ebay_tokens_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.ebay_tokens_id_seq OWNED BY public.ebay_tokens.id;


--
-- Name: ebay_user_categories; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.ebay_user_categories (
    merchant character varying(20) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    category numeric(10,0) DEFAULT NULL::numeric,
    site smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: ebay_winners; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.ebay_winners (
    claim bigint DEFAULT '0'::bigint NOT NULL,
    merchant character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    profile character varying(10) DEFAULT ''::character varying NOT NULL,
    channel bigint DEFAULT '0'::bigint NOT NULL,
    product character varying(30) DEFAULT ''::character varying NOT NULL,
    ebay_id bigint DEFAULT '0'::bigint NOT NULL,
    ebay_user character varying(40) DEFAULT ''::character varying NOT NULL,
    ebay_user_eias character varying(64) DEFAULT ''::character varying NOT NULL,
    email character varying(65) DEFAULT '0'::character varying NOT NULL,
    created timestamp with time zone,
    amount numeric(10,2) DEFAULT 0.00 NOT NULL,
    qty bigint DEFAULT '0'::bigint NOT NULL,
    transaction numeric DEFAULT '0'::numeric NOT NULL,
    app character varying(10) DEFAULT ''::character varying NOT NULL,
    feedback_received bigint DEFAULT '0'::bigint NOT NULL,
    paid bigint DEFAULT '0'::bigint NOT NULL,
    feedback_left bigint DEFAULT '0'::bigint NOT NULL,
    feedback_dirty smallint DEFAULT '0'::smallint NOT NULL,
    dispute_status text DEFAULT 'NONE'::text NOT NULL,
    dispute_id bigint DEFAULT '0'::bigint NOT NULL,
    site_id smallint DEFAULT '0'::smallint NOT NULL,
    eias character varying(64) DEFAULT ''::character varying NOT NULL,
    ebay_orderid character varying(64) DEFAULT ''::character varying NOT NULL
);


--
-- Name: ebaystore_categories; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.ebaystore_categories (
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    eias character varying(64) DEFAULT ''::character varying NOT NULL,
    ebayuser character varying(25) DEFAULT ''::character varying NOT NULL,
    catnum numeric DEFAULT '0'::numeric NOT NULL,
    category character varying(128) DEFAULT ''::character varying NOT NULL
);


--
-- Name: email_abusers; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.email_abusers (
    id bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    ipaddress character varying(20) DEFAULT ''::character varying NOT NULL,
    count bigint DEFAULT '0'::bigint NOT NULL,
    lastattempt_gmt bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: email_log; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.email_log (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    email character varying(65) DEFAULT ''::character varying NOT NULL,
    created timestamp with time zone,
    state text DEFAULT ''::text NOT NULL,
    uridata text
);


--
-- Name: email_log_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.email_log_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: email_log_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.email_log_id_seq OWNED BY public.email_log.id;


--
-- Name: event_recovery_txns; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.event_recovery_txns (
    mid bigint,
    created_gmt bigint,
    class character varying(20) DEFAULT ''::character varying NOT NULL,
    action character varying(20) DEFAULT ''::character varying NOT NULL,
    guid character varying(36) DEFAULT ''::character varying NOT NULL
);


--
-- Name: external_items; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.external_items (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    channel bigint DEFAULT '0'::bigint NOT NULL,
    buyer_email character varying(65) DEFAULT ''::character varying NOT NULL,
    buyer_userid character varying(30) DEFAULT ''::character varying NOT NULL,
    buyer_eias character varying(64) DEFAULT ''::character varying NOT NULL,
    seller_eias character varying(64) DEFAULT ''::character varying NOT NULL,
    sku character varying(35) DEFAULT ''::character varying NOT NULL,
    prod_name character varying(200) DEFAULT ''::character varying NOT NULL,
    price numeric(10,2) DEFAULT 0.00 NOT NULL,
    qty integer DEFAULT 0 NOT NULL,
    mkt text DEFAULT ''::text NOT NULL,
    mkt_site character varying(3) DEFAULT ''::character varying NOT NULL,
    mkt_listingid numeric DEFAULT '0'::numeric NOT NULL,
    mkt_transactionid numeric DEFAULT '0'::numeric NOT NULL,
    mkt_orderid bigint DEFAULT '0'::bigint NOT NULL,
    zoovy_orderid character varying(30) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    mustpurchaseby_gmt bigint DEFAULT '0'::bigint NOT NULL,
    modified_gmt bigint DEFAULT '0'::bigint NOT NULL,
    emailsent_gmt bigint DEFAULT '0'::bigint NOT NULL,
    paid_gmt bigint DEFAULT '0'::bigint NOT NULL,
    shipped_gmt bigint DEFAULT '0'::bigint NOT NULL,
    feedback_gmt bigint DEFAULT '0'::bigint NOT NULL,
    stage text,
    data text,
    ref numeric DEFAULT '0'::numeric NOT NULL,
    synced_gmt bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: external_items_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.external_items_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: external_items_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.external_items_id_seq OWNED BY public.external_items.id;


--
-- Name: faq_answers; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.faq_answers (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    topic_id bigint DEFAULT '0'::bigint NOT NULL,
    keywords character varying(128) DEFAULT ''::character varying NOT NULL,
    question character varying(80) DEFAULT ''::character varying NOT NULL,
    answer text NOT NULL,
    limit_profile character varying(8) DEFAULT ''::character varying NOT NULL,
    priority smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: faq_answers_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.faq_answers_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: faq_answers_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.faq_answers_id_seq OWNED BY public.faq_answers.id;


--
-- Name: faq_topics; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.faq_topics (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    title character varying(30) DEFAULT ''::character varying NOT NULL,
    priority smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: faq_topics_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.faq_topics_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: faq_topics_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.faq_topics_id_seq OWNED BY public.faq_topics.id;


--
-- Name: giftcards; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.giftcards (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    code character varying(16) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    created_by character varying(15) DEFAULT ''::character varying NOT NULL,
    expires_gmt bigint DEFAULT '0'::bigint NOT NULL,
    last_order character varying(30) DEFAULT ''::character varying NOT NULL,
    cid bigint DEFAULT '0'::bigint NOT NULL,
    note character varying(128) DEFAULT ''::character varying NOT NULL,
    balance numeric(10,2) DEFAULT 0.00 NOT NULL,
    txncnt integer DEFAULT 0,
    combinable smallint DEFAULT '0'::smallint NOT NULL,
    modified_gmt bigint DEFAULT '0'::bigint NOT NULL,
    cashequiv smallint DEFAULT '0'::smallint NOT NULL,
    synced_gmt bigint DEFAULT '0'::bigint NOT NULL,
    is_deleted smallint DEFAULT '0'::smallint NOT NULL,
    src_guid character varying(70) DEFAULT NULL::character varying,
    src_series character varying(16) DEFAULT ''::character varying NOT NULL
);


--
-- Name: giftcards_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.giftcards_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: giftcards_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.giftcards_id_seq OWNED BY public.giftcards.id;


--
-- Name: giftcards_log; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.giftcards_log (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    luser character varying(10) DEFAULT ''::character varying NOT NULL,
    gcid bigint DEFAULT '0'::bigint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    note character varying(40) DEFAULT ''::character varying NOT NULL,
    txncnt integer DEFAULT 0,
    balance numeric(10,2) DEFAULT NULL::numeric
);


--
-- Name: google_notifications; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.google_notifications (
    id bigint NOT NULL,
    created timestamp with time zone,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    data text,
    request_uri character varying(255) DEFAULT ''::character varying NOT NULL,
    processed_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lock_pid bigint DEFAULT '0'::bigint NOT NULL,
    lock_gmt bigint DEFAULT '0'::bigint NOT NULL,
    call_type character varying(15) DEFAULT 'UNKNOWN'::character varying NOT NULL,
    google_serial character varying(32) DEFAULT NULL::character varying,
    google_invnum character varying(32) DEFAULT NULL::character varying
);


--
-- Name: google_notifications_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.google_notifications_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: google_notifications_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.google_notifications_id_seq OWNED BY public.google_notifications.id;


--
-- Name: google_orders; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.google_orders (
    id bigint NOT NULL,
    created timestamp with time zone,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    google_orderid character varying(20) DEFAULT ''::character varying NOT NULL,
    our_orderid character varying(20) DEFAULT ''::character varying NOT NULL
);


--
-- Name: google_orders_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.google_orders_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: google_orders_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.google_orders_id_seq OWNED BY public.google_orders.id;


--
-- Name: guid_registry; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.guid_registry (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    created_ts timestamp with time zone,
    guidtype character varying(6) DEFAULT ''::character varying NOT NULL,
    guid character varying(45) DEFAULT ''::character varying NOT NULL,
    data character varying(32) DEFAULT ''::character varying NOT NULL
);


--
-- Name: ifolders; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.ifolders (
    fid bigint NOT NULL,
    fname character varying(100) DEFAULT ''::character varying NOT NULL,
    imagecount bigint DEFAULT '0'::bigint NOT NULL,
    merchant character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    parentfid bigint DEFAULT '0'::bigint NOT NULL,
    parentname character varying(175) DEFAULT ''::character varying NOT NULL,
    ts bigint DEFAULT '0'::bigint NOT NULL,
    itexists smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: ifolders_fid_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.ifolders_fid_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: ifolders_fid_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.ifolders_fid_seq OWNED BY public.ifolders.fid;


--
-- Name: image_cache; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.image_cache (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    filename character varying(128) DEFAULT ''::character varying NOT NULL
);


--
-- Name: image_cache_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.image_cache_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: image_cache_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.image_cache_id_seq OWNED BY public.image_cache.id;


--
-- Name: images; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.images (
    id bigint NOT NULL,
    imgname character varying(80) DEFAULT ''::character varying NOT NULL,
    format text DEFAULT ''::text NOT NULL,
    ts bigint DEFAULT '0'::bigint NOT NULL,
    merchant character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    fid bigint DEFAULT '0'::bigint NOT NULL,
    itexists smallint DEFAULT '0'::smallint NOT NULL,
    thumbsize bigint DEFAULT '0'::bigint NOT NULL,
    mastersize bigint DEFAULT '0'::bigint NOT NULL,
    h smallint DEFAULT '-1'::smallint NOT NULL,
    w smallint DEFAULT '-1'::smallint NOT NULL
);


--
-- Name: images_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.images_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: images_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.images_id_seq OWNED BY public.images.id;


--
-- Name: inventory_detail; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.inventory_detail (
    id bigint NOT NULL,
    uuid character varying(36) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    pid character varying(20) DEFAULT ''::character varying NOT NULL,
    sku character varying(35) DEFAULT ''::character varying NOT NULL,
    wms_geo character varying(3) DEFAULT NULL::character varying,
    wms_zone character varying(3) DEFAULT NULL::character varying,
    wms_pos character varying(12) DEFAULT NULL::character varying,
    qty bigint DEFAULT '0'::bigint NOT NULL,
    cost_i bigint DEFAULT '0'::bigint NOT NULL,
    note character varying(25) DEFAULT ''::character varying NOT NULL,
    container character varying(8) DEFAULT ''::character varying NOT NULL,
    origin character varying(16) DEFAULT ''::character varying NOT NULL,
    basetype text DEFAULT 'ERROR'::text,
    supplier_id character varying(10) DEFAULT NULL::character varying,
    supplier_sku character varying(25) DEFAULT ''::character varying NOT NULL,
    market_dst character varying(4) DEFAULT NULL::character varying,
    market_refid character varying(16) DEFAULT ''::character varying NOT NULL,
    market_ends_ts timestamp with time zone,
    market_sold_qty bigint DEFAULT '0'::bigint NOT NULL,
    market_sale_ts timestamp with time zone,
    preference smallint DEFAULT '0'::smallint NOT NULL,
    created_ts timestamp with time zone,
    modified_ts timestamp with time zone,
    modified_by character varying(10) DEFAULT ''::character varying NOT NULL,
    modified_inc bigint DEFAULT '0'::bigint NOT NULL,
    modified_qty_was bigint DEFAULT '0'::bigint NOT NULL,
    verify_ts timestamp with time zone,
    verify_inc bigint DEFAULT '0'::bigint NOT NULL,
    our_orderid character varying(30) DEFAULT ''::character varying NOT NULL,
    pick_batchid character varying(8) DEFAULT ''::character varying NOT NULL,
    pick_route text,
    pick_done_ts timestamp with time zone,
    grpasm_ref character varying(35) DEFAULT NULL::character varying,
    description text NOT NULL,
    vendor_status text,
    vendor character varying(6) DEFAULT ''::character varying NOT NULL,
    vendor_order_dbid bigint DEFAULT '0'::bigint NOT NULL,
    vendor_sku character varying(25) DEFAULT ''::character varying NOT NULL
);


--
-- Name: inventory_detail_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.inventory_detail_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: inventory_detail_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.inventory_detail_id_seq OWNED BY public.inventory_detail.id;


--
-- Name: inventory_locks; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.inventory_locks (
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    created timestamp with time zone,
    lock_pid bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: inventory_log; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.inventory_log (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    pid character varying(20) DEFAULT ''::character varying NOT NULL,
    sku character varying(35) DEFAULT ''::character varying NOT NULL,
    cmd character varying(10) DEFAULT ''::character varying NOT NULL,
    qty character varying(10) DEFAULT '0'::character varying NOT NULL,
    uuid character varying(20) DEFAULT ''::character varying NOT NULL,
    luser character varying(20) DEFAULT ''::character varying NOT NULL,
    ts timestamp with time zone,
    params text NOT NULL
);


--
-- Name: inventory_log_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.inventory_log_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: inventory_log_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.inventory_log_id_seq OWNED BY public.inventory_log.id;


--
-- Name: inventory_notifications; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.inventory_notifications (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    profile character varying(10) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    sent_gmt bigint DEFAULT '0'::bigint NOT NULL,
    product character varying(20) DEFAULT ''::character varying NOT NULL,
    sku character varying(45) DEFAULT ''::character varying NOT NULL,
    msgid character varying(12) DEFAULT ''::character varying NOT NULL,
    cid bigint DEFAULT '0'::bigint,
    email character varying(65) DEFAULT ''::character varying NOT NULL,
    vars text NOT NULL
);


--
-- Name: inventory_notifications_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.inventory_notifications_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: inventory_notifications_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.inventory_notifications_id_seq OWNED BY public.inventory_notifications.id;


--
-- Name: inventory_updates; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.inventory_updates (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT NULL::character varying,
    luser character varying(20) DEFAULT ''::character varying NOT NULL,
    "timestamp" timestamp with time zone,
    type text,
    product character varying(20) DEFAULT ''::character varying NOT NULL,
    sku character varying(35) DEFAULT ''::character varying NOT NULL,
    quantity bigint,
    appid character varying(10) DEFAULT ''::character varying NOT NULL,
    orderid character varying(16) DEFAULT ''::character varying NOT NULL
);


--
-- Name: inventory_updates_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.inventory_updates_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: inventory_updates_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.inventory_updates_id_seq OWNED BY public.inventory_updates.id;


--
-- Name: kpi_grp_counter; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.kpi_grp_counter (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    grptype character varying(1) NOT NULL,
    i bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: kpi_grp_lookup; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.kpi_grp_lookup (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    grp character varying(5) DEFAULT ''::character varying NOT NULL,
    soundex character varying(6) DEFAULT ''::character varying NOT NULL,
    pretty character varying(30) DEFAULT ''::character varying NOT NULL
);


--
-- Name: kpi_grp_lookup_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.kpi_grp_lookup_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: kpi_grp_lookup_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.kpi_grp_lookup_id_seq OWNED BY public.kpi_grp_lookup.id;


--
-- Name: kpi_stats; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.kpi_stats (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    dt bigint DEFAULT '0'::bigint NOT NULL,
    grp character varying(5) DEFAULT ''::character varying NOT NULL,
    stat_gms bigint DEFAULT '0'::bigint NOT NULL,
    stat_inc bigint DEFAULT '0'::bigint NOT NULL,
    stat_units bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: kpi_stats_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.kpi_stats_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: kpi_stats_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.kpi_stats_id_seq OWNED BY public.kpi_stats.id;


--
-- Name: kpi_user_collections; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.kpi_user_collections (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    title character varying(60) DEFAULT ''::character varying NOT NULL,
    created timestamp with time zone,
    is_hidden smallint,
    is_system bigint DEFAULT '0'::bigint NOT NULL,
    uuid character varying(36) NOT NULL,
    version smallint DEFAULT '0'::smallint NOT NULL,
    priority smallint DEFAULT '0'::smallint NOT NULL,
    yaml text NOT NULL,
    created_ts timestamp with time zone,
    modified_ts timestamp with time zone
);


--
-- Name: kpi_user_collections_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.kpi_user_collections_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: kpi_user_collections_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.kpi_user_collections_id_seq OWNED BY public.kpi_user_collections.id;


--
-- Name: kpi_user_graphs; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.kpi_user_graphs (
    uuid character varying(40) NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    created timestamp with time zone,
    graph character varying(20) DEFAULT ''::character varying NOT NULL,
    title character varying(60) DEFAULT ''::character varying NOT NULL,
    config text NOT NULL,
    collection bigint DEFAULT '0'::bigint NOT NULL,
    size character varying(6) DEFAULT ''::character varying NOT NULL,
    period character varying(20) DEFAULT ''::character varying NOT NULL,
    grpby character varying(10) DEFAULT ''::character varying NOT NULL,
    columns bigint DEFAULT '0'::bigint NOT NULL,
    is_system bigint DEFAULT '0'::bigint NOT NULL,
    sort_order integer DEFAULT 0 NOT NULL,
    "json" text
);


--
-- Name: listing_events; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.listing_events (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    luser character varying(10) DEFAULT ''::character varying NOT NULL,
    product character varying(20) DEFAULT ''::character varying NOT NULL,
    sku character varying(35) DEFAULT ''::character varying NOT NULL,
    qty character varying(10) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    launch_gmt bigint DEFAULT '0'::bigint NOT NULL,
    processed_gmt bigint DEFAULT '0'::bigint NOT NULL,
    target character varying(12) DEFAULT ''::character varying NOT NULL,
    target_listingid numeric,
    target_uuid bigint DEFAULT '0'::bigint NOT NULL,
    lock_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lock_id bigint DEFAULT '0'::bigint NOT NULL,
    verb text DEFAULT ''::text NOT NULL,
    request_batchid character varying(8) DEFAULT ''::character varying NOT NULL,
    request_app character varying(4) DEFAULT ''::character varying NOT NULL,
    request_app_uuid bigint,
    request_data text,
    result text DEFAULT ''::text NOT NULL,
    result_err_src text DEFAULT ''::text NOT NULL,
    result_err_code bigint DEFAULT '0'::bigint NOT NULL,
    result_err_msg text,
    attempts smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: listing_events_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.listing_events_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: listing_events_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.listing_events_id_seq OWNED BY public.listing_events.id;


--
-- Name: lusers; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.lusers (
    uid integer NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    luser character varying(20) DEFAULT ''::character varying NOT NULL,
    prt bigint DEFAULT '0'::bigint NOT NULL,
    fullname character varying(50) DEFAULT ''::character varying NOT NULL,
    jobtitle character varying(50) DEFAULT ''::character varying NOT NULL,
    email character varying(60) DEFAULT ''::character varying NOT NULL,
    phone character varying(20) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lastlogin_gmt bigint DEFAULT '0'::bigint NOT NULL,
    logins bigint DEFAULT '0'::bigint NOT NULL,
    is_billing text DEFAULT 'N'::text NOT NULL,
    is_customerservice text,
    is_admin text,
    roles text NOT NULL,
    expires_gmt bigint DEFAULT '0'::bigint NOT NULL,
    password character varying(50) DEFAULT ''::character varying NOT NULL,
    password_changed timestamp with time zone,
    dt_cuid character varying(128) DEFAULT ''::character varying NOT NULL,
    dt_register_gmt bigint DEFAULT '0'::bigint NOT NULL,
    dt_lastpoll_gmt bigint DEFAULT '0'::bigint NOT NULL,
    data text NOT NULL,
    allow_forums text DEFAULT 'N'::text NOT NULL,
    has_email text DEFAULT 'N'::text NOT NULL,
    wms_device_pin character varying(10) DEFAULT NULL::character varying,
    passhash character varying(64) DEFAULT ''::character varying NOT NULL,
    passsalt character varying(16) DEFAULT ''::character varying NOT NULL,
    passpin character varying(10) DEFAULT ''::character varying NOT NULL
);


--
-- Name: lusers_uid_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.lusers_uid_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: lusers_uid_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.lusers_uid_seq OWNED BY public.lusers.uid;


--
-- Name: nagios_status; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.nagios_status (
    id character varying(64) DEFAULT ''::character varying NOT NULL,
    lastrun_ts timestamp with time zone,
    nextrun_ts timestamp with time zone
);


--
-- Name: navcat_blobs; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.navcat_blobs (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    id character varying(25) DEFAULT ''::character varying NOT NULL,
    updated bigint DEFAULT '0'::bigint NOT NULL,
    data bytea
);


--
-- Name: navcat_memory; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.navcat_memory (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying,
    mid bigint DEFAULT '0'::bigint,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    pid character varying(20) DEFAULT ''::character varying NOT NULL,
    safename character varying(128) DEFAULT ''::character varying NOT NULL
);


--
-- Name: navcat_memory_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.navcat_memory_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: navcat_memory_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.navcat_memory_id_seq OWNED BY public.navcat_memory.id;


--
-- Name: navcat_updates; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.navcat_updates (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    verb text DEFAULT ''::text NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    path character varying(128) DEFAULT ''::character varying NOT NULL,
    pretty character varying(128) DEFAULT ''::character varying NOT NULL,
    products text NOT NULL,
    sort character varying(10) DEFAULT ''::character varying NOT NULL,
    meta text NOT NULL
);


--
-- Name: navcat_updates_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.navcat_updates_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: navcat_updates_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.navcat_updates_id_seq OWNED BY public.navcat_updates.id;


--
-- Name: newsletters; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.newsletters (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    id bigint DEFAULT '0'::bigint NOT NULL,
    name character varying(30) DEFAULT ''::character varying NOT NULL,
    exec_summary character varying(255) DEFAULT ''::character varying NOT NULL,
    mode bigint DEFAULT '0'::bigint NOT NULL,
    lastcampaign_gmt bigint DEFAULT '0'::bigint NOT NULL,
    recentsubscriber_gmt bigint DEFAULT '0'::bigint NOT NULL,
    total_subscribers bigint DEFAULT '0'::bigint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: oauth_sessions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.oauth_sessions (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    lusername character varying(20) DEFAULT ''::character varying NOT NULL,
    clientid character varying(10) DEFAULT ''::character varying NOT NULL,
    deviceid character varying(32) DEFAULT ''::character varying NOT NULL,
    authtoken character varying(128) DEFAULT ''::character varying NOT NULL,
    created_ts timestamp with time zone,
    expires_ts timestamp with time zone,
    ip_address character varying(32) DEFAULT ''::character varying NOT NULL,
    cached_flags character varying(255) DEFAULT ''::character varying NOT NULL,
    acl character varying(8192) DEFAULT NULL::character varying
);


--
-- Name: old_supplier_orders; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.old_supplier_orders (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    orderid character varying(20) DEFAULT ''::character varying NOT NULL,
    refid character varying(15) DEFAULT ''::character varying NOT NULL,
    suppliercode character varying(6) DEFAULT NULL::character varying,
    supplieroid character varying(20) DEFAULT ''::character varying NOT NULL,
    format text DEFAULT ''::text NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    dispatched_gmt bigint DEFAULT '0'::bigint NOT NULL,
    archived_gmt bigint DEFAULT '0'::bigint NOT NULL,
    received_gmt bigint DEFAULT '0'::bigint,
    dispatched_count bigint DEFAULT '0'::bigint,
    status text,
    conf_person character varying(30) DEFAULT ''::character varying NOT NULL,
    conf_email character varying(50) DEFAULT ''::character varying NOT NULL,
    conf_ordertotal numeric(10,2) DEFAULT NULL::numeric,
    conf_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lock_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lock_pid bigint DEFAULT '0'::bigint NOT NULL,
    wait_gmt bigint DEFAULT '0'::bigint NOT NULL,
    total_cost numeric(10,2) DEFAULT 0.00,
    attempts smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: old_supplier_orders_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.old_supplier_orders_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: old_supplier_orders_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.old_supplier_orders_id_seq OWNED BY public.old_supplier_orders.id;


--
-- Name: order_counters; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.order_counters (
    mid bigint DEFAULT '0'::bigint,
    merchant character varying(20) DEFAULT ''::character varying NOT NULL,
    counter bigint DEFAULT '0'::bigint,
    last_pid bigint DEFAULT '0'::bigint,
    last_server character varying(25) DEFAULT ''::character varying NOT NULL
);


--
-- Name: order_events; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.order_events (
    id bigint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    orderid character varying(30) DEFAULT ''::character varying NOT NULL,
    event character varying(10) DEFAULT ''::character varying NOT NULL,
    lock_id integer DEFAULT 0 NOT NULL,
    lock_gmt bigint DEFAULT '0'::bigint NOT NULL,
    attempts smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: order_events_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.order_events_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: order_events_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.order_events_id_seq OWNED BY public.order_events.id;


--
-- Name: order_payment_adjustments; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.order_payment_adjustments (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    orderid character varying(30) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    uuid character varying(32) DEFAULT ''::character varying NOT NULL,
    amount numeric(10,2) DEFAULT 0.00 NOT NULL,
    note text NOT NULL,
    luser character varying(10) DEFAULT ''::character varying NOT NULL
);


--
-- Name: order_payment_adjustments_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.order_payment_adjustments_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: order_payment_adjustments_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.order_payment_adjustments_id_seq OWNED BY public.order_payment_adjustments.id;


--
-- Name: order_ship_notifications; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.order_ship_notifications (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    oid character varying(30) DEFAULT ''::character varying NOT NULL,
    created_ts timestamp with time zone,
    mkt character varying(3) DEFAULT ''::character varying NOT NULL,
    transmit_ts timestamp with time zone,
    transmit_docid bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: orders; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.orders (
    id bigint NOT NULL,
    merchant character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt integer DEFAULT 0 NOT NULL,
    orderid character varying(30) DEFAULT ''::character varying NOT NULL,
    bs_settlement bigint DEFAULT '0'::bigint NOT NULL,
    v smallint DEFAULT '0'::smallint,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    modified_gmt bigint DEFAULT '0'::bigint NOT NULL,
    paid_gmt bigint DEFAULT '0'::bigint NOT NULL,
    paid_txn character varying(20) DEFAULT ''::character varying NOT NULL,
    inv_gmt bigint DEFAULT '0'::bigint NOT NULL,
    shipped_gmt bigint DEFAULT '0'::bigint NOT NULL,
    synced_gmt bigint DEFAULT '0'::bigint NOT NULL,
    customer bigint DEFAULT '0'::bigint NOT NULL,
    pool text DEFAULT ''::text NOT NULL,
    order_bill_name character varying(30) DEFAULT ''::character varying NOT NULL,
    order_bill_email character varying(30) DEFAULT ''::character varying NOT NULL,
    order_bill_zone character varying(12) DEFAULT ''::character varying NOT NULL,
    order_bill_phone character varying(12) DEFAULT ''::character varying NOT NULL,
    order_ship_name character varying(30) DEFAULT ''::character varying NOT NULL,
    order_ship_zone character varying(12) DEFAULT ''::character varying NOT NULL,
    review_status character varying(3) DEFAULT ''::character varying NOT NULL,
    order_payment_status character(3) DEFAULT ''::bpchar NOT NULL,
    order_payment_method character varying(4) DEFAULT ''::character varying NOT NULL,
    order_payment_lookup character varying(4) DEFAULT ''::character varying NOT NULL,
    order_erefid character varying(30) DEFAULT ''::character varying,
    order_total numeric(10,2) DEFAULT 0.00 NOT NULL,
    order_special character varying(40) DEFAULT ''::character varying NOT NULL,
    ship_method character varying(10) DEFAULT ''::character varying NOT NULL,
    mkt bigint DEFAULT '0'::bigint,
    mkt_bitstr character varying(24) DEFAULT ''::character varying NOT NULL,
    flags bigint DEFAULT '0'::bigint NOT NULL,
    items smallint DEFAULT '0'::smallint NOT NULL,
    yaml text NOT NULL,
    cartid character varying(30) DEFAULT NULL::character varying,
    sdomain text
);


--
-- Name: orders_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.orders_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: orders_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.orders_id_seq OWNED BY public.orders.id;


--
-- Name: patch_history; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.patch_history (
    id bigint NOT NULL,
    patch_id character varying(64) DEFAULT ''::character varying NOT NULL,
    patch_md5 character varying(32) DEFAULT ''::character varying NOT NULL,
    applied_ts timestamp with time zone,
    result character varying(10) DEFAULT ''::character varying NOT NULL,
    is_crashed smallint DEFAULT '0'::smallint NOT NULL,
    log text NOT NULL
);


--
-- Name: patch_history_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.patch_history_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: patch_history_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.patch_history_id_seq OWNED BY public.patch_history.id;


--
-- Name: private_files; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.private_files (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    guid character varying(36) DEFAULT ''::character varying NOT NULL,
    createdby character varying(10) DEFAULT ''::character varying NOT NULL,
    created timestamp with time zone,
    expires timestamp with time zone,
    title character varying(50) DEFAULT ''::character varying NOT NULL,
    filename character varying(100) DEFAULT ''::character varying NOT NULL,
    filetype character varying(12) DEFAULT NULL::character varying,
    meta text NOT NULL,
    reference bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: private_files_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.private_files_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: private_files_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.private_files_id_seq OWNED BY public.private_files.id;


--
-- Name: processing; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.processing (
    ebay_id bigint DEFAULT '0'::bigint NOT NULL,
    pid bigint DEFAULT '0'::bigint NOT NULL,
    ts bigint DEFAULT '0'::bigint NOT NULL,
    app character varying(10) DEFAULT ''::character varying NOT NULL
);


--
-- Name: product_relations; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.product_relations (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    pid character varying(20) DEFAULT ''::character varying NOT NULL,
    child_pid character varying(20) DEFAULT ''::character varying NOT NULL,
    relation character varying(16) DEFAULT ''::character varying NOT NULL,
    qty integer DEFAULT 0 NOT NULL,
    is_active smallint DEFAULT '0'::smallint NOT NULL,
    list_pos smallint DEFAULT '0'::smallint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: products; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.products (
    id bigint NOT NULL,
    mid integer DEFAULT 0 NOT NULL,
    merchant character varying(20) DEFAULT ''::character varying NOT NULL,
    product character varying(20) DEFAULT ''::character varying NOT NULL,
    ts bigint DEFAULT '0'::bigint NOT NULL,
    product_name character varying(80) DEFAULT ''::character varying NOT NULL,
    category character varying(60) DEFAULT ''::character varying NOT NULL,
    data text NOT NULL,
    salesrank bigint DEFAULT '0'::bigint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lastsold_gmt bigint DEFAULT '0'::bigint NOT NULL,
    base_price numeric(10,2) DEFAULT NULL::numeric,
    base_cost numeric(10,2) DEFAULT NULL::numeric,
    supplier character varying(6) DEFAULT NULL::character varying,
    supplier_id character varying(20) DEFAULT NULL::character varying,
    mfg character varying(20) DEFAULT NULL::character varying,
    mfg_id character varying(20) DEFAULT NULL::character varying,
    upc character varying(15) DEFAULT ''::character varying NOT NULL,
    options bigint DEFAULT '0'::bigint NOT NULL,
    profile character varying(10) DEFAULT ''::character varying NOT NULL,
    mkt bigint DEFAULT '0'::bigint NOT NULL,
    prod_is bigint DEFAULT '0'::bigint NOT NULL,
    mkt_bitstr character varying(24) DEFAULT ''::character varying NOT NULL,
    mkterr_bitstr character varying(16) DEFAULT ''::character varying NOT NULL
);


--
-- Name: products_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.products_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: products_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.products_id_seq OWNED BY public.products.id;


--
-- Name: projects; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.projects (
    id bigint NOT NULL,
    created_ts timestamp with time zone,
    updated_ts timestamp with time zone,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    title character varying(45) DEFAULT ''::character varying NOT NULL,
    uuid character varying(32) DEFAULT ''::character varying NOT NULL,
    secret character varying(32) DEFAULT ''::character varying NOT NULL,
    type text DEFAULT ''::text NOT NULL,
    github_repo character varying(255) DEFAULT ''::character varying NOT NULL,
    github_branch character varying(20) DEFAULT ''::character varying NOT NULL,
    github_txlog text NOT NULL,
    app_release character varying(6) DEFAULT '0'::character varying NOT NULL,
    app_version character varying(16) DEFAULT ''::character varying NOT NULL,
    app_seo character varying(6) DEFAULT ''::character varying NOT NULL,
    app_expire character varying(10) DEFAULT ''::character varying NOT NULL,
    app_force_secure smallint DEFAULT '0'::smallint NOT NULL,
    app_root character varying(50) DEFAULT ''::character varying NOT NULL
);


--
-- Name: projects_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.projects_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: projects_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.projects_id_seq OWNED BY public.projects.id;


--
-- Name: reprice_strategies; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.reprice_strategies (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    dst character varying(3) DEFAULT ''::character varying NOT NULL,
    is_active smallint DEFAULT '0'::smallint NOT NULL,
    is_suspended smallint DEFAULT '0'::smallint NOT NULL,
    strategy_id character varying(10) DEFAULT ''::character varying NOT NULL,
    created_ts timestamp with time zone,
    modified_ts timestamp with time zone,
    lastpoll_ts timestamp with time zone,
    yaml text NOT NULL,
    guid character varying(32) DEFAULT ''::character varying NOT NULL,
    count_total bigint DEFAULT '0'::bigint NOT NULL,
    count_success bigint DEFAULT '0'::bigint NOT NULL,
    count_failed bigint DEFAULT '0'::bigint NOT NULL,
    txlog text NOT NULL
);


--
-- Name: reprice_strategies_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.reprice_strategies_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: reprice_strategies_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.reprice_strategies_id_seq OWNED BY public.reprice_strategies.id;


--
-- Name: rss_feeds; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.rss_feeds (
    id bigint NOT NULL,
    cpg_code character varying(6) DEFAULT ''::character varying NOT NULL,
    cpg_type text DEFAULT ''::text NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    name character varying(30) DEFAULT ''::character varying NOT NULL,
    subject character varying(100) DEFAULT ''::character varying NOT NULL,
    sender character varying(65) DEFAULT ''::character varying NOT NULL,
    data text NOT NULL,
    status text DEFAULT 'PENDING'::text,
    tested bigint,
    starts_gmt bigint DEFAULT '0'::bigint NOT NULL,
    queued_gmt bigint DEFAULT '0'::bigint NOT NULL,
    finished_gmt bigint DEFAULT '0'::bigint NOT NULL,
    stat_queued bigint DEFAULT '0'::bigint NOT NULL,
    stat_sent bigint DEFAULT '0'::bigint NOT NULL,
    stat_opened bigint DEFAULT '0'::bigint NOT NULL,
    stat_viewed bigint DEFAULT '0'::bigint NOT NULL,
    stat_bounced bigint DEFAULT '0'::bigint NOT NULL,
    stat_clicked bigint DEFAULT '0'::bigint NOT NULL,
    stat_clickedinc bigint DEFAULT '0'::bigint NOT NULL,
    stat_purchased bigint DEFAULT '0'::bigint NOT NULL,
    stat_total_sales bigint DEFAULT '0'::bigint NOT NULL,
    stat_unsubscribed bigint DEFAULT '0'::bigint NOT NULL,
    recipient character varying(20) DEFAULT NULL::character varying,
    coupon character varying(8) DEFAULT ''::character varying NOT NULL,
    profile character varying(10) DEFAULT ''::character varying NOT NULL,
    prt integer DEFAULT 0 NOT NULL,
    layout character varying(64) DEFAULT ''::character varying NOT NULL,
    schedule character varying(10) DEFAULT ''::character varying NOT NULL,
    output_html text,
    output_txt text,
    preview_guid character varying(64) DEFAULT ''::character varying NOT NULL
);


--
-- Name: rss_feeds_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.rss_feeds_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: rss_feeds_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.rss_feeds_id_seq OWNED BY public.rss_feeds.id;


--
-- Name: search_catalogs; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.search_catalogs (
    id bigint NOT NULL,
    merchant character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    catalog character varying(20) DEFAULT ''::character varying NOT NULL,
    attribs text NOT NULL,
    dirty bigint,
    created timestamp with time zone,
    lastindex timestamp with time zone,
    format text DEFAULT ''::text NOT NULL,
    isolation_level smallint DEFAULT '5'::smallint NOT NULL,
    dictionary_days integer DEFAULT '-1'::integer NOT NULL,
    replacements text NOT NULL,
    killwords text NOT NULL,
    rewrites text NOT NULL,
    use_soundex smallint DEFAULT '1'::smallint NOT NULL,
    use_exact smallint DEFAULT '1'::smallint NOT NULL,
    use_wordstems smallint DEFAULT '1'::smallint NOT NULL,
    use_inflections smallint DEFAULT '1'::smallint NOT NULL,
    use_allwords smallint DEFAULT '0'::smallint NOT NULL,
    es_default_operator text DEFAULT 'AND'::text
);


--
-- Name: search_catalogs_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.search_catalogs_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: search_catalogs_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.search_catalogs_id_seq OWNED BY public.search_catalogs.id;


--
-- Name: sears_docs; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.sears_docs (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    docid numeric DEFAULT '0'::numeric NOT NULL,
    doctype character varying(10) DEFAULT ''::character varying NOT NULL,
    created_ts timestamp with time zone,
    processed_ts timestamp with time zone,
    yaml text,
    result text NOT NULL
);


--
-- Name: sears_docs_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.sears_docs_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: sears_docs_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.sears_docs_id_seq OWNED BY public.sears_docs.id;


--
-- Name: seo_pages; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.seo_pages (
    id bigint NOT NULL,
    mid bigint,
    created_ts timestamp with time zone,
    guid character varying(36) DEFAULT ''::character varying NOT NULL,
    domain character varying(65) DEFAULT ''::character varying NOT NULL,
    escaped_fragment character varying(128) DEFAULT NULL::character varying,
    sitemap_score smallint DEFAULT '100'::smallint NOT NULL,
    body text
);


--
-- Name: seo_pages_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.seo_pages_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: seo_pages_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.seo_pages_id_seq OWNED BY public.seo_pages.id;


--
-- Name: sequences; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.sequences (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    sequence_id character varying(10) DEFAULT ''::character varying NOT NULL,
    counter bigint DEFAULT '0'::bigint NOT NULL,
    last_update bigint DEFAULT '0'::bigint NOT NULL,
    last_request character varying(20) DEFAULT ''::character varying NOT NULL
);


--
-- Name: sessions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.sessions (
    id bigint NOT NULL,
    token character varying(32) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    luser character varying(20) DEFAULT ''::character varying NOT NULL,
    reseller character varying(10) DEFAULT ''::character varying NOT NULL,
    cluster character varying(10) DEFAULT ''::character varying NOT NULL,
    created_ts timestamp with time zone,
    expires_ts timestamp with time zone,
    ip_address character varying(20) DEFAULT ''::character varying NOT NULL,
    sessionid character varying(26) DEFAULT ''::character varying NOT NULL,
    securityid character varying(26) DEFAULT ''::character varying NOT NULL,
    cached_flags character varying(255) DEFAULT ''::character varying NOT NULL,
    domain character varying(65) DEFAULT ''::character varying NOT NULL,
    prt bigint DEFAULT '0'::bigint NOT NULL,
    profile character varying(10) DEFAULT ''::character varying NOT NULL
);


--
-- Name: sessions_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.sessions_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: sessions_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.sessions_id_seq OWNED BY public.sessions.id;


--
-- Name: site_emails; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.site_emails (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    profile character varying(10) DEFAULT ''::character varying NOT NULL,
    prt integer DEFAULT 0 NOT NULL,
    lang character varying(3) DEFAULT 'ENG'::character varying NOT NULL,
    msgid character varying(32) DEFAULT ''::character varying NOT NULL,
    format text,
    object text,
    subject character varying(60) DEFAULT ''::character varying NOT NULL,
    body text NOT NULL,
    msgfrom text,
    msgbcc text,
    created_ts timestamp with time zone,
    modified_ts timestamp with time zone,
    luser character varying(10) DEFAULT ''::character varying NOT NULL,
    metajson text NOT NULL
);


--
-- Name: site_emails_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.site_emails_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: site_emails_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.site_emails_id_seq OWNED BY public.site_emails.id;


--
-- Name: site_msgs; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.site_msgs (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt integer DEFAULT 0 NOT NULL,
    msgid character varying(48) DEFAULT ''::character varying NOT NULL,
    lang character varying(3) DEFAULT 'ENG'::character varying NOT NULL,
    msgtxt text NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint,
    luser character varying(10) DEFAULT ''::character varying NOT NULL,
    custom_category smallint DEFAULT '0'::smallint NOT NULL,
    custom_title text NOT NULL
);


--
-- Name: site_msgs_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.site_msgs_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: site_msgs_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.site_msgs_id_seq OWNED BY public.site_msgs.id;


--
-- Name: site_pages; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.site_pages (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    profile character varying(10) DEFAULT ''::character varying NOT NULL,
    safepath character varying(200) DEFAULT ''::character varying NOT NULL,
    data text NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lastmodified_gmt bigint DEFAULT '0'::bigint NOT NULL,
    domain character varying(50) DEFAULT ''::character varying NOT NULL
);


--
-- Name: site_pages_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.site_pages_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: site_pages_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.site_pages_id_seq OWNED BY public.site_pages.id;


--
-- Name: sku_lookup; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.sku_lookup (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    pid character varying(30) DEFAULT ''::character varying NOT NULL,
    invopts character varying(15) DEFAULT ''::character varying NOT NULL,
    grp_parent character varying(35) DEFAULT ''::character varying NOT NULL,
    sku character varying(45) NOT NULL,
    title character varying(80) DEFAULT '0'::character varying NOT NULL,
    cost numeric(10,2) DEFAULT 0.00 NOT NULL,
    price numeric(10,2) DEFAULT 0.00 NOT NULL,
    upc character varying(13) DEFAULT ''::character varying NOT NULL,
    mfgid character varying(25) DEFAULT ''::character varying NOT NULL,
    supplierid character varying(25) DEFAULT ''::character varying NOT NULL,
    prodasm text,
    assembly text,
    inv_available bigint DEFAULT '0'::bigint NOT NULL,
    qty_onshelf bigint DEFAULT '0'::bigint NOT NULL,
    qty_onorder bigint DEFAULT '0'::bigint NOT NULL,
    qty_needship bigint DEFAULT '0'::bigint NOT NULL,
    qty_markets bigint DEFAULT '0'::bigint NOT NULL,
    qty_legacy bigint DEFAULT '0'::bigint NOT NULL,
    qty_reserved bigint DEFAULT '0'::bigint NOT NULL,
    amz_asin character varying(15) DEFAULT ''::character varying NOT NULL,
    amz_feeds_done integer DEFAULT 0 NOT NULL,
    amz_feeds_todo integer DEFAULT 0 NOT NULL,
    amz_feeds_sent smallint DEFAULT '0'::smallint NOT NULL,
    amz_feeds_wait smallint DEFAULT '0'::smallint NOT NULL,
    amz_feeds_warn integer DEFAULT 0 NOT NULL,
    amz_feeds_error integer DEFAULT 0 NOT NULL,
    amz_productdb_gmt bigint DEFAULT '0'::bigint NOT NULL,
    amz_error text NOT NULL,
    inv_on_shelf bigint DEFAULT '0'::bigint NOT NULL,
    inv_on_order bigint DEFAULT '0'::bigint NOT NULL,
    inv_is_bo bigint DEFAULT '0'::bigint NOT NULL,
    inv_reorder bigint DEFAULT '0'::bigint NOT NULL,
    inv_is_rsvp bigint DEFAULT '0'::bigint NOT NULL,
    dss_agent character varying(8) DEFAULT ''::character varying NOT NULL,
    dss_run text,
    dss_mood text,
    dss_config text,
    rp_is text DEFAULT 'DISABLED'::text NOT NULL,
    rp_strategy character varying(10) DEFAULT ''::character varying NOT NULL,
    rp_nextpoll_ts timestamp with time zone,
    rp_lastpoll_ts timestamp with time zone,
    rp_config text NOT NULL,
    rp_minprice_i bigint DEFAULT '0'::bigint NOT NULL,
    rp_minship_i bigint DEFAULT '0'::bigint NOT NULL,
    rp_data text NOT NULL,
    is_container smallint DEFAULT '0'::smallint NOT NULL,
    ts timestamp with time zone,
    dirty bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: sku_lookup_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.sku_lookup_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: sku_lookup_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.sku_lookup_id_seq OWNED BY public.sku_lookup.id;


--
-- Name: snapshot_sites; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.snapshot_sites (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt bigint DEFAULT '0'::bigint NOT NULL,
    snapshot_file character varying(45) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: snapshot_sites_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.snapshot_sites_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: snapshot_sites_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.snapshot_sites_id_seq OWNED BY public.snapshot_sites.id;


--
-- Name: snapshot_status; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.snapshot_status (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt bigint DEFAULT '0'::bigint NOT NULL,
    server character varying(20) DEFAULT ''::character varying NOT NULL,
    snapshot_file character varying(45) DEFAULT ''::character varying NOT NULL,
    acked_gmt bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: snapshot_status_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.snapshot_status_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: snapshot_status_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.snapshot_status_id_seq OWNED BY public.snapshot_status.id;


--
-- Name: ssl_certificates; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.ssl_certificates (
    id bigint NOT NULL,
    created_ts timestamp with time zone,
    created_by character varying(10) DEFAULT ''::character varying NOT NULL,
    provisioned_ts timestamp with time zone,
    activated_ts timestamp with time zone,
    activated_by character varying(10) DEFAULT ''::character varying NOT NULL,
    live_ts timestamp with time zone,
    username character varying(20) DEFAULT NULL::character varying,
    mid bigint,
    domain character varying(65) DEFAULT NULL::character varying,
    keytxt text NOT NULL,
    csrtxt text NOT NULL,
    pemtxt text NOT NULL,
    certtxt text NOT NULL,
    inc_intermediate text,
    renewing smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: ssl_certificates_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.ssl_certificates_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: ssl_certificates_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.ssl_certificates_id_seq OWNED BY public.ssl_certificates.id;


--
-- Name: stat_listings; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.stat_listings (
    id bigint NOT NULL,
    mid integer DEFAULT 0 NOT NULL,
    pid character varying(20) DEFAULT ''::character varying NOT NULL,
    uuid numeric DEFAULT '0'::numeric NOT NULL,
    style text,
    cnt bigint DEFAULT '0'::bigint NOT NULL,
    listing_id numeric DEFAULT '0'::numeric NOT NULL,
    updated_gmt bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: stat_listings_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.stat_listings_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: stat_listings_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.stat_listings_id_seq OWNED BY public.stat_listings.id;


--
-- Name: store_optiongroups; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.store_optiongroups (
    sogid character varying(2) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    name character varying(60) DEFAULT ''::character varying NOT NULL,
    modified_ts timestamp with time zone,
    created_ts timestamp with time zone,
    yaml text NOT NULL,
    v smallint DEFAULT '0'::smallint NOT NULL,
    input_type character varying(15) DEFAULT ''::character varying NOT NULL,
    is_inv smallint DEFAULT '0'::smallint NOT NULL,
    is_global smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: supplier_inventory; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.supplier_inventory (
    id bigint DEFAULT '0'::bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    supplierid character varying(6) DEFAULT ''::character varying NOT NULL,
    sku character varying(35) DEFAULT NULL::character varying,
    upc character varying(15) DEFAULT NULL::character varying,
    mfgid character varying(16) DEFAULT NULL::character varying,
    qty_on_shelf bigint DEFAULT '0'::bigint NOT NULL,
    qty_on_order bigint DEFAULT '0'::bigint NOT NULL,
    updated_ts timestamp with time zone
);


--
-- Name: supplier_sessions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.supplier_sessions (
    id bigint NOT NULL,
    token character varying(32) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    muser character varying(20) DEFAULT ''::character varying NOT NULL,
    created_ts timestamp with time zone,
    expires_ts timestamp with time zone,
    ip_address character varying(20) DEFAULT ''::character varying NOT NULL,
    sessionid character varying(26) DEFAULT ''::character varying NOT NULL
);


--
-- Name: supplier_sessions_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.supplier_sessions_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: supplier_sessions_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.supplier_sessions_id_seq OWNED BY public.supplier_sessions.id;


--
-- Name: supplier_subscriptions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.supplier_subscriptions (
    id bigint NOT NULL,
    code character varying(10) DEFAULT ''::character varying NOT NULL,
    srcmid bigint DEFAULT '0'::bigint NOT NULL,
    srcuser character varying(20) DEFAULT ''::character varying NOT NULL,
    srcsafe character varying(100) DEFAULT ''::character varying NOT NULL,
    dstmid bigint NOT NULL,
    dstuser character varying(20) DEFAULT ''::character varying NOT NULL,
    dstsafe character varying(100) DEFAULT ''::character varying NOT NULL,
    pretty character varying(100) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    updated_gmt bigint DEFAULT '0'::bigint NOT NULL,
    product_count bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: supplier_subscriptions_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.supplier_subscriptions_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: supplier_subscriptions_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.supplier_subscriptions_id_seq OWNED BY public.supplier_subscriptions.id;


--
-- Name: suppliers; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.suppliers (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    code character varying(10) DEFAULT ''::character varying NOT NULL,
    profile character varying(30) DEFAULT NULL::character varying,
    format text DEFAULT ''::text NOT NULL,
    preference integer DEFAULT 0 NOT NULL,
    markup character varying(25) DEFAULT ''::character varying NOT NULL,
    name character varying(60) DEFAULT ''::character varying NOT NULL,
    phone character varying(12) DEFAULT ''::character varying NOT NULL,
    email character varying(65) DEFAULT ''::character varying NOT NULL,
    password character varying(20) DEFAULT NULL::character varying,
    website character varying(65) DEFAULT ''::character varying NOT NULL,
    account character varying(30) DEFAULT NULL::character varying,
    jedi_mid bigint,
    partner text DEFAULT ''::text,
    created_gmt bigint,
    lastsave_gmt bigint,
    inidata text NOT NULL,
    item_notes smallint DEFAULT '0'::smallint,
    lock_gmt bigint DEFAULT '0'::bigint,
    lock_pid bigint DEFAULT '0'::bigint,
    product_connector text,
    product_params text NOT NULL,
    ship_connector text,
    ship_params text NOT NULL,
    inventory_connector text,
    inventory_params text NOT NULL,
    inventory_log text NOT NULL,
    inventory_next_ts timestamp with time zone,
    inventory_last_ts timestamp with time zone,
    order_connector text,
    order_params text NOT NULL,
    track_connector text,
    track_last_ts timestamp with time zone,
    track_params text NOT NULL,
    mode character varying(1) DEFAULT ''::character varying NOT NULL
);


--
-- Name: suppliers_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.suppliers_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: suppliers_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.suppliers_id_seq OWNED BY public.suppliers.id;


--
-- Name: sync_log; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.sync_log (
    username character varying(20) DEFAULT NULL::character varying,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    created timestamp with time zone,
    client character varying(30) DEFAULT NULL::character varying,
    host character varying(15) DEFAULT NULL::character varying,
    remoteip character varying(20) DEFAULT ''::character varying NOT NULL,
    publicip character varying(20) DEFAULT ''::character varying NOT NULL,
    synctype character varying(10) DEFAULT ''::character varying NOT NULL,
    osver character varying(25) NOT NULL,
    fingerprint character varying(10) DEFAULT ''::character varying NOT NULL
);


--
-- Name: syndicate_refresh; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.syndicate_refresh (
    processed_gmt bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    product character varying(20) DEFAULT ''::character varying NOT NULL,
    ebay_id bigint DEFAULT '0'::bigint NOT NULL,
    locked_gmt bigint DEFAULT '0'::bigint NOT NULL,
    locked_pid bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: syndication; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.syndication (
    id bigint NOT NULL,
    mid bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    dstcode character varying(3) DEFAULT ''::character varying NOT NULL,
    domain character varying(50) DEFAULT ''::character varying NOT NULL,
    profile character varying(10) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lastsave_gmt bigint DEFAULT '0'::bigint NOT NULL,
    is_active smallint DEFAULT '0'::smallint NOT NULL,
    is_suspended smallint DEFAULT '0'::smallint NOT NULL,
    errcount smallint DEFAULT '0'::smallint NOT NULL,
    nextrun_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lastrun_gmt bigint DEFAULT '0'::bigint NOT NULL,
    diag_msg character varying(100) DEFAULT ''::character varying NOT NULL,
    data text NOT NULL,
    prod_count bigint DEFAULT '0'::bigint NOT NULL,
    lock_id character varying(10) DEFAULT ''::character varying NOT NULL,
    lock_gmt bigint DEFAULT '0'::bigint NOT NULL,
    products_lastrun_gmt bigint DEFAULT '0'::bigint NOT NULL,
    products_count bigint DEFAULT '0'::bigint NOT NULL,
    products_errors bigint DEFAULT '0'::bigint NOT NULL,
    products_nextqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    products_lastqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    images_lastrun_gmt bigint DEFAULT '0'::bigint NOT NULL,
    images_nextqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    images_lastqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    orders_lastrun_gmt bigint DEFAULT '0'::bigint NOT NULL,
    orders_nextqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    orders_lastqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    orderstatus_lastrun_gmt bigint DEFAULT '0'::bigint NOT NULL,
    orderstatus_nextqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    orderstatus_lastqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    tracking_lastqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    tracking_lastrun_gmt bigint DEFAULT '0'::bigint NOT NULL,
    tracking_nextqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    inventory_lastqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    inventory_lastrun_gmt bigint DEFAULT '0'::bigint NOT NULL,
    inventory_count bigint DEFAULT '0'::bigint NOT NULL,
    inventory_errors bigint DEFAULT '0'::bigint NOT NULL,
    inventory_nextqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    shipping_nextqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    shipping_lastqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    shipping_lastrun_gmt bigint DEFAULT '0'::bigint NOT NULL,
    accessories_nextqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    accessories_lastqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    accessories_lastrun_gmt bigint DEFAULT '0'::bigint NOT NULL,
    relations_nextqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    relations_lastqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    relations_lastrun_gmt bigint DEFAULT '0'::bigint NOT NULL,
    pricing_lastrun_gmt bigint DEFAULT '0'::bigint NOT NULL,
    pricing_count bigint DEFAULT '0'::bigint NOT NULL,
    pricing_errors bigint DEFAULT '0'::bigint NOT NULL,
    pricing_nextqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    pricing_lastqueue_gmt bigint DEFAULT '0'::bigint NOT NULL,
    private_file_guid character varying(36) DEFAULT '0'::character varying NOT NULL,
    inform_zoovy_marketing smallint DEFAULT '0'::smallint NOT NULL,
    consecutive_failures smallint DEFAULT '0'::smallint NOT NULL,
    txlog text NOT NULL
);


--
-- Name: syndication_files; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.syndication_files (
    id bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    dstcode character varying(3) DEFAULT ''::character varying NOT NULL,
    filename character varying(25) DEFAULT ''::character varying NOT NULL,
    title character varying(60) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    expires_gmt bigint DEFAULT '0'::bigint NOT NULL,
    data text NOT NULL
);


--
-- Name: syndication_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.syndication_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: syndication_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.syndication_id_seq OWNED BY public.syndication.id;


--
-- Name: syndication_jobs; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.syndication_jobs (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt smallint,
    dst character varying(3) DEFAULT ''::character varying NOT NULL,
    job_id character varying(36) DEFAULT '0'::character varying NOT NULL,
    job_type character varying(10) DEFAULT '0'::character varying NOT NULL,
    filename character varying(128) DEFAULT ''::character varying NOT NULL,
    created_ts timestamp with time zone,
    processed_ts timestamp with time zone
);


--
-- Name: syndication_jobs_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.syndication_jobs_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: syndication_jobs_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.syndication_jobs_id_seq OWNED BY public.syndication_jobs.id;


--
-- Name: syndication_linkshare_id; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.syndication_linkshare_id (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    sku character varying(35) DEFAULT ''::character varying NOT NULL,
    id bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: syndication_orderitems; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.syndication_orderitems (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    dst character varying(3) DEFAULT ''::character varying NOT NULL,
    mkt_orderid character varying(20) DEFAULT ''::character varying NOT NULL,
    mkt_sku character varying(30) DEFAULT ''::character varying NOT NULL,
    zoovy_orderid character varying(20) DEFAULT ''::character varying NOT NULL,
    zoovy_stid character varying(50) DEFAULT ''::character varying NOT NULL,
    please_sync_gmt bigint DEFAULT '1'::bigint NOT NULL
);


--
-- Name: syndication_orderitems_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.syndication_orderitems_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: syndication_orderitems_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.syndication_orderitems_id_seq OWNED BY public.syndication_orderitems.id;


--
-- Name: syndication_orders; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.syndication_orders (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    dst character varying(3) DEFAULT ''::character varying NOT NULL,
    mkt_orderid character varying(20) DEFAULT ''::character varying NOT NULL,
    zoovy_orderid character varying(30) DEFAULT ''::character varying NOT NULL,
    please_sync_gmt bigint DEFAULT '1'::bigint NOT NULL
);


--
-- Name: syndication_orders_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.syndication_orders_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: syndication_orders_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.syndication_orders_id_seq OWNED BY public.syndication_orders.id;


--
-- Name: syndication_pid_errors; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.syndication_pid_errors (
    id bigint NOT NULL,
    occurred_ts timestamp with time zone,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    archive_gmt bigint DEFAULT '0'::bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    dstcode character varying(3) DEFAULT ''::character varying NOT NULL,
    pid character varying(20) DEFAULT ''::character varying NOT NULL,
    sku character varying(35) DEFAULT ''::character varying NOT NULL,
    feed integer DEFAULT 0 NOT NULL,
    errcode bigint DEFAULT '0'::bigint NOT NULL,
    errmsg text,
    errcount bigint DEFAULT '0'::bigint NOT NULL,
    docid bigint DEFAULT '0'::bigint NOT NULL,
    batchid character varying(8) DEFAULT ''::character varying NOT NULL,
    listing_event_id bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: syndication_pid_errors_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.syndication_pid_errors_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: syndication_pid_errors_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.syndication_pid_errors_id_seq OWNED BY public.syndication_pid_errors.id;


--
-- Name: syndication_queued_events; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.syndication_queued_events (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    product character varying(20) DEFAULT ''::character varying NOT NULL,
    sku character varying(35) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    processed_gmt bigint DEFAULT '0'::bigint NOT NULL,
    dst character varying(3) DEFAULT ''::character varying NOT NULL,
    verb character varying(10) DEFAULT ''::character varying NOT NULL,
    origin_event bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: syndication_queued_events_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.syndication_queued_events_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: syndication_queued_events_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.syndication_queued_events_id_seq OWNED BY public.syndication_queued_events.id;


--
-- Name: syndication_stash; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.syndication_stash (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    profile character varying(10) DEFAULT ''::character varying NOT NULL,
    dstcode character varying(3) DEFAULT ''::character varying NOT NULL,
    sku character varying(35) DEFAULT ''::character varying NOT NULL,
    lastupdate_gmt bigint DEFAULT '0'::bigint NOT NULL,
    yaml text
);


--
-- Name: syndication_stash_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.syndication_stash_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: syndication_stash_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.syndication_stash_id_seq OWNED BY public.syndication_stash.id;


--
-- Name: syndication_summary; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.syndication_summary (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    dstcode character varying(3) DEFAULT ''::character varying NOT NULL,
    profile character varying(10) DEFAULT ''::character varying NOT NULL,
    created timestamp with time zone,
    feedtype text DEFAULT ''::text NOT NULL,
    sku_total bigint DEFAULT '0'::bigint NOT NULL,
    sku_validated bigint DEFAULT '0'::bigint NOT NULL,
    sku_transmitted bigint DEFAULT '0'::bigint NOT NULL,
    note text
);


--
-- Name: syndication_summary_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.syndication_summary_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: syndication_summary_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.syndication_summary_id_seq OWNED BY public.syndication_summary.id;


--
-- Name: task_locks; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.task_locks (
    created timestamp with time zone,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    taskid character varying(32) DEFAULT ''::character varying NOT NULL,
    appid character varying(64) DEFAULT ''::character varying NOT NULL
);


--
-- Name: templates; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.templates (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    projectid character varying(36) DEFAULT ''::character varying NOT NULL,
    templatetype character varying(10) DEFAULT ''::character varying NOT NULL,
    subdir character varying(45) DEFAULT ''::character varying NOT NULL,
    version numeric(6,0) DEFAULT '0'::numeric NOT NULL,
    guid character varying(36) DEFAULT ''::character varying NOT NULL,
    "json" text,
    html text,
    created_ts timestamp with time zone,
    modified_ts timestamp with time zone,
    lock_id bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: ticket_updates; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.ticket_updates (
    id bigint NOT NULL,
    parent bigint DEFAULT '0'::bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    author character varying(20) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    note character varying(2048) DEFAULT ''::character varying NOT NULL,
    private smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: ticket_updates_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.ticket_updates_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: ticket_updates_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.ticket_updates_id_seq OWNED BY public.ticket_updates.id;


--
-- Name: tickets; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.tickets (
    id bigint NOT NULL,
    tktcode character varying(12) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    profile character varying(10) DEFAULT ''::character varying NOT NULL,
    domain character varying(50) DEFAULT ''::character varying NOT NULL,
    cid bigint DEFAULT '0'::bigint NOT NULL,
    subject character varying(60) DEFAULT ''::character varying NOT NULL,
    orderid character varying(20) DEFAULT ''::character varying NOT NULL,
    note character varying(2048) DEFAULT ''::character varying NOT NULL,
    status text DEFAULT ''::text NOT NULL,
    class text DEFAULT ''::text,
    is_refund smallint DEFAULT '0'::smallint,
    stage character varying(3) DEFAULT 'NEW'::character varying,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    updated_gmt bigint DEFAULT '0'::bigint NOT NULL,
    closed_gmt bigint DEFAULT '0'::bigint NOT NULL,
    updates smallint DEFAULT '0'::smallint NOT NULL,
    escalated smallint DEFAULT '0'::smallint NOT NULL,
    refund_amount numeric(10,2) DEFAULT 0.00 NOT NULL,
    last_access_gmt bigint DEFAULT '0'::bigint NOT NULL,
    last_access_user character varying(10) DEFAULT ''::character varying NOT NULL,
    classdata character varying(100) DEFAULT ''::character varying NOT NULL
);


--
-- Name: tickets_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.tickets_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: tickets_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.tickets_id_seq OWNED BY public.tickets.id;


--
-- Name: todo; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.todo (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    luser character varying(10) DEFAULT ''::character varying NOT NULL,
    pid character varying(20) DEFAULT ''::character varying NOT NULL,
    dstcode character varying(3) DEFAULT ''::character varying NOT NULL,
    class text DEFAULT ''::text NOT NULL,
    priority smallint DEFAULT '0'::smallint,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    due_gmt bigint DEFAULT '0'::bigint,
    expires_gmt bigint DEFAULT '0'::bigint NOT NULL,
    completed_gmt bigint DEFAULT '0'::bigint NOT NULL,
    title character varying(100) DEFAULT ''::character varying NOT NULL,
    detail text NOT NULL,
    link character varying(100) DEFAULT ''::character varying NOT NULL,
    ticket_id bigint DEFAULT '0'::bigint NOT NULL,
    groupcode character varying(25) DEFAULT ''::character varying NOT NULL,
    panel character varying(50) DEFAULT NULL::character varying,
    privatefile_guid character varying(36) DEFAULT ''::character varying NOT NULL
);


--
-- Name: todo_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.todo_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: todo_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.todo_id_seq OWNED BY public.todo.id;


--
-- Name: toxml; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.toxml (
    id bigint NOT NULL,
    docid character varying(40) DEFAULT ''::character varying,
    title character varying(60) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    format text DEFAULT ''::text NOT NULL,
    subtype character(1) DEFAULT ''::bpchar NOT NULL,
    digest character varying(32) DEFAULT ''::character varying NOT NULL,
    updated_gmt bigint DEFAULT '0'::bigint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    definition_mgid character(3) DEFAULT NULL::bpchar,
    definition_info_url character varying(128) DEFAULT ''::character varying NOT NULL,
    definition_dispatch_url character varying(128) DEFAULT ''::character varying NOT NULL,
    definition_document_url character varying(128) DEFAULT ''::character varying NOT NULL,
    definition_lastpoll_gmt bigint DEFAULT '0'::bigint NOT NULL,
    definition_secret_key character varying(30) DEFAULT ''::character varying NOT NULL,
    rank_selected bigint DEFAULT '0'::bigint NOT NULL,
    rank_remember bigint DEFAULT '0'::bigint NOT NULL,
    wrapper_categories bigint DEFAULT '0'::bigint NOT NULL,
    wrapper_colors bigint DEFAULT '0'::bigint NOT NULL,
    properties bigint,
    stars smallint DEFAULT '0'::smallint NOT NULL,
    system smallint DEFAULT '1'::smallint
);


--
-- Name: toxml_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.toxml_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: toxml_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.toxml_id_seq OWNED BY public.toxml.id;


--
-- Name: toxml_ranks; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.toxml_ranks (
    id bigint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    merchant character varying(20) DEFAULT ''::character varying NOT NULL,
    docid character varying(55) DEFAULT ''::character varying NOT NULL,
    format text DEFAULT ''::text NOT NULL,
    selected smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: toxml_ranks_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.toxml_ranks_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: toxml_ranks_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.toxml_ranks_id_seq OWNED BY public.toxml_ranks.id;


--
-- Name: txntest_log; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.txntest_log (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    gateway character varying(10) DEFAULT ''::character varying NOT NULL,
    orderid character varying(20) DEFAULT ''::character varying NOT NULL,
    uid character varying(30) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    ps character(3) DEFAULT ''::bpchar NOT NULL,
    result character varying(15) DEFAULT ''::character varying NOT NULL,
    tender character varying(15) DEFAULT ''::character varying NOT NULL,
    amt numeric(10,2) DEFAULT 0.00 NOT NULL
);


--
-- Name: txntest_log_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.txntest_log_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: txntest_log_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.txntest_log_id_seq OWNED BY public.txntest_log.id;


--
-- Name: upic; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.upic (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    orderid character varying(30) DEFAULT ''::character varying NOT NULL,
    carrier character varying(4) DEFAULT ''::character varying NOT NULL,
    track character varying(20) DEFAULT ''::character varying NOT NULL,
    dvalue numeric(6,2) DEFAULT 0.00 NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    void_gmt bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: upic_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.upic_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: upic_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.upic_id_seq OWNED BY public.upic.id;


--
-- Name: user_event_timers; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.user_event_timers (
    id bigint NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    dispatch_gmt bigint DEFAULT '0'::bigint NOT NULL,
    processed_gmt bigint DEFAULT '0'::bigint NOT NULL,
    processed_id bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    event character varying(27) DEFAULT ''::character varying NOT NULL,
    uuid character varying(20) DEFAULT ''::character varying NOT NULL,
    yaml text,
    lock_id integer DEFAULT 0 NOT NULL,
    lock_gmt bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: user_event_timers_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.user_event_timers_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: user_event_timers_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.user_event_timers_id_seq OWNED BY public.user_event_timers.id;


--
-- Name: user_events_future; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.user_events_future (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    profile character varying(10) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    dispatch_gmt bigint DEFAULT '0'::bigint NOT NULL,
    processed_gmt bigint DEFAULT '0'::bigint NOT NULL,
    type text DEFAULT ''::text NOT NULL,
    uuid character varying(45) DEFAULT ''::character varying NOT NULL,
    msgid character varying(12) DEFAULT ''::character varying NOT NULL,
    cid bigint DEFAULT '0'::bigint,
    email character varying(65) DEFAULT ''::character varying NOT NULL,
    vars text NOT NULL
);


--
-- Name: user_events_future_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.user_events_future_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: user_events_future_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.user_events_future_id_seq OWNED BY public.user_events_future.id;


--
-- Name: user_events_tracking; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.user_events_tracking (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    prt smallint DEFAULT '0'::smallint NOT NULL,
    dst character varying(3) DEFAULT ''::character varying NOT NULL,
    oid character varying(30) DEFAULT ''::character varying NOT NULL,
    carrier character varying(4) DEFAULT ''::character varying NOT NULL,
    tracking character varying(32) NOT NULL,
    shipped_gmt bigint DEFAULT '0'::bigint NOT NULL,
    ack_gmt bigint DEFAULT '0'::bigint NOT NULL,
    due_gmt bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: user_events_tracking_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.user_events_tracking_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: user_events_tracking_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.user_events_tracking_id_seq OWNED BY public.user_events_tracking.id;


--
-- Name: vendor_orderitems; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.vendor_orderitems (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    our_orderid character varying(30) DEFAULT ''::character varying NOT NULL,
    uuid character varying(32) DEFAULT ''::character varying NOT NULL,
    sku character varying(45) DEFAULT ''::character varying NOT NULL,
    stid character varying(100) DEFAULT ''::character varying NOT NULL,
    qty bigint DEFAULT '0'::bigint NOT NULL,
    cost numeric(10,2) DEFAULT 0.00,
    description text,
    status text,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL,
    created_ts timestamp with time zone,
    modified_gmt bigint DEFAULT '0'::bigint NOT NULL,
    modified_ts timestamp with time zone,
    vendor character varying(6) DEFAULT ''::character varying NOT NULL,
    vendor_order_dbid bigint DEFAULT '0'::bigint NOT NULL,
    vendor_sku character varying(25) DEFAULT ''::character varying NOT NULL
);


--
-- Name: vendor_orderitems_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.vendor_orderitems_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: vendor_orderitems_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.vendor_orderitems_id_seq OWNED BY public.vendor_orderitems.id;


--
-- Name: vendor_orders; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.vendor_orders (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    our_orderid character varying(30) DEFAULT ''::character varying NOT NULL,
    our_vendor_po character varying(20) DEFAULT ''::character varying NOT NULL,
    vendor character varying(20) DEFAULT ''::character varying NOT NULL,
    vendor_refid character varying(20) DEFAULT ''::character varying NOT NULL,
    format text DEFAULT ''::text NOT NULL,
    created_ts timestamp with time zone,
    dispatched_ts timestamp with time zone,
    archived_ts timestamp with time zone,
    received_ts timestamp with time zone,
    dispatched_count bigint DEFAULT '0'::bigint,
    status text,
    conf_person character varying(30) DEFAULT ''::character varying NOT NULL,
    conf_email character varying(50) DEFAULT ''::character varying NOT NULL,
    conf_ordertotal numeric(10,2) DEFAULT NULL::numeric,
    conf_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lock_gmt bigint DEFAULT '0'::bigint NOT NULL,
    lock_pid bigint DEFAULT '0'::bigint NOT NULL,
    wait_gmt bigint DEFAULT '0'::bigint NOT NULL,
    total_cost numeric(10,2) DEFAULT 0.00,
    attempts smallint DEFAULT '0'::smallint NOT NULL,
    txlog text
);


--
-- Name: vendor_orders_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.vendor_orders_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: vendor_orders_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.vendor_orders_id_seq OWNED BY public.vendor_orders.id;


--
-- Name: vendors; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.vendors (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    created_ts timestamp with time zone,
    modified_ts timestamp with time zone,
    vendor_code character varying(6) DEFAULT ''::character varying NOT NULL,
    vendor_name character varying(41) DEFAULT ''::character varying NOT NULL,
    qb_reference_id character varying(41) DEFAULT ''::character varying NOT NULL,
    addr1 character varying(41) DEFAULT ''::character varying NOT NULL,
    addr2 character varying(41) DEFAULT ''::character varying NOT NULL,
    city character varying(31) DEFAULT ''::character varying NOT NULL,
    state character varying(21) DEFAULT ''::character varying NOT NULL,
    postalcode character varying(31) DEFAULT ''::character varying NOT NULL,
    phone character varying(21) DEFAULT ''::character varying NOT NULL,
    contact character varying(41) DEFAULT ''::character varying NOT NULL,
    email character varying(100) DEFAULT ''::character varying NOT NULL,
    txlog text
);


--
-- Name: vendors_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.vendors_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: vendors_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.vendors_id_seq OWNED BY public.vendors.id;


--
-- Name: warehouse_zone_locations; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.warehouse_zone_locations (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    warehouse_code character varying(3) DEFAULT ''::character varying NOT NULL,
    zone_code character varying(3) DEFAULT ''::character varying NOT NULL,
    created_ts timestamp with time zone,
    created_by character varying(10) DEFAULT ''::character varying NOT NULL,
    counted_ts timestamp with time zone,
    counted_by character varying(10) DEFAULT ''::character varying NOT NULL,
    change_count bigint DEFAULT '0'::bigint NOT NULL,
    change_ts timestamp with time zone,
    "row" character varying(3) DEFAULT ''::character varying NOT NULL,
    shelf character varying(3) DEFAULT ''::character varying NOT NULL,
    slot character varying(3) DEFAULT ''::character varying NOT NULL,
    accuracy smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: warehouse_zone_locations_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.warehouse_zone_locations_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: warehouse_zone_locations_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.warehouse_zone_locations_id_seq OWNED BY public.warehouse_zone_locations.id;


--
-- Name: warehouse_zones; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.warehouse_zones (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    geo character varying(3) DEFAULT ''::character varying NOT NULL,
    zone character varying(3) DEFAULT ''::character varying NOT NULL,
    zone_title character varying(100) DEFAULT ''::character varying NOT NULL,
    zone_type text,
    zone_preference smallint DEFAULT '0'::smallint NOT NULL,
    created_ts timestamp with time zone,
    created_by character varying(10) DEFAULT ''::character varying NOT NULL,
    yaml text NOT NULL
);


--
-- Name: warehouse_zones_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.warehouse_zones_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: warehouse_zones_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.warehouse_zones_id_seq OWNED BY public.warehouse_zones.id;


--
-- Name: warehouses; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.warehouses (
    id bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    geo character varying(3) DEFAULT ''::character varying NOT NULL,
    warehouse_title character varying(100) DEFAULT ''::character varying NOT NULL,
    warehouse_zip character varying(12) DEFAULT ''::character varying NOT NULL,
    warehouse_city character varying(30) DEFAULT ''::character varying NOT NULL,
    warehouse_state character varying(2) DEFAULT ''::character varying NOT NULL,
    created_ts timestamp with time zone,
    modified_ts timestamp with time zone,
    shipping_latency_in_days smallint DEFAULT '0'::smallint NOT NULL,
    shipping_cutoff_hour_pst smallint DEFAULT '0'::smallint NOT NULL
);


--
-- Name: warehouses_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.warehouses_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: warehouses_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.warehouses_id_seq OWNED BY public.warehouses.id;


--
-- Name: watcher_sellerids; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.watcher_sellerids (
    mid bigint DEFAULT '0'::bigint NOT NULL,
    dst character varying(3) DEFAULT NULL::character varying,
    sellerid character varying(20) DEFAULT ''::character varying,
    sellername character varying(50) DEFAULT ''::character varying NOT NULL
);


--
-- Name: wholesale_schedules; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.wholesale_schedules (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    code character varying(4) DEFAULT ''::character varying NOT NULL,
    created_ts timestamp with time zone,
    "json" text NOT NULL
);


--
-- Name: wholesale_schedules_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.wholesale_schedules_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: wholesale_schedules_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.wholesale_schedules_id_seq OWNED BY public.wholesale_schedules.id;


--
-- Name: wishlist; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.wishlist (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    merchant character varying(20) DEFAULT ''::character varying NOT NULL,
    cid bigint DEFAULT '0'::bigint NOT NULL,
    customer character varying(65) DEFAULT ''::character varying NOT NULL,
    searchkey1 character varying(60) DEFAULT ''::character varying NOT NULL,
    searchkey2 character varying(60) DEFAULT ''::character varying NOT NULL,
    eventname character varying(80) DEFAULT ''::character varying NOT NULL,
    created_gmt bigint DEFAULT '0'::bigint NOT NULL
);


--
-- Name: wishlist_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.wishlist_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: wishlist_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.wishlist_id_seq OWNED BY public.wishlist.id;


--
-- Name: wishlist_items; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.wishlist_items (
    id bigint NOT NULL,
    mid bigint DEFAULT '0'::bigint NOT NULL,
    merchant character varying(20) DEFAULT ''::character varying NOT NULL,
    registryid bigint DEFAULT '0'::bigint NOT NULL,
    stid character varying(60) DEFAULT ''::character varying NOT NULL,
    qty_desired integer DEFAULT 0 NOT NULL,
    qty_purchased integer DEFAULT 0 NOT NULL
);


--
-- Name: wishlist_items_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.wishlist_items_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: wishlist_items_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.wishlist_items_id_seq OWNED BY public.wishlist_items.id;


--
-- Name: zusers; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.zusers (
    mid bigint NOT NULL,
    username character varying(20) DEFAULT ''::character varying NOT NULL,
    password character varying(50) DEFAULT ''::character varying NOT NULL,
    password_changed timestamp with time zone,
    reseller character varying(12) DEFAULT ''::character varying NOT NULL,
    created timestamp with time zone,
    last_login timestamp with time zone,
    logins bigint DEFAULT '0'::bigint NOT NULL,
    cached_flags character varying(255) DEFAULT ''::character varying NOT NULL,
    email character varying(65) DEFAULT ''::character varying NOT NULL,
    phone character varying(20) DEFAULT ''::character varying NOT NULL,
    salesperson character varying(20) DEFAULT ''::character varying NOT NULL,
    tech_contact character varying(10) DEFAULT ''::character varying NOT NULL,
    overduenotify_gmt bigint DEFAULT '0'::bigint NOT NULL,
    ipaddr character varying(16) DEFAULT ''::character varying NOT NULL,
    data text NOT NULL,
    sugarguid character varying(65) DEFAULT ''::character varying NOT NULL,
    bill_day smallint DEFAULT '0'::smallint NOT NULL,
    bill_package character varying(8) DEFAULT ''::character varying NOT NULL,
    bill_provisioned date,
    bill_nextrun date,
    bill_lastexec timestamp with time zone,
    bill_orderdate timestamp with time zone,
    invoice_count smallint DEFAULT '0'::smallint NOT NULL,
    bill_lock_id bigint DEFAULT '0'::bigint NOT NULL,
    bill_lock_gmt bigint DEFAULT '0'::bigint NOT NULL,
    bill_customrates text NOT NULL,
    bill_pricing_revision smallint DEFAULT '0'::smallint NOT NULL,
    bpp_member smallint DEFAULT '0'::smallint NOT NULL,
    bpp_lastcheck_gmt bigint DEFAULT '0'::bigint NOT NULL,
    published_file character varying(45) DEFAULT ''::character varying NOT NULL,
    published_gmt bigint DEFAULT '0'::bigint NOT NULL,
    bpp_review_count integer DEFAULT 0 NOT NULL,
    cluster character varying(10) DEFAULT 'beast'::character varying NOT NULL,
    bs_returndays smallint DEFAULT '0'::smallint NOT NULL,
    tkts_available integer DEFAULT 0 NOT NULL,
    tkts_used integer DEFAULT 0 NOT NULL,
    tkts_lastused_gmt bigint DEFAULT '0'::bigint NOT NULL,
    is_newbie smallint DEFAULT '1'::smallint NOT NULL
);


--
-- Name: zusers_mid_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.zusers_mid_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: zusers_mid_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.zusers_mid_seq OWNED BY public.zusers.mid;


--
-- Name: amazon_order_events id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.amazon_order_events ALTER COLUMN id SET DEFAULT nextval('public.amazon_order_events_id_seq'::regclass);


--
-- Name: amazon_orders id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.amazon_orders ALTER COLUMN id SET DEFAULT nextval('public.amazon_orders_id_seq'::regclass);


--
-- Name: amazon_overrides id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.amazon_overrides ALTER COLUMN id SET DEFAULT nextval('public.amazon_overrides_id_seq'::regclass);


--
-- Name: amazon_reports id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.amazon_reports ALTER COLUMN id SET DEFAULT nextval('public.amazon_reports_id_seq'::regclass);


--
-- Name: amazon_thesaurus id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.amazon_thesaurus ALTER COLUMN id SET DEFAULT nextval('public.amazon_thesaurus_id_seq'::regclass);


--
-- Name: amzpay_order_lookup id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.amzpay_order_lookup ALTER COLUMN id SET DEFAULT nextval('public.amzpay_order_lookup_id_seq'::regclass);


--
-- Name: amzreprice_profiles id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.amzreprice_profiles ALTER COLUMN id SET DEFAULT nextval('public.amzreprice_profiles_id_seq'::regclass);


--
-- Name: batch_jobs id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.batch_jobs ALTER COLUMN id SET DEFAULT nextval('public.batch_jobs_id_seq'::regclass);


--
-- Name: batch_parameters id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.batch_parameters ALTER COLUMN id SET DEFAULT nextval('public.batch_parameters_id_seq'::regclass);


--
-- Name: buycom_dbmaps id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.buycom_dbmaps ALTER COLUMN id SET DEFAULT nextval('public.buycom_dbmaps_id_seq'::regclass);


--
-- Name: buycom_files_processed id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.buycom_files_processed ALTER COLUMN id SET DEFAULT nextval('public.buycom_files_processed_id_seq'::regclass);


--
-- Name: campaign_recipients id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.campaign_recipients ALTER COLUMN id SET DEFAULT nextval('public.campaign_recipients_id_seq'::regclass);


--
-- Name: checkouts id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.checkouts ALTER COLUMN id SET DEFAULT nextval('public.checkouts_id_seq'::regclass);


--
-- Name: customer cid; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer ALTER COLUMN cid SET DEFAULT nextval('public.customer_cid_seq'::regclass);


--
-- Name: customer_addr id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_addr ALTER COLUMN id SET DEFAULT nextval('public.customer_addr_id_seq'::regclass);


--
-- Name: customer_addrs id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_addrs ALTER COLUMN id SET DEFAULT nextval('public.customer_addrs_id_seq'::regclass);


--
-- Name: customer_counter id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_counter ALTER COLUMN id SET DEFAULT nextval('public.customer_counter_id_seq'::regclass);


--
-- Name: customer_lists id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_lists ALTER COLUMN id SET DEFAULT nextval('public.customer_lists_id_seq'::regclass);


--
-- Name: customer_notes id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_notes ALTER COLUMN id SET DEFAULT nextval('public.customer_notes_id_seq'::regclass);


--
-- Name: customer_po_transactions id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_po_transactions ALTER COLUMN id SET DEFAULT nextval('public.customer_po_transactions_id_seq'::regclass);


--
-- Name: customer_returned_item id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_returned_item ALTER COLUMN id SET DEFAULT nextval('public.customer_returned_item_id_seq'::regclass);


--
-- Name: customer_reviews id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_reviews ALTER COLUMN id SET DEFAULT nextval('public.customer_reviews_id_seq'::regclass);


--
-- Name: customer_secure id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_secure ALTER COLUMN id SET DEFAULT nextval('public.customer_secure_id_seq'::regclass);


--
-- Name: customer_wholesale id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_wholesale ALTER COLUMN id SET DEFAULT nextval('public.customer_wholesale_id_seq'::regclass);


--
-- Name: customers cid; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customers ALTER COLUMN cid SET DEFAULT nextval('public.customers_cid_seq'::regclass);


--
-- Name: customers_authenticator id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customers_authenticator ALTER COLUMN id SET DEFAULT nextval('public.customers_authenticator_id_seq'::regclass);


--
-- Name: domain_logs id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.domain_logs ALTER COLUMN id SET DEFAULT nextval('public.domain_logs_id_seq'::regclass);


--
-- Name: domains id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.domains ALTER COLUMN id SET DEFAULT nextval('public.domains_id_seq'::regclass);


--
-- Name: domains_email_alias id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.domains_email_alias ALTER COLUMN id SET DEFAULT nextval('public.domains_email_alias_id_seq'::regclass);


--
-- Name: domains_log id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.domains_log ALTER COLUMN id SET DEFAULT nextval('public.domains_log_id_seq'::regclass);


--
-- Name: domains_parked id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.domains_parked ALTER COLUMN id SET DEFAULT nextval('public.domains_parked_id_seq'::regclass);


--
-- Name: domains_pool id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.domains_pool ALTER COLUMN id SET DEFAULT nextval('public.domains_pool_id_seq'::regclass);


--
-- Name: domains_url_map id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.domains_url_map ALTER COLUMN id SET DEFAULT nextval('public.domains_url_map_id_seq'::regclass);


--
-- Name: ebay_jobs id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ebay_jobs ALTER COLUMN id SET DEFAULT nextval('public.ebay_jobs_id_seq'::regclass);


--
-- Name: ebay_listings id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ebay_listings ALTER COLUMN id SET DEFAULT nextval('public.ebay_listings_id_seq'::regclass);


--
-- Name: ebay_orders id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ebay_orders ALTER COLUMN id SET DEFAULT nextval('public.ebay_orders_id_seq'::regclass);


--
-- Name: ebay_power_queue id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ebay_power_queue ALTER COLUMN id SET DEFAULT nextval('public.ebay_power_queue_id_seq'::regclass);


--
-- Name: ebay_profiles id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ebay_profiles ALTER COLUMN id SET DEFAULT nextval('public.ebay_profiles_id_seq'::regclass);


--
-- Name: ebay_tokens id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ebay_tokens ALTER COLUMN id SET DEFAULT nextval('public.ebay_tokens_id_seq'::regclass);


--
-- Name: email_log id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.email_log ALTER COLUMN id SET DEFAULT nextval('public.email_log_id_seq'::regclass);


--
-- Name: external_items id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.external_items ALTER COLUMN id SET DEFAULT nextval('public.external_items_id_seq'::regclass);


--
-- Name: faq_answers id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.faq_answers ALTER COLUMN id SET DEFAULT nextval('public.faq_answers_id_seq'::regclass);


--
-- Name: faq_topics id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.faq_topics ALTER COLUMN id SET DEFAULT nextval('public.faq_topics_id_seq'::regclass);


--
-- Name: giftcards id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.giftcards ALTER COLUMN id SET DEFAULT nextval('public.giftcards_id_seq'::regclass);


--
-- Name: google_notifications id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.google_notifications ALTER COLUMN id SET DEFAULT nextval('public.google_notifications_id_seq'::regclass);


--
-- Name: google_orders id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.google_orders ALTER COLUMN id SET DEFAULT nextval('public.google_orders_id_seq'::regclass);


--
-- Name: ifolders fid; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ifolders ALTER COLUMN fid SET DEFAULT nextval('public.ifolders_fid_seq'::regclass);


--
-- Name: image_cache id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.image_cache ALTER COLUMN id SET DEFAULT nextval('public.image_cache_id_seq'::regclass);


--
-- Name: images id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.images ALTER COLUMN id SET DEFAULT nextval('public.images_id_seq'::regclass);


--
-- Name: inventory_detail id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.inventory_detail ALTER COLUMN id SET DEFAULT nextval('public.inventory_detail_id_seq'::regclass);


--
-- Name: inventory_log id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.inventory_log ALTER COLUMN id SET DEFAULT nextval('public.inventory_log_id_seq'::regclass);


--
-- Name: inventory_notifications id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.inventory_notifications ALTER COLUMN id SET DEFAULT nextval('public.inventory_notifications_id_seq'::regclass);


--
-- Name: inventory_updates id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.inventory_updates ALTER COLUMN id SET DEFAULT nextval('public.inventory_updates_id_seq'::regclass);


--
-- Name: kpi_grp_lookup id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.kpi_grp_lookup ALTER COLUMN id SET DEFAULT nextval('public.kpi_grp_lookup_id_seq'::regclass);


--
-- Name: kpi_stats id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.kpi_stats ALTER COLUMN id SET DEFAULT nextval('public.kpi_stats_id_seq'::regclass);


--
-- Name: kpi_user_collections id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.kpi_user_collections ALTER COLUMN id SET DEFAULT nextval('public.kpi_user_collections_id_seq'::regclass);


--
-- Name: listing_events id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.listing_events ALTER COLUMN id SET DEFAULT nextval('public.listing_events_id_seq'::regclass);


--
-- Name: lusers uid; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.lusers ALTER COLUMN uid SET DEFAULT nextval('public.lusers_uid_seq'::regclass);


--
-- Name: navcat_memory id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.navcat_memory ALTER COLUMN id SET DEFAULT nextval('public.navcat_memory_id_seq'::regclass);


--
-- Name: navcat_updates id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.navcat_updates ALTER COLUMN id SET DEFAULT nextval('public.navcat_updates_id_seq'::regclass);


--
-- Name: old_supplier_orders id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.old_supplier_orders ALTER COLUMN id SET DEFAULT nextval('public.old_supplier_orders_id_seq'::regclass);


--
-- Name: order_events id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.order_events ALTER COLUMN id SET DEFAULT nextval('public.order_events_id_seq'::regclass);


--
-- Name: order_payment_adjustments id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.order_payment_adjustments ALTER COLUMN id SET DEFAULT nextval('public.order_payment_adjustments_id_seq'::regclass);


--
-- Name: orders id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.orders ALTER COLUMN id SET DEFAULT nextval('public.orders_id_seq'::regclass);


--
-- Name: patch_history id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.patch_history ALTER COLUMN id SET DEFAULT nextval('public.patch_history_id_seq'::regclass);


--
-- Name: private_files id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.private_files ALTER COLUMN id SET DEFAULT nextval('public.private_files_id_seq'::regclass);


--
-- Name: products id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.products ALTER COLUMN id SET DEFAULT nextval('public.products_id_seq'::regclass);


--
-- Name: projects id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.projects ALTER COLUMN id SET DEFAULT nextval('public.projects_id_seq'::regclass);


--
-- Name: reprice_strategies id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reprice_strategies ALTER COLUMN id SET DEFAULT nextval('public.reprice_strategies_id_seq'::regclass);


--
-- Name: rss_feeds id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.rss_feeds ALTER COLUMN id SET DEFAULT nextval('public.rss_feeds_id_seq'::regclass);


--
-- Name: search_catalogs id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.search_catalogs ALTER COLUMN id SET DEFAULT nextval('public.search_catalogs_id_seq'::regclass);


--
-- Name: sears_docs id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sears_docs ALTER COLUMN id SET DEFAULT nextval('public.sears_docs_id_seq'::regclass);


--
-- Name: seo_pages id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.seo_pages ALTER COLUMN id SET DEFAULT nextval('public.seo_pages_id_seq'::regclass);


--
-- Name: sessions id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions ALTER COLUMN id SET DEFAULT nextval('public.sessions_id_seq'::regclass);


--
-- Name: site_emails id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.site_emails ALTER COLUMN id SET DEFAULT nextval('public.site_emails_id_seq'::regclass);


--
-- Name: site_msgs id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.site_msgs ALTER COLUMN id SET DEFAULT nextval('public.site_msgs_id_seq'::regclass);


--
-- Name: site_pages id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.site_pages ALTER COLUMN id SET DEFAULT nextval('public.site_pages_id_seq'::regclass);


--
-- Name: sku_lookup id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sku_lookup ALTER COLUMN id SET DEFAULT nextval('public.sku_lookup_id_seq'::regclass);


--
-- Name: snapshot_sites id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.snapshot_sites ALTER COLUMN id SET DEFAULT nextval('public.snapshot_sites_id_seq'::regclass);


--
-- Name: snapshot_status id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.snapshot_status ALTER COLUMN id SET DEFAULT nextval('public.snapshot_status_id_seq'::regclass);


--
-- Name: ssl_certificates id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ssl_certificates ALTER COLUMN id SET DEFAULT nextval('public.ssl_certificates_id_seq'::regclass);


--
-- Name: stat_listings id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.stat_listings ALTER COLUMN id SET DEFAULT nextval('public.stat_listings_id_seq'::regclass);


--
-- Name: supplier_sessions id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.supplier_sessions ALTER COLUMN id SET DEFAULT nextval('public.supplier_sessions_id_seq'::regclass);


--
-- Name: supplier_subscriptions id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.supplier_subscriptions ALTER COLUMN id SET DEFAULT nextval('public.supplier_subscriptions_id_seq'::regclass);


--
-- Name: suppliers id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.suppliers ALTER COLUMN id SET DEFAULT nextval('public.suppliers_id_seq'::regclass);


--
-- Name: syndication id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication ALTER COLUMN id SET DEFAULT nextval('public.syndication_id_seq'::regclass);


--
-- Name: syndication_jobs id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication_jobs ALTER COLUMN id SET DEFAULT nextval('public.syndication_jobs_id_seq'::regclass);


--
-- Name: syndication_orderitems id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication_orderitems ALTER COLUMN id SET DEFAULT nextval('public.syndication_orderitems_id_seq'::regclass);


--
-- Name: syndication_orders id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication_orders ALTER COLUMN id SET DEFAULT nextval('public.syndication_orders_id_seq'::regclass);


--
-- Name: syndication_pid_errors id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication_pid_errors ALTER COLUMN id SET DEFAULT nextval('public.syndication_pid_errors_id_seq'::regclass);


--
-- Name: syndication_queued_events id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication_queued_events ALTER COLUMN id SET DEFAULT nextval('public.syndication_queued_events_id_seq'::regclass);


--
-- Name: syndication_stash id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication_stash ALTER COLUMN id SET DEFAULT nextval('public.syndication_stash_id_seq'::regclass);


--
-- Name: syndication_summary id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication_summary ALTER COLUMN id SET DEFAULT nextval('public.syndication_summary_id_seq'::regclass);


--
-- Name: ticket_updates id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ticket_updates ALTER COLUMN id SET DEFAULT nextval('public.ticket_updates_id_seq'::regclass);


--
-- Name: tickets id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.tickets ALTER COLUMN id SET DEFAULT nextval('public.tickets_id_seq'::regclass);


--
-- Name: todo id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.todo ALTER COLUMN id SET DEFAULT nextval('public.todo_id_seq'::regclass);


--
-- Name: toxml id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.toxml ALTER COLUMN id SET DEFAULT nextval('public.toxml_id_seq'::regclass);


--
-- Name: toxml_ranks id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.toxml_ranks ALTER COLUMN id SET DEFAULT nextval('public.toxml_ranks_id_seq'::regclass);


--
-- Name: txntest_log id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.txntest_log ALTER COLUMN id SET DEFAULT nextval('public.txntest_log_id_seq'::regclass);


--
-- Name: upic id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.upic ALTER COLUMN id SET DEFAULT nextval('public.upic_id_seq'::regclass);


--
-- Name: user_event_timers id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_event_timers ALTER COLUMN id SET DEFAULT nextval('public.user_event_timers_id_seq'::regclass);


--
-- Name: user_events_future id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_events_future ALTER COLUMN id SET DEFAULT nextval('public.user_events_future_id_seq'::regclass);


--
-- Name: user_events_tracking id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_events_tracking ALTER COLUMN id SET DEFAULT nextval('public.user_events_tracking_id_seq'::regclass);


--
-- Name: vendor_orderitems id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.vendor_orderitems ALTER COLUMN id SET DEFAULT nextval('public.vendor_orderitems_id_seq'::regclass);


--
-- Name: vendor_orders id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.vendor_orders ALTER COLUMN id SET DEFAULT nextval('public.vendor_orders_id_seq'::regclass);


--
-- Name: vendors id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.vendors ALTER COLUMN id SET DEFAULT nextval('public.vendors_id_seq'::regclass);


--
-- Name: warehouse_zone_locations id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.warehouse_zone_locations ALTER COLUMN id SET DEFAULT nextval('public.warehouse_zone_locations_id_seq'::regclass);


--
-- Name: warehouse_zones id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.warehouse_zones ALTER COLUMN id SET DEFAULT nextval('public.warehouse_zones_id_seq'::regclass);


--
-- Name: warehouses id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.warehouses ALTER COLUMN id SET DEFAULT nextval('public.warehouses_id_seq'::regclass);


--
-- Name: wholesale_schedules id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.wholesale_schedules ALTER COLUMN id SET DEFAULT nextval('public.wholesale_schedules_id_seq'::regclass);


--
-- Name: wishlist id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.wishlist ALTER COLUMN id SET DEFAULT nextval('public.wishlist_id_seq'::regclass);


--
-- Name: wishlist_items id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.wishlist_items ALTER COLUMN id SET DEFAULT nextval('public.wishlist_items_id_seq'::regclass);


--
-- Name: zusers mid; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.zusers ALTER COLUMN mid SET DEFAULT nextval('public.zusers_mid_seq'::regclass);


--
-- Name: amazon_orders idx_17377_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.amazon_orders
    ADD CONSTRAINT idx_17377_primary PRIMARY KEY (id);


--
-- Name: amazon_order_events idx_17416_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.amazon_order_events
    ADD CONSTRAINT idx_17416_primary PRIMARY KEY (id);


--
-- Name: amazon_overrides idx_17440_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.amazon_overrides
    ADD CONSTRAINT idx_17440_primary PRIMARY KEY (id);


--
-- Name: amazon_reports idx_17465_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.amazon_reports
    ADD CONSTRAINT idx_17465_primary PRIMARY KEY (id);


--
-- Name: amazon_thesaurus idx_17486_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.amazon_thesaurus
    ADD CONSTRAINT idx_17486_primary PRIMARY KEY (id);


--
-- Name: amzpay_order_lookup idx_17525_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.amzpay_order_lookup
    ADD CONSTRAINT idx_17525_primary PRIMARY KEY (id);


--
-- Name: amzreprice_profiles idx_17550_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.amzreprice_profiles
    ADD CONSTRAINT idx_17550_primary PRIMARY KEY (id);


--
-- Name: batch_jobs idx_17569_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.batch_jobs
    ADD CONSTRAINT idx_17569_primary PRIMARY KEY (id);


--
-- Name: batch_parameters idx_17620_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.batch_parameters
    ADD CONSTRAINT idx_17620_primary PRIMARY KEY (id);


--
-- Name: buycom_dbmaps idx_17662_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.buycom_dbmaps
    ADD CONSTRAINT idx_17662_primary PRIMARY KEY (id);


--
-- Name: buycom_files_processed idx_17681_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.buycom_files_processed
    ADD CONSTRAINT idx_17681_primary PRIMARY KEY (id);


--
-- Name: campaign_recipients idx_17729_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.campaign_recipients
    ADD CONSTRAINT idx_17729_primary PRIMARY KEY (id);


--
-- Name: checkouts idx_17768_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.checkouts
    ADD CONSTRAINT idx_17768_primary PRIMARY KEY (id);


--
-- Name: ciengine_agents idx_17804_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ciengine_agents
    ADD CONSTRAINT idx_17804_primary PRIMARY KEY (mid, agentid);


--
-- Name: customer idx_17861_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer
    ADD CONSTRAINT idx_17861_primary PRIMARY KEY (cid);


--
-- Name: customers idx_17917_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customers
    ADD CONSTRAINT idx_17917_primary PRIMARY KEY (cid);


--
-- Name: customers_authenticator idx_17976_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customers_authenticator
    ADD CONSTRAINT idx_17976_primary PRIMARY KEY (id);


--
-- Name: customer_addr idx_17992_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_addr
    ADD CONSTRAINT idx_17992_primary PRIMARY KEY (id);


--
-- Name: customer_addrs idx_18012_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_addrs
    ADD CONSTRAINT idx_18012_primary PRIMARY KEY (id);


--
-- Name: customer_counter idx_18032_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_counter
    ADD CONSTRAINT idx_18032_primary PRIMARY KEY (id);


--
-- Name: customer_lists idx_18039_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_lists
    ADD CONSTRAINT idx_18039_primary PRIMARY KEY (id);


--
-- Name: customer_notes idx_18061_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_notes
    ADD CONSTRAINT idx_18061_primary PRIMARY KEY (id);


--
-- Name: customer_po_transactions idx_18079_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_po_transactions
    ADD CONSTRAINT idx_18079_primary PRIMARY KEY (id);


--
-- Name: customer_returned_item idx_18104_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_returned_item
    ADD CONSTRAINT idx_18104_primary PRIMARY KEY (id);


--
-- Name: customer_reviews idx_18181_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_reviews
    ADD CONSTRAINT idx_18181_primary PRIMARY KEY (id);


--
-- Name: customer_secure idx_18220_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_secure
    ADD CONSTRAINT idx_18220_primary PRIMARY KEY (id);


--
-- Name: customer_wholesale idx_18247_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.customer_wholesale
    ADD CONSTRAINT idx_18247_primary PRIMARY KEY (id);


--
-- Name: domains idx_18332_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.domains
    ADD CONSTRAINT idx_18332_primary PRIMARY KEY (id);


--
-- Name: domains_email_alias idx_18383_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.domains_email_alias
    ADD CONSTRAINT idx_18383_primary PRIMARY KEY (id);


--
-- Name: domains_log idx_18406_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.domains_log
    ADD CONSTRAINT idx_18406_primary PRIMARY KEY (id);


--
-- Name: domains_parked idx_18422_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.domains_parked
    ADD CONSTRAINT idx_18422_primary PRIMARY KEY (id);


--
-- Name: domains_pool idx_18434_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.domains_pool
    ADD CONSTRAINT idx_18434_primary PRIMARY KEY (id);


--
-- Name: domains_url_map idx_18444_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.domains_url_map
    ADD CONSTRAINT idx_18444_primary PRIMARY KEY (id);


--
-- Name: domain_logs idx_18475_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.domain_logs
    ADD CONSTRAINT idx_18475_primary PRIMARY KEY (id);


--
-- Name: ebay_jobs idx_18524_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ebay_jobs
    ADD CONSTRAINT idx_18524_primary PRIMARY KEY (id);


--
-- Name: ebay_listings idx_18550_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ebay_listings
    ADD CONSTRAINT idx_18550_primary PRIMARY KEY (id);


--
-- Name: ebay_orders idx_18653_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ebay_orders
    ADD CONSTRAINT idx_18653_primary PRIMARY KEY (id);


--
-- Name: ebay_power_queue idx_18681_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ebay_power_queue
    ADD CONSTRAINT idx_18681_primary PRIMARY KEY (id);


--
-- Name: ebay_profiles idx_18731_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ebay_profiles
    ADD CONSTRAINT idx_18731_primary PRIMARY KEY (id);


--
-- Name: ebay_tokens idx_18752_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ebay_tokens
    ADD CONSTRAINT idx_18752_primary PRIMARY KEY (id);


--
-- Name: email_log idx_18929_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.email_log
    ADD CONSTRAINT idx_18929_primary PRIMARY KEY (id);


--
-- Name: external_items idx_18954_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.external_items
    ADD CONSTRAINT idx_18954_primary PRIMARY KEY (id);


--
-- Name: faq_answers idx_19016_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.faq_answers
    ADD CONSTRAINT idx_19016_primary PRIMARY KEY (id);


--
-- Name: faq_topics idx_19041_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.faq_topics
    ADD CONSTRAINT idx_19041_primary PRIMARY KEY (id);


--
-- Name: giftcards idx_19057_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.giftcards
    ADD CONSTRAINT idx_19057_primary PRIMARY KEY (id);


--
-- Name: google_notifications idx_19116_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.google_notifications
    ADD CONSTRAINT idx_19116_primary PRIMARY KEY (id);


--
-- Name: google_orders idx_19142_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.google_orders
    ADD CONSTRAINT idx_19142_primary PRIMARY KEY (id);


--
-- Name: ifolders idx_19167_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ifolders
    ADD CONSTRAINT idx_19167_primary PRIMARY KEY (fid);


--
-- Name: images idx_19189_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.images
    ADD CONSTRAINT idx_19189_primary PRIMARY KEY (id);


--
-- Name: image_cache idx_19219_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.image_cache
    ADD CONSTRAINT idx_19219_primary PRIMARY KEY (id);


--
-- Name: inventory_detail idx_19231_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.inventory_detail
    ADD CONSTRAINT idx_19231_primary PRIMARY KEY (id);


--
-- Name: inventory_log idx_19298_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.inventory_log
    ADD CONSTRAINT idx_19298_primary PRIMARY KEY (id);


--
-- Name: inventory_notifications idx_19321_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.inventory_notifications
    ADD CONSTRAINT idx_19321_primary PRIMARY KEY (id);


--
-- Name: inventory_updates idx_19349_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.inventory_updates
    ADD CONSTRAINT idx_19349_primary PRIMARY KEY (id);


--
-- Name: kpi_grp_lookup idx_19378_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.kpi_grp_lookup
    ADD CONSTRAINT idx_19378_primary PRIMARY KEY (id);


--
-- Name: kpi_stats idx_19392_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.kpi_stats
    ADD CONSTRAINT idx_19392_primary PRIMARY KEY (id);


--
-- Name: kpi_user_collections idx_19410_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.kpi_user_collections
    ADD CONSTRAINT idx_19410_primary PRIMARY KEY (id);


--
-- Name: listing_events idx_19461_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.listing_events
    ADD CONSTRAINT idx_19461_primary PRIMARY KEY (id);


--
-- Name: lusers idx_19511_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.lusers
    ADD CONSTRAINT idx_19511_primary PRIMARY KEY (uid);


--
-- Name: navcat_memory idx_19582_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.navcat_memory
    ADD CONSTRAINT idx_19582_primary PRIMARY KEY (id);


--
-- Name: navcat_updates idx_19598_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.navcat_updates
    ADD CONSTRAINT idx_19598_primary PRIMARY KEY (id);


--
-- Name: old_supplier_orders idx_19669_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.old_supplier_orders
    ADD CONSTRAINT idx_19669_primary PRIMARY KEY (id);


--
-- Name: orders idx_19714_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.orders
    ADD CONSTRAINT idx_19714_primary PRIMARY KEY (id);


--
-- Name: order_events idx_19797_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.order_events
    ADD CONSTRAINT idx_19797_primary PRIMARY KEY (id);


--
-- Name: order_payment_adjustments idx_19821_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.order_payment_adjustments
    ADD CONSTRAINT idx_19821_primary PRIMARY KEY (id);


--
-- Name: patch_history idx_19861_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.patch_history
    ADD CONSTRAINT idx_19861_primary PRIMARY KEY (id);


--
-- Name: private_files idx_19878_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.private_files
    ADD CONSTRAINT idx_19878_primary PRIMARY KEY (id);


--
-- Name: products idx_19913_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.products
    ADD CONSTRAINT idx_19913_primary PRIMARY KEY (id);


--
-- Name: projects idx_19979_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.projects
    ADD CONSTRAINT idx_19979_primary PRIMARY KEY (id);


--
-- Name: reprice_strategies idx_20016_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reprice_strategies
    ADD CONSTRAINT idx_20016_primary PRIMARY KEY (id);


--
-- Name: rss_feeds idx_20046_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.rss_feeds
    ADD CONSTRAINT idx_20046_primary PRIMARY KEY (id);


--
-- Name: search_catalogs idx_20111_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.search_catalogs
    ADD CONSTRAINT idx_20111_primary PRIMARY KEY (id);


--
-- Name: sears_docs idx_20146_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sears_docs
    ADD CONSTRAINT idx_20146_primary PRIMARY KEY (id);


--
-- Name: seo_pages idx_20163_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.seo_pages
    ADD CONSTRAINT idx_20163_primary PRIMARY KEY (id);


--
-- Name: sessions idx_20191_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions
    ADD CONSTRAINT idx_20191_primary PRIMARY KEY (id);


--
-- Name: site_emails idx_20225_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.site_emails
    ADD CONSTRAINT idx_20225_primary PRIMARY KEY (id);


--
-- Name: site_msgs idx_20251_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.site_msgs
    ADD CONSTRAINT idx_20251_primary PRIMARY KEY (id);


--
-- Name: site_pages idx_20276_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.site_pages
    ADD CONSTRAINT idx_20276_primary PRIMARY KEY (id);


--
-- Name: sku_lookup idx_20301_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sku_lookup
    ADD CONSTRAINT idx_20301_primary PRIMARY KEY (id);


--
-- Name: snapshot_sites idx_20387_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.snapshot_sites
    ADD CONSTRAINT idx_20387_primary PRIMARY KEY (id);


--
-- Name: snapshot_status idx_20403_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.snapshot_status
    ADD CONSTRAINT idx_20403_primary PRIMARY KEY (id);


--
-- Name: ssl_certificates idx_20421_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ssl_certificates
    ADD CONSTRAINT idx_20421_primary PRIMARY KEY (id);


--
-- Name: stat_listings idx_20441_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.stat_listings
    ADD CONSTRAINT idx_20441_primary PRIMARY KEY (id);


--
-- Name: suppliers idx_20483_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.suppliers
    ADD CONSTRAINT idx_20483_primary PRIMARY KEY (id);


--
-- Name: supplier_inventory idx_20526_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.supplier_inventory
    ADD CONSTRAINT idx_20526_primary PRIMARY KEY (id);


--
-- Name: supplier_sessions idx_20545_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.supplier_sessions
    ADD CONSTRAINT idx_20545_primary PRIMARY KEY (id);


--
-- Name: supplier_subscriptions idx_20563_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.supplier_subscriptions
    ADD CONSTRAINT idx_20563_primary PRIMARY KEY (id);


--
-- Name: syndication idx_20622_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication
    ADD CONSTRAINT idx_20622_primary PRIMARY KEY (id);


--
-- Name: syndication_jobs idx_20763_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication_jobs
    ADD CONSTRAINT idx_20763_primary PRIMARY KEY (id);


--
-- Name: syndication_orderitems idx_20790_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication_orderitems
    ADD CONSTRAINT idx_20790_primary PRIMARY KEY (id);


--
-- Name: syndication_orders idx_20812_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication_orders
    ADD CONSTRAINT idx_20812_primary PRIMARY KEY (id);


--
-- Name: syndication_pid_errors idx_20830_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication_pid_errors
    ADD CONSTRAINT idx_20830_primary PRIMARY KEY (id);


--
-- Name: syndication_queued_events idx_20862_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication_queued_events
    ADD CONSTRAINT idx_20862_primary PRIMARY KEY (id);


--
-- Name: syndication_stash idx_20886_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication_stash
    ADD CONSTRAINT idx_20886_primary PRIMARY KEY (id);


--
-- Name: syndication_summary idx_20906_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.syndication_summary
    ADD CONSTRAINT idx_20906_primary PRIMARY KEY (id);


--
-- Name: templates idx_20938_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.templates
    ADD CONSTRAINT idx_20938_primary PRIMARY KEY (mid, templatetype, subdir);


--
-- Name: tickets idx_20960_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.tickets
    ADD CONSTRAINT idx_20960_primary PRIMARY KEY (id);


--
-- Name: ticket_updates idx_21011_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ticket_updates
    ADD CONSTRAINT idx_21011_primary PRIMARY KEY (id);


--
-- Name: todo idx_21031_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.todo
    ADD CONSTRAINT idx_21031_primary PRIMARY KEY (id);


--
-- Name: toxml idx_21071_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.toxml
    ADD CONSTRAINT idx_21071_primary PRIMARY KEY (id);


--
-- Name: toxml_ranks idx_21116_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.toxml_ranks
    ADD CONSTRAINT idx_21116_primary PRIMARY KEY (id);


--
-- Name: txntest_log idx_21136_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.txntest_log
    ADD CONSTRAINT idx_21136_primary PRIMARY KEY (id);


--
-- Name: upic idx_21162_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.upic
    ADD CONSTRAINT idx_21162_primary PRIMARY KEY (id);


--
-- Name: user_events_future idx_21184_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_events_future
    ADD CONSTRAINT idx_21184_primary PRIMARY KEY (id);


--
-- Name: user_events_tracking idx_21216_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_events_tracking
    ADD CONSTRAINT idx_21216_primary PRIMARY KEY (id);


--
-- Name: user_event_timers idx_21239_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_event_timers
    ADD CONSTRAINT idx_21239_primary PRIMARY KEY (id);


--
-- Name: vendors idx_21269_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.vendors
    ADD CONSTRAINT idx_21269_primary PRIMARY KEY (id);


--
-- Name: vendor_orderitems idx_21303_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.vendor_orderitems
    ADD CONSTRAINT idx_21303_primary PRIMARY KEY (id);


--
-- Name: vendor_orders idx_21336_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.vendor_orders
    ADD CONSTRAINT idx_21336_primary PRIMARY KEY (id);


--
-- Name: warehouses idx_21375_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.warehouses
    ADD CONSTRAINT idx_21375_primary PRIMARY KEY (id);


--
-- Name: warehouse_zones idx_21399_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.warehouse_zones
    ADD CONSTRAINT idx_21399_primary PRIMARY KEY (id);


--
-- Name: warehouse_zone_locations idx_21422_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.warehouse_zone_locations
    ADD CONSTRAINT idx_21422_primary PRIMARY KEY (id);


--
-- Name: wholesale_schedules idx_21459_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.wholesale_schedules
    ADD CONSTRAINT idx_21459_primary PRIMARY KEY (id);


--
-- Name: wishlist idx_21472_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.wishlist
    ADD CONSTRAINT idx_21472_primary PRIMARY KEY (id);


--
-- Name: wishlist_items idx_21494_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.wishlist_items
    ADD CONSTRAINT idx_21494_primary PRIMARY KEY (id);


--
-- Name: zusers idx_21512_primary; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.zusers
    ADD CONSTRAINT idx_21512_primary PRIMARY KEY (mid);


--
-- Name: idx_17337_docid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17337_docid ON public.amazon_docs USING btree (docid);


--
-- Name: idx_17337_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17337_mid ON public.amazon_docs USING btree (mid, retrieved_gmt);


--
-- Name: idx_17361_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17361_mid ON public.amazon_document_contents USING btree (mid, docid, msgid);


--
-- Name: idx_17377_amz_orderid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17377_amz_orderid ON public.amazon_orders USING btree (amazon_orderid);


--
-- Name: idx_17377_fulfillment_ack_processed_gmt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17377_fulfillment_ack_processed_gmt ON public.amazon_orders USING btree (fulfillment_ack_processed_gmt, fulfillment_ack_requested_gmt);


--
-- Name: idx_17377_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17377_mid ON public.amazon_orders USING btree (mid, prt, our_orderid);


--
-- Name: idx_17377_mid_prt_docid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17377_mid_prt_docid ON public.amazon_orders USING btree (mid, prt, docid);


--
-- Name: idx_17377_neworder_ack_processed_gmt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17377_neworder_ack_processed_gmt ON public.amazon_orders USING btree (neworder_ack_processed_gmt);


--
-- Name: idx_17416_lock_gmt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17416_lock_gmt ON public.amazon_order_events USING btree (lock_gmt);


--
-- Name: idx_17416_processed_gmt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17416_processed_gmt ON public.amazon_order_events USING btree (processed_gmt);


--
-- Name: idx_17440_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17440_mid ON public.amazon_overrides USING btree (mid, prt, pid, locale);


--
-- Name: idx_17465_docid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17465_docid ON public.amazon_reports USING btree (mid, docid);


--
-- Name: idx_17486_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17486_mid ON public.amazon_thesaurus USING btree (mid, name);


--
-- Name: idx_17486_midguid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17486_midguid ON public.amazon_thesaurus USING btree (mid, guid);


--
-- Name: idx_17486_midname; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17486_midname ON public.amazon_thesaurus USING btree (mid, name);


--
-- Name: idx_17525_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17525_mid ON public.amzpay_order_lookup USING btree (mid, cartid);


--
-- Name: idx_17525_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17525_mid_2 ON public.amzpay_order_lookup USING btree (mid, amz_payid);


--
-- Name: idx_17550_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17550_mid ON public.amzreprice_profiles USING btree (mid, code);


--
-- Name: idx_17569_in_cs; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17569_in_cs ON public.batch_jobs USING btree (created_ts, status);


--
-- Name: idx_17569_in_mbf; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17569_in_mbf ON public.batch_jobs USING btree (mid, batch_exec, end_ts);


--
-- Name: idx_17569_un_ug; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17569_un_ug ON public.batch_jobs USING btree (username, guid);


--
-- Name: idx_17620_in_midluser; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17620_in_midluser ON public.batch_parameters USING btree (mid, luser);


--
-- Name: idx_17620_in_miduuid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17620_in_miduuid ON public.batch_parameters USING btree (mid, uuid);


--
-- Name: idx_17645_maccheese; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17645_maccheese ON public.blast_macros USING btree (mid, prt, macroid);


--
-- Name: idx_17662_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17662_mid ON public.buycom_dbmaps USING btree (mid, mapid);


--
-- Name: idx_17681_created; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17681_created ON public.buycom_files_processed USING btree (created);


--
-- Name: idx_17681_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17681_mid ON public.buycom_files_processed USING btree (mid, filename);


--
-- Name: idx_17690_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17690_mid ON public.campaigns USING btree (mid, campaignid);


--
-- Name: idx_17729_cpg; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17729_cpg ON public.campaign_recipients USING btree (cpg, cid, mid);


--
-- Name: idx_17729_created_gmt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17729_created_gmt ON public.campaign_recipients USING btree (created_gmt, sent_gmt);


--
-- Name: idx_17729_locked_gmt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17729_locked_gmt ON public.campaign_recipients USING btree (locked_gmt);


--
-- Name: idx_17729_locked_pid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17729_locked_pid ON public.campaign_recipients USING btree (locked_pid, locked_gmt);


--
-- Name: idx_17768_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17768_mid ON public.checkouts USING btree (mid, sdomain, handled_gmt);


--
-- Name: idx_17824_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17824_mid ON public.crm_setup USING btree (mid, prt);


--
-- Name: idx_17851_currency; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17851_currency ON public.currencies USING btree (currency);


--
-- Name: idx_17861_cid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17861_cid ON public.customer USING btree (mid, cid);


--
-- Name: idx_17861_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17861_mid ON public.customer USING btree (mid, prt, email);


--
-- Name: idx_17861_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17861_mid_2 ON public.customer USING btree (mid, modified_gmt);


--
-- Name: idx_17917_cid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17917_cid ON public.customers USING btree (mid, cid);


--
-- Name: idx_17917_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17917_mid ON public.customers USING btree (mid, prt, email);


--
-- Name: idx_17917_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_17917_mid_2 ON public.customers USING btree (mid, modified_gmt);


--
-- Name: idx_17976_un1; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17976_un1 ON public.customers_authenticator USING btree (mid, prt, cid, src);


--
-- Name: idx_17976_un2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17976_un2 ON public.customers_authenticator USING btree (mid, prt, src, authkey);


--
-- Name: idx_17992_parent; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_17992_parent ON public.customer_addr USING btree (parent, mid, type, code);


--
-- Name: idx_18012_parent; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18012_parent ON public.customer_addrs USING btree (parent, mid, type, code);


--
-- Name: idx_18039_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18039_mid ON public.customer_lists USING btree (mid, cid, listid, sku);


--
-- Name: idx_18061_created_gmt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18061_created_gmt ON public.customer_notes USING btree (created_gmt);


--
-- Name: idx_18061_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18061_mid ON public.customer_notes USING btree (mid, cid);


--
-- Name: idx_18079_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18079_mid ON public.customer_po_transactions USING btree (mid, cid, created_gmt);


--
-- Name: idx_18104_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18104_mid ON public.customer_returned_item USING btree (mid, orderid, stid, stid_serial);


--
-- Name: idx_18104_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18104_mid_2 ON public.customer_returned_item USING btree (mid, tktcode);


--
-- Name: idx_18104_mid_3; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18104_mid_3 ON public.customer_returned_item USING btree (mid, closed_ts, stage);


--
-- Name: idx_18181_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18181_mid ON public.customer_reviews USING btree (mid, pid, approved_gmt);


--
-- Name: idx_18220_in_expires; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18220_in_expires ON public.customer_secure USING btree (expires);


--
-- Name: idx_18220_uni_midcidid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18220_uni_midcidid ON public.customer_secure USING btree (mid, cid, id);


--
-- Name: idx_18247_in_contact; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18247_in_contact ON public.customer_wholesale USING btree (mid, prt, billing_contact);


--
-- Name: idx_18247_in_domain; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18247_in_domain ON public.customer_wholesale USING btree (mid, prt, domain);


--
-- Name: idx_18247_in_email; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18247_in_email ON public.customer_wholesale USING btree (mid, prt, email);


--
-- Name: idx_18247_in_phone; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18247_in_phone ON public.customer_wholesale USING btree (mid, prt, phone);


--
-- Name: idx_18247_midcid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18247_midcid ON public.customer_wholesale USING btree (mid, cid);


--
-- Name: idx_18315_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18315_mid ON public.devices USING btree (mid, deviceid);


--
-- Name: idx_18332_domain; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18332_domain ON public.domains USING btree (domain);


--
-- Name: idx_18332_id; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18332_id ON public.domains USING btree (id);


--
-- Name: idx_18332_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18332_mid ON public.domains USING btree (mid);


--
-- Name: idx_18332_username; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18332_username ON public.domains USING btree (username);


--
-- Name: idx_18383_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18383_mid ON public.domains_email_alias USING btree (mid, domain, alias);


--
-- Name: idx_18406_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18406_mid ON public.domains_log USING btree (mid, domain, created_gmt);


--
-- Name: idx_18422_domain; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18422_domain ON public.domains_parked USING btree (domain);


--
-- Name: idx_18434_domain; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18434_domain ON public.domains_pool USING btree (domain);


--
-- Name: idx_18434_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18434_mid ON public.domains_pool USING btree (mid);


--
-- Name: idx_18444_path; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18444_path ON public.domains_url_map USING btree (mid, domain, path);


--
-- Name: idx_18459_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18459_mid ON public.domain_hosts USING btree (mid, domainname, hostname);


--
-- Name: idx_18475_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18475_mid ON public.domain_logs USING btree (mid, domain, created_ts);


--
-- Name: idx_18493_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18493_mid ON public.dss_competitors USING btree (mid, mkt, mktid);


--
-- Name: idx_18493_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18493_mid_2 ON public.dss_competitors USING btree (mid, mkt, mktname);


--
-- Name: idx_18506_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18506_mid ON public.ebaystore_categories USING btree (mid, eias, catnum);


--
-- Name: idx_18524_uni_midprtjobid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18524_uni_midprtjobid ON public.ebay_jobs USING btree (mid, prt, job_id);


--
-- Name: idx_18550_channel; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18550_channel ON public.ebay_listings USING btree (channel);


--
-- Name: idx_18550_dispatchid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18550_dispatchid ON public.ebay_listings USING btree (dispatchid);


--
-- Name: idx_18550_ebay_id; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18550_ebay_id ON public.ebay_listings USING btree (ebay_id);


--
-- Name: idx_18550_launched_gmt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18550_launched_gmt ON public.ebay_listings USING btree (launched_gmt);


--
-- Name: idx_18550_lock_pid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18550_lock_pid ON public.ebay_listings USING btree (lock_pid);


--
-- Name: idx_18550_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18550_mid ON public.ebay_listings USING btree (mid, channel);


--
-- Name: idx_18550_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18550_mid_2 ON public.ebay_listings USING btree (mid, ends_gmt, product);


--
-- Name: idx_18550_mid_3; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18550_mid_3 ON public.ebay_listings USING btree (mid, product, ends_gmt);


--
-- Name: idx_18653_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18653_mid ON public.ebay_orders USING btree (mid, ebay_orderid);


--
-- Name: idx_18681_dirty; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18681_dirty ON public.ebay_power_queue USING btree (dirty);


--
-- Name: idx_18681_expires; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18681_expires ON public.ebay_power_queue USING btree (expires_ts);


--
-- Name: idx_18681_in_status; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18681_in_status ON public.ebay_power_queue USING btree (status, mid);


--
-- Name: idx_18681_locked; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18681_locked ON public.ebay_power_queue USING btree (locked);


--
-- Name: idx_18681_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18681_mid ON public.ebay_power_queue USING btree (mid, product);


--
-- Name: idx_18731_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18731_mid ON public.ebay_profiles USING btree (mid, prt, code);


--
-- Name: idx_18731_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18731_mid_2 ON public.ebay_profiles USING btree (mid, code);


--
-- Name: idx_18752_merchant; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18752_merchant ON public.ebay_tokens USING btree (username, prt);


--
-- Name: idx_18752_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18752_mid ON public.ebay_tokens USING btree (mid, ebay_username);


--
-- Name: idx_18852_merchant; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18852_merchant ON public.ebay_user_categories USING btree (merchant, created_gmt);


--
-- Name: idx_18852_merchant_2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18852_merchant_2 ON public.ebay_user_categories USING btree (merchant, category);


--
-- Name: idx_18862_channel; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18862_channel ON public.ebay_winners USING btree (channel);


--
-- Name: idx_18862_claim; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18862_claim ON public.ebay_winners USING btree (claim, mid);


--
-- Name: idx_18862_ebay_id; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18862_ebay_id ON public.ebay_winners USING btree (ebay_id, email, transaction);


--
-- Name: idx_18862_ebay_id2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18862_ebay_id2 ON public.ebay_winners USING btree (ebay_id, ebay_user, transaction);


--
-- Name: idx_18862_feedback_dirty; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18862_feedback_dirty ON public.ebay_winners USING btree (feedback_dirty);


--
-- Name: idx_18862_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18862_mid ON public.ebay_winners USING btree (mid, profile);


--
-- Name: idx_18913_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18913_mid ON public.email_abusers USING btree (mid, ipaddress);


--
-- Name: idx_18929_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18929_mid ON public.email_log USING btree (mid, email);


--
-- Name: idx_18944_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18944_mid ON public.event_recovery_txns USING btree (mid, class, action, guid);


--
-- Name: idx_18954_in_synced; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18954_in_synced ON public.external_items USING btree (mid, synced_gmt);


--
-- Name: idx_18954_mid_3; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18954_mid_3 ON public.external_items USING btree (mid, channel);


--
-- Name: idx_18954_mid_4; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18954_mid_4 ON public.external_items USING btree (mid, buyer_email);


--
-- Name: idx_18954_mid_5; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18954_mid_5 ON public.external_items USING btree (mid, stage);


--
-- Name: idx_18954_mid_6; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18954_mid_6 ON public.external_items USING btree (mid, sku);


--
-- Name: idx_18954_mid_7; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18954_mid_7 ON public.external_items USING btree (mid, buyer_userid);


--
-- Name: idx_18954_midmktid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18954_midmktid ON public.external_items USING btree (mid, mkt_listingid);


--
-- Name: idx_18954_p; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_18954_p ON public.external_items USING btree (mkt, stage);


--
-- Name: idx_18954_refx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_18954_refx ON public.external_items USING btree (mid, buyer_email, mkt_listingid, sku, ref);


--
-- Name: idx_19016_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19016_mid ON public.faq_answers USING btree (mid);


--
-- Name: idx_19041_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19041_mid ON public.faq_topics USING btree (mid);


--
-- Name: idx_19057_guid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19057_guid ON public.giftcards USING btree (mid, src_guid);


--
-- Name: idx_19057_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19057_mid ON public.giftcards USING btree (mid, code);


--
-- Name: idx_19098_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19098_mid ON public.giftcards_log USING btree (mid, gcid, txncnt);


--
-- Name: idx_19116_google_serial; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19116_google_serial ON public.google_notifications USING btree (google_serial);


--
-- Name: idx_19116_processed_gmt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19116_processed_gmt ON public.google_notifications USING btree (processed_gmt);


--
-- Name: idx_19116_processed_gmt_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19116_processed_gmt_2 ON public.google_notifications USING btree (processed_gmt, lock_gmt, lock_pid);


--
-- Name: idx_19142_google_orderid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19142_google_orderid ON public.google_orders USING btree (google_orderid);


--
-- Name: idx_19155_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19155_mid ON public.guid_registry USING btree (mid, guidtype, guid);


--
-- Name: idx_19167_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19167_mid ON public.ifolders USING btree (mid, fname);


--
-- Name: idx_19167_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19167_mid_2 ON public.ifolders USING btree (mid, parentfid, fname);


--
-- Name: idx_19189_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19189_mid ON public.images USING btree (mid, ts);


--
-- Name: idx_19189_mid_3; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19189_mid_3 ON public.images USING btree (mid, fid, imgname);


--
-- Name: idx_19231_in_midmod; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19231_in_midmod ON public.inventory_detail USING btree (mid, modified_ts);


--
-- Name: idx_19231_in_midpid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19231_in_midpid ON public.inventory_detail USING btree (mid, pid);


--
-- Name: idx_19231_in_midsup; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19231_in_midsup ON public.inventory_detail USING btree (mid, supplier_id, sku);


--
-- Name: idx_19231_in_midwms; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19231_in_midwms ON public.inventory_detail USING btree (mid, wms_zone);


--
-- Name: idx_19231_in_mkt; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19231_in_mkt ON public.inventory_detail USING btree (mid, market_dst, market_refid);


--
-- Name: idx_19231_in_uuid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19231_in_uuid ON public.inventory_detail USING btree (mid, sku, uuid);


--
-- Name: idx_19231_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19231_mid ON public.inventory_detail USING btree (mid, vendor_status);


--
-- Name: idx_19231_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19231_mid_2 ON public.inventory_detail USING btree (mid, container);


--
-- Name: idx_19231_mid_3; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19231_mid_3 ON public.inventory_detail USING btree (mid, our_orderid);


--
-- Name: idx_19231_mid_vendor_orderid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19231_mid_vendor_orderid ON public.inventory_detail USING btree (mid, vendor, vendor_order_dbid);


--
-- Name: idx_19290_uer; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19290_uer ON public.inventory_locks USING btree (username);


--
-- Name: idx_19298_pid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19298_pid ON public.inventory_log USING btree (mid, pid, ts);


--
-- Name: idx_19321_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19321_mid ON public.inventory_notifications USING btree (mid, product);


--
-- Name: idx_19321_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19321_mid_2 ON public.inventory_notifications USING btree (mid, cid);


--
-- Name: idx_19349_username; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19349_username ON public.inventory_updates USING btree (username, sku);


--
-- Name: idx_19369_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19369_mid ON public.kpi_grp_counter USING btree (mid, grptype);


--
-- Name: idx_19378_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19378_mid ON public.kpi_grp_lookup USING btree (mid, grp);


--
-- Name: idx_19392_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19392_mid ON public.kpi_stats USING btree (mid, dt, grp);


--
-- Name: idx_19410_in_miduuid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19410_in_miduuid ON public.kpi_user_collections USING btree (mid, uuid);


--
-- Name: idx_19410_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19410_mid ON public.kpi_user_collections USING btree (mid);


--
-- Name: idx_19431_miduuid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19431_miduuid ON public.kpi_user_graphs USING btree (mid, uuid);


--
-- Name: idx_19461_in_not_processed_gmt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19461_in_not_processed_gmt ON public.listing_events USING btree (processed_gmt, launch_gmt);


--
-- Name: idx_19461_in_powerlister; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19461_in_powerlister ON public.listing_events USING btree (request_batchid, request_app, processed_gmt);


--
-- Name: idx_19461_in_powerlister2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19461_in_powerlister2 ON public.listing_events USING btree (request_batchid);


--
-- Name: idx_19461_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19461_mid ON public.listing_events USING btree (mid, product);


--
-- Name: idx_19461_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19461_mid_2 ON public.listing_events USING btree (mid, request_batchid, request_app, request_app_uuid);


--
-- Name: idx_19511_merchant; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19511_merchant ON public.lusers USING btree (username, luser);


--
-- Name: idx_19511_merchant_2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19511_merchant_2 ON public.lusers USING btree (username, luser);


--
-- Name: idx_19511_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19511_mid ON public.lusers USING btree (mid, luser);


--
-- Name: idx_19511_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19511_mid_2 ON public.lusers USING btree (mid, dt_cuid);


--
-- Name: idx_19565_id; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19565_id ON public.nagios_status USING btree (id);


--
-- Name: idx_19570_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19570_mid ON public.navcat_blobs USING btree (mid, id);


--
-- Name: idx_19582_pid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19582_pid ON public.navcat_memory USING btree (pid, created_gmt);


--
-- Name: idx_19598_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19598_mid ON public.navcat_updates USING btree (mid, path);


--
-- Name: idx_19621_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19621_mid_2 ON public.newsletters USING btree (mid, prt, id);


--
-- Name: idx_19646_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19646_mid ON public.oauth_sessions USING btree (mid, authtoken);


--
-- Name: idx_19669_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19669_mid_2 ON public.old_supplier_orders USING btree (mid, orderid);


--
-- Name: idx_19669_srcmid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19669_srcmid ON public.old_supplier_orders USING btree (mid, suppliercode, supplieroid);


--
-- Name: idx_19669_unq_order; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19669_unq_order ON public.old_supplier_orders USING btree (mid, orderid, suppliercode);


--
-- Name: idx_19714_in_bill_email; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19714_in_bill_email ON public.orders USING btree (mid, order_bill_email);


--
-- Name: idx_19714_in_created; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19714_in_created ON public.orders USING btree (mid, created_gmt);


--
-- Name: idx_19714_in_customer; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19714_in_customer ON public.orders USING btree (mid, customer);


--
-- Name: idx_19714_in_erefid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19714_in_erefid ON public.orders USING btree (mid, order_erefid);


--
-- Name: idx_19714_in_orderid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19714_in_orderid ON public.orders USING btree (mid, orderid);


--
-- Name: idx_19714_in_paidship; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19714_in_paidship ON public.orders USING btree (mid, paid_gmt, shipped_gmt);


--
-- Name: idx_19714_in_pool; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19714_in_pool ON public.orders USING btree (mid, pool);


--
-- Name: idx_19714_in_synced; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19714_in_synced ON public.orders USING btree (mid, synced_gmt);


--
-- Name: idx_19714_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19714_mid ON public.orders USING btree (mid, created_gmt);


--
-- Name: idx_19714_uni_midcartid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19714_uni_midcartid ON public.orders USING btree (mid, cartid);


--
-- Name: idx_19786_merchant; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19786_merchant ON public.order_counters USING btree (merchant);


--
-- Name: idx_19786_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19786_mid ON public.order_counters USING btree (mid);


--
-- Name: idx_19797_lock_gmt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19797_lock_gmt ON public.order_events USING btree (lock_gmt, lock_id);


--
-- Name: idx_19821_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19821_mid ON public.order_payment_adjustments USING btree (mid, orderid, uuid);


--
-- Name: idx_19821_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19821_mid_2 ON public.order_payment_adjustments USING btree (mid, prt, created_gmt);


--
-- Name: idx_19845_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19845_mid ON public.order_ship_notifications USING btree (mid, prt, oid);


--
-- Name: idx_19845_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19845_mid_2 ON public.order_ship_notifications USING btree (mid, mkt, transmit_ts);


--
-- Name: idx_19861_patch_id; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19861_patch_id ON public.patch_history USING btree (patch_id);


--
-- Name: idx_19878_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19878_mid ON public.private_files USING btree (mid, filename);


--
-- Name: idx_19878_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19878_mid_2 ON public.private_files USING btree (mid, guid, filetype);


--
-- Name: idx_19878_mid_3; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19878_mid_3 ON public.private_files USING btree (mid, filetype);


--
-- Name: idx_19878_mid_4; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19878_mid_4 ON public.private_files USING btree (mid, expires);


--
-- Name: idx_19901_ebay_id; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19901_ebay_id ON public.processing USING btree (ebay_id);


--
-- Name: idx_19913_mid_supplierid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19913_mid_supplierid ON public.products USING btree (mid, supplier_id);


--
-- Name: idx_19913_midprod; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19913_midprod ON public.products USING btree (mid, product);


--
-- Name: idx_19913_midts; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19913_midts ON public.products USING btree (mid, ts);


--
-- Name: idx_19959_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_19959_mid ON public.product_relations USING btree (mid, pid, relation, child_pid);


--
-- Name: idx_19959_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_19959_mid_2 ON public.product_relations USING btree (mid, child_pid, relation);


--
-- Name: idx_20016_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20016_mid ON public.reprice_strategies USING btree (mid, strategy_id);


--
-- Name: idx_20046_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20046_mid ON public.rss_feeds USING btree (mid);


--
-- Name: idx_20046_status; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20046_status ON public.rss_feeds USING btree (status);


--
-- Name: idx_20111_dirty; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20111_dirty ON public.search_catalogs USING btree (dirty);


--
-- Name: idx_20111_merchant; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20111_merchant ON public.search_catalogs USING btree (merchant, catalog);


--
-- Name: idx_20111_merchant_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20111_merchant_2 ON public.search_catalogs USING btree (merchant);


--
-- Name: idx_20146_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20146_mid ON public.sears_docs USING btree (mid, docid);


--
-- Name: idx_20146_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20146_mid_2 ON public.sears_docs USING btree (mid, created_ts, processed_ts);


--
-- Name: idx_20163_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20163_mid ON public.seo_pages USING btree (mid, domain, guid, escaped_fragment);


--
-- Name: idx_20177_mids; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20177_mids ON public.sequences USING btree (mid, sequence_id);


--
-- Name: idx_20191_token; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20191_token ON public.sessions USING btree (token, mid);


--
-- Name: idx_20225_midxx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20225_midxx ON public.site_emails USING btree (mid, prt, msgid, lang);


--
-- Name: idx_20251_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20251_mid_2 ON public.site_msgs USING btree (mid, prt, msgid, lang);


--
-- Name: idx_20276_in_domain; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20276_in_domain ON public.site_pages USING btree (mid, safepath, domain);


--
-- Name: idx_20276_in_prt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20276_in_prt ON public.site_pages USING btree (mid, prt, safepath);


--
-- Name: idx_20301_in_amz_todo; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20301_in_amz_todo ON public.sku_lookup USING btree (mid, amz_feeds_todo);


--
-- Name: idx_20301_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20301_mid ON public.sku_lookup USING btree (mid, pid, invopts);


--
-- Name: idx_20301_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20301_mid_2 ON public.sku_lookup USING btree (mid, upc);


--
-- Name: idx_20301_mid_3; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20301_mid_3 ON public.sku_lookup USING btree (mid, mfgid);


--
-- Name: idx_20301_mid_asin; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20301_mid_asin ON public.sku_lookup USING btree (mid, amz_asin);


--
-- Name: idx_20301_uni_midsku; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20301_uni_midsku ON public.sku_lookup USING btree (mid, sku);


--
-- Name: idx_20387_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20387_mid ON public.snapshot_sites USING btree (mid, prt);


--
-- Name: idx_20403_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20403_mid ON public.snapshot_status USING btree (mid, prt, server);


--
-- Name: idx_20441_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20441_mid ON public.stat_listings USING btree (mid, pid, listing_id);


--
-- Name: idx_20441_updated_gmt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20441_updated_gmt ON public.stat_listings USING btree (updated_gmt);


--
-- Name: idx_20460_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20460_mid ON public.store_optiongroups USING btree (mid, sogid);


--
-- Name: idx_20483_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20483_mid ON public.suppliers USING btree (mid, code);


--
-- Name: idx_20526_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20526_mid ON public.supplier_inventory USING btree (mid, supplierid, sku);


--
-- Name: idx_20545_u_tokenmid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20545_u_tokenmid ON public.supplier_sessions USING btree (token, mid);


--
-- Name: idx_20563_dstmid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20563_dstmid_2 ON public.supplier_subscriptions USING btree (dstmid, srcmid, srcsafe);


--
-- Name: idx_20563_unq_code; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20563_unq_code ON public.supplier_subscriptions USING btree (code, srcsafe);


--
-- Name: idx_20589_created; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20589_created ON public.sync_log USING btree (created);


--
-- Name: idx_20589_created_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20589_created_2 ON public.sync_log USING btree (created);


--
-- Name: idx_20589_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20589_mid ON public.sync_log USING btree (mid, created);


--
-- Name: idx_20589_username; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20589_username ON public.sync_log USING btree (username, created);


--
-- Name: idx_20606_locked_gmt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20606_locked_gmt ON public.syndicate_refresh USING btree (locked_gmt);


--
-- Name: idx_20606_processed_gmt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20606_processed_gmt ON public.syndicate_refresh USING btree (processed_gmt, username, product);


--
-- Name: idx_20622_in_dst; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20622_in_dst ON public.syndication USING btree (dstcode, is_active);


--
-- Name: idx_20622_z; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20622_z ON public.syndication USING btree (mid, dstcode, profile);


--
-- Name: idx_20740_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20740_mid ON public.syndication_files USING btree (mid, dstcode, filename);


--
-- Name: idx_20763_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20763_mid ON public.syndication_jobs USING btree (mid, username, prt, dst, job_id);


--
-- Name: idx_20780_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20780_mid ON public.syndication_linkshare_id USING btree (mid, id);


--
-- Name: idx_20780_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20780_mid_2 ON public.syndication_linkshare_id USING btree (mid, sku);


--
-- Name: idx_20790_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20790_mid ON public.syndication_orderitems USING btree (mid, dst, mkt_orderid);


--
-- Name: idx_20812_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20812_mid ON public.syndication_orders USING btree (mid, dst, mkt_orderid);


--
-- Name: idx_20830_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20830_mid ON public.syndication_pid_errors USING btree (mid, sku, dstcode, feed, errcode);


--
-- Name: idx_20830_midpid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20830_midpid ON public.syndication_pid_errors USING btree (mid, pid);


--
-- Name: idx_20830_midssk; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20830_midssk ON public.syndication_pid_errors USING btree (mid, dstcode, feed, sku);


--
-- Name: idx_20862_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20862_mid ON public.syndication_queued_events USING btree (mid, dst, processed_gmt);


--
-- Name: idx_20886_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20886_mid ON public.syndication_stash USING btree (mid, profile, dstcode, sku);


--
-- Name: idx_20906_created; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20906_created ON public.syndication_summary USING btree (created);


--
-- Name: idx_20906_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20906_mid ON public.syndication_summary USING btree (mid, dstcode, profile, feedtype);


--
-- Name: idx_20929_username; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20929_username ON public.task_locks USING btree (username, taskid);


--
-- Name: idx_20938_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_20938_mid ON public.templates USING btree (mid, projectid);


--
-- Name: idx_20960_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_20960_mid ON public.tickets USING btree (mid, prt, tktcode);


--
-- Name: idx_21011_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21011_mid ON public.ticket_updates USING btree (mid, parent);


--
-- Name: idx_21031_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21031_mid ON public.todo USING btree (mid, luser);


--
-- Name: idx_21071_format; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21071_format ON public.toxml USING btree (format, docid, mid);


--
-- Name: idx_21116_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21116_mid_2 ON public.toxml_ranks USING btree (mid, format, docid);


--
-- Name: idx_21136_user_uid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21136_user_uid ON public.txntest_log USING btree (username, uid);


--
-- Name: idx_21162_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21162_mid ON public.upic USING btree (mid, orderid, track);


--
-- Name: idx_21184_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21184_mid ON public.user_events_future USING btree (mid, type, uuid);


--
-- Name: idx_21184_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21184_mid_2 ON public.user_events_future USING btree (mid, cid);


--
-- Name: idx_21216_due_gmt; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21216_due_gmt ON public.user_events_tracking USING btree (due_gmt);


--
-- Name: idx_21216_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21216_mid ON public.user_events_tracking USING btree (mid, prt, dst, oid, carrier, tracking);


--
-- Name: idx_21216_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21216_mid_2 ON public.user_events_tracking USING btree (mid, prt, dst, ack_gmt);


--
-- Name: idx_21239_in_pdl; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21239_in_pdl ON public.user_event_timers USING btree (processed_gmt, dispatch_gmt, lock_id);


--
-- Name: idx_21239_mue; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21239_mue ON public.user_event_timers USING btree (mid, uuid, event);


--
-- Name: idx_21269_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21269_mid ON public.vendors USING btree (mid, vendor_code);


--
-- Name: idx_21303_mid_vendor_orderid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21303_mid_vendor_orderid ON public.vendor_orderitems USING btree (mid, vendor, vendor_order_dbid);


--
-- Name: idx_21303_srcmid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21303_srcmid_2 ON public.vendor_orderitems USING btree (mid, our_orderid, stid);


--
-- Name: idx_21303_status; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21303_status ON public.vendor_orderitems USING btree (status);


--
-- Name: idx_21336_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21336_mid_2 ON public.vendor_orders USING btree (mid, our_orderid);


--
-- Name: idx_21336_srcmid; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21336_srcmid ON public.vendor_orders USING btree (mid, vendor, vendor_refid);


--
-- Name: idx_21336_unq_order; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21336_unq_order ON public.vendor_orders USING btree (mid, vendor, our_vendor_po);


--
-- Name: idx_21375_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21375_mid ON public.warehouses USING btree (mid, geo);


--
-- Name: idx_21399_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21399_mid ON public.warehouse_zones USING btree (mid, geo, zone);


--
-- Name: idx_21422_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21422_mid ON public.warehouse_zone_locations USING btree (mid, warehouse_code, zone_code, "row", shelf, slot);


--
-- Name: idx_21449_un2; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21449_un2 ON public.watcher_sellerids USING btree (mid, dst, sellerid);


--
-- Name: idx_21459_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21459_mid ON public.wholesale_schedules USING btree (mid, code);


--
-- Name: idx_21472_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21472_mid ON public.wishlist USING btree (mid, cid);


--
-- Name: idx_21472_mid_2; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21472_mid_2 ON public.wishlist USING btree (mid, searchkey1);


--
-- Name: idx_21472_mid_3; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21472_mid_3 ON public.wishlist USING btree (mid, searchkey2);


--
-- Name: idx_21494_mid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21494_mid ON public.wishlist_items USING btree (mid, registryid, stid);


--
-- Name: idx_21512_phone; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21512_phone ON public.zusers USING btree (phone);


--
-- Name: idx_21512_reseller; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21512_reseller ON public.zusers USING btree (reseller);


--
-- Name: idx_21512_salesperson; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_21512_salesperson ON public.zusers USING btree (salesperson);


--
-- Name: idx_21512_sugarguid; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21512_sugarguid ON public.zusers USING btree (sugarguid);


--
-- Name: idx_21512_username; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX idx_21512_username ON public.zusers USING btree (username);


--
-- Name: amazon_document_contents on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.amazon_document_contents FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_amazon_document_contents();


--
-- Name: batch_parameters on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.batch_parameters FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_batch_parameters();


--
-- Name: campaigns on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.campaigns FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_campaigns();


--
-- Name: ciengine_agents on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.ciengine_agents FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_ciengine_agents();


--
-- Name: domain_hosts on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.domain_hosts FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_domain_hosts();


--
-- Name: domain_logs on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.domain_logs FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_domain_logs();


--
-- Name: ebay_power_queue on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.ebay_power_queue FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_ebay_power_queue();


--
-- Name: kpi_user_collections on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.kpi_user_collections FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_kpi_user_collections();


--
-- Name: nagios_status on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.nagios_status FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_nagios_status();


--
-- Name: oauth_sessions on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.oauth_sessions FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_oauth_sessions();


--
-- Name: order_ship_notifications on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.order_ship_notifications FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_order_ship_notifications();


--
-- Name: projects on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.projects FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_projects();


--
-- Name: reprice_strategies on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.reprice_strategies FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_reprice_strategies();


--
-- Name: sessions on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.sessions FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_sessions();


--
-- Name: site_emails on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.site_emails FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_site_emails();


--
-- Name: store_optiongroups on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.store_optiongroups FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_store_optiongroups();


--
-- Name: supplier_sessions on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.supplier_sessions FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_supplier_sessions();


--
-- Name: templates on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.templates FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_templates();


--
-- Name: wholesale_schedules on_update_current_timestamp; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER on_update_current_timestamp BEFORE UPDATE ON public.wholesale_schedules FOR EACH ROW EXECUTE FUNCTION public.on_update_current_timestamp_wholesale_schedules();


--
-- PostgreSQL database dump complete
--

\unrestrict commercerack

