-- One row per scheduled job. Whoever holds an unexpired lock runs it; the other instances skip.
create table job_locks (
    name       text primary key,
    lock_until timestamptz not null,
    locked_at  timestamptz not null,
    locked_by  text not null
);
