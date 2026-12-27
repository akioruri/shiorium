-- Check each exact evidence ID using items_active. Originals cannot themselves
-- carry evidence. Fail closed on malformed source rows. A second expansion of
-- personal_access through live_knowledge could cross-join every library with
-- every revision for every job in the workspace.
CREATE OR REPLACE VIEW available_tasks AS
 SELECT t.id,t.model,t.state,t.created,t.draft,t.source,t.target,t.baseline,t.topic,
        a.user_id,a.kb_id AS kb,a.policy,a.can_edit,t.evidence AS refs,t.tag_key
 FROM wiki_tasks t JOIN personal_access a ON a.kb_id=t.destination
 WHERE (a.generator=t.model OR (t.tag_key IS NOT NULL AND a.generator IS NULL AND t.model=''))
 AND cardinality(t.evidence)>0
 AND (t.target IS NULL OR EXISTS (
   SELECT FROM items i WHERE i.id=t.target AND i.kb=t.destination
    AND NOT i.deleted AND i.current_id=t.baseline))
 AND NOT EXISTS (
   SELECT FROM unnest(t.evidence) ref WHERE NOT coalesce((
     SELECT true
     FROM items i JOIN personal_access la ON la.kb_id=i.kb AND la.user_id=a.user_id
     JOIN revisions r ON r.id=i.current_id
     WHERE i.current_id=ref AND i.kind='document' AND NOT i.deleted AND cardinality(r.sources)=0
       AND la.generator IS NOT DISTINCT FROM a.generator
       AND (i.kb=a.kb_id OR (t.tag_key IS NULL AND i.kb=ANY(a.dependencies)))
     LIMIT 1
   ),false));
