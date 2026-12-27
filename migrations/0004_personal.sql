-- Keep the legacy lab tables isolated. No destructive changes to existing documents.
CREATE TABLE workspaces(id uuid PRIMARY KEY DEFAULT gen_random_uuid(), owner_id uuid NOT NULL UNIQUE REFERENCES users, name text NOT NULL);
CREATE TABLE personal_libraries(
 kb uuid PRIMARY KEY REFERENCES knowledge_bases, workspace uuid NOT NULL REFERENCES workspaces,
 policy text NOT NULL DEFAULT 'semi' CHECK(policy IN ('auto','semi','review')),
 generator text, embedder text, dependencies uuid[] NOT NULL DEFAULT '{}');
CREATE TABLE items(
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(), kb uuid NOT NULL REFERENCES personal_libraries,
 kind text NOT NULL CHECK(kind IN ('document','wiki')), current_id uuid, deleted boolean NOT NULL DEFAULT false,
 UNIQUE(id,kb));
CREATE TABLE revisions(
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(), item uuid NOT NULL REFERENCES items,
 title text NOT NULL CHECK(length(title) BETWEEN 1 AND 255), body text NOT NULL,
 tags text[] NOT NULL, links uuid[] NOT NULL, sources uuid[] NOT NULL,
 digest text NOT NULL, author_id uuid NOT NULL REFERENCES users, origin text NOT NULL,
 created timestamptz NOT NULL DEFAULT now(), UNIQUE(item,id));
ALTER TABLE items ADD FOREIGN KEY(id,current_id) REFERENCES revisions(item,id);
CREATE INDEX revisions_item ON revisions(item,created DESC);
CREATE INDEX revisions_sources ON revisions USING gin(sources);
CREATE INDEX items_kb ON items(kb);
CREATE TABLE passages(
 revision uuid REFERENCES revisions, ordinal int, section jsonb NOT NULL,
 body text NOT NULL, terms tsvector NOT NULL, embedding vector, profile text,
 PRIMARY KEY(revision,ordinal));
CREATE INDEX passages_terms ON passages USING gin(terms);
CREATE INDEX passages_text ON passages USING gin(body gin_trgm_ops);
CREATE TABLE knowledge_events(
 actor uuid REFERENCES users, request_id uuid, fingerprint text NOT NULL, result jsonb NOT NULL,
 operation text NOT NULL, origin text NOT NULL, created timestamptz NOT NULL DEFAULT now(),
 PRIMARY KEY(actor,request_id));
CREATE TABLE wiki_tasks(
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(), source uuid NOT NULL REFERENCES revisions,
 model text NOT NULL, state text NOT NULL DEFAULT 'queued', draft text, target uuid REFERENCES items,
 baseline uuid REFERENCES revisions, created timestamptz NOT NULL DEFAULT now());
CREATE TABLE disputes(
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(), kb uuid REFERENCES personal_libraries,
 first_version uuid NOT NULL REFERENCES revisions, second_version uuid NOT NULL REFERENCES revisions,
 reason text NOT NULL, decision text, resolved_by uuid REFERENCES users,
 CHECK(first_version<>second_version));
-- The personal release permits original documents as evidence, never derived pages.
CREATE VIEW personal_access AS
 SELECT p.*,l.workspace,l.dependencies,l.generator,l.embedder,l.policy
 FROM knowledge_base_permissions p JOIN personal_libraries l ON l.kb=p.kb_id
 JOIN workspaces w ON w.id=l.workspace AND w.owner_id=p.user_id
 JOIN users u ON u.id=p.user_id WHERE p.can_read AND NOT u.disabled AND NOT u.suspended;
CREATE VIEW live_knowledge AS
 SELECT i.id,i.kb,i.kind,r.id version,r.title,r.body,r.tags,r.links,r.sources,r.created,a.user_id,a.embedder
 FROM items i JOIN revisions r ON r.id=i.current_id JOIN personal_access a ON a.kb_id=i.kb
 WHERE NOT i.deleted AND NOT EXISTS (
  SELECT FROM unnest(r.sources) s WHERE NOT EXISTS(
   SELECT FROM items d JOIN personal_access da ON da.kb_id=d.kb AND da.user_id=a.user_id
   WHERE d.current_id=s AND NOT d.deleted AND d.kind='document'
     AND (d.kb=i.kb OR (da.workspace=a.workspace AND d.kb=ANY(a.dependencies)))
 ));
