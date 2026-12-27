-- Count distinct current originals, including documents with no tag.
WITH grouped AS (
 SELECT l.kb, lower(coalesce(t.tag,'')) AS key, min(coalesce(t.tag,'')) AS label,
        count(DISTINCT l.id) AS documents
 FROM live_knowledge l LEFT JOIN LATERAL unnest(l.tags) t(tag) ON true
 WHERE l.user_id=$1 AND ($2::uuid IS NULL OR l.kb=$2) AND l.kind='document'
 GROUP BY l.kb,lower(coalesce(t.tag,''))
)
SELECT jsonb_build_object('kb',g.kb,'tag',g.label,'documents',g.documents,
 'page',p.id,'published_documents',cardinality(p.sources),'state',job.state)
FROM grouped g
LEFT JOIN items i ON i.kb=g.kb AND i.wiki_tag=g.key AND NOT i.deleted
LEFT JOIN live_knowledge p ON p.id=i.id AND p.user_id=$1
LEFT JOIN available_tasks job ON job.kb=g.kb AND job.user_id=$1 AND job.tag_key=g.key
 AND job.state IN ('queued','failed','review')
ORDER BY g.documents DESC,g.key,g.kb
