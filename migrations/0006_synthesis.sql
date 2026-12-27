ALTER TABLE wiki_tasks ADD COLUMN destination uuid REFERENCES personal_libraries,
 ADD COLUMN evidence uuid[] NOT NULL DEFAULT '{}', ADD COLUMN topic text;
-- Only complete, current source sets with a compatible data destination qualify.
CREATE VIEW available_tasks AS
 SELECT t.id,t.model,t.state,t.created,t.draft,t.source,t.target,t.baseline,t.topic,
        a.user_id,a.kb_id AS kb,a.policy,a.can_edit,
        CASE WHEN t.destination IS NULL THEN ARRAY[t.source] ELSE t.evidence END AS refs
 FROM wiki_tasks t JOIN live_knowledge s ON s.version=t.source
 JOIN personal_access a ON a.user_id=s.user_id AND a.kb_id=coalesce(t.destination,s.kb)
 WHERE a.generator=t.model AND s.kind='document' AND NOT EXISTS (
   SELECT FROM unnest(t.evidence) ref WHERE NOT EXISTS(
     SELECT FROM live_knowledge l JOIN personal_access la ON la.kb_id=l.kb AND la.user_id=l.user_id
     WHERE l.version=ref AND l.kind='document' AND l.user_id=a.user_id AND la.generator=t.model
     AND (l.kb=a.kb_id OR l.kb=ANY(a.dependencies))
   ));
