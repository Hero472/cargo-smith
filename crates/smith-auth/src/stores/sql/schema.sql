CREATE TABLE IF NOT EXISTS auth_users (
    id TEXT PRIMARY KEY,
    username TEXT,
    email TEXT,
    email_verified_at BIGINT,
    password_hash TEXT,
    role TEXT NOT NULL,
    blocked_at BIGINT,
    blocked_until BIGINT,
    blocked_reason TEXT,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS auth_users_username ON auth_users (username);
CREATE UNIQUE INDEX IF NOT EXISTS auth_users_email ON auth_users (email);
CREATE INDEX IF NOT EXISTS auth_users_role ON auth_users (role);

CREATE TABLE IF NOT EXISTS auth_sessions (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    refresh_id TEXT,
    previous_refresh_id TEXT,
    rotated_at BIGINT,
    created_at BIGINT NOT NULL,
    expires_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS auth_sessions_user ON auth_sessions (user_id);
CREATE INDEX IF NOT EXISTS auth_sessions_expiry ON auth_sessions (expires_at);

CREATE TABLE IF NOT EXISTS auth_verifications (
    token_hash TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    purpose TEXT NOT NULL,
    email TEXT NOT NULL,
    code_hash TEXT,
    code_attempts BIGINT NOT NULL,
    sent_at BIGINT NOT NULL,
    expires_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS auth_verifications_email ON auth_verifications (email, purpose);
CREATE INDEX IF NOT EXISTS auth_verifications_user ON auth_verifications (user_id);

CREATE TABLE IF NOT EXISTS auth_teams (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    roles TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS auth_team_members (
    team_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    role TEXT NOT NULL,
    joined_at BIGINT NOT NULL,
    PRIMARY KEY (team_id, user_id)
);
CREATE INDEX IF NOT EXISTS auth_team_members_user ON auth_team_members (user_id);

CREATE TABLE IF NOT EXISTS auth_identities (
    provider TEXT NOT NULL,
    subject TEXT NOT NULL,
    user_id TEXT NOT NULL,
    connected_at BIGINT NOT NULL,
    PRIMARY KEY (provider, subject)
);
CREATE UNIQUE INDEX IF NOT EXISTS auth_identities_user ON auth_identities (user_id, provider);

CREATE TABLE IF NOT EXISTS auth_login_attempts (
    state_hash TEXT PRIMARY KEY,
    browser_hash TEXT NOT NULL,
    provider TEXT NOT NULL,
    session_id TEXT,
    expires_at BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS auth_two_factor (
    user_id TEXT PRIMARY KEY,
    secret TEXT NOT NULL,
    started_at BIGINT NOT NULL,
    enabled_at BIGINT,
    last_step BIGINT,
    recovery_hashes TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS auth_pending_logins (
    token_hash TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    expires_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS auth_pending_logins_user ON auth_pending_logins (user_id);
