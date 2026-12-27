SELECT jsonb_build_object('id',id,'kind',kind,'version',version,'created',created,'origin',origin,
       'title',title,'bytes',bytes,'available',blocked IS NULL,'blocked',blocked)
FROM revision_history
WHERE user_id=$1 AND CASE WHEN $3::boolean THEN kb=$2 AND deleted AND version=current_id
                          ELSE id=$2 END
ORDER BY created DESC,version
