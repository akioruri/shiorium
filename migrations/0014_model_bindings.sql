-- A library authorizes a destination, not just an alias which can be reused.
-- Existing database connections have an immutable, known destination.
-- Legacy environment aliases have no previous endpoint on record and need
-- confirmation by their owner before sending any data.
ALTER TABLE personal_libraries
  ADD COLUMN settings_revision uuid NOT NULL DEFAULT gen_random_uuid(),
  ADD COLUMN generator_target jsonb,
  ADD COLUMN embedder_target jsonb;

UPDATE personal_libraries l SET generator_target =
  jsonb_build_array(c.kind,c.config->>'endpoint',c.config->>'model',NULL::int)
FROM service_connections c WHERE c.kind='generator' AND l.generator=c.name;
UPDATE personal_libraries l SET embedder_target =
  jsonb_build_array(c.kind,c.config->>'endpoint',c.config->>'model',c.config->'dimensions')
FROM service_connections c WHERE c.kind='embedder' AND l.embedder=c.name;
