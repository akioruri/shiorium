-- The caller serializes writes on the workspace. NULL selects a full rebuild.
WITH groups AS (
 SELECT lower(tag) AS key, min(tag) AS title, array_agg(i.current_id ORDER BY r.title,i.id) AS refs
 FROM items i JOIN revisions r ON r.id=i.current_id CROSS JOIN LATERAL (SELECT DISTINCT ON (lower(x)) x AS tag FROM unnest(r.tags) x ORDER BY lower(x),x) labels
 WHERE i.kb=$1 AND NOT i.deleted AND i.kind='document'
 AND ($2::text[] IS NULL OR lower(tag)=ANY($2))
 GROUP BY lower(tag)
)
INSERT INTO wiki_tasks(source,model,destination,evidence,topic,tag_key,target,baseline)
SELECT g.refs[1],coalesce(l.generator,''),l.kb,g.refs,g.title,g.key,p.id,p.current_id
FROM groups g JOIN personal_libraries l ON l.kb=$1
LEFT JOIN items p ON p.kb=l.kb AND p.wiki_tag=g.key AND NOT p.deleted
