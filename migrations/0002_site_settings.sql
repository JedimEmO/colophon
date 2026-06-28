-- Editable site-wide copy (home hero, section titles, nav/footer, page headers).
-- Singleton row (id is always 1); the settings live as a JSON blob so adding a
-- field is a code change only (no migration). Defaults come from
-- `SiteSettings::default()` in cms-api when the row is absent.
CREATE TABLE site_settings (
    id   INTEGER PRIMARY KEY CHECK (id = 1),
    data TEXT NOT NULL
);
