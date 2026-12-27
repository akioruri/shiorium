-- Summaries and job metadata only. Original bodies are retrieved on demand.
WITH library AS (
    SELECT k.id FROM knowledge_bases k
    JOIN knowledge_base_permissions p ON p.kb_id=k.id
    JOIN users u ON u.id=p.user_id
    WHERE k.id=$1 AND u.id=$2 AND p.can_read AND NOT u.disabled AND NOT u.suspended
), docs AS (
    SELECT d.id,d.name,d.folder_id,d.active_version,d.latest_version
    FROM documents d JOIN library l ON d.kb_id=l.id
), history AS (
    SELECT d.id AS document, d.name, v.id, v.revision, v.extension, v.created_at,
           j.state, j.processed,j.total,j.attempts,j.error_code, d.active_version=v.id AS active
    FROM docs d JOIN document_versions v ON d.id=v.document_id
    JOIN indexing_jobs j ON j.version_id=v.id
)
SELECT jsonb_build_object(
    'folders',coalesce((SELECT jsonb_agg(jsonb_build_object('id',f.id,'name',f.name,
        'parent_id',f.parent_id,'created_at',f.created_at) ORDER BY f.name,f.id)
        FROM folders f JOIN library l ON f.kb_id=l.id),'[]'::jsonb),
    'documents',coalesce((SELECT jsonb_agg(to_jsonb(row) ORDER BY row.updated DESC,row.name) FROM (
        SELECT d.id,d.name,d.folder_id,d.active_version AS version, v.revision,v.extension, v.profile=$3 AS compatible,
               h.created_at AS updated, h.state, h.revision AS latest_revision,h.id AS latest_id,
               size.chunks, size.body_bytes
        FROM docs d JOIN history h ON d.latest_version=h.id
        LEFT JOIN document_versions v ON d.active_version=v.id
        CROSS JOIN LATERAL (
            SELECT count(*) AS chunks, coalesce(sum(octet_length(c.body)),0) AS body_bytes
            FROM chunks c WHERE c.version_id=d.active_version AND c.kb_id=$1
        ) size
    ) row),'[]'::jsonb),
    'jobs',coalesce((SELECT jsonb_agg(to_jsonb(j) ORDER BY j.created_at DESC) FROM (
        SELECT * FROM history ORDER BY created_at DESC LIMIT 100
    ) j),'[]'::jsonb),
    'versions',(SELECT count(*) FROM history),
    'pending',(SELECT count(*) FROM history WHERE state NOT IN ('done','cancelled','failed')),
    'failed',(SELECT count(*) FROM history WHERE state='failed')
) FROM library
