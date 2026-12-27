-- A service cannot be removed or repointed under an existing OCR authorization.
ALTER TABLE service_connections DROP CONSTRAINT service_connections_kind_check;
ALTER TABLE service_connections ADD CONSTRAINT service_connections_kind_check
    CHECK (kind IN ('s3','generator','embedder','ocr'));
ALTER TABLE personal_libraries
    ADD COLUMN ocr_mode text NOT NULL DEFAULT 'auto'
        CHECK (ocr_mode IN ('native','auto','priority','force')),
    ADD COLUMN ocr_service text REFERENCES service_connections(name) ON DELETE RESTRICT,
    ADD COLUMN ocr_revision uuid NOT NULL DEFAULT gen_random_uuid(),
    ADD CONSTRAINT ocr_selection CHECK (
        (ocr_mode <> 'native' OR ocr_service IS NULL)
        AND (ocr_mode <> 'priority' OR ocr_service IS NOT NULL)
    );
