#!/usr/bin/env bash
# Tests services/api/scripts/run_migrations.sh --status, --rollback, checksum
# mismatch reporting and failure handling against a stubbed psql (no live
# PostgreSQL server needed).
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RUNNER="$ROOT/services/api/scripts/run_migrations.sh"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
failures=0

pass() { echo "PASS: $1"; }
fail() { echo "FAIL: $1"; failures=$((failures+1)); }

sha() { sha256sum "$1" | awk '{print $1}'; }

# Stub psql. State lives in $PSQL_STATE as "version checksum name" lines;
# every invocation is appended to $PSQL_CALLS.
mkdir -p "$tmp/bin"
cat > "$tmp/bin/psql" <<'STUB'
#!/usr/bin/env bash
echo "$*" >> "$PSQL_CALLS"
sql=""; file=""
while [ $# -gt 0 ]; do
  case "$1" in
    -c) sql="$2"; shift 2 ;;
    -f) file="$2"; shift 2 ;;
    *) shift ;;
  esac
done
lookup() { # $1 version -> matching state line
  grep -E "^$1 " "$PSQL_STATE" 2>/dev/null | head -1
}
if [ -n "$file" ]; then exit 0; fi
if [ -n "$sql" ]; then
  version=$(printf '%s' "$sql" | sed -n "s/.*WHERE version = '\([^']*\)'.*/\1/p")
  row=$(lookup "$version")
  case "$sql" in
    *"COUNT(*)"*) if [ -n "$row" ]; then echo " 1"; else echo " 0"; fi ;;
    *"applied_at, checksum"*) [ -n "$row" ] && echo " 2026-01-01 00:00:00 | $(echo "$row" | awk '{print $2}')" ;;
    *"SELECT checksum"*) [ -n "$row" ] && echo " $(echo "$row" | awk '{print $2}')" ;;
    *"SELECT name"*) [ -n "$row" ] && echo " $(echo "$row" | awk '{print $3}')" ;;
  esac
  exit 0
fi
# Transactional apply via stdin.
input=$(cat)
echo "APPLY" >> "$PSQL_CALLS"
target=$(printf '%s\n' "$input" | sed -n 's/^\\i //p')
if grep -q -- '-- FAIL' "$target" 2>/dev/null; then
  echo "ERROR: simulated failure in $target" >&2
  exit 3
fi
values=$(printf '%s\n' "$input" | sed -n "s/^VALUES ('\([^']*\)', '\([^']*\)', NOW(), '\([^']*\)');/\1 \3 \2/p")
[ -n "$values" ] && echo "$values" >> "$PSQL_STATE"
exit 0
STUB
chmod +x "$tmp/bin/psql"

# Fresh copy of the runner with its own migrations dir.
make_fixture() { # $1 dir
  mkdir -p "$1/scripts" "$1/database/migrations"
  cp "$RUNNER" "$1/scripts/run_migrations.sh"
  echo "CREATE TABLE IF NOT EXISTS schema_migrations ();" > "$1/database/migrations/000_create_schema_migrations.sql"
  echo "CREATE TABLE a ();" > "$1/database/migrations/001_init.sql"
  echo "CREATE TABLE b ();" > "$1/database/migrations/002_users.sql"
  : > "$1/state"; : > "$1/calls"
}
record() { # $1 dir, $2 version, [$3 checksum override]
  local chk="${3:-$(sha "$1/database/migrations/$2.sql")}"
  echo "$2 $chk $2" >> "$1/state"
}
run_runner() { # $1 dir, rest = args; sets out / rc
  out=$(PATH="$tmp/bin:$PATH" PSQL_STATE="$1/state" PSQL_CALLS="$1/calls" \
        DATABASE_URL="postgres://stub/test" bash "$1/scripts/run_migrations.sh" "${@:2}" 2>&1)
  rc=$?
}
applies() { grep -c '^APPLY$' "$1/calls"; }

# --- --status ---------------------------------------------------------------
d="$tmp/status"; make_fixture "$d"
record "$d" 000_create_schema_migrations; record "$d" 001_init
run_runner "$d" --status
[ $rc -eq 0 ] && pass "--status exits zero" || fail "--status exits zero (exit $rc)"
grep -qE '001 +001_init +2026-01-0100:00:00' <<<"$out" && pass "--status lists applied migration with applied_at" || fail "--status lists applied migration: $out"
grep -qE '002 +002_users +\(pending\)' <<<"$out" && pass "--status lists pending migration" || fail "--status lists pending migration: $out"
grep -q 'There are pending migrations' <<<"$out" && pass "--status reports pending state" || fail "--status reports pending state"
[ "$(applies "$d")" -eq 0 ] && pass "--status applies nothing" || fail "--status applied a migration"
grep -q 'MODIFIED' <<<"$out" && fail "--status flags unmodified files" || pass "--status does not flag unmodified files"

d="$tmp/status-clean"; make_fixture "$d"
record "$d" 000_create_schema_migrations; record "$d" 001_init; record "$d" 002_users
run_runner "$d" --status
grep -q 'All migrations are up to date' <<<"$out" && pass "--status reports up to date" || fail "--status reports up to date: $out"

# --- --rollback -------------------------------------------------------------
d="$tmp/rollback"; make_fixture "$d"
record "$d" 000_create_schema_migrations; record "$d" 001_init
before=$(cat "$d/state")
run_runner "$d" --rollback 001_init
[ $rc -eq 0 ] && pass "--rollback exits zero for an applied version" || fail "--rollback exits zero (exit $rc): $out"
grep -q 'Rollback instructions for version 001_init (001_init)' <<<"$out" && pass "--rollback prints instructions for the requested version" || fail "--rollback instructions: $out"
grep -q "DELETE FROM schema_migrations WHERE version = '001_init'" <<<"$out" && pass "--rollback names the tracking row to delete" || fail "--rollback names the tracking row"
[ "$(applies "$d")" -eq 0 ] && [ "$(cat "$d/state")" = "$before" ] && pass "--rollback applies nothing and changes no state" || fail "--rollback changed state"

run_runner "$d" --rollback 002_users
[ $rc -ne 0 ] && grep -q 'not in schema_migrations' <<<"$out" && pass "--rollback of an unapplied version exits non-zero" || fail "--rollback unapplied (exit $rc): $out"

run_runner "$d" --rollback
[ $rc -ne 0 ] && grep -q 'requires a version argument' <<<"$out" && pass "--rollback without a version exits non-zero" || fail "--rollback without version (exit $rc)"

# --- checksum mismatch ------------------------------------------------------
d="$tmp/mismatch"; make_fixture "$d"
record "$d" 000_create_schema_migrations; record "$d" 001_init; record "$d" 002_users
echo "ALTER TABLE a ADD COLUMN sneaky int;" >> "$d/database/migrations/001_init.sql"
run_runner "$d" --status
grep -qE '001_init.*MODIFIED' <<<"$out" && pass "--status marks a modified applied migration" || fail "--status marks modified: $out"
grep -q 'Checksum mismatch for \[001_init\]' <<<"$out" && pass "--status reports the checksum mismatch" || fail "--status reports checksum mismatch"
grep -qE '002_users.*MODIFIED' <<<"$out" && fail "--status flags an unmodified neighbour" || pass "--status leaves unmodified migrations unflagged"
run_runner "$d"
grep -q 'Checksum mismatch for \[001_init\]' <<<"$out" && pass "run reports the checksum mismatch" || fail "run reports checksum mismatch: $out"
[ "$(applies "$d")" -eq 0 ] && pass "run does not re-apply a modified migration" || fail "run re-applied a modified migration"

# --- apply and failure ------------------------------------------------------
d="$tmp/apply"; make_fixture "$d"
record "$d" 000_create_schema_migrations; record "$d" 001_init
run_runner "$d"
[ $rc -eq 0 ] && grep -q '^002_users ' "$d/state" && pass "run applies and records a pending migration" || fail "run applies pending (exit $rc): $out"
grep -q "^002_users $(sha "$d/database/migrations/002_users.sql") " "$d/state" && pass "run records the file's SHA-256 checksum" || fail "run records checksum"

d="$tmp/failing"; make_fixture "$d"
record "$d" 000_create_schema_migrations; record "$d" 001_init
echo "-- FAIL" >> "$d/database/migrations/002_users.sql"
run_runner "$d"
[ $rc -ne 0 ] && pass "a failing migration exits non-zero" || fail "failing migration exited zero: $out"
grep -q '^002_users ' "$d/state" && fail "failed migration was recorded" || pass "a failing migration is not recorded"

exit $failures
