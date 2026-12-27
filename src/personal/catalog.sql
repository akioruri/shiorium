-- Browsing should not tokenize a query or rank every passage in the library.
SELECT jsonb_build_object('id',l.id,'version',l.version,'title',l.title,'kb',l.kb,
       'format',f.info->>'format','kind',l.kind,'tags',l.tags,'updated',l.created,'bytes',coalesce(f.bytes,octet_length(l.body)),
       'conflicts',evidence_conflicts($1,l.version,l.sources))
FROM live_knowledge l LEFT JOIN revision_files rf ON rf.revision=l.version LEFT JOIN file_assets f ON f.id=rf.asset
WHERE l.user_id=$1 AND ($2::uuid IS NULL OR l.kb=$2)
  AND ($3::text IS NULL OR l.kind=$3)
 AND ($6::text IS NULL OR CASE WHEN $6='' THEN cardinality(l.tags)=0
       ELSE EXISTS(SELECT FROM unnest(l.tags) tag WHERE lower(tag)=lower($6)) END)
ORDER BY CASE WHEN $4='name' THEN lower(l.title) END ASC,
         CASE WHEN $4='oldest' THEN l.created END ASC,
         CASE WHEN $4='size' THEN coalesce(f.bytes,octet_length(l.body)) END DESC,
         l.created DESC,l.id
LIMIT 101 OFFSET $5
