-- Two types of statement template: Forms (the title, field blocks and footer laid out from
-- their settings, as before) and Markdown (the whole statement written as Markdown, with
-- variables, named styles and ::: blocks; statements-pdf markdown.rs). Every existing template is
-- a Forms one. Both share the page, logo, letterhead, table and format settings.
ALTER TABLE statement_templates ADD COLUMN kind TEXT NOT NULL DEFAULT 'forms'
    CHECK (kind IN ('forms', 'markdown'));
-- A Markdown template's text ('' for Forms ones).
ALTER TABLE statement_templates ADD COLUMN body TEXT NOT NULL DEFAULT '';
-- A Markdown template's named styles, as CSS: `.name { property: value; }`, a subset of CSS
-- (statements-pdf stylesheet.rs). '' for Forms ones.
ALTER TABLE statement_templates ADD COLUMN stylesheet TEXT NOT NULL DEFAULT '';
