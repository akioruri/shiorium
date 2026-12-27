-- Do not repeatedly select a failed passage. A profile is independent of
-- credentials, and a lease also deduplicates work between server processes.
WITH candidate AS MATERIALIZED (
 SELECT p.revision,p.ordinal,p.body,l.settings_revision
 FROM vector_sources l JOIN passages p ON p.revision=l.version
 LEFT JOIN passage_jobs j ON j.revision=p.revision AND j.ordinal=p.ordinal AND j.profile=$2
 WHERE l.embedder=$1 AND l.embedder_target=$3 AND p.profile IS DISTINCT FROM $2
   AND (j.revision IS NULL OR j.next_attempt<=now())
   AND NOT EXISTS (SELECT FROM passage_jobs paused JOIN vector_sources src ON src.version=paused.revision
       WHERE paused.model=$1 AND paused.profile=$2 AND src.embedder=$1 AND src.embedder_target=$3
         AND (paused.category='authorization' OR
             (paused.category='rate_limit' AND paused.next_attempt>now())))
 ORDER BY p.revision,p.ordinal LIMIT 1 FOR UPDATE OF p SKIP LOCKED
), claim AS (
 INSERT INTO passage_jobs(revision,ordinal,model,profile,lease,next_attempt)
 SELECT revision,ordinal,$1,$2,$4,now()+interval '1 minute' FROM candidate
 ON CONFLICT(revision,ordinal,profile) DO UPDATE SET
   lease=$4,model=$1,updated=now(),next_attempt=excluded.next_attempt
 WHERE passage_jobs.next_attempt<=now()
 RETURNING revision,ordinal,attempts
)
SELECT c.revision,c.ordinal,c.body,c.settings_revision,j.attempts
FROM candidate c JOIN claim j USING(revision,ordinal)
