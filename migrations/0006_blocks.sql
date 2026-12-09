-- The body of a doc as block rows: structure in the rows, each block's text a small Yjs document.

create table blocks (
    id              uuid primary key,             -- chosen by the client for blocks it makes
    project_id      uuid not null references projects (id) on delete cascade,
    owner_type      text not null check (owner_type = 'doc'),   -- story descriptions come with stories
    owner_id        uuid not null,                -- no foreign key: purged with the owner
    parent_block_id uuid,
    sort_key        text collate "C" not null,
    type            text not null check (type in ('heading', 'paragraph', 'bullet', 'numbered', 'check', 'quote', 'code',
                        'table', 'row', 'cell', 'divider', 'image', 'file', 'callout', 'toggle', 'doc_link', 'task_list')),
    attrs           jsonb not null default '{}',
    ytext           bytea,                        -- compacted Yjs state; null for blocks without text
    plain_text      text not null default '',
    version         bigint not null default 0,    -- rises on every structure change
    deleted_at      timestamptz,
    deleted_by      uuid references users (id),
    merged_into     uuid,                         -- joined into this block (Backspace at its start)
    merged_pos      bytea,                        -- Yjs relative position in merged_into where this text starts
    created_at      timestamptz not null default now(),
    updated_at      timestamptz not null default now(),
    unique (project_id, id),
    foreign key (project_id, parent_block_id) references blocks (project_id, id) on delete cascade
);
create index ix_blocks_owner on blocks (owner_id, parent_block_id, sort_key);

-- Live text edits, append-only until compaction folds them into blocks.ytext
create table block_updates (
    seq           bigserial primary key,
    project_id    uuid not null,
    block_id      uuid not null,
    update        bytea not null,
    actor_user_id uuid references users (id),
    token_id      uuid,
    at            timestamptz not null default now(),
    foreign key (project_id, block_id) references blocks (project_id, id) on delete cascade
);
create index ix_block_updates_block on block_updates (block_id, seq);

-- The base of a Markdown three-way merge, kept 24 hours
create table content_etags (
    etag       text primary key,
    project_id uuid not null references projects (id) on delete cascade,
    owner_type text not null check (owner_type = 'doc'),
    owner_id   uuid not null,
    markdown   text not null,
    base       jsonb not null,                    -- the block list as the reader got it
    created_at timestamptz not null default now()
);
create index ix_content_etags_created on content_etags (created_at);

-- Changes for open editors travel as events too; they never reach the server-sent event streams.
alter table events drop constraint events_topic_check;
alter table events add constraint events_topic_check
    check (topic in ('member', 'project', 'notification', 'test', 'doc', 'blocks'));
