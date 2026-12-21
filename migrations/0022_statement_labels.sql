-- Categories become labels: a statement row has any number of labels (none, one or several) from
-- the org's list, instead of one `type`.
--
-- 1. The org's list of types becomes its list of labels (same ids and names). A label's name can't
--    hold a comma (Google Sheets keep a row's labels in one cell, comma-separated), so any comma
--    already in a name becomes a semicolon, here and in the rules that use it.
-- 2. Rows hold their labels in statement_transaction_labels, by the label's id (a rename changes
--    nothing there). Each row's type becomes its one label; `type` and `type_manual` go. There's
--    no "set by hand" any more: rules only ever add labels, so nothing a person sets is replaced.
-- 3. Type rules become label rules: each still gives one label, by name, but every rule that matches
--    a row adds its label (no longer just the first).
-- 4. Quick filters compare `label` instead of `type` (filter_sql.rs): `label = 'X'` is true for a
--    row that has X among its labels. `type` is rewritten where it stands as a name: at the start or
--    after a space or `(`, and before a space or one of = ! < >, written type, TYPE or Type. (Text
--    in quotes that happens to hold " type " would change too; no filter here has any.)

ALTER TABLE statement_types RENAME TO statement_labels;

CREATE TABLE statement_transaction_labels (
    transaction_id INTEGER NOT NULL REFERENCES statement_transactions (id) ON DELETE CASCADE,
    label_id       INTEGER NOT NULL REFERENCES statement_labels (id) ON DELETE CASCADE,
    PRIMARY KEY (transaction_id, label_id)
) STRICT;
CREATE INDEX statement_transaction_labels_label ON statement_transaction_labels (label_id);

-- Every type in use is on the list already (0012, and the app since), but make sure.
INSERT OR IGNORE INTO statement_labels (org_id, name)
    SELECT DISTINCT org_id, type FROM statement_transactions WHERE type IS NOT NULL AND type <> '';
INSERT INTO statement_transaction_labels (transaction_id, label_id)
    SELECT t.id, l.id FROM statement_transactions t
    JOIN statement_labels l ON l.org_id = t.org_id AND l.name = t.type;

ALTER TABLE statement_transactions DROP COLUMN type;
ALTER TABLE statement_transactions DROP COLUMN type_manual;

ALTER TABLE statement_type_rules RENAME TO statement_label_rules;
ALTER TABLE statement_label_rules RENAME COLUMN type TO label;
DROP INDEX statement_type_rules_account;
CREATE INDEX statement_label_rules_account ON statement_label_rules (account_id, position);

UPDATE statement_label_rules SET label = replace(label, ',', ';') WHERE label LIKE '%,%';
UPDATE statement_labels SET name = replace(name, ',', ';') WHERE name LIKE '%,%';

UPDATE statement_quick_filters
SET expression = substr(
        replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(
            ' ' || expression,
            ' type ', ' label '), '(type ', '(label '),
            ' type=', ' label='), '(type=', '(label='),
            ' type!', ' label!'), '(type!', '(label!'),
            ' type<', ' label<'), '(type<', '(label<'),
            ' type>', ' label>'), '(type>', '(label>'),
        2)
WHERE expression LIKE '%type%';
UPDATE statement_quick_filters
SET expression = substr(
        replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(
            ' ' || expression,
            ' TYPE ', ' label '), '(TYPE ', '(label '),
            ' TYPE=', ' label='), '(TYPE=', '(label='),
            ' TYPE!', ' label!'), '(TYPE!', '(label!'),
            ' TYPE<', ' label<'), '(TYPE<', '(label<'),
            ' TYPE>', ' label>'), '(TYPE>', '(label>'),
        2)
WHERE expression LIKE '%type%';
UPDATE statement_quick_filters
SET expression = substr(
        replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(
            ' ' || expression,
            ' Type ', ' label '), '(Type ', '(label '),
            ' Type=', ' label='), '(Type=', '(label='),
            ' Type!', ' label!'), '(Type!', '(label!'),
            ' Type<', ' label<'), '(Type<', '(label<'),
            ' Type>', ' label>'), '(Type>', '(label>'),
        2)
WHERE expression LIKE '%type%';

-- 5. Markdown templates' variables follow: {row.category} is {row.labels} (comma-separated), and a
--    summary table's {category.…} row is {label.…}, repeated for each label.
UPDATE statement_templates
SET body = replace(replace(body, '{row.category}', '{row.labels}'), '{category.', '{label.')
WHERE body LIKE '%{row.category}%' OR body LIKE '%{category.%';
