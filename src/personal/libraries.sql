-- Aggregate each view once per request. Correlated counts repeatedly expand
-- the same source/permission checks for every library in a large workspace.
WITH jobs AS MATERIALIZED (
 SELECT kb,count(*) FILTER(WHERE state IN ('review','failed')) AS attention,
        count(*) FILTER(WHERE state='queued' AND can_edit) AS queued
 FROM available_tasks WHERE user_id=$1 AND state IN ('review','failed','queued') GROUP BY kb
), flags AS MATERIALIZED (
 SELECT kb,count(*) AS pending FROM current_disputes WHERE user_id=$1 AND decision IS NULL GROUP BY kb
), repairs AS MATERIALIZED (
 SELECT kb,count(*) AS repairs FROM repairable_pages WHERE user_id=$1 GROUP BY kb
), totals AS MATERIALIZED (
 SELECT kb,count(*) FILTER(WHERE kind='document') AS documents,
           count(*) FILTER(WHERE kind='wiki') AS pages
 FROM live_knowledge WHERE user_id=$1 GROUP BY kb
), dependencies AS (
 SELECT unnest(dependencies) AS kb FROM personal_access WHERE user_id=$1
)
SELECT jsonb_build_object(
 'id',k.id,'title',k.name,'description',k.description,'workspace',a.workspace,
 'ocr_mode',l.ocr_mode,'ocr_service',l.ocr_service,'ocr_revision',l.ocr_revision,
 'policy',a.policy,'dependencies',a.dependencies,'generator',a.generator,
 'embedder',a.embedder,'management_version',l.management_version,
 'settings_revision',l.settings_revision,
 'generator_target',l.generator_target,'embedder_target',l.embedder_target,
 'history',a.can_history,'download',a.can_download,'manage',a.can_manage,
 'upload',a.can_upload,'edit',a.can_edit,'delete',a.can_delete,
 'repairs',coalesce(r.repairs,0),'attention',coalesce(j.attention,0)+coalesce(f.pending,0),
 'queued',coalesce(j.queued,0),'documents',coalesce(t.documents,0),'pages',coalesce(t.pages,0),
 'affected',coalesce(d.affected,0))
FROM personal_access a JOIN knowledge_bases k ON k.id=a.kb_id
JOIN personal_libraries l ON l.kb=k.id
LEFT JOIN jobs j ON j.kb=k.id LEFT JOIN flags f ON f.kb=k.id
LEFT JOIN repairs r ON r.kb=k.id LEFT JOIN totals t ON t.kb=k.id
LEFT JOIN (SELECT kb,count(*) AS affected FROM dependencies GROUP BY kb) d ON d.kb=k.id
WHERE a.user_id=$1 ORDER BY k.created_at,k.id
