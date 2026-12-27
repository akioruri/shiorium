-- Ordinary links do not determine visibility. Suppress stale links so an
-- unavailable neighbour cannot prevent an unrelated edit or leak its ID.
SELECT to_jsonb(l)-'user_id'-'embedder'-'body'||jsonb_build_object(
 'text',l.body,'topic_outdated',NOT tag_sources_match(l.kb,i.wiki_tag,l.sources),
 'automatic_tags',r.automatic_tags,'wiki_tag',i.wiki_tag,'authority',i.authority,
 'links',ARRAY(SELECT b.id FROM live_knowledge b WHERE b.user_id=$1 AND b.kb=l.kb AND b.id=ANY(l.links)
               ORDER BY array_position(l.links,b.id)),
 'related',ARRAY(SELECT jsonb_build_object('id',b.id,'title',b.title) FROM live_knowledge b
                 WHERE b.user_id=$1 AND b.kb=l.kb AND (b.id=ANY(l.links) OR l.id=ANY(b.links))),
 'conflicts',evidence_conflicts($1,l.version,l.sources),
 'backlinks',ARRAY(SELECT b.id FROM live_knowledge b WHERE b.user_id=$1 AND $2=ANY(b.links)),
 'evidence',ARRAY(SELECT jsonb_build_object('id',e.id,'version',e.version,'title',e.title) FROM live_knowledge e
                  WHERE e.user_id=$1 AND e.version=ANY(l.sources) ORDER BY array_position(l.sources,e.version)))
FROM live_knowledge l JOIN items i ON i.id=l.id JOIN revisions r ON r.id=l.version
WHERE l.user_id=$1 AND l.id=$2 AND ($3::uuid IS NULL OR l.version=$3)
