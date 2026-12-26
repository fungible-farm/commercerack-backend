-- Review issue 9: relay_drain applied to every member of crk_relay, and the login role is one (it must be, to
-- SET ROLE crk_relay). So any outbox query the login ran outside a tenant tx saw and could mark every shop's
-- events. 🤓 Same fix as crk_app_own_shop (20261221000000): current_user is crk_relay only after SET ROLE, so
-- the policy now holds only while the relay (commercerack_events::claim / mark_dispatched) acts as crk_relay.
-- Without it the login falls back to tenant_isolation, which fails closed when app.shop_id is unset.
DROP POLICY IF EXISTS relay_drain ON outbox_events;
CREATE POLICY relay_drain ON outbox_events FOR ALL TO crk_relay
    USING (current_user = 'crk_relay') WITH CHECK (current_user = 'crk_relay');

-- The migrating login must be able to SET ROLE crk_relay, as 20261209000001 does for crk_app. PG16+: a
-- CREATEROLE login that created crk_relay holds it WITH ADMIN but SET FALSE, and a later superuser
-- `GRANT crk_relay TO <login>` leaves that SET FALSE, so the relay failed with "permission denied to set role
-- crk_relay". PG15 has no SET option (membership is enough). A superuser passes both checks.
DO $$ BEGIN
    IF current_setting('server_version_num')::int >= 160000 THEN
        IF NOT pg_has_role(current_user, 'crk_relay', 'SET') THEN
            EXECUTE format('GRANT crk_relay TO %I WITH SET TRUE', current_user);
        END IF;
    ELSIF NOT pg_has_role(current_user, 'crk_relay', 'MEMBER') THEN
        EXECUTE format('GRANT crk_relay TO %I', current_user);
    END IF;
EXCEPTION WHEN insufficient_privilege THEN
    RAISE EXCEPTION 'login role % must be a member of crk_relay (GRANT crk_relay TO % WITH SET TRUE)',
        current_user, current_user;
END $$;
