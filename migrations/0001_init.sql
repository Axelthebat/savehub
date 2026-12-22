CREATE TABLE users (
    id UUID PRIMARY KEY,
    username TEXT NOT NULL,
    email TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT 'user' CHECK (role IN ('user', 'admin')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX idx_users_username_lower ON users (lower(username));
CREATE UNIQUE INDEX idx_users_email_lower ON users (lower(email));

CREATE TABLE sessions (
    id TEXT PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_sessions_user_id ON sessions (user_id);
CREATE INDEX idx_sessions_expires_at ON sessions (expires_at);

CREATE TABLE saves (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    game_name TEXT NOT NULL,
    platform TEXT NOT NULL,
    description TEXT NOT NULL,
    description_format TEXT NOT NULL DEFAULT 'markdown' CHECK (description_format IN ('markdown', 'plain')),
    tags TEXT[] NOT NULL DEFAULT '{}',
    file_path TEXT NOT NULL,
    original_filename TEXT NOT NULL,
    file_size BIGINT NOT NULL CHECK (file_size > 0),
    file_sha256 TEXT NOT NULL CHECK (char_length(file_sha256) = 64),
    downloads_count BIGINT NOT NULL DEFAULT 0 CHECK (downloads_count >= 0),
    search_vector TSVECTOR GENERATED ALWAYS AS (
        setweight(to_tsvector('simple', coalesce(game_name, '')), 'A') ||
        setweight(to_tsvector('simple', coalesce(title, '')), 'B') ||
        setweight(to_tsvector('simple', coalesce(description, '')), 'C')
    ) STORED,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_saves_search_vector ON saves USING GIN (search_vector);
CREATE INDEX idx_saves_tags ON saves USING GIN (tags);
CREATE INDEX idx_saves_platform ON saves (platform);
CREATE INDEX idx_saves_user_id ON saves (user_id);
CREATE INDEX idx_saves_created_at ON saves (created_at DESC);
CREATE INDEX idx_saves_downloads_count ON saves (downloads_count DESC);

CREATE TABLE save_images (
    id UUID PRIMARY KEY,
    save_id UUID NOT NULL REFERENCES saves(id) ON DELETE CASCADE,
    image_path TEXT NOT NULL,
    sort_order INT NOT NULL DEFAULT 0
);

CREATE INDEX idx_save_images_save_id_order ON save_images (save_id, sort_order, id);
