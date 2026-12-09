-- Email and password accounts. A user signs in with a password, a provider, or both are possible in time; the email of
-- a password account names one account only.
alter table users
    add column password_hash text,
    add column password_changed_at timestamptz;
create unique index users_password_email on users (email) where password_hash is not null;

-- One-time links: the first site admin's setup, an invite to make an account, and a password reset. Only a digest of
-- each token is kept.
create table user_links (
    id uuid primary key default gen_random_uuid(),
    kind text not null check (kind in ('setup', 'invite', 'reset')),
    token_hash text not null unique,
    email citext,
    user_id uuid references users (id) on delete cascade,
    created_by uuid references users (id) on delete set null,
    created_at timestamptz not null,
    expires_at timestamptz not null,
    used_at timestamptz,
    check (kind <> 'invite' or email is not null),
    check (kind <> 'reset' or user_id is not null)
);
create index user_links_live on user_links (kind) where used_at is null;
