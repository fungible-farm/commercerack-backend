-- The worker purges expired sessions as its login, through crk_platform. Its DELETE picks rows with
-- FOR UPDATE SKIP LOCKED, which needs UPDATE on at least one column; without it a login that does not own the
-- table failed every pass. crk_platform may already insert and delete sessions, so this adds no reach.
GRANT UPDATE (expires_at) ON sessions TO crk_platform;
