create table users (
    id uuid primary key default gen_random_uuid(),
    oidc_issuer text,
    oidc_subject text,
    email citext,
    display_name text not null,
    avatar_url text,
    handle citext not null unique,
    theme text not null default 'system' check (theme in ('light', 'dark', 'system')),
    time_zone text,
    is_site_admin boolean not null default false,
    disabled_at timestamptz,
    last_login_at timestamptz,
    created_at timestamptz not null default now(),
    unique (oidc_issuer, oidc_subject)
);

create table api_tokens (
    id uuid primary key default gen_random_uuid(),
    user_id uuid not null references users (id) on delete cascade,
    name text not null,
    prefix text not null unique,
    secret_hash text not null,
    access text not null check (access in ('read', 'read_write')),
    all_projects boolean not null default true,
    expires_at timestamptz,
    last_used_at timestamptz,
    revoked_at timestamptz,
    warned_at timestamptz,
    created_at timestamptz not null default now(),
    unique (user_id, name)
);

-- One row per browser. A row with neither user_id nor bootstrap_user is anonymous: it carries the CSRF token of
-- the bootstrap form, and the state of a sign-in on its way to the provider.
create table sessions (
    id uuid primary key,
    user_id uuid references users (id) on delete cascade,
    bootstrap_user text,
    created_at timestamptz not null,
    last_seen_at timestamptz not null,
    return_to text,
    oidc_state text,
    oidc_nonce text,
    oidc_verifier text,
    id_token text
);
create index sessions_user on sessions (user_id);

create table audit_log (
    id bigserial primary key,
    at timestamptz not null default now(),
    project_id uuid,
    actor_type text not null check (actor_type in ('user', 'token', 'bootstrap', 'system')),
    actor_user_id uuid,
    token_id uuid,
    action text not null,
    target_type text,
    target_id text,
    data jsonb not null default '{}',
    source_ip inet,
    check (actor_type <> 'bootstrap' or source_ip is not null)
);
create index audit_log_project on audit_log (project_id, at);
