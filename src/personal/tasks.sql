SELECT to_jsonb(t) || jsonb_build_object(
 'conflicts',evidence_conflicts(t.user_id,NULL,t.refs),
 'evidence',ARRAY(
  SELECT jsonb_build_object('id',l.id,'title',l.title,'version',l.version,'kb',l.kb)
  FROM live_knowledge l WHERE l.user_id=$1 AND l.version=ANY(t.refs)
  ORDER BY l.title,l.id),
 'human_edited',coalesce(r.origin<>'worker',false))
FROM available_tasks t LEFT JOIN revisions r ON r.id=t.baseline
WHERE t.user_id=$1 AND t.kb=$2 AND (t.state IN ('review','failed') OR ($3 AND t.state='queued'))
ORDER BY CASE t.state WHEN 'review' THEN 1 WHEN 'failed' THEN 2 ELSE 3 END,t.created DESC,t.id
