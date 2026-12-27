-- A managed Wiki must cite exactly the current originals of its tag.
-- The same predicate guards direct saves, repair candidates and restores.
CREATE FUNCTION tag_sources_match(uuid,text,uuid[]) RETURNS boolean
LANGUAGE sql STABLE AS $$
 SELECT CASE WHEN $2 IS NULL THEN true ELSE (
   SELECT count(*)=cardinality($3) AND count(*)>0 AND bool_and(i.current_id=ANY($3))
   FROM items i JOIN revisions r ON r.id=i.current_id
   WHERE i.kb=$1 AND NOT i.deleted AND i.kind='document'
     AND EXISTS(SELECT FROM unnest(r.tags) label WHERE lower(label)=$2)
 ) END
$$;

-- Only show derived metadata while every citation is still accessible.
CREATE VIEW revision_history AS
SELECT i.id,i.kb,i.kind,i.current_id,i.deleted,r.id AS version,r.created,r.origin,a.user_id,
 CASE WHEN known.ok THEN r.title END AS title,
 CASE WHEN known.ok THEN octet_length(r.body) END AS bytes,
 CASE WHEN NOT known.ok THEN 'sources'
      WHEN i.wiki_tag IS NOT NULL AND i.deleted AND EXISTS (
        SELECT FROM items p WHERE p.kb=i.kb AND p.wiki_tag=i.wiki_tag AND NOT p.deleted
      ) THEN 'duplicate'
      WHEN NOT tag_sources_match(i.kb,i.wiki_tag,r.sources) THEN 'membership'
 END AS blocked
FROM revisions r JOIN items i ON i.id=r.item
JOIN personal_access a ON a.kb_id=i.kb AND a.can_history
CROSS JOIN LATERAL (
 SELECT NOT EXISTS(
   SELECT FROM unnest(r.sources) ver WHERE NOT EXISTS(
     SELECT FROM items d JOIN personal_access da ON da.kb_id=d.kb AND da.user_id=a.user_id
     WHERE d.current_id=ver AND NOT d.deleted AND d.kind='document'
       AND (d.kb=i.kb OR (da.workspace=a.workspace AND d.kb=ANY(a.dependencies)))
   )
 ) AS ok
) known;

-- Keep pending counts and editable recovery candidates under identical grants.
CREATE VIEW repairable_pages AS
SELECT i.id,i.kb,a.user_id,r.id AS version,e.versions,e.details
FROM items i JOIN revisions r ON r.id=i.current_id
JOIN personal_access a ON a.kb_id=i.kb
CROSS JOIN LATERAL (
 SELECT array_agg(d.current_id ORDER BY s.n) AS versions,
        jsonb_agg(jsonb_build_object('id',d.id,'title',latest.title,'version',d.current_id,
                 'previous',s.ver) ORDER BY s.n) AS details
 FROM unnest(r.sources) WITH ORDINALITY s(ver,n)
 JOIN revisions old ON old.id=s.ver
 JOIN items d ON d.id=old.item AND d.kind='document' AND NOT d.deleted
 JOIN revisions latest ON latest.id=d.current_id
 JOIN personal_access da ON da.kb_id=d.kb AND da.user_id=a.user_id AND da.can_history
 WHERE d.kb=i.kb OR (da.workspace=a.workspace AND d.kb=ANY(a.dependencies))
 HAVING count(*)=cardinality(r.sources) AND bool_or(d.current_id<>s.ver)
) e
WHERE a.can_history AND a.can_edit AND NOT i.deleted AND i.kind='wiki'
 AND (i.wiki_tag IS NULL OR r.origin<>'worker')
 AND tag_sources_match(i.kb,i.wiki_tag,e.versions)
 AND NOT EXISTS (SELECT FROM available_tasks t WHERE t.target=i.id AND t.state IN ('queued','review','failed'))
;

CREATE INDEX wiki_tasks_active_target ON wiki_tasks(target)
 WHERE state IN ('queued','review','failed');
CREATE INDEX wiki_tasks_queue ON wiki_tasks(created,id) WHERE state='queued';
