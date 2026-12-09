-- Projects, keys, membership, invites, gates, and the events and notices that changing them writes.
create table projects (
    id                    uuid primary key default gen_random_uuid(),
    name                  text not null,
    state                 text not null default 'active' check (state in ('active', 'archived', 'deletion_pending')),
    archived_at           timestamptz,
    deletion_requested_at timestamptz,
    time_zone             text not null default 'Asia/Ho_Chi_Minh',
    version               bigint not null default 0,
    created_by            uuid references users (id),
    created_at            timestamptz not null default now()
);

-- Every key a project ever had; one is current. A retired key redirects and stays reserved until reserved_until.
create table project_keys (
    key            citext primary key,
    project_id     uuid references projects (id) on delete set null, -- null after the project is purged
    is_current     boolean not null default true,
    reserved_until timestamptz,
    created_at     timestamptz not null default now(),
    check (key::text ~ '^[a-z][a-z0-9-]{1,31}$'), -- ::text: on citext, ~ ignores case
    check (key not in ('admin', 'api', 'auth', 'login', 'logout', 'assets', 'static', 'health', 'settings', 'new', '_'))
);
create unique index ux_project_keys_current on project_keys (project_id) where is_current;

create table memberships (
    project_id uuid not null references projects (id) on delete cascade,
    user_id    uuid not null references users (id),
    role       text not null check (role in ('owner', 'admin', 'member', 'guest')),
    added_by   uuid references users (id),
    added_at   timestamptz not null default now(),
    primary key (project_id, user_id)
);
create index ix_memberships_user on memberships (user_id);

-- A project always keeps an owner. Deferred, so a swap inside one transaction passes; skipped when the project
-- itself is going.
create function memberships_keep_owner() returns trigger language plpgsql as $$
begin
    if exists (select 1 from projects where id = old.project_id)
       and not exists (select 1 from memberships where project_id = old.project_id and role = 'owner') then
        raise exception 'owner.last: project % would have no owner', old.project_id using errcode = 'P0001';
    end if;
    return null;
end $$;
create constraint trigger memberships_keep_owner
    after delete or update of role on memberships
    deferrable initially deferred
    for each row execute function memberships_keep_owner();

create table invites (
    id               uuid primary key default gen_random_uuid(),
    project_id       uuid not null references projects (id) on delete cascade,
    email            citext not null,
    role             text not null check (role in ('admin', 'member', 'guest')),
    invited_by       uuid references users (id),
    created_at       timestamptz not null default now(),
    expires_at       timestamptz not null,
    accepted_at      timestamptz,
    accepted_user_id uuid references users (id)
);
create unique index ux_invites_open on invites (project_id, email) where accepted_at is null;

create table user_project_prefs (
    user_id         uuid not null references users (id) on delete cascade,
    project_id      uuid not null references projects (id) on delete cascade,
    last_tab        text,
    last_visited_at timestamptz,
    primary key (user_id, project_id)
);

create table gates (
    project_id    uuid not null references projects (id) on delete cascade,
    gate_no       smallint not null check (gate_no between 0 and 6),
    owner_user_id uuid references users (id),
    primary key (project_id, gate_no)
);

create table api_token_projects (
    token_id   uuid not null references api_tokens (id) on delete cascade,
    project_id uuid not null references projects (id) on delete cascade,
    primary key (token_id, project_id)
);

-- Live notices, written in the transaction of the change. No foreign key: a purged project's events age out.
create table events (
    id         bigserial primary key,
    project_id uuid,
    topic      text not null check (topic in ('member', 'project', 'notification', 'test')),
    kind       text not null,
    payload    jsonb not null default '{}',
    at         timestamptz not null default now()
);
create index ix_events_project on events (project_id, id);
create index ix_events_at on events (at);

create table notifications (
    id          uuid primary key default gen_random_uuid(),
    user_id     uuid not null references users (id) on delete cascade,
    project_id  uuid,
    kind        text not null check (kind in ('mention', 'reply', 'assigned', 'approval_requested', 'project_lifecycle', 'token_expiry')),
    target_type text,
    target_id   text,
    data        jsonb not null default '{}',
    read_at     timestamptz,
    created_at  timestamptz not null default now()
);
create index ix_notifications_unread on notifications (user_id, read_at);
