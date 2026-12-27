ALTER TABLE items ADD COLUMN legacy_path text, ADD COLUMN authority smallint NOT NULL DEFAULT 0 CHECK(authority>=0);
ALTER TABLE disputes ADD COLUMN winner uuid REFERENCES revisions;
CREATE INDEX revisions_hash ON revisions(digest);
CREATE INDEX items_active ON items(current_id);
