ALTER TABLE revisions ADD COLUMN automatic_tags boolean NOT NULL DEFAULT false;
ALTER TABLE items ADD COLUMN wiki_tag text CHECK (wiki_tag IS NULL OR kind='wiki');
CREATE UNIQUE INDEX one_tag_page ON items(kb,wiki_tag) WHERE NOT deleted AND wiki_tag IS NOT NULL;
ALTER TABLE wiki_tasks ADD COLUMN tag_key text;
CREATE UNIQUE INDEX one_tag_job ON wiki_tasks(destination,tag_key)
 WHERE tag_key IS NOT NULL AND state IN ('queued','review','failed');
CREATE INDEX revisions_tags ON revisions USING gin(tags);

-- Retire the old per-document pipeline. Keep explicit synthesis and human edits.
UPDATE wiki_tasks SET state='superseded' WHERE destination IS NULL AND state IN ('queued','review','failed');
UPDATE items i SET deleted=true FROM revisions r
 WHERE i.kind='wiki' AND i.current_id=r.id AND r.origin='worker'
 AND EXISTS (SELECT FROM wiki_tasks t WHERE t.target=i.id AND t.destination IS NULL);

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
   SELECT FROM unnest(t.evidence) ref WHERE NOT EXISTS(
     SELECT FROM live_knowledge l JOIN personal_access la ON la.kb_id=l.kb AND la.user_id=l.user_id
     WHERE l.version=ref AND l.kind='document' AND l.user_id=a.user_id
     AND la.generator IS NOT DISTINCT FROM a.generator
     AND (l.kb=a.kb_id OR (t.tag_key IS NULL AND l.kb=ANY(a.dependencies)))
   ));
