SELECT jsonb_build_object('id',d.id,'kb',d.kb,'first_version',d.first_version,
 'second_version',d.second_version,'reason',d.reason,'decision',d.decision,
 'resolved_by',d.resolved_by,'winner',d.winner,
 'first',jsonb_build_object('id',first_id,'title',first_title,'version',first_version),
 'second',jsonb_build_object('id',second_id,'title',second_title,'version',second_version))
FROM current_disputes d WHERE d.user_id=$1 AND d.kb=$2
ORDER BY d.decision IS NOT NULL,d.id
