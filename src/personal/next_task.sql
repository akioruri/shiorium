-- Claim one job without holding the transaction through generation.
WITH candidate AS MATERIALIZED (
 SELECT a.*,l.generator_target,l.settings_revision,task_decisions(a.user_id,a.refs) AS decisions,
   NOT EXISTS(SELECT FROM unnest(a.refs) ref JOIN items i ON i.current_id=ref
     JOIN personal_libraries s ON s.kb=i.kb
     WHERE s.generator_target IS DISTINCT FROM l.generator_target) AS same_destination
 FROM available_tasks a JOIN wiki_tasks t ON t.id=a.id JOIN personal_libraries l ON l.kb=a.kb
 WHERE a.state='queued' AND a.can_edit AND (t.lease_until IS NULL OR t.lease_until<now())
 ORDER BY a.created,a.id LIMIT 1 FOR UPDATE OF t SKIP LOCKED
), claimed AS (
 UPDATE wiki_tasks t SET lease=$1,lease_until=now()+interval '2 minutes'
 FROM candidate a WHERE t.id=a.id RETURNING t.id
)
SELECT a.id,a.model,a.kb,a.user_id,a.topic,a.generator_target,a.settings_revision,
 a.decisions,a.same_destination,
 ARRAY(SELECT
   CASE WHEN a.model='' THEN
          translate(r.title,chr(10)||chr(13),'  ') || chr(10) ||
          CASE WHEN n<=40 THEN
            CASE WHEN hit.pos>81 THEN '…' ELSE '' END ||
            substring(r.body FROM greatest(1,hit.pos-80) FOR 240) ||
            CASE WHEN length(r.body)>=greatest(1,hit.pos-80)+240 THEN '…' ELSE '' END
          ELSE '' END
        WHEN a.tag_key IS NULL THEN r.title||chr(10)||r.body
        WHEN budget < 8 THEN left(r.title,8)
        ELSE left(r.title,least(100,budget/3)) || chr(10) ||
          substring(r.body FROM greatest(1,hit.pos - budget/4)
                    FOR budget - least(100,budget/3) - 3)
   END
 FROM (
   SELECT ver,row_number() OVER (ORDER BY
      EXISTS(SELECT FROM jsonb_array_elements(a.decisions) d WHERE d->>'winner'=ver::text) DESC,
      original_order) AS n
   FROM unnest(a.refs) WITH ORDINALITY e(ver,original_order)
 ) evidence
 JOIN revisions r ON r.id=evidence.ver
 CROSS JOIN LATERAL (SELECT 19000/cardinality(a.refs) AS budget) limits
 CROSS JOIN LATERAL (SELECT strpos(lower(r.body),a.tag_key) AS pos) hit
 ORDER BY n) AS parts
FROM candidate a JOIN claimed t ON a.id=t.id
