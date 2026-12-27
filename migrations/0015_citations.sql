-- The offsets are half-open UTF-8 ranges into the immutable revision.
-- Older passages keep their original ordinal and can still be opened.
ALTER TABLE passages
  ADD COLUMN byte_start bigint,
  ADD COLUMN byte_end bigint,
  ADD COLUMN page_number integer,
  ADD CONSTRAINT valid_location CHECK (byte_start>=0 AND byte_end>byte_start AND page_number>0);

CREATE INDEX decisions_first ON disputes(first_version);
CREATE INDEX decisions_second ON disputes(second_version);
CREATE INDEX passages_profile ON passages(profile) WHERE profile IS NOT NULL;

-- Scope decisions to current evidence and to the caller's live permissions.
-- A change of version immediately retires the old annotation on every page.
CREATE FUNCTION evidence_conflicts(actor uuid, ver uuid, refs uuid[])
RETURNS jsonb LANGUAGE sql STABLE AS $$
  SELECT coalesce(jsonb_agg(to_jsonb(d)-'user_id' ORDER BY d.decision IS NOT NULL,d.id),'[]'::jsonb)
  FROM current_disputes d
  WHERE d.user_id=actor AND (d.first_version=ver OR d.second_version=ver
      OR d.first_version=ANY(refs) OR d.second_version=ANY(refs));
$$;
