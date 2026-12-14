backend
=======

CommerceRack Backend Server
release 201408

installation:
=======

SERVER BUILD instructions in ./BUILD.md

cd /
# git clone git@github.com:CommerceRack/backend.git
or
git clone https://github.com/CommerceRack/backend.git
ln -s /backend /httpd
ln -s /backend/lib /backend/modules


cd /backend
git clone https://github.com/CommerceRack/backend-static.git
ln -s /backend/backend-static /backend/static


to provision a user:
=======
/mnt


containers (2026):
=======
`just init && just up` runs the backend (uWSGI/PSGI `uwsgi/jsonapi.pl` on :9000) against Postgres 18, Redis, memcached.

* Postgres schema: `db/postgres/10-schema.sql`, generated from `schema.sql` (MySQL) by pgloader. Regenerate: `just db-migrate db-dump`.
* `DB_TYPE=pg` selects `DBINFO::DSN::pg()` (env `DB_*`); `mysql` keeps the legacy per-tenant path.
* Dead third-party integrations live in the cpanfile `legacy` feature (`--build-arg CPAN_FEATURES=legacy`).
* Tests: `just test`.
