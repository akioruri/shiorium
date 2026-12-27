-- Only a short claim and conditional publication use a database connection.
-- Leases outlive the configured provider timeouts, and can be taken over after
-- process loss. A stale worker cannot commit against another worker's lease.
ALTER TABLE wiki_tasks ADD COLUMN lease uuid, ADD COLUMN lease_until timestamptz;

CREATE TABLE passage_jobs (
  revision uuid NOT NULL, ordinal int NOT NULL, profile text NOT NULL,
  model text NOT NULL, lease uuid, attempts integer NOT NULL DEFAULT 0,
  category text, next_attempt timestamptz, updated timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY(revision,ordinal,profile),
  FOREIGN KEY(revision,ordinal) REFERENCES passages(revision,ordinal) ON DELETE CASCADE
);
CREATE INDEX passage_job_model ON passage_jobs(model,category,next_attempt);

CREATE TABLE upload_claims (
  actor uuid REFERENCES users ON DELETE CASCADE, request_id uuid, fingerprint text NOT NULL,
  lease uuid NOT NULL, lease_until timestamptz NOT NULL, failed boolean NOT NULL DEFAULT false,
  PRIMARY KEY(actor,request_id)
);
CREATE INDEX upload_claim_expiry ON upload_claims(lease_until);

-- A model only receives rulings on the evidence explicitly included in a job.
CREATE FUNCTION task_decisions(actor uuid, refs uuid[]) RETURNS jsonb LANGUAGE sql STABLE AS $$
  SELECT coalesce(jsonb_agg(jsonb_build_object(
    'first_version',d.first_version,'second_version',d.second_version,
    'first',d.first_title,'second',d.second_title,'reason',d.reason,
    'winner',d.winner,'decision',d.decision) ORDER BY d.id),'[]'::jsonb)
  FROM current_disputes d
  WHERE d.user_id=actor AND d.first_version=ANY(refs) AND d.second_version=ANY(refs)
$$;

-- Matching aliases alone are insufficient after a change of provider.
CREATE VIEW vector_sources AS
 SELECT l.version,l.kb,l.id,l.title,l.user_id,l.embedder,b.embedder_target,b.settings_revision
 FROM live_knowledge l JOIN personal_libraries b ON b.kb=l.kb
 WHERE l.embedder IS NOT NULL AND b.embedder_target IS NOT NULL
 AND NOT EXISTS (
   SELECT FROM unnest(l.sources) s JOIN items i ON i.current_id=s
   JOIN personal_libraries e ON e.kb=i.kb
   WHERE e.embedder IS DISTINCT FROM l.embedder OR e.embedder_target IS DISTINCT FROM b.embedder_target
 );
