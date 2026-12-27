-- Never disclose a hidden page if any original is deleted or no longer authorized.
-- Only editors with history access can reconcile superseded citations.
SELECT jsonb_build_object('id',i.id,'version',r.id,'kb',i.kb,'kind','wiki','title',r.title,
 'wiki_tag',i.wiki_tag,'text',CASE WHEN $3::uuid IS NOT NULL THEN r.body END,'tags',r.tags,
 'links',ARRAY(SELECT id FROM live_knowledge WHERE user_id=$1 AND kb=i.kb AND id=ANY(r.links)),
 'sources',e.versions,'evidence',e.details)
FROM repairable_pages e
JOIN items i ON i.id=e.id
JOIN revisions r ON r.id=e.version
WHERE e.user_id=$1 AND e.kb=$2 AND ($3 IS NULL OR i.id=$3)
ORDER BY r.created DESC,i.id
