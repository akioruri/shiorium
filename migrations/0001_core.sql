CREATE EXTENSION IF NOT EXISTS vector;
CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE TABLE users (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    issuer text NOT NULL, subject text NOT NULL,
    disabled boolean NOT NULL DEFAULT false,
    suspended boolean NOT NULL DEFAULT false,
    UNIQUE (issuer, subject)
);
CREATE TABLE knowledge_bases (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    slug text NOT NULL UNIQUE CHECK (slug <> ''),
    name text NOT NULL, description text NOT NULL DEFAULT '',
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE knowledge_base_permissions (
    user_id uuid NOT NULL REFERENCES users ON DELETE CASCADE,
    kb_id uuid NOT NULL REFERENCES knowledge_bases ON DELETE CASCADE,
    can_read boolean NOT NULL DEFAULT false,
    can_download boolean NOT NULL DEFAULT false,
    can_history boolean NOT NULL DEFAULT false,
    PRIMARY KEY(user_id,kb_id)
);
CREATE TABLE documents (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    kb_id uuid NOT NULL REFERENCES knowledge_bases ON DELETE CASCADE,
    name text NOT NULL CHECK (name <> ''),
    active_version uuid, latest_version uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE(kb_id,name), UNIQUE(kb_id,id)
);
CREATE TABLE document_versions (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    kb_id uuid NOT NULL, document_id uuid NOT NULL,
    revision bigint NOT NULL CHECK(revision > 0),
    extension text NOT NULL, content_hash text NOT NULL, object_key text NOT NULL,
    profile text NOT NULL, dimensions int NOT NULL CHECK(dimensions > 0),
    settings jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY(kb_id,document_id) REFERENCES documents(kb_id,id) ON DELETE CASCADE,
    UNIQUE(document_id,revision), UNIQUE(document_id,id), UNIQUE(kb_id,id,profile,dimensions)
);
ALTER TABLE documents ADD FOREIGN KEY(id,active_version) REFERENCES document_versions(document_id,id);
ALTER TABLE documents ADD FOREIGN KEY(id,latest_version) REFERENCES document_versions(document_id,id);

CREATE TABLE indexing_jobs (
    version_id uuid PRIMARY KEY REFERENCES document_versions ON DELETE CASCADE,
    state text NOT NULL DEFAULT 'pending'
        CHECK (state IN ('pending','parsing','chunking','embedding','indexing','done','failed','cancelled')),
    attempts int NOT NULL DEFAULT 0, lease uuid, lease_until timestamptz,
    ready_at timestamptz NOT NULL DEFAULT now(),
    total int NOT NULL DEFAULT 0, processed int NOT NULL DEFAULT 0,
    billed_tokens bigint NOT NULL DEFAULT 0,
    error_code text, created_at timestamptz NOT NULL DEFAULT now(),
    CHECK((lease IS NULL) = (lease_until IS NULL))
);
CREATE INDEX jobs_ready ON indexing_jobs(ready_at,lease_until) WHERE state NOT IN ('done','failed','cancelled');

CREATE TABLE embedding_cache (
    kb_id uuid NOT NULL REFERENCES knowledge_bases ON DELETE CASCADE,
    profile text NOT NULL, input_hash text NOT NULL,
    embedding vector NOT NULL,
    PRIMARY KEY(kb_id,profile,input_hash)
);
CREATE TABLE chunks (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    kb_id uuid NOT NULL, version_id uuid NOT NULL, ordinal int NOT NULL,
    section jsonb NOT NULL, body text NOT NULL, content_hash text NOT NULL,
    byte_start bigint NOT NULL, byte_end bigint NOT NULL,
    tokens int NOT NULL CHECK(tokens > 0), terms tsvector NOT NULL,
    identifiers text[] NOT NULL, profile text NOT NULL,
    dimensions int NOT NULL, embedding vector NOT NULL,
    UNIQUE(version_id,ordinal),
    FOREIGN KEY (kb_id,version_id,profile,dimensions)
        REFERENCES document_versions(kb_id,id,profile,dimensions) ON DELETE CASCADE,
    CHECK (vector_dims(embedding)=dimensions),
    CHECK (byte_start >= 0 AND byte_end > byte_start)
);
CREATE INDEX chunks_kb ON chunks(kb_id,version_id);
CREATE INDEX chunks_terms ON chunks USING gin(terms);
CREATE INDEX chunks_identifiers ON chunks USING gin(identifiers);
CREATE INDEX chunks_trgm ON chunks USING gin(body gin_trgm_ops);
