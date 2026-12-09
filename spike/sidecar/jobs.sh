#!/usr/bin/env bash
# #179 R3: Rust and Java compete for the same ShedLock rows; a trigger records every change of them.
set -euo pipefail
sql() { docker exec -i roxpro-postgres-1 psql -v ON_ERROR_STOP=1 -U roxpro -d roxpro -Atq "$@"; }
SECONDS_RUN=${1:-60}
cleanup() { sql -c "drop trigger if exists spike_lock on shedlock; drop function if exists spike_lock(); drop table if exists spike_lock_log; delete from indexer_offsets where consumer = 'meilisearch'"; }
trap cleanup EXIT
cleanup
sql <<'SQL'
create table spike_lock_log (id bigserial primary key, name text, holder text, kind text, overlapped boolean);
create function spike_lock() returns trigger language plpgsql as $$
begin
  if tg_op = 'INSERT' then
    insert into spike_lock_log (name, holder, kind, overlapped) values (new.name, new.locked_by, 'take', false);
  elsif new.locked_at <> old.locked_at then   -- taken: was the previous holder still inside its lock?
    insert into spike_lock_log (name, holder, kind, overlapped) values (new.name, new.locked_by, 'take', old.lock_until > new.locked_at);
  else
    insert into spike_lock_log (name, holder, kind, overlapped) values (new.name, new.locked_by, 'release', false);
  end if;
  return null;
end $$;
create trigger spike_lock after insert or update on shedlock for each row execute function spike_lock();
SQL
java_offset() { sql -c "select last_event_id from indexer_offsets where consumer = 'opensearch'"; }
before=$(java_offset)
docker run --rm --network roxpro_default -e DATABASE_URL=postgres://roxpro:roxpro-local@postgres:5432/roxpro roxpro-rust sidecar-spike contend "$SECONDS_RUN"

sql -c "select '     ' || name || ': ' || who || ' took it ' || count(*) || ' times' from (select name, case when holder = 'rust' then 'Rust' else 'Java' end as who from spike_lock_log where kind = 'take') t group by name, who order by name, who"
# A take while another holder had not released is an overlap, whichever side did it
bad=$(sql -c "
  with l as (select *, lag(kind) over w as prev_kind from spike_lock_log window w as (partition by name order by id))
  select count(*) from l where overlapped or (kind = 'take' and prev_kind = 'take')")
both=$(sql -c "select count(*) from (select name from spike_lock_log where kind = 'take' group by name having count(distinct holder = 'rust') = 2) x")
rows=$(sql -c "select count(*) from indexer_offsets where consumer in ('opensearch', 'meilisearch')")
fail=0
if [[ $bad == 0 && $both == 2 ]]; then echo "PASS R3 shared locks: both apps took both locks, never at the same time"; else echo "FAIL R3 shared locks: overlaps=$bad, locks taken by both=$both"; fail=1; fi
if [[ $rows == 2 ]]; then echo "PASS R3 offsets: meilisearch has its own row (Java's opensearch row: $before -> $(java_offset))"; else echo "FAIL R3 offsets: rows=$rows"; fail=1; fi
exit $fail
