# Plan: Quick filters as SQL, balances on the server, Summary grid

Quick filters become SQL expressions the user writes (`type IN ('EXP', 'ABC') AND day() >= '2025-03-01'`),
checked on the server and applied in the query that fetches the rows. Running balances are worked
out in that query too, over all of the account's rows. A new **Summary** tab shows the same data
month by month, with its own quick filters.

**Status key:** ✅ done · 🔜 next · ⬜ not started

## Decisions

| Topic | Decision |
|---|---|
| Amounts | Stored as whole cents (`statement_transactions.amount_cents INTEGER`), not the file's text. The API sends `amount_cents`. Parsers (`statements-core`) still read the file's text; row ids already used cents. |
| Expressions | SQLite `WHERE` syntax, parsed with `sqlparser` and checked before it runs (`crates/site/src/filter_sql.rs`): only the grid's fields (bare names, each mapped to fixed SQL), values (always bound parameters), the listed operators and functions. No subqueries, other tables or columns, `CASE`, casts or placeholders. Never run as the user wrote it. |
| Quotes | Text in `'single'` or `"double"` quotes (double quotes are text, not names, as people write it). |
| Missing values | Comparisons are true or false, never unknown: `type != 'RENT'`, `NOT IN`, `NOT LIKE`, `NOT (…)` are true for a row with no type. |
| Case | Text comparisons ignore case (`COLLATE NOCASE`); `LIKE` does too. |
| Dates | `date` and `effective_date` are the raw values; `coalesce(effective_date, date)` spells a fixed choice out. `day()` (or `day`) is the date a row counts on and follows the "Use effective dates" toggle. `month` is the Month column's: the effective date's month, else the date's, whatever the toggle. |
| Where filters run | Quick filters: in SQL on the server (the request names the toggled filters). Grid column filters: in the browser, on what the server sent. |
| Effective-date toggle | On the status bar, shared with the print dialog's setting. It decides `day()` (date quick filters and printing). Order, shading, Month and the grid's balances always go by the transaction date, as the bank's statement does. Once quick filters run on the server (step 4), toggling refetches. |
| Summary grid | One row per month (on the date basis): `month`, `incoming`, `outgoing`, `net`, `opening`, `closing`. Its quick filters use those month fields only, not row fields. Totals aren't filtered by row content, so opening + incoming − outgoing = closing on every row. No details panel. |
| Editing | No Quick filters tab: each grid's "⋯" menu has "Edit quick filters", which opens that grid's filters only (`/statements/filters?grid=…`). No grid picker on a group: it belongs to the grid it was made in. Group names only need to differ within a grid. |
| Filter groups | Belong to one grid (Statement or Summary). Toggled filters in a group combine with OR, groups with AND. Yearly groups are converted to one filter per year that has rows. |
| Category renames | Follow into the Statement grid's expressions: only `type = 'X'`, `type != 'X'` and `type IN (…)` comparisons are rewritten, the rest stays as written. A category such a comparison uses counts as in use (it can't be deleted). |
| Summary splits | A split's rows count on the side of the row they split, so a split moves money between categories or months, never into incoming and outgoing both. |
| Print period | Prefilled from the printed rows' first and last dates (expressions don't state a range the page can read); still editable. |
| Migration | One migration for this work (0020): amounts in cents, and quick filters as expressions. |

## Steps

| # | Step | Done when | Status |
|---|---|---|---|
| 1 | Amounts in cents | Migration 0020 converts every row; the app shows, sums and prints the same amounts | ✅ |
| 2 | SQL filter checker | `filter_sql::compile` refuses anything but the allowed subset and runs the rest against real rows; `POST …/statement-accounts/{id}/filter-check` gives matches or the error and where; `GET /api/statement-filter-fields` lists fields and functions | ✅ |
| 3 | Balances on the server | Each row comes with the account's balance after it, worked out in SQL over all the account's rows; the browser no longer works balances out | ✅ |
| 4 | Quick filters as expressions, run on the server, per grid | The editor writes expressions (live "matches N rows" and errors); the grid sends the toggled filters and the server applies them in SQL; existing filters and yearly groups are converted by the migration | ✅ (pending your check) |
| 5 | Summary tab | Month-by-month grid with the status bar and its own quick filters | ✅ (pending your check) |

## Fields

Statement grid (a row of `statement_transactions` as `t`): `date`, `effective_date`, `month`,
`description`, `type`, `amount` (rands), `amount_cents`, `currency`, `hand_added`, and `day()`.

Functions: `day()`, `coalesce`, `lower`, `upper`, `substr`, `length`, `abs`, `round`, `strftime`.
