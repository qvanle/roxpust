-- Stored copies of a doc: versions people save or the app keeps, and the hidden daily snapshots.

create table doc_versions (
    id          uuid primary key,
    project_id  uuid not null,
    doc_id      uuid not null,
    kind        text not null check (kind in ('named', 'ratified', 'before_restore')),
    name        text not null check (length(btrim(name)) between 1 and 200),
    note        text,
    title       text not null,
    content     jsonb not null,                -- the blocks in order, each one's Yjs state base64-encoded
    created_by  uuid references users (id),
    created_via text,                          -- the token's name
    created_at  timestamptz not null default now(),
    foreign key (project_id, doc_id) references docs (project_id, id) on delete cascade
);
create index ix_doc_versions_doc on doc_versions (doc_id, created_at desc);

-- kept 30 days
create table doc_snapshots (
    id         uuid primary key,
    project_id uuid not null,
    doc_id     uuid not null,
    day        date not null,                  -- in the project's time zone
    title      text not null,
    content    jsonb not null,
    created_at timestamptz not null default now(),
    unique (doc_id, day),
    foreign key (project_id, doc_id) references docs (project_id, id) on delete cascade
);
create index ix_doc_snapshots_day on doc_snapshots (day);
