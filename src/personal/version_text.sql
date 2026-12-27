-- A history preview is never a replacement for fetch(id, version). A hidden
-- baseline can only be inspected by an editor reviewing that exact proposal.
SELECT jsonb_build_object('title',r.title,'text',r.body)
FROM revision_history h JOIN revisions r ON r.id=h.version
JOIN personal_access a ON a.kb_id=h.kb AND a.user_id=h.user_id
WHERE h.user_id=$1 AND h.id=$2 AND h.version=$3 AND NOT h.deleted
AND CASE WHEN $4::uuid IS NULL THEN h.blocked IS NULL
 ELSE a.can_manage AND a.can_edit AND h.kind='wiki'
  AND EXISTS(SELECT FROM available_tasks t
             WHERE t.user_id=a.user_id AND t.id=$4 AND t.state='review'
              AND t.target=h.id AND t.baseline=h.version)
  AND NOT EXISTS(
    SELECT FROM unnest(r.sources) ref WHERE NOT EXISTS(
      SELECT FROM revisions old JOIN items d ON d.id=old.item
      JOIN personal_access da ON da.kb_id=d.kb AND da.user_id=a.user_id AND da.can_history
      WHERE old.id=ref AND d.kind='document' AND NOT d.deleted
       AND (d.kb=h.kb OR (da.workspace=a.workspace AND d.kb=ANY(a.dependencies)))
    )
  )
 END
