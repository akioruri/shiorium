-- NULL represents the library root. Parent links never cross a library.
CREATE TABLE folders (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    kb_id uuid NOT NULL REFERENCES knowledge_bases ON DELETE CASCADE,
    parent_id uuid,
    name text NOT NULL CHECK (name NOT IN ('','.','..') AND octet_length(name)<=255
                             AND name !~ '[[:cntrl:]/]' AND strpos(name,chr(92))=0),
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK (parent_id IS DISTINCT FROM id),
    UNIQUE(kb_id,id),
    FOREIGN KEY(kb_id,parent_id) REFERENCES folders(kb_id,id) ON DELETE CASCADE,
    UNIQUE NULLS NOT DISTINCT (kb_id,parent_id,name)
);

ALTER TABLE documents
    ADD COLUMN folder_id uuid,
    ADD FOREIGN KEY(kb_id,folder_id) REFERENCES folders(kb_id,id) ON DELETE CASCADE,
    DROP CONSTRAINT documents_kb_id_name_key,
    ADD UNIQUE NULLS NOT DISTINCT (kb_id,folder_id,name);
