-- 1. Instance settings (single row id = 1) + onboarding lock
CREATE TABLE site_settings (
    id SMALLINT PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    site_name TEXT NOT NULL DEFAULT 'SaveHub',
    site_description TEXT NOT NULL DEFAULT 'Arquivo self-hosted de saves de jogos.',
    setup_completed BOOLEAN NOT NULL DEFAULT FALSE,
    allow_registration BOOLEAN NOT NULL DEFAULT TRUE,
    allow_comments BOOLEAN NOT NULL DEFAULT TRUE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

INSERT INTO site_settings (id) VALUES (1) ON CONFLICT (id) DO NOTHING;

-- 2. Extend users: master admin, ban flag, avatar, bio, privacy controls
ALTER TABLE users
    ADD COLUMN is_master BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN is_banned BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN avatar_path TEXT NULL,
    ADD COLUMN bio TEXT NOT NULL DEFAULT '',
    ADD COLUMN show_email BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN show_join_date BOOLEAN NOT NULL DEFAULT TRUE,
    ADD COLUMN show_saves BOOLEAN NOT NULL DEFAULT TRUE,
    ADD COLUMN profile_public BOOLEAN NOT NULL DEFAULT TRUE;

CREATE UNIQUE INDEX idx_users_single_master ON users (is_master) WHERE is_master = TRUE;

-- Do not force onboarding if users already existed before v3 migration
UPDATE site_settings
SET setup_completed = TRUE
WHERE EXISTS (SELECT 1 FROM users);

-- 3. Account recovery codes (stored hashed with SHA-256)
CREATE TABLE recovery_codes (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    code_hash TEXT NOT NULL,
    used_at TIMESTAMPTZ NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_recovery_codes_user_id ON recovery_codes (user_id);

-- 4. Save versions (GitHub commit-style history)
CREATE TABLE save_versions (
    id UUID PRIMARY KEY,
    save_id UUID NOT NULL REFERENCES saves(id) ON DELETE CASCADE,
    author_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    version_number INT NOT NULL CHECK (version_number >= 1),
    version_label TEXT NOT NULL,
    changelog TEXT NOT NULL DEFAULT '',
    file_path TEXT NOT NULL,
    original_filename TEXT NOT NULL,
    file_size BIGINT NOT NULL CHECK (file_size > 0),
    file_sha256 TEXT NOT NULL CHECK (char_length(file_sha256) = 64),
    downloads_count BIGINT NOT NULL DEFAULT 0 CHECK (downloads_count >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (save_id, version_number)
);

CREATE INDEX idx_save_versions_save_id_num ON save_versions (save_id, version_number DESC);

-- Backfill existing saves as v1.0
INSERT INTO save_versions (
    id, save_id, author_id, version_number, version_label, changelog,
    file_path, original_filename, file_size, file_sha256, downloads_count, created_at
)
SELECT
    gen_random_uuid(), id, user_id, 1, 'v1.0', 'Versão inicial',
    file_path, original_filename, file_size, file_sha256, downloads_count, created_at
FROM saves;

-- 5. Votes (likes / dislikes) on saves and profiles
CREATE TABLE save_votes (
    save_id UUID NOT NULL REFERENCES saves(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    value SMALLINT NOT NULL CHECK (value IN (-1, 1)),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (save_id, user_id)
);

CREATE INDEX idx_save_votes_save_id ON save_votes (save_id);

CREATE TABLE profile_votes (
    target_user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    voter_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    value SMALLINT NOT NULL CHECK (value IN (-1, 1)),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (target_user_id, voter_id),
    CHECK (target_user_id <> voter_id)
);

CREATE INDEX idx_profile_votes_target ON profile_votes (target_user_id);

-- 6. Comments on saves and profiles
CREATE TABLE save_comments (
    id UUID PRIMARY KEY,
    save_id UUID NOT NULL REFERENCES saves(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    body TEXT NOT NULL CHECK (char_length(body) BETWEEN 1 AND 2000),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_save_comments_save_id ON save_comments (save_id, created_at DESC);

CREATE TABLE profile_comments (
    id UUID PRIMARY KEY,
    profile_user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    author_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    body TEXT NOT NULL CHECK (char_length(body) BETWEEN 1 AND 2000),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_profile_comments_target ON profile_comments (profile_user_id, created_at DESC);

-- 7. Security audit logs
CREATE TABLE audit_logs (
    id UUID PRIMARY KEY,
    actor_user_id UUID NULL REFERENCES users(id) ON DELETE SET NULL,
    action TEXT NOT NULL,
    target TEXT NOT NULL DEFAULT '',
    details TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_audit_logs_created_at ON audit_logs (created_at DESC);
