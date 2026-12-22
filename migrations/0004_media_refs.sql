-- Media access control: a media blob's access is derived from the content that
-- references it. This table records the linkage (which content uses which blob);
-- the download guard reads each referrer's *live* ACL at request time (so an ACL
-- change re-gates the blob instantly, with nothing cached to go stale).
--
-- A blob with no referrer is served only to admins (fail closed). A one-time
-- startup reconcile backfills this from existing content, so current public
-- images keep working after the upgrade.
CREATE TABLE media_references (
    media_id     TEXT NOT NULL,
    content_id   TEXT NOT NULL,
    content_type TEXT NOT NULL,   -- 'post' | 'video' | 'project'
    PRIMARY KEY (media_id, content_id)
);
CREATE INDEX idx_media_refs_media ON media_references(media_id);
