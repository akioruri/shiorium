-- A removed library keeps its documents, revisions and permissions. All serving,
-- retrieval and worker views already depend on personal_access.
ALTER TABLE personal_libraries
    ADD COLUMN removed_at timestamptz,
    ADD COLUMN management_version uuid NOT NULL DEFAULT gen_random_uuid();

CREATE OR REPLACE VIEW personal_access AS
 SELECT p.*,l.workspace,l.dependencies,l.generator,l.embedder,l.policy
 FROM knowledge_base_permissions p JOIN personal_libraries l ON l.kb=p.kb_id
 JOIN workspaces w ON w.id=l.workspace AND w.owner_id=p.user_id
 JOIN users u ON u.id=p.user_id
 WHERE p.can_read AND NOT u.disabled AND NOT u.suspended AND l.removed_at IS NULL;

