-- The wiki: the doc tree and its metadata, slugs and templates. Bodies are blocks (0006).
alter table projects add column plan_seq integer not null default 1, add column cycle_seq integer not null default 1;
alter table user_project_prefs add column expanded_nodes jsonb not null default '[]', add column recent_docs uuid[] not null default '{}';
alter table events drop constraint events_topic_check;
alter table events add constraint events_topic_check check (topic in ('member', 'project', 'notification', 'test', 'doc'));

create table docs (
    id               uuid primary key,
    project_id       uuid not null references projects (id) on delete cascade,
    area             text not null check (area in ('chain', 'free')),
    parent_id        uuid,
    type             text not null check (type in ('pillar', 'strategy', 'tactic', 'plan', 'cycle', 'subdoc', 'free')),
    subdoc_kind      text check (subdoc_kind in ('brief', 'scope', 'team', 'risks', 'kickoff', 'daily', 'review')),
    number           integer,                     -- Plan N and Cycle N per project, Daily NN per cycle
    title            text not null check (length(btrim(title)) between 1 and 200),
    sort_key         text collate "C" not null,   -- byte order, as clients sort (spike F5)
    status           text check (status in ('draft', 'ratified')),
    ratified_by      uuid references users (id),
    ratified_at      timestamptz,
    drafted_by       uuid references users (id), -- who returned a ratified doc to Draft: the banner
    drafted_at       timestamptz,
    state            text not null default 'active' check (state in ('active', 'archived')),
    archived_at      timestamptz,
    archived_by      uuid references users (id),
    archive_root     uuid,                        -- the doc whose archive took this one along; unarchive returns the same set
    deleted_at       timestamptz,
    deleted_by       uuid references users (id),
    delete_root      uuid,                        -- likewise for Trash
    version          bigint not null default 0,
    created_by       uuid references users (id),
    created_at       timestamptz not null default now(),
    updated_by       uuid references users (id),
    updated_at       timestamptz not null default now(),
    updated_via      text,                        -- token name when the last change came through a token
    unique (project_id, id),
    foreign key (project_id, parent_id) references docs (project_id, id),
    check ((type = 'subdoc') = (subdoc_kind is not null)),
    check ((type in ('pillar', 'strategy', 'tactic', 'plan', 'cycle')) = (status is not null)),
    check (area = case when type = 'free' then 'free' else 'chain' end),
    check ((type in ('plan', 'cycle') or subdoc_kind = 'daily') = (number is not null))
);
create index ix_docs_tree on docs (project_id, parent_id, sort_key) where deleted_at is null;
create index ix_docs_deleted on docs (project_id, deleted_at) where deleted_at is not null;
create unique index ux_docs_plan_number on docs (project_id, number) where type = 'plan';
create unique index ux_docs_cycle_number on docs (project_id, number) where type = 'cycle';
create unique index ux_docs_daily_number on docs (parent_id, number) where subdoc_kind = 'daily';
create unique index ux_docs_fixed_subdoc on docs (parent_id, subdoc_kind) where type = 'subdoc' and subdoc_kind <> 'daily';

-- The guard as a backstop: the app checks first and names the rule; this refuses anything that slips by.
create function docs_guard() returns trigger language plpgsql as $$
declare
    parent_type text;
    want        text;
begin
    if new.parent_id is null then
        parent_type := null;
    else
        select type into parent_type from docs where id = new.parent_id and project_id = new.project_id;
    end if;
    want := case new.type
        when 'pillar'   then null
        when 'strategy' then 'pillar'
        when 'tactic'   then 'strategy'
        when 'plan'     then 'tactic'
        when 'cycle'    then 'plan'
        when 'subdoc'   then 'cycle'
        else 'free'
    end;
    if new.type = 'free' then
        if parent_type is not null and parent_type <> 'free' then
            raise exception 'guard.parent_type: a free doc must sit in the free area' using errcode = 'P0001';
        end if;
    elsif parent_type is distinct from want then
        raise exception 'guard.parent_type: a % must sit under %', new.type, coalesce('a ' || want, 'the chain root')
            using errcode = 'P0001';
    end if;
    return new;
end $$;
create trigger docs_guard
    before insert or update of parent_id, type, subdoc_kind, area on docs
    for each row execute function docs_guard();

-- Current and old slugs; one lookup serves both, and old ones redirect
create table doc_slugs (
    project_id uuid not null,
    slug       citext not null check (slug::text ~ '^[a-z0-9]+(-[a-z0-9]+)*$'),
    doc_id     uuid not null,
    is_current boolean not null default true,
    created_at timestamptz not null default now(),
    primary key (project_id, slug),
    foreign key (project_id, doc_id) references docs (project_id, id) on delete cascade
);
create unique index ux_doc_slugs_current on doc_slugs (doc_id) where is_current;

-- A project's copy of a template; no row means the built-in one
create table templates (
    id          uuid primary key,
    project_id  uuid not null references projects (id) on delete cascade,
    doc_type    text not null check (doc_type in ('pillar', 'strategy', 'tactic', 'plan', 'cycle', 'subdoc', 'free')),
    subdoc_kind text check (subdoc_kind in ('brief', 'scope', 'team', 'risks', 'kickoff', 'daily', 'review')),
    markdown    text not null,
    updated_by  uuid references users (id),
    updated_at  timestamptz not null default now(),
    check ((doc_type = 'subdoc') = (subdoc_kind is not null))
);
create unique index ux_templates_kind on templates (project_id, doc_type, subdoc_kind) nulls not distinct;
