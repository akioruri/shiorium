-- Original bytes and passive previews share the revision transaction and pg_dump.
CREATE TABLE file_assets (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    name text NOT NULL,
    bytes bigint NOT NULL CHECK (bytes > 0),
    digest text NOT NULL,
    info jsonb NOT NULL
);
CREATE TABLE file_blocks (
    asset uuid REFERENCES file_assets ON DELETE CASCADE,
    ordinal bigint NOT NULL,
    payload bytea NOT NULL,
    PRIMARY KEY (asset, ordinal)
);
CREATE TABLE file_pages (
    asset uuid REFERENCES file_assets ON DELETE CASCADE,
    ordinal integer NOT NULL,
    payload bytea NOT NULL,
    PRIMARY KEY (asset, ordinal)
);
CREATE TABLE revision_files (
    revision uuid PRIMARY KEY REFERENCES revisions ON DELETE CASCADE,
    asset uuid NOT NULL REFERENCES file_assets
);
-- All downloads and preview requests resolve through the *current* accessible version.
CREATE VIEW live_files AS
 SELECT l.user_id,l.id,l.version,f.id asset,f.bytes,f.name,f.info,a.can_download
 FROM live_knowledge l JOIN revision_files rf ON rf.revision=l.version
 JOIN file_assets f ON f.id=rf.asset
 JOIN personal_access a ON a.user_id=l.user_id AND a.kb_id=l.kb;
