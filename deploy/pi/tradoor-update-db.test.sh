#!/usr/bin/env bash
# Use a disposable PostgreSQL cluster. The tests create and rename their own databases.
set -euo pipefail
if [ "${TRADOOR_UPDATE_TEST_POSTGRES:-0}" != 1 ]; then
  echo 'skip DB rollback tests (set TRADOOR_UPDATE_TEST_POSTGRES=1 and the PG connection variables)'
  exit 0
fi

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
export TRADOOR_UPDATE_TEST=1 CONF=/nonexistent APP_DIR="$work/app" STATE="$work/state"
source "$here/tradoor-update"
DB_NAME="tradoor_rollback_test_$$"
snap="${DB_NAME}_snap"
old=v0.14.1.1
new=v0.15.0.1

db_psql() { local db=$1; shift; psql -X -v ON_ERROR_STOP=1 -qAt -d "$db" "$@"; }
cleanup() {
  local rc=$? db
  if (( rc != 0 )); then
    for db in "$work"/*.log; do [ ! -f "$db" ] || cat "$db" >&2; done
  fi
  for db in $(pg "SELECT quote_ident(datname) FROM pg_database
      WHERE datname = '$DB_NAME' OR left(datname, length('${DB_NAME}_')) = '${DB_NAME}_'"); do
    pg "DROP DATABASE $db WITH (FORCE)" || true
  done
  rm -rf -- "$work"
}
trap cleanup EXIT
mkdir -p "$STATE" "$RELEASES/$old/bin" "$RELEASES/$new/bin"

cycle_units() { :; }
stop_units() { :; }
start_units() { :; }
health_ok() { [ "$(current_rel)" = "$old" ]; }
db_snapshot() { echo "${DB_NAME}_snap"; }
transient_busy() { return 1; }
tg() { log "$1"; }
journalctl() { :; }
rollback_stamp=20261221_210000
date() {
  if [ "${1:-}" = '+%Y%m%d_%H%M%S' ]; then printf '%s\n' "$rollback_stamp"; else command date "$@"; fi
}

pg "CREATE DATABASE \"$DB_NAME\""
db_psql "$DB_NAME" -f "$here/../../migrations/V46__heatmap.sql"
db_psql "$DB_NAME" -c "CREATE TABLE rollback_fixture (marker text); INSERT INTO rollback_fixture VALUES ('snapshot');
  INSERT INTO heatmap_block VALUES ('perp', 3000, 0, 25, '\x01'), ('perp~hd', 3000, 0, 5, '\x10');"
pg "CREATE DATABASE \"$snap\" WITH TEMPLATE \"$DB_NAME\""
pg "ALTER DATABASE \"$snap\" WITH ALLOW_CONNECTIONS false"
db_psql "$DB_NAME" -c "UPDATE rollback_fixture SET marker = 'new';
  UPDATE heatmap_block SET data = '\x02' WHERE market = 'perp';
  UPDATE heatmap_block SET data = '\x11' WHERE market = 'perp~hd';
  INSERT INTO heatmap_block VALUES ('perp~hd', 60000, 0, 5, '\x12'), ('perp~bands~hd', 60000, 0, 5, '\x13');"
# Three HD rows of one byte each (two bytes stored): their stored sizes plus 64 bytes a row, the legacy row left out.
[ "$(hd_bytes)" = 198 ]
echo 'ok hd_bytes estimates the HD rows from their stored size'

switch_to "$new"
echo "$old" >"$STATE/previous"
printf '%s %s %s\n' "$snap" "$old" "$new" >"$STATE/last_snapshot"
cmd_rollback --with-db
[ "$(current_rel)" = "$old" ]
[ "$(db_psql "$DB_NAME" -c 'SELECT marker FROM rollback_fixture')" = snapshot ]
[ "$(db_psql "$DB_NAME" -c "SELECT string_agg(encode(data, 'hex'), ',' ORDER BY market, res) FROM heatmap_block")" = '01,13,11,12' ]
echo 'ok manual DB rollback retains both HD resolutions and bands while restoring legacy and other data'

# Make an HD write incompatible with the snapshot to exercise both failure policies.
pg "CREATE DATABASE \"$snap\" WITH TEMPLATE \"$DB_NAME\""
db_psql "$snap" -c "ALTER TABLE heatmap_block ADD CHECK (data <> '\xff')"
pg "ALTER DATABASE \"$snap\" WITH ALLOW_CONNECTIONS false"
db_psql "$DB_NAME" -c "INSERT INTO heatmap_block VALUES ('perp~hd', 3000, 600000, 5, '\xff')"
switch_to "$new"
echo "$old" >"$STATE/previous"
printf '%s %s %s\n' "$snap" "$old" "$new" >"$STATE/last_snapshot"
if (cmd_rollback --with-db) >"$work/manual.log" 2>&1; then
  echo 'manual rollback unexpectedly succeeded' >&2
  exit 1
fi
grep -q 'vor dem Datenbankwechsel abgebrochen' "$work/manual.log"
[ "$(current_rel)" = "$new" ]
[ "$(pg "SELECT datallowconn FROM pg_database WHERE datname = '$snap'")" = f ]
[ "$(db_psql "$DB_NAME" -c 'SELECT count(*) FROM heatmap_block WHERE start = 600000')" = 1 ]
echo 'ok failed HD import aborts the manual DB rollback without switching active data'

switch_to "$old"
rollback_stamp=20261221_210001
if deploy_release "$new" >"$work/auto.log" 2>&1; then
  echo 'failed health check unexpectedly succeeded' >&2
  exit 1
fi
grep -q 'Übernahme der HD-Heatmap fehlgeschlagen. Rollback wird fortgesetzt.' "$work/auto.log"
grep -q "Sie liegt in ${DB_NAME}_failed_20261221_210001. prune behält" "$work/auto.log"
[ "$(current_rel)" = "$old" ]
[ "$(db_psql "$DB_NAME" -c 'SELECT count(*) FROM heatmap_block WHERE start = 600000')" = 0 ]
[ "$(pg "SELECT count(*) FROM pg_database WHERE left(datname, length('${DB_NAME}_failed_')) = '${DB_NAME}_failed_' AND NOT datallowconn")" = 2 ]
echo 'ok failed HD import logs the loss and the automatic rollback restores service'

# ---- a rollback without the database: v0.14.1.1 cannot start on migrations it does not know ----
units_log="$work/units.log"
stop_units() { echo stop >>"$units_log"; }
start_units() { echo "start $(current_rel)" >>"$units_log"; }
db_psql "$DB_NAME" -c "CREATE TABLE refinery_schema_history (version int4 PRIMARY KEY, name varchar(255), applied_on varchar(255), checksum varchar(255));
  INSERT INTO refinery_schema_history SELECT v, 'm' || v, '', '' FROM generate_series(1, 67) v;"
pg "CREATE DATABASE \"$snap\" WITH TEMPLATE \"$DB_NAME\""
pg "ALTER DATABASE \"$snap\" WITH ALLOW_CONNECTIONS false"
db_psql "$DB_NAME" -c "INSERT INTO refinery_schema_history SELECT v, 'm' || v, '', '' FROM generate_series(68, 71) v;"
switch_to "$new"
echo "$old" >"$STATE/previous"
printf '%s %s %s\n' "$snap" "$old" "$new" >"$STATE/last_snapshot"
: >"$STATE/skip"; : >"$units_log"
if (cmd_rollback) >"$work/binary.log" 2>&1; then
  echo 'a binary rollback onto a newer schema unexpectedly succeeded' >&2
  exit 1
fi
grep -q 'Schema V71, v0.14.1.1 kennt nur bis V67' "$work/binary.log"
grep -q 'sudo tradoor-update rollback --with-db' "$work/binary.log"
[ "$(current_rel)" = "$new" ]
[ ! -s "$units_log" ]
if is_skipped "$new"; then exit 1; fi
[ "$(pg "SELECT datallowconn FROM pg_database WHERE datname = '$snap'")" = f ]
echo 'ok a binary rollback onto a schema the old release cannot run is refused before the services stop'

# The same without a matching snapshot: still refused, with the schema from the old release's RELEASE.
printf 'tag=%s\nschema=67\n' "$old" >"$RELEASES/$old/RELEASE"
: >"$STATE/last_snapshot"
if (cmd_rollback) >"$work/binary.log" 2>&1; then
  echo 'a binary rollback without a snapshot unexpectedly succeeded' >&2
  exit 1
fi
grep -q 'keinen passenden DB-Snapshot' "$work/binary.log"
[ "$(current_rel)" = "$new" ]
[ ! -s "$units_log" ]
echo 'ok the schema from RELEASE refuses it as well when no snapshot matches'

# A schema the old release knows: the binary rollback goes ahead.
printf 'tag=%s\nschema=71\n' "$old" >"$RELEASES/$old/RELEASE"
cmd_rollback >"$work/binary.log" 2>&1
[ "$(current_rel)" = "$old" ]
is_skipped "$new"
[ "$(cat "$units_log")" = "stop
start $old" ]
echo 'ok a binary rollback onto a schema the old release knows goes ahead'

# Schema unknown, and the old release does not come up: the current one is started again.
switch_to "$new"
echo "$old" >"$STATE/previous"
rm -f "$RELEASES/$old/RELEASE"
: >"$STATE/skip"; : >"$units_log"
health_ok() { [ "$(current_rel)" = "$new" ]; }
if (cmd_rollback) >"$work/binary.log" 2>&1; then
  echo 'an unhealthy binary rollback unexpectedly succeeded' >&2
  exit 1
fi
grep -q 'Schema von v0.14.1.1 unbekannt' "$work/binary.log"
grep -q 'v0.15.0.1 läuft wieder' "$work/binary.log"
[ "$(current_rel)" = "$new" ]
[ "$(previous_rel)" = "$old" ]
if is_skipped "$new"; then exit 1; fi
[ "$(cat "$units_log")" = "stop
start $old
stop
start $new" ]
echo 'ok an unhealthy binary rollback switches back and starts the current release again'
