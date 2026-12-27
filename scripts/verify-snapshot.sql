-- Compare output on both sides of a test migration or a restore. Do not print
-- source text, credential data or actual ACLs. Fail on any invalid digest.
\set ON_ERROR_STOP on
DO $$
BEGIN
 IF EXISTS(SELECT FROM revisions WHERE encode(sha256(convert_to(body,'UTF8')),'hex')<>digest) THEN
   RAISE EXCEPTION 'revision digest mismatch';
 END IF;
 IF EXISTS (SELECT FROM file_assets f CROSS JOIN LATERAL (
    SELECT string_agg(payload,''::bytea ORDER BY ordinal) AS bytestring FROM file_blocks b WHERE b.asset=f.id
  ) q WHERE octet_length(bytestring) IS DISTINCT FROM f.bytes
       OR encode(sha256(bytestring),'hex') IS DISTINCT FROM f.digest) THEN
   RAISE EXCEPTION 'asset digest or size mismatch';
 END IF;
 IF EXISTS(SELECT FROM items i LEFT JOIN revisions r ON i.current_id=r.id AND r.item=i.id WHERE r.id IS NULL) THEN
   RAISE EXCEPTION 'unresolved item pointer';
 END IF;
END $$;
SELECT 'revisions',count(*),md5(string_agg(id::text||digest,',' ORDER BY id)) FROM revisions;
SELECT 'items',count(*),md5(string_agg(i::text,',' ORDER BY id)) FROM items i;
SELECT 'visible',count(*),md5(string_agg(version::text,',' ORDER BY version)) FROM live_knowledge;
SELECT 'assets',count(*),md5(string_agg(id::text||digest,',' ORDER BY id)) FROM file_assets;
SELECT 'pages',count(*),md5(string_agg(encode(sha256(payload),'hex'),',' ORDER BY asset,ordinal)) FROM file_pages;
SELECT 'bindings',count(*),md5(string_agg(r::text,',' ORDER BY revision)) FROM revision_files r;
SELECT 'permissions',count(*),md5(string_agg(p::text,',' ORDER BY kb_id,user_id)) FROM knowledge_base_permissions p;
SELECT 'passages',count(*),md5(string_agg(md5(revision::text||ordinal::text||section::text||body||terms::text),',' ORDER BY revision,ordinal)) FROM passages;
SELECT 'events',count(*),md5(string_agg(e::text,',' ORDER BY actor,request_id)) FROM knowledge_events e;
