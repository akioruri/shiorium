-- A dispute describes a pair of original versions. Retain the decision log,
-- but retire its effect when either original changes or leaves the library.
CREATE VIEW current_disputes AS
 SELECT d.*,a.user_id,x.id AS first_id,y.id AS second_id,
        f.title AS first_title,s.title AS second_title
 FROM disputes d
 JOIN personal_access a ON a.kb_id=d.kb
 JOIN items x ON x.current_id=d.first_version AND x.kb=d.kb AND x.kind='document' AND NOT x.deleted
 JOIN items y ON y.current_id=d.second_version AND y.kb=d.kb AND y.kind='document' AND NOT y.deleted
 JOIN revisions f ON f.id=x.current_id
 JOIN revisions s ON s.id=y.current_id;
CREATE INDEX open_disputes_by_library ON disputes(kb,first_version,second_version)
 WHERE decision IS NULL;
