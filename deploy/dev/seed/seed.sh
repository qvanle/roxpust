#!/usr/bin/env bash
# Empties every table of the stack's database and loads deploy/dev/seed/*.sql. Called by `make seed` and `make it`.
set -euo pipefail
cd "$(dirname "$0")/../../.."
psql() { eval "$COMPOSE_CMD exec -T postgres psql -q -v ON_ERROR_STOP=1 -U roxpust -d roxpust"; }
psql <<'SQL'
do $$
declare tables text;
begin
  select string_agg(format('%I', tablename), ', ') into tables
  from pg_tables where schemaname = 'public' and tablename <> '_sqlx_migrations';
  execute 'truncate ' || tables || ' restart identity cascade';
end $$;
SQL
cat deploy/dev/seed/*.sql | psql
echo "seeded"
