-- Explicit lab grants, unrelated users and libraries remain read-only by default.
ALTER TABLE users ADD COLUMN can_create_library boolean NOT NULL DEFAULT false;
ALTER TABLE knowledge_base_permissions
    ADD COLUMN can_upload boolean NOT NULL DEFAULT false,
    ADD COLUMN can_edit boolean NOT NULL DEFAULT false,
    ADD COLUMN can_delete boolean NOT NULL DEFAULT false,
    ADD COLUMN can_manage boolean NOT NULL DEFAULT false;
UPDATE users SET can_create_library=true WHERE issuer='urn:shiorium:lab' AND subject='operator';
UPDATE knowledge_base_permissions p
SET can_upload=true,can_edit=true,can_delete=true,can_manage=true,can_download=true
FROM users u,knowledge_bases k
WHERE p.user_id=u.id AND p.kb_id=k.id AND p.can_read
  AND u.issuer='urn:shiorium:lab' AND u.subject='operator' AND k.slug='local-lab';

-- A web worker can only claim jobs explicitly submitted by the offline UI.
ALTER TABLE indexing_jobs ADD COLUMN web_upload boolean NOT NULL DEFAULT false;

-- Survive library deletion and restart. Never use user-supplied paths for cleanup.
CREATE TABLE lab_object_cleanup (
    kb_id uuid NOT NULL,
    digest text NOT NULL CHECK (digest ~ '^[0-9a-f]{64}$'),
    queued_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (kb_id,digest)
);
CREATE INDEX versions_by_digest ON document_versions(kb_id,content_hash);
