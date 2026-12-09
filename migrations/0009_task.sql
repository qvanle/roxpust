-- Task (FR-3.1 to FR-3.6) and the cycle doc's sprint fields (FR-2.6.1 to 2.6.4). A sprint is one row tied 1:1 to its
-- cycle doc; its name, dates, goal and plan (the doc's parent) are read from the doc, so the two can never drift apart.

alter table projects add column story_seq integer not null default 0;
alter table user_project_prefs add column swimlanes boolean not null default false;

alter table docs
    add column cycle_start date,
    add column cycle_end   date,
    add column goal        text check (length(goal) <= 2000),
    add constraint docs_cycle_fields check (type = 'cycle' or (cycle_start is null and cycle_end is null and goal is null)),
    add constraint docs_cycle_dates check (cycle_end is null or cycle_start is null or cycle_end >= cycle_start);

create table sprints (
    id             uuid primary key,
    project_id     uuid not null references projects (id) on delete cascade,
    cycle_doc_id   uuid not null unique,
    state          text not null default 'planned' check (state in ('planned', 'active', 'closed')),
    started_at     timestamptz,
    started_by     uuid references users (id),
    closed_at      timestamptz,
    closed_by      uuid references users (id),
    burndown_final jsonb,                        -- frozen at close
    version        bigint not null default 0,
    unique (project_id, id),
    foreign key (project_id, cycle_doc_id) references docs (project_id, id) on delete cascade,
    check ((state = 'planned') = (started_at is null)),
    check ((state = 'closed') = (closed_at is not null))
);

-- Every cycle doc made before this migration gets its sprint
insert into sprints (id, project_id, cycle_doc_id)
select gen_random_uuid(), project_id, id from docs where type = 'cycle';

create table stories (
    id            uuid primary key,
    project_id    uuid not null references projects (id) on delete cascade,
    number        integer not null check (number > 0),
    title         text check (length(btrim(title)) between 1 and 200),
    status        text not null default 'idea'
                  check (status in ('idea', 'refining', 'ready', 'specifying', 'implementing', 'review', 'done')),
    sprint_id     uuid,                          -- null: in the backlog
    sort_key      text collate "C" not null,     -- rank in the backlog or in its sprint
    assignee_id   uuid references users (id),
    priority      text not null default 'medium' check (priority in ('urgent', 'high', 'medium', 'low')),
    due_date      date,
    tactic_doc_id uuid,
    reporter_id   uuid references users (id),
    created_at    timestamptz not null default now(),
    updated_by    uuid references users (id),
    updated_at    timestamptz not null default now(),
    updated_via   text,                          -- token name, as on docs
    done_at       timestamptz,                   -- last reached Done: velocity and Ready-to-Done
    version       bigint not null default 0,     -- every write quotes it: the first of two moves wins
    deleted_at    timestamptz,
    deleted_by    uuid references users (id),
    erased_at     timestamptz,                   -- after 7 days in Trash only the number is kept
    unique (project_id, number),                 -- numbers are never reused, erased ones included
    unique (project_id, id),
    foreign key (project_id, sprint_id) references sprints (project_id, id) on delete set null (sprint_id),
    foreign key (project_id, tactic_doc_id) references docs (project_id, id) on delete set null (tactic_doc_id),
    check ((erased_at is null) = (title is not null)),
    check (erased_at is null or deleted_at is not null)
);
create index ix_stories_rank on stories (project_id, sprint_id, sort_key) where deleted_at is null;
create index ix_stories_assignee on stories (project_id, assignee_id) where deleted_at is null;
create index ix_stories_deleted on stories (project_id, deleted_at) where deleted_at is not null and erased_at is null;

create table subtasks (
    id          uuid primary key,
    project_id  uuid not null,
    story_id    uuid not null,
    title       text not null check (length(btrim(title)) between 1 and 200),
    assignee_id uuid references users (id),
    done        boolean not null default false,
    sort_key    text collate "C" not null,
    created_at  timestamptz not null default now(),
    foreign key (project_id, story_id) references stories (project_id, id) on delete cascade
);
create index ix_subtasks_story on subtasks (story_id, sort_key);

-- "Blocked by" is read from the other side, never stored twice
create table story_links (
    id            uuid primary key,
    project_id    uuid not null,
    from_story_id uuid not null,
    to_story_id   uuid not null,
    kind          text not null check (kind in ('blocks', 'relates')),
    created_by    uuid references users (id),
    created_at    timestamptz not null default now(),
    unique (from_story_id, to_story_id, kind),
    check (from_story_id <> to_story_id),
    foreign key (project_id, from_story_id) references stories (project_id, id) on delete cascade,
    foreign key (project_id, to_story_id) references stories (project_id, id) on delete cascade
);
create index ix_story_links_to on story_links (to_story_id);

create table labels (
    id         uuid primary key,
    project_id uuid not null references projects (id) on delete cascade,
    name       citext not null check (length(btrim(name)) between 1 and 50),
    color      text not null check (color ~ '^#[0-9a-f]{6}$'),
    unique (project_id, name),
    unique (project_id, id)
);

create table story_labels (
    project_id uuid not null,
    story_id   uuid not null,
    label_id   uuid not null,
    primary key (story_id, label_id),
    foreign key (project_id, story_id) references stories (project_id, id) on delete cascade,
    foreign key (project_id, label_id) references labels (project_id, id) on delete cascade
);
create index ix_story_labels_label on story_labels (label_id);

-- Gate approvals for stories (gates 2-6); wiki ratification lives on docs
create table approvals (
    id            uuid primary key,
    project_id    uuid not null,
    story_id      uuid not null,
    gate_no       smallint not null check (gate_no between 2 and 6),
    from_status   text not null,
    to_status     text not null,
    requested_by  uuid references users (id),
    requested_via text,
    requested_at  timestamptz not null default now(),
    owner_user_id uuid references users (id),   -- current approver; follows the gate owner
    state         text not null check (state in ('pending', 'approved', 'rejected', 'cancelled', 'self_approved')),
    decided_by    uuid references users (id),
    decided_at    timestamptz,
    note          text check (length(note) <= 2000),
    foreign key (project_id, story_id) references stories (project_id, id) on delete cascade,
    check ((state = 'pending') = (decided_at is null))
);
create unique index ux_approvals_pending on approvals (story_id) where state = 'pending';
create index ix_approvals_waiting on approvals (project_id, requested_at) where state = 'pending';

-- Append-only history: rows are never changed; they go only with their story
create table story_activity (
    id            bigserial primary key,
    project_id    uuid not null,
    story_id      uuid not null,
    actor_user_id uuid references users (id),
    via           text,                          -- token name
    kind          text not null,
    data          jsonb not null default '{}',
    at            timestamptz not null default now(),
    foreign key (project_id, story_id) references stories (project_id, id) on delete cascade
);
create index ix_story_activity_story on story_activity (story_id, id);
create index ix_story_activity_project on story_activity (project_id, id desc);

create function story_activity_append_only() returns trigger language plpgsql as $$
begin
    raise exception 'story_activity is append-only' using errcode = 'P0001';
end $$;
create trigger story_activity_append_only before update on story_activity
    for each row execute function story_activity_append_only();

-- Named filters, shared by every member and used by wiki Task list blocks
create table saved_filters (
    id         uuid primary key,
    project_id uuid not null references projects (id) on delete cascade,
    name       citext not null check (length(btrim(name)) between 1 and 80),
    query      jsonb not null default '{}',
    created_by uuid references users (id),
    created_at timestamptz not null default now(),
    unique (project_id, name)
);

-- Story descriptions are block rows too
alter table blocks drop constraint blocks_owner_type_check;
alter table blocks add constraint blocks_owner_type_check check (owner_type in ('doc', 'story'));
alter table content_etags drop constraint content_etags_owner_type_check;
alter table content_etags add constraint content_etags_owner_type_check check (owner_type in ('doc', 'story'));

alter table events drop constraint events_topic_check;
alter table events add constraint events_topic_check
    check (topic in ('member', 'project', 'notification', 'test', 'doc', 'blocks', 'story', 'approval', 'sprint'));
