-- Reject confirmation if any child was added, removed, moved, renamed or
-- replaced by a new version while the confirmation dialog was open.
WITH RECURSIVE tree AS (
    SELECT id,parent_id,name FROM folders WHERE kb_id=$1 AND id=$2
    UNION ALL
    SELECT f.id,f.parent_id,f.name FROM folders f JOIN tree t ON f.parent_id=t.id WHERE f.kb_id=$1
), entries AS (
    SELECT t.id, jsonb_build_array('folder',t.id,t.parent_id,t.name) AS details FROM tree t
    UNION ALL
    SELECT d.id, jsonb_build_array('file',d.id,d.folder_id,d.name,d.latest_version)
    FROM documents d JOIN tree t ON d.folder_id=t.id WHERE d.kb_id=$1
)
SELECT root.name, (SELECT array_agg(id) FROM tree) AS ids,
       (SELECT count(*)-1 FROM tree) AS folders,
       (SELECT count(*) FROM entries)-(SELECT count(*) FROM tree) AS documents,
       (SELECT encode(sha256(convert_to(jsonb_agg(details ORDER BY id)::text,'UTF8')),'hex')
          FROM entries) AS revision
FROM tree root WHERE root.id=$2
