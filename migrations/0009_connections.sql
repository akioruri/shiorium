CREATE TABLE service_connections(
 name text PRIMARY KEY, kind text NOT NULL CHECK(kind IN ('s3','generator','embedder')),
 config jsonb NOT NULL, credential bytea NOT NULL,
 revision uuid NOT NULL DEFAULT gen_random_uuid()
);
CREATE UNIQUE INDEX one_store ON service_connections(kind) WHERE kind='s3';
CREATE TABLE object_copies(
 asset uuid REFERENCES file_assets ON DELETE CASCADE, destination text NOT NULL,
 location text NOT NULL, PRIMARY KEY(asset,destination)
);
