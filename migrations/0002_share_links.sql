CREATE TABLE share_links (
    id UUID PRIMARY KEY,
    code TEXT UNIQUE NOT NULL,
    save_id UUID NOT NULL REFERENCES saves(id) ON DELETE CASCADE,
    created_by UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NULL,
    clicks_count BIGINT NOT NULL DEFAULT 0 CHECK (clicks_count >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_share_links_save_id ON share_links (save_id, created_at DESC);
CREATE INDEX idx_share_links_expires_at ON share_links (expires_at);
