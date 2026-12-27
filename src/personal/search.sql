-- Select matching passage IDs with GIN before touching the live view. Avoid
-- carrying whole documents or excerpts through grouping and window sorts.
WITH lexical AS (
 SELECT p.revision,p.ordinal,
    CASE WHEN strpos(lower(p.body),lower($3))>0 THEN 3.0
         WHEN cardinality($12::text[])>0 THEN 2.0 ELSE 1.0 END
      + CASE WHEN cardinality($13::text[])>0 THEN
          hits.coverage::float8/cardinality($13)*0.7 ELSE 0 END AS score
 FROM passages p
 CROSS JOIN LATERAL (
   SELECT count(*) AS coverage FROM unnest($13::text[]) term
   WHERE p.terms @@ to_tsquery('simple',term)
 ) hits
 WHERE (p.body ILIKE $11 ESCAPE '\' OR p.terms @@ to_tsquery('simple',nullif($4,'')))
   AND p.body ~* ALL($12::text[])
   AND (strpos(lower(p.body),lower($3))>0 OR cardinality($12)>0 OR hits.coverage>=$14)
), best_text AS (
 SELECT DISTINCT ON (revision) revision,ordinal,score FROM lexical
 ORDER BY revision,score DESC,ordinal
), titles AS (
 SELECT r.id AS revision FROM revisions r
 WHERE (strpos(lower(r.title),lower($3))>0 AND r.title ~* ALL($12::text[]))
    OR EXISTS (SELECT FROM unnest(r.tags) tag WHERE lower(tag)=lower($3))
), semantic AS (
 SELECT DISTINCT ON (p.revision) p.revision,p.ordinal,
    CASE WHEN p.profile=$5 THEN 1-(p.embedding <=> $6::vector) END AS score
 FROM passages p JOIN items i ON i.current_id=p.revision
 WHERE $6::vector IS NOT NULL AND p.profile=$5 AND p.embedding IS NOT NULL
   AND i.kb=$2 AND NOT i.deleted
 ORDER BY p.revision,score DESC NULLS LAST,p.ordinal
), matches AS (
 SELECT revision,coalesce(t.ordinal,s.ordinal) AS ordinal,
        CASE WHEN h.revision IS NOT NULL THEN 4 ELSE coalesce(t.score,0) END AS lexical,
        s.score AS semantic
 FROM best_text t FULL JOIN titles h USING(revision)
 FULL JOIN (SELECT * FROM semantic WHERE score>0) s USING(revision)
), visible AS (
 SELECT l.id,l.version,l.created,m.ordinal,m.lexical,m.semantic
 FROM matches m JOIN live_knowledge l ON l.version=m.revision
 WHERE l.user_id=$1 AND ($2::uuid IS NULL OR l.kb=$2)
   AND ($8::text IS NULL OR l.kind=$8)
   AND ($10::text IS NULL OR CASE WHEN $10='' THEN cardinality(l.tags)=0
       ELSE EXISTS(SELECT FROM unnest(l.tags) tag WHERE lower(tag)=lower($10)) END)
), ranked AS (
 SELECT *,row_number() OVER (ORDER BY lexical DESC,created DESC,id) lr,
   row_number() OVER (ORDER BY semantic DESC NULLS LAST,id) sr FROM visible
), scored AS MATERIALIZED (
 SELECT *, (CASE WHEN lexical>0 THEN 1.0/(60+lr) ELSE 0 END
          + CASE WHEN semantic>0 THEN 1.0/(60+sr) ELSE 0 END) relevance
 FROM ranked
), priorities AS (
 -- Promote a winning source only when both current versions are visible hits.
 SELECT d.winner,max(greatest(x.relevance,y.relevance)) AS relevance
 FROM current_disputes d JOIN scored x ON x.version=d.first_version
 JOIN scored y ON y.version=d.second_version
 WHERE d.user_id=$1 AND d.winner IS NOT NULL GROUP BY d.winner
), page AS (
 SELECT s.id,s.version,s.ordinal,s.created,r.title,r.tags,r.sources,i.kb,i.kind,
        f.info->>'format' AS format,coalesce(f.bytes,octet_length(r.body)) AS bytes,
        greatest(s.relevance,w.relevance) AS score,w.winner IS NOT NULL AS preferred
 FROM scored s JOIN revisions r ON r.id=s.version JOIN items i ON i.id=s.id
 LEFT JOIN priorities w ON w.winner=s.version
 LEFT JOIN revision_files rf ON rf.revision=s.version LEFT JOIN file_assets f ON f.id=rf.asset
 ORDER BY CASE WHEN $9='name' THEN lower(r.title) END,
   CASE WHEN $9='oldest' THEN s.created END,
   CASE WHEN $9='size' THEN coalesce(f.bytes,octet_length(r.body)) END DESC,
   CASE WHEN $9='latest' THEN s.created END DESC,
   score DESC,preferred DESC,s.created DESC,s.id
 LIMIT 101 OFFSET $7
)
SELECT jsonb_build_object('id',r.id,'version',r.version,'title',r.title,'kb',r.kb,
 'kind',r.kind,'tags',r.tags,'updated',r.created,'format',r.format,'bytes',r.bytes,
 'passage',CASE WHEN p.ordinal IS NOT NULL THEN jsonb_build_object(
   'ordinal',p.ordinal,'section',p.section,'text',p.body,
   'byte_start',p.byte_start,'byte_end',p.byte_end,
   'page',coalesce(p.page_number,CASE WHEN r.format IS NOT NULL AND p.byte_start IS NOT NULL THEN 1 END)) END,
 'conflicts',evidence_conflicts($1,r.version,r.sources))
FROM page r LEFT JOIN passages p ON p.revision=r.version AND p.ordinal=r.ordinal
ORDER BY CASE WHEN $9='name' THEN lower(r.title) END,
 CASE WHEN $9='oldest' THEN r.created END, CASE WHEN $9='size' THEN r.bytes END DESC,
 CASE WHEN $9='latest' THEN r.created END DESC,r.score DESC,r.preferred DESC,r.created DESC,r.id
