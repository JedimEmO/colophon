-- Per-document access control as a JSON blob: {"read":[...],"write":[...]} where
-- each grant is a compact token ("public" | "aud:<id>" | "role:<id>" |
-- "user:<subject>"). A JSON column (vs a junction table) follows the
-- site_settings precedent: schemaless, filtered with JSON1 like tags/tech_stack,
-- read/written atomically with the document.
--
-- The NOT NULL default backfills every existing row as world-readable,
-- editor-writable, so the upgrade preserves the pre-ACL "published == public"
-- behaviour.
ALTER TABLE posts    ADD COLUMN acl TEXT NOT NULL DEFAULT '{"read":["public"],"write":["role:editor"]}';
ALTER TABLE videos   ADD COLUMN acl TEXT NOT NULL DEFAULT '{"read":["public"],"write":["role:editor"]}';
ALTER TABLE projects ADD COLUMN acl TEXT NOT NULL DEFAULT '{"read":["public"],"write":["role:editor"]}';
