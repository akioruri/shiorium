-- Scores, ranks and adjacent chunks never include documents outside the ACL.
WITH allowed AS MATERIALIZED (
    SELECT c.*, d.id AS document_id, d.name
    FROM users u
    JOIN knowledge_base_permissions p ON p.user_id=u.id AND p.can_read
    JOIN documents d ON d.kb_id=p.kb_id
    JOIN chunks c ON c.version_id=d.active_version AND c.kb_id=d.kb_id
    WHERE u.id=$1 AND NOT u.disabled AND NOT u.suspended
      AND ($2::uuid[] IS NULL OR p.kb_id=ANY($2))
      AND ($3::uuid[] IS NULL OR d.id=ANY($3))
      AND ($4::text IS NULL OR c.section ? $4)
),
lexical AS (
    SELECT id, identifiers && $9::text[] AS exact,
           terms @@ to_tsquery('simple',nullif($14,'')) AS context_match,
           row_number() OVER (ORDER BY
                ($13::boolean AND identifiers && $9::text[]) DESC,
                coalesce(ts_rank_cd(terms, q.query, 32),0) + similarity(body,$7) DESC, name,ordinal,id) AS pos
    FROM allowed, (SELECT to_tsquery('simple',nullif($8,'')) AS query) q
    WHERE $10 AND (terms @@ q.query OR identifiers && $9::text[] OR body % $7 OR strpos(lower(body),lower($7))>0)
    ORDER BY pos LIMIT ($11::integer*5)
),
semantic AS (
    SELECT id,row_number() OVER (ORDER BY embedding <=> $5::vector,name,ordinal,id) AS pos
    FROM allowed WHERE $5::vector IS NOT NULL AND profile=$6 AND dimensions=vector_dims($5::vector)
    ORDER BY pos LIMIT ($11*5)
),
ranked AS (
    SELECT coalesce(l.id,s.id) AS id,l.pos AS keyword_rank,s.pos AS vector_rank,
           (coalesce(1.0/(60+l.pos),0)+coalesce(1.0/(60+s.pos),0)
           + CASE WHEN $13 AND l.exact THEN
                -- A bounded bonus for matching independent query terms.
                -- Repeated occurrences of an identifier do not earn extra points.
                CASE WHEN l.context_match THEN 0.003 ELSE 0.002 END
             ELSE 0 END)::float8 AS score
    FROM lexical l FULL JOIN semantic s USING(id)
),
unique_hits AS (
    SELECT DISTINCT ON (a.document_id,a.content_hash) a.id, r.score,r.keyword_rank,r.vector_rank
    FROM ranked r JOIN allowed a ON a.id=r.id
    ORDER BY a.document_id,a.content_hash,r.score DESC,a.ordinal
),
top_hits AS (
    SELECT * FROM unique_hits ORDER BY score DESC,id LIMIT $11
)
SELECT a.id,a.kb_id,a.document_id,a.name,a.version_id,a.section,a.body,a.ordinal,a.byte_start,a.byte_end,
       t.score,t.keyword_rank,t.vector_rank,
       CASE WHEN t.vector_rank IS NOT NULL THEN 1 - (a.embedding <=> $5::vector) END AS cosine_similarity,
       CASE WHEN $12 THEN coalesce((SELECT jsonb_agg(jsonb_build_object('id',n.id,'body',n.body,'section',n.section) ORDER BY n.ordinal)
           FROM allowed n WHERE n.version_id=a.version_id AND n.ordinal IN (a.ordinal-1,a.ordinal+1)), '[]'::jsonb)
       ELSE '[]'::jsonb END AS neighbors
FROM top_hits t JOIN allowed a ON a.id=t.id ORDER BY t.score DESC,t.id
