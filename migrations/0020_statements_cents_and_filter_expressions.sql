-- no-transaction
-- Ten changes for statements; the first two rebuild tables (so foreign keys go off: see below).
--
-- 1. Statement rows keep their amount as whole cents (amount_cents INTEGER), not as the text the file
-- wrote (`-1,234.50`): sums, balances and filters work on the number in SQL, and nothing parses
-- amounts on the fly any more. Row ids already use cents (0015), so no id changes.
--
-- Changing a column's type means rebuilding the table, and other tables reference it, so foreign
-- keys go off for the rebuild (SQLite's documented procedure; as in 0013), outside a transaction,
-- with an explicit BEGIN/COMMIT. The conversion is the one statements-core's id::amount_cents
-- makes (commas and a leading + dropped, at most two decimals): checked against it on every row of
-- a copy of the dev database.
--
-- 2. Quick filters become SQL expressions (filter_sql.rs), and each group belongs to a grid
-- (Statement or Summary). Existing filters are converted: a date range to day() >= / <=, categories
-- to type IN (…), description texts to description LIKE '%…%', amounts to amount >= / <=. A yearly
-- group (one filter per year, worked out from the rows) becomes a group with one filter per year
-- that has rows, e.g. "2024/25": day() >= '2024-03-01' AND day() < '2025-03-01'.
--
-- 3. Statement templates print dates in a pattern (statements-pdf format_date, e.g. DD MMM YYYY)
-- instead of choosing between two styles: 'short' becomes D MMM YYYY and 'padded' DD MMM YYYY, which
-- print exactly what they did.
--
-- 4. Statement templates pick their font (statements-pdf FONTS); existing ones keep the one they
-- printed in, Libertinus Serif.
--
-- 5. A template's logo goes left, centred or right of the title, or across the page above it
-- (keeping its proportions, or stretched to the usual logo height); existing ones stay right, where
-- they printed.
--
-- 6. A template's table colours: its heading row's fill and every other row's (#rrggbb, or none).
-- Existing ones keep what they printed: bank style navy and light grey, standard none.
--
-- 7. A template's header fields and its summary figures become field blocks (`blocks`, JSON,
-- statements-pdf FieldBlock): label / value rows with a caption, a box (border, its colour and
-- thickness, fill, padding) and the gap between labels and values, one block under the other, each
-- piece of text in its own style. The header fields become the first block: in a thin grey box with
-- bold values in bank style, plain otherwise, as they printed. The summary, if any, becomes the
-- second, its figures as variables ({count}, {total.in}, {total.out}, {total.net},
-- {balance.opening}, {balance.closing}) lined up on the right, under its heading; in bank style in
-- the shaded panel with the closing balance (or net) in bold. `header_fields` and the summary in
-- `totals` go.
--
-- 8. Templates set their left and right margins; existing ones keep what they printed (18 mm, bank
-- style 16 mm).
--
-- 9. How a template's title, subtitle and footer look, and its table's text sizes (JSON,
-- statements-pdf TextStyles: font, size, colour, bold, italic). '{}' is what the standard layout
-- printed; bank style keeps its sizes.
--
-- 10. There's one layout now (bank style's, its blocks one under the other; what set the layouts
-- apart moved into the templates' blocks and text above), and every page is A4: `layout` and
-- `paper` go.

PRAGMA foreign_keys = OFF;
BEGIN;

CREATE TABLE statement_transactions_new (
    id             INTEGER PRIMARY KEY,
    org_id         INTEGER NOT NULL REFERENCES organisations (id) ON DELETE CASCADE,
    account_id     INTEGER NOT NULL REFERENCES statement_accounts (id) ON DELETE CASCADE,
    -- The row id: a 48-bit hash of date, amount in cents, normalised description and occurrence
    -- (statements-core id.rs; 0015).
    txn_id         INTEGER NOT NULL,
    -- YYYY-MM-DD
    date           TEXT    NOT NULL,
    -- Money in positive, money out negative.
    amount_cents   INTEGER NOT NULL,
    description    TEXT    NOT NULL,
    currency       TEXT    NOT NULL,
    type           TEXT,
    type_manual    INTEGER NOT NULL DEFAULT 0,
    created_at     TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at     TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    -- YYYY-MM-DD: the day it counts towards when that isn't `date`.
    effective_date TEXT,
    occurrence     INTEGER NOT NULL DEFAULT 0,
    -- The row this one is part of a split of (statement_splits.rs).
    split_of       INTEGER,
    hand_added     INTEGER NOT NULL DEFAULT 0,
    UNIQUE (account_id, txn_id)
) STRICT;

INSERT INTO statement_transactions_new
    (id, org_id, account_id, txn_id, date, amount_cents, description, currency, type, type_manual,
     created_at, updated_at, effective_date, occurrence, split_of, hand_added)
SELECT id, org_id, account_id, txn_id, date,
       CAST(ROUND(CAST(REPLACE(REPLACE(TRIM(amount), ',', ''), '+', '') AS REAL) * 100) AS INTEGER),
       description, currency, type, type_manual, created_at, updated_at, effective_date,
       occurrence, split_of, hand_added
FROM statement_transactions;

DROP TABLE statement_transactions;
ALTER TABLE statement_transactions_new RENAME TO statement_transactions;
CREATE INDEX statement_transactions_org ON statement_transactions (org_id);
CREATE INDEX statement_transactions_split_of ON statement_transactions (account_id, split_of)
    WHERE split_of IS NOT NULL;
-- An account's rows in date order: balances and statement queries.
CREATE INDEX statement_transactions_account_date ON statement_transactions (account_id, date);

-- 2. Quick filters.
CREATE TABLE statement_filter_groups_new (
    id         INTEGER PRIMARY KEY,
    org_id     INTEGER NOT NULL REFERENCES organisations (id) ON DELETE CASCADE,
    position   INTEGER NOT NULL,
    name       TEXT    NOT NULL,
    -- The grid it belongs to: 'statement' (filters rows) or 'summary' (filters months).
    grid       TEXT    NOT NULL DEFAULT 'statement' CHECK (grid IN ('statement', 'summary')),
    created_at TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;
INSERT INTO statement_filter_groups_new (id, org_id, position, name, grid, created_at)
SELECT id, org_id, position, name, 'statement', created_at FROM statement_filter_groups;

CREATE TABLE statement_quick_filters_new (
    id         INTEGER PRIMARY KEY,
    org_id     INTEGER NOT NULL REFERENCES organisations (id) ON DELETE CASCADE,
    group_id   INTEGER NOT NULL REFERENCES statement_filter_groups (id) ON DELETE CASCADE,
    position   INTEGER NOT NULL,
    name       TEXT    NOT NULL,
    -- A SQLite WHERE expression over the grid's fields, checked before it runs (filter_sql.rs).
    expression TEXT    NOT NULL
) STRICT;

-- A filter's conditions, joined with AND (the leading " AND " cut off).
INSERT INTO statement_quick_filters_new (id, org_id, group_id, position, name, expression)
SELECT f.id, f.org_id, f.group_id, f.position, f.name,
       coalesce(nullif(substr(
              coalesce(' AND day() >= ''' || f.date_from || '''', '')
           || coalesce(' AND day() <= ''' || f.date_to || '''', '')
           || CASE WHEN json_array_length(f.types) > 0 THEN
                  ' AND type IN (' || (SELECT group_concat('''' || replace(j.value, '''', '''''') || '''', ', ')
                                     FROM json_each(f.types) j) || ')'
              ELSE '' END
           || CASE WHEN json_array_length(f.contains) > 0 THEN
                  ' AND (' || (SELECT group_concat('description LIKE ''%' || replace(j.value, '''', '''''') || '%''', ' OR ')
                                FROM json_each(f.contains) j) || ')'
              ELSE '' END
           || coalesce(' AND amount >= ' || f.min_amount, '')
           || coalesce(' AND amount <= ' || f.max_amount, ''),
           6), ''), 'true')
FROM statement_quick_filters f;

-- Yearly groups: one filter per year that has rows in the org (by date or effective date),
-- newest first, named as the grid named them ("2024/25"; "2024" for years from 1 January).
INSERT INTO statement_quick_filters_new (org_id, group_id, position, name, expression)
SELECT g.org_id, g.id,
       row_number() OVER (PARTITION BY g.id ORDER BY y.year DESC) - 1,
       CASE WHEN g.start_month = 1 AND g.start_day = 1 THEN CAST(y.year AS TEXT)
            ELSE y.year || '/' || printf('%02d', (y.year + 1) % 100) END,
       printf('day() >= ''%04d-%02d-%02d'' AND day() < ''%04d-%02d-%02d''',
              y.year, g.start_month, g.start_day, y.year + 1, g.start_month, g.start_day)
FROM statement_filter_groups g
JOIN (
    SELECT DISTINCT g2.id AS group_id,
           CAST(substr(d.day, 1, 4) AS INTEGER)
           - (substr(d.day, 6, 5) < printf('%02d-%02d', g2.start_month, g2.start_day)) AS year
    FROM statement_filter_groups g2
    JOIN (SELECT org_id, date AS day FROM statement_transactions
          UNION
          SELECT org_id, effective_date FROM statement_transactions WHERE effective_date IS NOT NULL) d
        ON d.org_id = g2.org_id
    WHERE g2.kind = 'yearly'
) y ON y.group_id = g.id
WHERE g.kind = 'yearly';

DROP TABLE statement_quick_filters;
DROP TABLE statement_filter_groups;
ALTER TABLE statement_filter_groups_new RENAME TO statement_filter_groups;
ALTER TABLE statement_quick_filters_new RENAME TO statement_quick_filters;
CREATE INDEX statement_filter_groups_org ON statement_filter_groups (org_id, position);
CREATE INDEX statement_quick_filters_group ON statement_quick_filters (group_id, position);

-- 3. Template date formats.
ALTER TABLE statement_templates ADD COLUMN date_format TEXT NOT NULL DEFAULT 'D MMM YYYY';
UPDATE statement_templates SET date_format = 'DD MMM YYYY' WHERE date_style = 'padded';
ALTER TABLE statement_templates DROP COLUMN date_style;

-- 4. Template fonts.
ALTER TABLE statement_templates ADD COLUMN font TEXT NOT NULL DEFAULT 'Libertinus Serif';

-- 5. Template logo positions.
ALTER TABLE statement_templates ADD COLUMN logo_position TEXT NOT NULL DEFAULT 'right'
    CHECK (logo_position IN ('left', 'center', 'right', 'stretch'));
ALTER TABLE statement_templates ADD COLUMN logo_keep_aspect INTEGER NOT NULL DEFAULT 1;

-- 6. Template table colours.
ALTER TABLE statement_templates ADD COLUMN table_heading_color TEXT;
ALTER TABLE statement_templates ADD COLUMN table_shading_color TEXT;
UPDATE statement_templates SET table_heading_color = '#1f3b57', table_shading_color = '#f5f5f5'
WHERE layout = 'bank';

-- 7. Template field blocks, from the header fields and the summary.
ALTER TABLE statement_templates ADD COLUMN blocks TEXT NOT NULL DEFAULT '[]';
UPDATE statement_templates
SET blocks = (
    SELECT json_group_array(json(b.block) ORDER BY b.n)
    FROM (
        SELECT 1 AS n, json_object(
            'caption', '',
            'caption_style', json('{"font":"","size":9.5,"color":"#000000","bold":true,"italic":false}'),
            'box', json(CASE WHEN layout = 'bank'
                             THEN '{"border_color":"#afafaf","border_pt":0.5,"fill":null,"padding_pt":9}'
                             ELSE '{"border_color":null,"border_pt":0.5,"fill":null,"padding_pt":0}' END),
            'gap_pt', CASE WHEN layout = 'bank' THEN 12 ELSE 14 END,
            'figures', json('false'),
            'fields', (
                SELECT json_group_array(json_object(
                    'label', json_extract(f.value, '$.label'),
                    'value', json_extract(f.value, '$.value'),
                    'label_style', json('{"font":"","size":9.5,"color":"#5f5f5f","bold":false,"italic":false}'),
                    'value_style', json(CASE WHEN layout = 'bank'
                        THEN '{"font":"","size":9.5,"color":"#000000","bold":true,"italic":false}'
                        ELSE '{"font":"","size":9.5,"color":"#000000","bold":false,"italic":false}' END))
                    ORDER BY f.key)
                FROM json_each(statement_templates.header_fields) f)) AS block
        UNION ALL
        SELECT 2, json_object(
            'caption', coalesce(json_extract(totals, '$.summary_title'), ''),
            'caption_style', json('{"font":"","size":9.5,"color":"#000000","bold":true,"italic":false}'),
            'box', CASE WHEN layout = 'bank'
                        THEN json_object('border_color', NULL, 'border_pt', 0.5,
                                         'fill', table_shading_color, 'padding_pt', 9)
                        ELSE json('{"border_color":null,"border_pt":0.5,"fill":null,"padding_pt":0}') END,
            'gap_pt', CASE WHEN layout = 'bank' THEN 12 ELSE 14 END,
            'figures', json('true'),
            'fields', (
                SELECT json_group_array(json_object(
                    'label', json_extract(s.value, '$.label'),
                    'value', CASE json_extract(s.value, '$.key')
                                 WHEN 'count' THEN '{count}'
                                 WHEN 'money_in' THEN '{total.in}'
                                 WHEN 'money_out' THEN '{total.out}'
                                 WHEN 'net' THEN '{total.net}'
                                 WHEN 'opening_balance' THEN '{balance.opening}'
                                 ELSE '{balance.closing}' END,
                    'label_style', json('{"font":"","size":9.5,"color":"#5f5f5f","bold":false,"italic":false}'),
                    'value_style', json(CASE WHEN layout = 'bank'
                                              AND json_extract(s.value, '$.key') IN ('closing_balance', 'net')
                        THEN '{"font":"","size":9.5,"color":"#000000","bold":true,"italic":false}'
                        ELSE '{"font":"","size":9.5,"color":"#000000","bold":false,"italic":false}' END))
                    ORDER BY s.key)
                FROM json_each(statement_templates.totals, '$.summary') s))
        WHERE json_array_length(totals, '$.summary') > 0
    ) b);
UPDATE statement_templates SET totals = json_remove(totals, '$.summary', '$.summary_title');
ALTER TABLE statement_templates DROP COLUMN header_fields;

-- 8. Template side margins (as the layouts always printed: 18 mm, bank 16 mm).
ALTER TABLE statement_templates ADD COLUMN margin_left_mm INTEGER NOT NULL DEFAULT 18
    CHECK (margin_left_mm BETWEEN 5 AND 60);
ALTER TABLE statement_templates ADD COLUMN margin_right_mm INTEGER NOT NULL DEFAULT 18
    CHECK (margin_right_mm BETWEEN 5 AND 60);
UPDATE statement_templates SET margin_left_mm = 16, margin_right_mm = 16 WHERE layout = 'bank';

-- 9. Template text styles (as the layouts always printed).
ALTER TABLE statement_templates ADD COLUMN text_styles TEXT NOT NULL DEFAULT '{}';
UPDATE statement_templates
SET text_styles = '{"title":{"font":"","size":17,"color":"#000000","bold":true,"italic":false},"subtitle":{"font":"","size":10.5,"color":"#5f5f5f","bold":false,"italic":false},"footer":{"font":"","size":7.5,"color":"#5f5f5f","bold":false,"italic":false}}'
WHERE layout = 'bank';

-- 10. One layout, A4.
ALTER TABLE statement_templates DROP COLUMN layout;
ALTER TABLE statement_templates DROP COLUMN paper;

COMMIT;
PRAGMA foreign_keys = ON;
