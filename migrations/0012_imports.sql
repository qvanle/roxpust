-- Imports (FR-2.9, FR-3.8; cards #223, #224): a Markdown or CSV upload is kept as an attachment of owner `import`,
-- previewed, then committed in one transaction or cancelled. stories.vikunja_id keeps the ID a CSV import brought
-- (FR-3.8.7).

create table imports (
    id            uuid primary key,
    project_id    uuid not null references projects (id) on delete cascade,
    kind          text not null check (kind in ('markdown', 'csv')),
    state         text not null default 'preview' check (state in ('preview', 'committed', 'failed', 'cancelled')),
    file_name     text not null,
    attachment_id uuid references attachments (id) on delete set null,
    target        jsonb not null default '{}',   -- Markdown: the parent doc or area
    report        jsonb not null default '{}',   -- what the preview found, and the CSV mapping; after commit, what was made
    created_by    uuid references users (id),
    created_at    timestamptz not null default now(),
    committed_at  timestamptz
);
create index ix_imports_project on imports (project_id, created_at desc);

alter table stories add column vikunja_id text;
