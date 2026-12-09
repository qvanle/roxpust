-- Comment threads on docs (stories come later), and who and what a doc or comment mentions.

create table comment_threads (
    id          uuid primary key,
    project_id  uuid not null references projects (id) on delete cascade,
    target_type text not null check (target_type in ('doc', 'story')),
    target_id   uuid not null,
    anchor      jsonb,                         -- {blockId, start, end}: Yjs relative positions, base64; null for the whole doc
    quote       text,                          -- the anchored text when the thread began
    state       text not null default 'open' check (state in ('open', 'resolved')),  -- "detached" is worked out on read
    resolved_by uuid references users (id),
    resolved_at timestamptz,
    created_by  uuid references users (id),
    created_at  timestamptz not null default now(),
    unique (project_id, id)
);
create index ix_comment_threads_target on comment_threads (target_type, target_id);

create table comments (
    id          uuid primary key,
    project_id  uuid not null,
    thread_id   uuid not null,
    author_id   uuid not null references users (id),
    body_md     text not null check (length(btrim(body_md)) between 1 and 20000),
    created_via text,                          -- the token's name
    created_at  timestamptz not null default now(),
    edited_at   timestamptz,
    deleted_at  timestamptz,
    deleted_by  uuid references users (id),
    foreign key (project_id, thread_id) references comment_threads (project_id, id) on delete cascade
);
create index ix_comments_thread on comments (thread_id, created_at);

-- rebuilt each time the source is saved
create table mentions (
    project_id  uuid not null references projects (id) on delete cascade,
    source_type text not null check (source_type in ('doc', 'comment', 'story')),
    source_id   uuid not null,
    target_type text not null check (target_type in ('user', 'doc', 'story')),
    target_id   uuid not null,
    primary key (source_type, source_id, target_type, target_id)
);
create index ix_mentions_target on mentions (target_type, target_id);
