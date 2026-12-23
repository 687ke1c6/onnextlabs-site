# Outcomes: 30 Nov 2026 — amounts in cents, SQL quick filters, server balances, Summary tab

All five steps of [the plan](../plans/statement-filters.md) are built. Tests pass (99 site, all
workspace), clippy is clean, the web app builds. **Not checked in a browser yet, and nothing is
committed.**

## Before you look

1. **Restart the server** (and rebuild the db-server) so it picks up the migration.
2. Your dev database was already updated to match. Backups, in case:
   - `backups/onnextlabs-20261130T151023Z-before-0020-filters.db` (before the quick filter part)
   - the earlier one from before the migration collapse is also in `backups/`.

## What changed

### 1. Amounts are stored in cents
- `statement_transactions.amount` (the file's text, e.g. `-1,234.50`) is now
  `amount_cents INTEGER`. Every stored amount was checked to convert exactly (1,795 rows, total
  unchanged to the cent).
- The API sends `amount_cents`; the web app formats it. Parsers still read the file's text, so row
  ids don't change.
- Google Sheets now gets amounts with two decimals (`-5.00` where a file said `-5`).

### 2. Quick filters are SQL expressions, checked before they run
- Write them like a WHERE clause: `type IN ('EXP', 'ABC') AND day() >= '2025-03-01'`.
- Parsed with `sqlparser`; only the grid's fields, values (always bound parameters), the listed
  operators and functions get through. No subqueries, other tables, `CASE`, casts or placeholders.
  The text you type never reaches the database as SQL.
- Text in `'single'` or `"double"` quotes. Text comparisons ignore case. `type != 'RENT'` includes
  rows with no category.
- `day()` follows the Effective dates switch; `date` and `effective_date` are the raw values;
  `month` is the Month column's (effective date's month, else the date's).
- Code: `crates/site/src/filter_sql.rs`.

### 3. Balances come from the server
- Each row carries `balance_cents`, worked out in SQL over **all** the account's rows (by
  transaction date, then stored order). Filtered rows still show the true balance.
- The browser no longer calculates balances.

### 4. Quick filters run on the server, per grid
- **Statement grid:** toggled filters are sent with the request and applied after balances.
  Toggling refetches; so does the Effective dates switch while a filter is on.
- **Quick filters page (rewritten):** each group picks a grid (Statement or Summary); each filter
  is a name + expression, with a live "Matches N of M rows" or the error and where. Field list on
  the side; click to insert.
- **Category renames** still update filters (only `type = 'X'`, `!=`, `IN (…)` values are
  rewritten). A category used that way still can't be deleted.
- **Your filters were converted:** "Tax year" and "Calendar Year" are now one filter per year,
  e.g. `2025/26` = `day() >= '2025-03-01' AND day() < '2026-03-01'`.

### 5. Summary tab (next to Statement)
- One row per month, empty months included: Month, Incoming, Outgoing, Net, Rows, and Opening /
  Closing when the account has a starting balance.
- Status bar: In / Out / Net totals, the Effective dates switch (decides which month a row is in),
  and its own quick filters on month fields (e.g. `closing < 0`).
- opening + incoming − outgoing = closing on every month.
- Splits count on the side of the row they split, so a split rent payment stays money out (with
  effective dates, the moved part shifts to the other month).

### Late change: quick filters open from the grid
- The **Quick filters tab is gone**. Each grid's "⋯" menu → **Edit quick filters** opens the
  editor for that grid only (`/statements/filters?grid=statement` or `?grid=summary`), with a
  back link to the grid.
- The **"For the" dropdown is gone**: a group belongs to the grid you made it from. The field list
  shows only that grid's fields.
- Saving keeps the other grid's filters as they are. Group names only need to differ within a grid.
- "Edit quick filters" shows only for people who can change statements (as before).

## Changed behaviour to know about

- **Print period** is now prefilled from the printed rows' first and last dates (expressions don't
  state a range the page can read). Still editable.
- **Converted description texts** became `LIKE '%…%'`: a `%` or `_` in them acts as a wildcard, so
  they can match slightly more, never less. Yours had none.
- **A broken filter** (e.g. after a field rename) refuses the grid's request and names the filter,
  rather than silently showing everything.

## Bug found and fixed on the way

sqlx numbers a plain `?` by its own count, ignoring earlier `?1`–`?3` in the same query, so a
filter with two values would have bound the wrong ones. Compiled filters now use numbered
placeholders in such queries; there's a test.

## Migrations

One migration for this work, still uncommitted:
`migrations/0020_statements_cents_and_filter_expressions.sql` (amounts in cents + quick filters as
expressions).

## To check in the browser

1. **Quick filters:** open them from the Statement grid's "⋯" menu, then from the Summary grid's;
   each shows only its own groups. Your converted Tax year / Calendar Year filters are under the
   Statement grid. Type an expression and watch the match count and errors; save, and check the
   other grid's filters are still there.
2. **Statement grid:** toggle a tax year with Effective dates on and off (balances shouldn't
   change); rename a category used in a filter.
3. **Summary tab:** with and without a starting balance; the Effective dates switch; a Summary
   filter like `closing < 0`; a month with a split.
4. **Printing** from a filtered Statement grid.
5. **Amounts** look the same as before everywhere (grid, row panel, splits, exclusions, category
   rule previews, status-bar sum).

## Also uncommitted from earlier in the session

- FNB PDF parser (`crates/statements-core/src/fnb_pdf.rs`, format `fnb_pdf`).
- Bank accounts & templates moved to the Manage menu (`/portal/<org>/banking`).

## Added 1 Dec

- **Template editor fixes:** the Layout dropdown showed "Standard" for a bank-style template (and
  the logo / letterhead pickers could show the wrong choice); Save never enabled after edits. Both
  fixed.
- **Row details drawer** shows "Balance after: …" when the account has a starting balance (the same
  figure as the grid's Balance column).
- **Date format** in a template is now a pattern, e.g. `DD MMM YYYY`, `DD/MM/YYYY`,
  `dddd, D MMMM YYYY`. Parts: `YYYY` `YY` `MMMM` `MMM` `MM` `M` `DD` `D` `dddd` `ddd`; anything else
  prints as typed, and `[text]` prints literally. The editor shows today's date in it as you type.
  Existing templates kept what they printed (`D MMM YYYY`).
- **Fonts:** a Font dropdown in the template's Page and formats: Libertinus Serif (default, as
  before), Liberation Sans (Arial-like), Liberation Serif (Times-like), New Computer Modern, DejaVu
  Sans Mono. The Liberation fonts are new, from the official 2.1.5 release under the SIL Open Font
  License (`crates/statements-pdf/fonts/`, licence included); they add about 3 MB to the binary.
- **Logo position:** left, centred, right (the default, as before), or **left to right** across the
  page (with "Keep its proportions": on, its height follows the width; off, it's stretched at the
  usual logo height), under the logo picker. Left
  puts the title on the right; centred puts the logo on its own line with the title centred under
  it. The logo keeps its shape (same height, its own width) wherever it goes.
- **Upload from the template:** an "Upload…" button beside the logo and letterhead pickers (for
  people who can add documents) puts the file in Documents / Branding and selects it. It refuses
  the wrong kind of file and ones too big to print (logo 5 MB, letterhead 10 MB).
- **Table colours:** a Colours section in the template: the heading row's fill and every other
  row's shading (each can be off), with a picker, a hex field and a small preview. Heading text turns
  white or black, whichever reads better. Bank style keeps its navy and light grey; standard starts
  with none. In bank style the summary panel uses the shading colour.
- **Header fields look:** a "Look" area in the template's Header fields section with:
  - an optional caption (variables allowed, up to 60 characters);
  - an optional border with its own colour;
  - padding (0–40 pt);
  - a gap between labels and values (0–200 pt; standard 14, bank 12, as before);
  - Bold / Italic for the labels and, separately, for the values.

  Bank style keeps its grey box and bold values. Standard starts plain, as before.
- **Drag to reorder** header fields, table columns and summary figures by the grip on each row's
  left (or focus the grip and press ↑ / ↓); a line shows where the row will land. The up / down
  arrow buttons are gone.
- **Left and right page margins** (5–60 mm) beside the top and bottom ones in Page and formats.
  They were fixed before; templates keep what they printed (standard 18 mm, bank 16 mm).
- **Template editor, tighter; one layout:**
  - **One layout.** Standard and Bank style are merged into bank style's look; the Layout choice
    is gone, here and in New template. The summary now sits **under** the header fields, not beside
    them. Totals by category can be turned on for any template.
  - **One text component** everywhere: a full-width text box with a small chip on its right
    summing up its look (colour dot, size, **B** / *I*, the font if it isn't the template's); click the
    chip for a popover with Font, Size, Colour and Bold / Italic. It's used for the
    title, subtitle and footer (listed down the Text section), both captions, each header field's
    label and value, and each summary figure's label (its figure gets the same controls without
    the text). "Template font" in the font list means the one in Page and formats.
  - **Header fields:** the look (caption, box, gap) is above the fields. A new field copies the last
    one's look.
  - **Box control** for the header fields and the summary: a small picture of it, Border on or off
    with colour and thickness (0.25–4 pt), Fill on or off with colour, Padding.
  - **Totals:** the summary has the same caption / box / gap look (the old Heading is its caption).
  - **Page and formats:** Font, Date format (today's date beside its name; the parts list is now
    its tooltip) and Currency on one line; the four margins on one line. Paper is gone (always A4).
  - **Table columns:** the column headings' and rows' text sizes moved here.
  - Number fields only take a number in range: a blank or out-of-range one goes back to the last
    good value when you leave it.
  - **Your template** kept its look: the caption, no box, the 50 pt gap, bold labels and values.
    Its summary moved under the header fields, in a light grey panel with Net and Closing balance
    in bold.
  - Templates made as **Standard** become plain bank style: no boxes, their sizes, their summary
    heading as the caption. Their footer no longer starts with the account name.
- **Fixed:** in the template editor the header fields' look and the summary's were one object, so
  editing one caption (or box, or gap) changed both. Your template's summary was put back (no
  caption, light grey panel).
- **Field blocks replace Header fields and the Summary:**
  - The template's **Field blocks** section holds any number of blocks (up to 8), one under the
    other in the PDF. Each has a caption, a box, a gap, draggable label / value rows, and
    **Values on the right, as figures** for a summary.
  - Drag blocks by their grip; fields drag within their block.
  - The Summary in Totals is gone; the section is now **Table totals** (totals row, subtotals,
    opening balance row, totals by category).
  - Summary figures are variables now: `{count}`, `{total.in}`, `{total.out}` (no minus sign
    any more), `{total.net}`, `{balance.opening}`, `{balance.closing}`. The balances print
    nothing without a starting balance, so their rows drop out (they printed "—").
  - Your template: block 1 is your details (caption, 50 pt gap, bold labels and values), block 2
    the summary panel, unchanged. Its "Closing Balance" value is `R {balance.closing}`: the balance
    already has the R, so you may want to drop yours.
- **Export / import templates** (Manage → Banking → Statement templates):
  - Each template row has an **Export** button: it downloads `<name>.template.json`.
  - **Import…** beside New template takes such a file and opens the new template.
  - The file carries the logo and letterhead (base64; up to about 20 MB). Importing puts them in
    Documents / Branding, or uses your copy if Documents already has the same file (same content),
    so importing twice doesn't make copies. Someone who can't add documents gets the template
    without them (unless Documents already has them), with a note saying so.
  - A name already in use gets a number: "Bank (2)".
  - Settings an older file doesn't have get a new template's values, and it's checked like a save.
- Migration 0020 has eight more parts for these (date format, font, logo position, table colours,
  header field style, side margins, text styles, one layout: `layout` and `paper` dropped). Your
  dev database is updated (backups in `backups/`, the latest
  `onnextlabs-20261201T111308Z-before-0020-one-layout.db`).

To check: open your template, then Save and preview; try a field's B / I / colour and the box
control.
