#!/bin/sh
# render config from env, create runtime dirs the legacy code assumes, then exec CMD.
set -eu
: "${DB_TYPE:=pg}" "${HOSTNAME:=commercerack}"
export DB_TYPE HOSTNAME
envsubst < /backend/docker/commercerack.ini > /etc/commercerack.ini
mkdir -p /dev/shm/spooler /local/cache /local/media-cache /httpd/logs /users
exec "$@"
