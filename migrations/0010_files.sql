-- Files on docs and stories (FR-2.7.5, FR-2.7.6, FR-3.1.9; card #221). The bytes never pass through the app: the
-- browser PUTs them to private object storage with a signed URL, then says the upload is complete. A row is `pending`
-- until then, and one never completed expires. There is no size limit here: storage's single-upload ceiling is the
-- only one.

create table attachments (
    id          uuid primary key,
    project_id  uuid not null references projects (id) on delete cascade,
    owner_type  text not null check (owner_type in ('doc', 'story', 'subtask', 'comment', 'import')),
    owner_id    uuid not null,                     -- no foreign key: the owner's module answers for it
    file_name   text not null check (length(file_name) between 1 and 255),
    mime        text not null,
    size_bytes  bigint not null check (size_bytes >= 0),   -- declared at the slot, measured at completion
    storage_key text not null unique,
    state       text not null default 'pending' check (state in ('pending', 'ready')),
    expires_at  timestamptz,                       -- a pending slot is erased after this
    created_by  uuid references users (id),
    created_at  timestamptz not null default now(),
    orphaned_at timestamptz,                       -- nothing uses it since; erased 30 days later (FR-2.7.10)
    check ((state = 'pending') = (expires_at is not null))
);
create index ix_attachments_owner on attachments (project_id, owner_type, owner_id) where state = 'ready';
create index ix_attachments_orphaned on attachments (orphaned_at) where orphaned_at is not null;
create index ix_attachments_pending on attachments (expires_at) where state = 'pending';
