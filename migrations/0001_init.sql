-- colophon CMS initial schema.
-- Tags / link lists are stored as JSON text columns (single-author scale);
-- timestamps are RFC3339 TEXT; ids are UUID v7 TEXT.

CREATE TABLE posts (
    id             TEXT PRIMARY KEY,
    slug           TEXT NOT NULL,
    title          TEXT NOT NULL,
    excerpt        TEXT,
    body_markdown  TEXT NOT NULL,
    body_html      TEXT NOT NULL,
    tags           TEXT NOT NULL DEFAULT '[]',
    cover_image_id TEXT,
    published      INTEGER NOT NULL DEFAULT 0,
    published_at   TEXT,
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL
);
CREATE UNIQUE INDEX idx_posts_slug ON posts(slug);
CREATE INDEX idx_posts_pub ON posts(published, published_at DESC);

CREATE TABLE videos (
    id                   TEXT PRIMARY KEY,
    slug                 TEXT NOT NULL,
    title                TEXT NOT NULL,
    youtube_id           TEXT NOT NULL,
    description_markdown TEXT NOT NULL DEFAULT '',
    description_html     TEXT NOT NULL DEFAULT '',
    thumbnail_url        TEXT,
    duration_seconds     INTEGER,
    tags                 TEXT NOT NULL DEFAULT '[]',
    published            INTEGER NOT NULL DEFAULT 0,
    published_at         TEXT,
    created_at           TEXT NOT NULL,
    updated_at           TEXT NOT NULL
);
CREATE UNIQUE INDEX idx_videos_slug ON videos(slug);
CREATE INDEX idx_videos_pub ON videos(published, published_at DESC);

CREATE TABLE projects (
    id             TEXT PRIMARY KEY,
    slug           TEXT NOT NULL,
    name           TEXT NOT NULL,
    tagline        TEXT,
    body_markdown  TEXT NOT NULL DEFAULT '',
    body_html      TEXT NOT NULL DEFAULT '',
    repo_url       TEXT,
    live_url       TEXT,
    cover_image_id TEXT,
    screenshot_ids TEXT NOT NULL DEFAULT '[]',
    tech_stack     TEXT NOT NULL DEFAULT '[]',
    featured       INTEGER NOT NULL DEFAULT 0,
    published      INTEGER NOT NULL DEFAULT 0,
    published_at   TEXT,
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL
);
CREATE UNIQUE INDEX idx_projects_slug ON projects(slug);
CREATE INDEX idx_projects_pub ON projects(published, featured DESC, published_at DESC);

-- Singleton profile / about row (id is always 1).
CREATE TABLE profile (
    id              INTEGER PRIMARY KEY CHECK (id = 1),
    display_name    TEXT NOT NULL DEFAULT 'Admin',
    headline        TEXT,
    bio_markdown    TEXT NOT NULL DEFAULT '',
    bio_html        TEXT NOT NULL DEFAULT '',
    avatar_image_id TEXT,
    email           TEXT,
    social_links    TEXT NOT NULL DEFAULT '[]',
    updated_at      TEXT NOT NULL DEFAULT ''
);

-- Uploaded media metadata; blobs live on disk under UPLOADS_DIR.
CREATE TABLE media (
    id            TEXT PRIMARY KEY,
    original_name TEXT NOT NULL,
    content_type  TEXT,
    size          INTEGER NOT NULL,
    stored_path   TEXT NOT NULL,
    uploaded_at   TEXT NOT NULL
);
