-- A new original can invalidate multiple pages. Coalesce work on the latest
-- complete set of versions, retaining any human-edited page for review.
INSERT INTO wiki_tasks(source,model,destination,evidence,topic,target,baseline)
SELECT $2,a.generator,i.kb,array_agg(d.current_id ORDER BY refs.n),r.title,i.id,r.id
FROM items i JOIN revisions r ON r.id=i.current_id
JOIN personal_access a ON a.kb_id=i.kb
CROSS JOIN LATERAL unnest(r.sources) WITH ORDINALITY AS refs(ver,n)
JOIN revisions old ON old.id=refs.ver JOIN items d ON old.item=d.id
WHERE i.wiki_tag IS NULL AND i.kind='wiki' AND NOT i.deleted AND a.generator IS NOT NULL AND a.user_id=$3
 AND EXISTS(SELECT FROM revisions orig WHERE orig.item=$1 AND orig.id=ANY(r.sources))
 AND EXISTS(SELECT FROM wiki_tasks t WHERE t.target=i.id AND t.destination IS NOT NULL AND t.state='published')
GROUP BY a.generator,i.kb,r.title,i.id,r.id
HAVING bool_and(NOT d.deleted)
