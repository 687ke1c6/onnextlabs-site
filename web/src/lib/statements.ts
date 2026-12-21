import { type Accessor, createRoot, createSignal, type Signal } from "solid-js";
import { json, send } from "~/lib/orgs";
import type { DeleteImpact } from "~/lib/deleteImpact";

/** A row as parsed (preview) or stored. `txn_id` is the row id: a hash of its date, amount, description and occurrence. */
export type Transaction = {
  txn_id: number;
  date: string;
  /** Money in positive, money out negative. */
  amount_cents: number;
  description: string;
  currency: string;
  /** The row's labels, in name order (none: empty). */
  labels: string[];
  /** YYYY-MM-DD: the date the row counts towards when it isn't `date` (set by hand, e.g. in a Google Sheet). */
  effective_date: string | null;
};

/**
 * A file that states its rows' ids (a Google Sheet export): how those ids compare with the rows.
 * Rows always get new ids computed from them; this checks the import.
 */
export type IdCheck = {
  /** Already the row's id (a sheet this app wrote). */
  current: number;
  /** The old n8n id of the row as written. */
  n8n_matched: number;
  /** The old n8n id of the row with the amount written another way (Sheets reformatted it). */
  n8n_reformatted: number;
  /** Neither: the row was edited after its id was made (1-based file lines). */
  mismatched: { line: number; id: number }[];
  /** Lines with a blank id: rows added to the sheet by hand (imported as they are; deletable). */
  no_id: number[];
};

export type PreviewRow = Transaction & {
  /** Already stored for this org and account: saving updates it. */
  stored: boolean;
};

/** An account statements are uploaded into. */
export type Account = {
  id: number;
  name: string;
  identifier: string | null;
  /** What statement PDFs show about the account. */
  holder_name: string | null;
  product_name: string | null;
  /** The balance at the start of `opening_balance_date` (both or neither), which statement balances are worked out from. */
  opening_balance_cents: number | null;
  opening_balance_date: string | null;
  /** The statement template it was last printed with. */
  last_template_id: number | null;
};

/** An account's statement details, as typed (blank = none). */
export type AccountDetails = {
  holder_name: string;
  product_name: string;
  /** e.g. `40,957.20` or `-1200` */
  opening_balance: string;
  /** YYYY-MM-DD */
  opening_balance_date: string;
};

/** An account, with what's in it. */
export type AccountSummary = Account & {
  uploads: number;
  rows: number;
  /** When a statement was last saved into it. */
  last_uploaded_at: string | null;
};

/** How the account number a statement states compares with the account's identifier. */
export type AccountCheck = "match" | "mismatch" | "no_identifier" | "not_stated";

/** A line of a statement an upload exclusion leaves out. */
export type ExcludedRow = {
  txn_id: number;
  date: string;
  /** Money in positive, money out negative. */
  amount_cents: number;
  description: string;
  currency: string;
  /** Saved before the exclusion existed: it stays until deleted (the exclusion's ▶ lists and deletes them). */
  stored: boolean;
};

export type Preview = {
  filename: string;
  format: string;
  format_name: string;
  /** The account number the file states, if its format states one. */
  account_number: string | null;
  /** The account it would be saved into. */
  account: Account;
  account_check: AccountCheck;
  /** On a mismatch or no_identifier: another account whose identifier is the stated number, if any. */
  suggested_account: Account | null;
  first_date: string | null;
  last_date: string | null;
  rows: number;
  /** Rows that will have at least one label. */
  labelled: number;
  new: number;
  existing: number;
  transactions: PreviewRow[];
  /** Lines the account's upload exclusions leave out: never saved. */
  excluded: ExcludedRow[];
  id_check: IdCheck | null;
  /** Labels the file gives that aren't on the list yet; saving adds them. */
  new_labels: string[];
  /** Where the copy of the file is saved in Documents... */
  documents_folder: string;
  /** ...unless this exact file is already there, in which case that document is used. */
  existing_document: { id: number; folder: string; filename: string } | null;
};

export type UploadSummary = {
  id: number;
  format: string;
  /** e.g. "Standard Bank PDF statement (2026-01 layout)". */
  format_name: string;
  /** The account it was saved into. */
  account_id: number;
  account_name: string;
  /** The account number the file itself states ("" if none). */
  account_number: string;
  filename: string;
  rows_parsed: number;
  rows_new: number;
  rows_updated: number;
  document_id: number | null;
  uploaded_at: string;
  uploaded_by: string | null;
  first_date: string | null;
  last_date: string | null;
};

export type UploadDetail = UploadSummary & { transactions: Transaction[] };

/** A statement format uploads can be in. */
export type StatementFormat = { id: string; name: string; pdf: boolean };

export const fetchFormats = async () => json<StatementFormat[]>(await fetch("/api/statement-formats"), "Couldn't load the statement formats.");

/** A label rule: rows it matches get its label (every matching rule adds its own). It belongs to an account. */
export type Rule = {
  label: string;
  /** Matches when the description contains any of these, ignoring case. */
  contains: string[];
  min_amount: number | null;
  max_amount: number | null;
};

const base = (org: string) => `/api/orgs/${encodeURIComponent(org)}`;
const accounts = (org: string) => `${base(org)}/statement-accounts`;

function form(file: File, account: number, labels?: Record<number, string[]>) {
  const body = new FormData();
  body.append("account", String(account));
  if (labels && Object.keys(labels).length > 0) body.append("labels", JSON.stringify(labels));
  body.append("file", file);
  return body;
}

/** Parses a statement for an account without saving anything. */
export const previewStatement = async (org: string, file: File, account: number) =>
  json<Preview>(
    await fetch(`${base(org)}/statements/preview`, { method: "POST", body: form(file, account) }),
    "Couldn't read that statement.",
  );

/**
 * Parses and saves it into the account; the file itself is kept in Documents. `labels`: rows whose
 * labels were changed in the preview, by row id: those rows get exactly these labels.
 */
export const saveStatement = async (org: string, file: File, account: number, labels?: Record<number, string[]>) =>
  json<UploadDetail>(
    await fetch(`${base(org)}/statements`, { method: "POST", body: form(file, account, labels) }),
    "Couldn't save the statement.",
  );

export const fetchUploads = async (org: string, account: number) =>
  json<UploadSummary[]>(await fetch(`${base(org)}/statements?account=${account}`), "Couldn't load statements.");

// ---- accounts ----

export const fetchAccounts = async (org: string) => json<AccountSummary[]>(await fetch(accounts(org)), "Couldn't load bank accounts.");

export const createAccount = async (org: string, name: string, identifier: string, details?: AccountDetails) =>
  json<Account>(await send("POST", accounts(org), { name, identifier, details }), "Couldn't create the bank account.");

/** Without `details`, the account's details stay as they are. */
export const updateAccount = async (org: string, id: number, name: string, identifier: string, details?: AccountDetails) =>
  json<Account>(await send("PATCH", `${accounts(org)}/${id}`, { name, identifier, details }), "Couldn't save the bank account.");

/** What deleting the account would remove. */
export const fetchAccountDeleteImpact = async (org: string, id: number) =>
  json<DeleteImpact>(await fetch(`${accounts(org)}/${id}/delete-impact`), "Couldn't work out what this deletes.");

/** Deletes the account and everything in it (`confirm` is its name, typed). */
export const deleteAccount = async (org: string, id: number, confirm: string) =>
  json<void>(await send("DELETE", `${accounts(org)}/${id}`, { confirm }), "Couldn't delete the bank account.");

// ---- saved statements ----

export const fetchUpload = async (org: string, id: number) =>
  json<UploadDetail>(await fetch(`${base(org)}/statements/${id}`), "Couldn't load this statement.");

/** What deleting a saved statement would remove; `shared_rows` stay (another statement has them). */
export const fetchUploadDeleteImpact = async (org: string, id: number) =>
  json<DeleteImpact & { shared_rows: number }>(
    await fetch(`${base(org)}/statements/${id}/delete-impact`),
    "Couldn't work out what this deletes.",
  );

export const deleteUpload = async (org: string, id: number) =>
  json<void>(await send("DELETE", `${base(org)}/statements/${id}`), "Couldn't delete the statement.");

// ---- label rules (per account) ----

export const fetchRules = async (org: string, account: number) =>
  json<{ rules: Rule[] }>(await fetch(`${accounts(org)}/${account}/rules`), "Couldn't load the label rules.");

export const saveRules = async (org: string, account: number, rules: Rule[]) =>
  json<{ rules: Rule[] }>(await send("PUT", `${accounts(org)}/${account}/rules`, { rules }), "Couldn't save the label rules.");

// ---- upload exclusions (per account) ----

/** Lines a statement states that are never saved: the description contains any of `contains` (ignoring case). */
export type Exclusion = {
  contains: string[];
  /** Why, for whoever reads the rules later. */
  note: string;
};

export const fetchExclusions = async (org: string, account: number) =>
  json<{ rules: Exclusion[] }>(await fetch(`${accounts(org)}/${account}/exclusions`), "Couldn't load the exclusions.");

export const saveExclusions = async (org: string, account: number, rules: Exclusion[]) =>
  json<{ rules: Exclusion[] }>(await send("PUT", `${accounts(org)}/${account}/exclusions`, { rules }), "Couldn't save the exclusions.");

/** A saved row an exclusion matches. */
export type ExcludedMatch = {
  id: number;
  date: string;
  description: string;
  /** Money in positive, money out negative. */
  amount_cents: number;
  currency: string;
  /** Rows in its split (deleted with it), and documents attached (the links go; the documents stay). */
  split_rows: number;
  attachments: number;
};

/** The account's saved rows exclusion `rule` (0-based) matches, oldest first. */
export const fetchExcludedMatches = async (org: string, account: number, rule: number) =>
  json<{ rows: ExcludedMatch[] }>(
    await fetch(`${accounts(org)}/${account}/exclusions/${rule}/matches`),
    "Couldn't find the matching rows.",
  );

/** Deletes those of the rows the exclusion still matches, with their splits. Needs `delete-statement-rows`. */
export const deleteExcludedMatches = async (org: string, account: number, rule: number, ids: number[]) =>
  json<{ deleted: number }>(
    await send("POST", `${accounts(org)}/${account}/exclusions/${rule}/matches/delete`, { ids }),
    "Couldn't delete the rows.",
  );

/** A stored row the saved rules would add labels to. */
export type LabelChange = {
  /** The row's own id. */
  id: number;
  date: string;
  description: string;
  /** Money in positive, money out negative. */
  amount_cents: number;
  currency: string;
  /** Its labels now. */
  labels: string[];
  /** The labels the rules would add (ones it doesn't have). */
  add: string[];
};

/**
 * The stored rows in the account the saved rules (or just rule `rule`, 0-based) would add labels to,
 * as saving a statement would. Rows that already have every label their rules give are left out.
 */
export const previewApplyRules = async (org: string, account: number, rule: number | null) =>
  json<{ changes: LabelChange[] }>(
    await send("POST", `${accounts(org)}/${account}/rules/apply/preview`, { rule }),
    "Couldn't work out which rows would change.",
  );

/** Adds the accepted rows' labels (only those the rules still add). `updated`: rows that got one. */
export const applyRules = async (org: string, account: number, rule: number | null, changes: LabelChange[]) =>
  json<{ updated: number }>(
    await send("POST", `${accounts(org)}/${account}/rules/apply`, {
      rule,
      accepted: Object.fromEntries(changes.map((c) => [c.id, c.add])),
    }),
    "Couldn't apply the rules.",
  );

// ---- display helpers ----

const dateFormat = new Intl.DateTimeFormat(undefined, { dateStyle: "medium" });

export function formatDate(iso: string | null): string {
  if (!iso) return "—";
  // A bare YYYY-MM-DD is a calendar date: read it as local, or west of UTC it shows a day early.
  const day = /^(\d{4})-(\d{2})-(\d{2})$/.exec(iso);
  const d = day ? new Date(+day[1], +day[2] - 1, +day[3]) : new Date(iso);
  return Number.isNaN(d.getTime()) ? iso : dateFormat.format(d);
}

/** "1 Mar 2027 – 31 May 2027" for a statement's first and last transaction. */
export const formatPeriod = (first: string | null, last: string | null) =>
  first && last ? (first === last ? formatDate(first) : `${formatDate(first)} – ${formatDate(last)}`) : "—";

/** An amount in cents for display: -2717756 -> "−27,177.56". */
export const formatAmount = (cents: number) => formatMoney(cents);

export const isNegative = (cents: number) => cents < 0;

/** A stored row in the org, with the most recent upload that contained it. */
export type OrgTransaction = Transaction & {
  /** The row's own id (for editing); `txn_id` is the row id from the statement. */
  id: number;
  account_id: number;
  /** A split row (added by hand): the original row's `txn_id`. */
  split_of: number | null;
  /** A statement row: how many rows its split has (0 = not split). */
  split_rows: number;
  /** Not from a bank statement (a split row, or a Google Sheet row without an id): can be deleted. */
  hand_added: boolean;
  /** Documents attached to the row. */
  attachments: number;
  /** e.g. "Aug 2024": from `effective_date` if set, else `date`, as in the sheet's `month` column. */
  month: string;
  updated_at: string;
  upload_id: number | null;
  upload_filename: string | null;
  /**
   * The bank account's balance after this row, in cents, when the account has a starting balance:
   * worked out on the server over all its rows, by transaction date then the order stored.
   */
  balance_cents: number | null;
};

/**
 * One account's rows the toggled quick filters let through (all with none), newest first, each with
 * the account's balance after it. `date_basis` is which date `day()` is in the filters.
 */
export const queryTransactions = async (
  org: string,
  body: { account: number; filters: { name: string; expression: string }[][]; date_basis: DateBasis },
) => json<OrgTransaction[]>(await send("POST", `${base(org)}/statement-transactions/query`, body), "Couldn't load transactions.");

/** A month of the Summary grid. Cents; `outgoing_cents` is positive. Balances null without a starting balance. */
export type SummaryMonth = {
  /** YYYY-MM */
  month: string;
  incoming_cents: number;
  outgoing_cents: number;
  net_cents: number;
  rows: number;
  opening_cents: number | null;
  closing_cents: number | null;
};

/** An account's months, newest first, those the Summary grid's toggled quick filters let through. */
export const fetchSummary = async (
  org: string,
  body: { account: number; filters: { name: string; expression: string }[][]; date_basis: DateBasis },
) => json<{ months: SummaryMonth[] }>(await send("POST", `${base(org)}/statement-summary`, body), "Couldn't load the summary.");

/** Every stored row in one account, newest first. */
export const fetchOrgTransactions = async (org: string, account: number) =>
  json<OrgTransaction[]>(await fetch(`${base(org)}/statement-transactions?account=${account}`), "Couldn't load transactions.");

/** An amount in cents as rands (for sorting and arithmetic shown to people). */
export const amountValue = (cents: number) => cents / 100;

// ---- labels ----

/** A label on the org's list, with how many rows and rules use it. */
export type LabelInfo = { id: number; name: string; rows: number; rules: number };

const labelsUrl = (org: string) => `${base(org)}/statement-labels`;

export const fetchLabels = async (org: string) => json<LabelInfo[]>(await fetch(labelsUrl(org)), "Couldn't load the labels.");

export const createLabel = async (org: string, name: string) =>
  json<LabelInfo[]>(await send("POST", labelsUrl(org), { name }), "Couldn't add the label.");

/** Renames it on every row, rule and quick filter too. */
export const renameLabel = async (org: string, id: number, name: string) =>
  json<LabelInfo[]>(await send("PATCH", `${labelsUrl(org)}/${id}`, { name }), "Couldn't rename the label.");

/** Refused while a row, rule or quick filter uses it. */
export const deleteLabel = async (org: string, id: number) =>
  json<LabelInfo[]>(await send("DELETE", `${labelsUrl(org)}/${id}`), "Couldn't delete the label.");

/** Sets a row's labels (names on the list; empty: none). Returns them as stored, in name order. */
export const setRowLabels = async (org: string, row: number, labels: string[]) =>
  json<{ labels: string[] }>(
    await send("PATCH", `${base(org)}/statement-transactions/${row}`, { labels }),
    "Couldn't change the labels.",
  );

/** Adds labels to many rows and takes labels off them at once. Returns each row's labels after. */
export const changeRowsLabels = async (org: string, rows: number[], change: { add?: string[]; remove?: string[] }) =>
  json<{ rows: Record<number, string[]> }>(
    await send("POST", `${base(org)}/statement-transactions/labels`, { rows, add: change.add ?? [], remove: change.remove ?? [] }),
    "Couldn't change the labels.",
  );


// ---- one row ----

/** A row of a split, or the original row a split belongs to. */
export type SplitRow = {
  /** The row's own id (for opening it). */
  id: number;
  txn_id: number;
  date: string;
  effective_date: string | null;
  description: string;
  /** Money in positive, money out negative. */
  amount_cents: number;
  currency: string;
  labels: string[];
};

/** A split row as sent when saving a split: `id` for an existing one (kept, with its documents). */
export type SplitRowInput = {
  id?: number;
  date: string;
  effective_date: string | null;
  description: string;
  amount: string;
  labels: string[];
};

export type RowDetail = OrgTransaction & {
  /** A split row: the row it splits, if that's still stored. */
  split_parent: SplitRow | null;
  /** A statement row: the rows of its split. */
  splits: SplitRow[];
  account_name: string;
  account_identifier: string | null;
  /** Saved statements containing the row, with their files in Documents. */
  uploads: { id: number; filename: string; uploaded_at: string; document_id: number | null }[];
  /** Documents attached to the row. */
  documents: {
    document_id: number;
    folder: string;
    filename: string;
    content_type: string | null;
    size: number;
    attached_at: string;
    attached_by: string | null;
    /** Its file is gone from storage. */
    missing: boolean;
  }[];
};

const row = (org: string, id: number) => `${base(org)}/statement-transactions/${id}`;

export const fetchRow = async (org: string, id: number) => json<RowDetail>(await fetch(row(org, id)), "Couldn't load the row.");

/**
 * Sets the split of row `id`: its rows become exactly `rows` (which must add up to zero); an
 * empty list removes the split. Returns the row.
 */
export const saveSplit = async (org: string, id: number, rows: SplitRowInput[]) =>
  json<RowDetail>(await send("PUT", `${row(org, id)}/split`, { rows }), "Couldn't save the split.");

/** Deletes a row added by hand (not a split row), with its split's rows if it has a split. */
export const deleteRow = async (org: string, id: number) => json<void>(await send("DELETE", row(org, id)), "Couldn't delete the row.");

/** Sets (YYYY-MM-DD) or clears (null) any row's effective date. Returns the row. */
export const setEffectiveDate = async (org: string, id: number, effective_date: string | null) =>
  json<RowDetail>(await send("PATCH", `${row(org, id)}/effective-date`, { effective_date }), "Couldn't change the effective date.");

/** An amount typed by hand, in cents; null if it isn't one (at most two decimals). */
export function amountCents(amount: string): number | null {
  const plain = amount.replace(/,/g, "").trim();
  if (!/^[+-]?(\d+\.?\d{0,2}|\.\d{1,2})$/.test(plain)) return null;
  return Math.round(Number(plain) * 100);
}

/** Cents as an amount with two decimals: -472616 -> "-4726.16". */
export const formatCents = (cents: number) => `${cents < 0 ? "-" : ""}${(Math.abs(cents) / 100).toFixed(2)}`;

/** Links an existing document to the row. */
export const attachDocument = async (org: string, id: number, documentId: number) =>
  json<RowDetail>(await send("POST", `${row(org, id)}/documents`, { document_id: documentId }), "Couldn't attach the document.");

/** Removes the link; the document itself stays. */
export const detachDocument = async (org: string, id: number, documentId: number) =>
  json<RowDetail>(await send("DELETE", `${row(org, id)}/documents/${documentId}`), "Couldn't remove the document.");

// ---- statement PDFs ----

/** How a piece of text looks (statements-pdf TextStyle). */
export type TextStyle = {
  /** A family from `TemplateList.fonts`, or "" for the template's font. */
  font: string;
  /** In points, in half points (5 to 48). */
  size: number;
  /** #rrggbb */
  color: string;
  bold: boolean;
  italic: boolean;
};

/** A box around a block: border (none, or a colour and thickness), fill, padding. */
export type BoxStyle = {
  border_color: string | null;
  /** 0.25 to 4, in quarter points. */
  border_pt: number;
  fill: string | null;
  /** 0 to 40. */
  padding_pt: number;
};

/** How a block of label / value rows looks: its caption, its box, and the gap between labels and values. */
export type BlockStyle = {
  /** May use variables; "" for none. */
  caption: string;
  caption_style: TextStyle;
  box: BoxStyle;
  /** 0 to 200. */
  gap_pt: number;
};

/** How the title, subtitle and footer look, and the table's text sizes. */
export type TextStyles = {
  title: TextStyle;
  subtitle: TextStyle;
  footer: TextStyle;
  table_heading_size: number;
  table_rows_size: number;
};

/** Muted text: labels, the subtitle, the footer. */
export const MUTED = "#5f5f5f";
export const plainStyle = (size = 9.5): TextStyle => ({ font: "", size, color: "#000000", bold: false, italic: false });
export const labelStyle = (): TextStyle => ({ ...plainStyle(), color: MUTED });

/** A row of a field block: a label and its value (may use variables), each in its own style. */
export type BlockField = { label: string; value: string; label_style: TextStyle; value_style: TextStyle };

/** A block of label / value rows near the top of a statement; blocks stack one under the other. */
export type FieldBlock = BlockStyle & {
  /** The values are figures: lined up on the right, in even-width digits. */
  figures: boolean;
  fields: BlockField[];
};

/** `type` is the labels column (its stored name). */
export type ColumnKey = "date" | "effective_date" | "description" | "type" | "amount" | "debit" | "credit" | "balance";

/** A column of a template's transaction table: what it shows, and its heading. */
export type Column = { key: ColumnKey; label: string };

/** A column a table can have: its usual heading and what it shows. */
export type ColumnChoice = { key: ColumnKey; label: string; hint: string };

/** The transaction table's totals, and what they're called (labels may use variables). */
export type TotalsOptions = {
  /** A totals row at the end of the table. */
  table_row: boolean;
  table_row_label: string;
  /** A subtotal after each label's rows, when grouped by label. */
  subtotals: boolean;
  subtotal_label: string;
  /** The table's first row when a running balance prints. */
  opening_row_label: string;
};

/** Which date decides the period, the balances and the running balance's order. */
export type DateBasis = "transaction" | "effective";

/** How a template lays a statement out: from its settings (Forms), or from its Markdown text. */
export type TemplateKind = "forms" | "markdown";

/** How statements print: one of the org's templates (any account can print with any of them). */
export type TemplateSettings = {
  name: string;
  /** Set when it's made; saving doesn't change it. */
  kind: TemplateKind;
  /** Title, subtitle, footer and field blocks can use `{name}` variables. */
  title: string;
  subtitle: string;
  /** Blocks of label / value rows near the top, one under the other. */
  blocks: FieldBlock[];
  footer: string;
  /** A Documents image. */
  logo_document_id: number | null;
  /** A Documents PDF drawn behind the pages. */
  letterhead_document_id: number | null;
  /** The letterhead on every page (its second page, if it has one, behind the later ones), or the first only. */
  letterhead_every_page: boolean;
  /** Space kept clear at the top and bottom of each page, in mm (5 to 150). */
  margin_top_mm: number;
  margin_bottom_mm: number;
  margin_left_mm: number;
  margin_right_mm: number;
  /** The transaction table's columns, in order, with their headings. */
  columns: Column[];
  totals: TotalsOptions;
  /** The totals by label table. */
  show_summary: boolean;
  /** Group the rows by label (a row with several labels prints under each). */
  group_by_type: boolean;
  /** How dates print, e.g. `DD MMM YYYY` (see `formatDatePattern`). */
  date_format: string;
  /** A font family from the list (`TemplateList.fonts`). */
  font: string;
  /** Where the logo goes: left, centred above the title, right, or across the page (`TemplateList.logo_positions`). */
  logo_position: "left" | "center" | "right" | "stretch";
  /** Across the page: keep its proportions (height follows width), or fill the width at the usual height. */
  logo_keep_aspect: boolean;
  /** The transaction table's heading row fill (#rrggbb); null: none. */
  table_heading_color: string | null;
  /** Every other row's fill; null: none. */
  table_shading_color: string | null;
  text_styles: TextStyles;
  /** Before balances and totals, e.g. `R`. */
  currency_symbol: string;
  /** A Markdown template's text (Markdown, variables, `{.style}`s and `:::` blocks); "" for Forms. */
  body: string;
  /** A Markdown template's named styles, as CSS: `.name { property: value; }` (statements-pdf stylesheet.rs); "" for Forms. */
  stylesheet: string;
};

export type Template = TemplateSettings & { id: number; updated_at: string };

type DocumentPlace = { folder: string; filename: string };

/** A template, with where its logo and letterhead are in Documents (null if none or gone). */
export type TemplateView = Template & { logo: DocumentPlace | null; letterhead: DocumentPlace | null };

export type Choice = { name: string; label: string };

export type TemplateList = {
  templates: Template[];
  variables: Choice[];
  columns: ColumnChoice[];
  /** The parts of a date format, with what each prints. */
  date_tokens: Choice[];
  /** The fonts a template can use: `name` the family, `label` what it's like. */
  fonts: Choice[];
  /** Where a logo can go. */
  logo_positions: Choice[];
  /** Markdown templates' `:::` blocks: `name` how it's written, `label` what it does. */
  markdown_blocks: Choice[];
  /** The styles every Markdown template has, with what uses them. */
  builtin_styles: Choice[];
  /** How the built-in styles look unless a template's stylesheet says otherwise (CSS). */
  builtin_css: string;
  /** The CSS properties a stylesheet can use: `name` the property, `label` its values. */
  style_properties: Choice[];
  /** The variables of a Markdown template's own `::: transactions` table (`row.*`, `group.*`). */
  transactions_variables: Choice[];
  /** The variables of a Markdown template's own `::: summary` table (`label.*`). */
  summary_variables: Choice[];
  /** What `::: transactions` and `::: summary` alone print, as a table to write out and change. */
  transactions_table: string;
  summary_table: string;
};

/**
 * A Markdown template's text with `::: <block>` written out as `table` (followed by `:::`), so it
 * can be changed: the first `::: <block>` standing alone is replaced; without one, the block and
 * its table go in on their own lines at `cursor`. `cursor` is where the cursor goes after.
 */
export const writeOutTable = (text: string, block: "transactions" | "summary", table: string, cursor: number): { text: string; cursor: number } => {
  const written = `::: ${block}\n${table.endsWith("\n") ? table : `${table}\n`}:::`;
  const lines = text.split("\n");
  const alone = lines.findIndex(
    (l, i) => l.trim() === `::: ${block}` && !(lines.slice(i + 1).find((n) => n.trim() !== "") ?? "").trimStart().startsWith("|"),
  );
  if (alone >= 0) {
    const start = lines.slice(0, alone).join("\n").length + (alone > 0 ? 1 : 0);
    const out = text.slice(0, start) + written + text.slice(start + lines[alone].length);
    return { text: out, cursor: start + written.length };
  }
  const before = text.slice(0, cursor);
  const lead = before === "" || before.endsWith("\n") ? "" : "\n";
  const after = text.slice(cursor);
  const trail = after.startsWith("\n") ? "" : "\n";
  const insert = `${lead}${written}${trail}`;
  return { text: before + insert + after, cursor: cursor + insert.length };
};

/**
 * A Markdown template's text with style `name` applied where the cursor or selection is, in the
 * one form that fits (statements-pdf markdown.rs): text selected on one line becomes
 * `[text]{.name}`; lines selected go inside `::: {.name}` … `:::`; on an empty line, an empty
 * `::: {.name}` block; otherwise the line the cursor is on gets `{.name}` at its end (in place of
 * a style already there). `cursor` is where the cursor goes after.
 */
export const applyStyle = (text: string, start: number, end: number, name: string): { text: string; cursor: number } => {
  const tag = `{.${name}}`;
  const selected = text.slice(start, end);
  if (selected.trim() !== "" && !selected.includes("\n")) {
    const out = text.slice(0, start) + `[${selected}]${tag}` + text.slice(end);
    return { text: out, cursor: start + selected.length + tag.length + 2 };
  }
  const lineStart = text.lastIndexOf("\n", start - 1) + 1;
  if (selected.includes("\n")) {
    const lineEnd = text.indexOf("\n", Math.max(end - 1, start));
    const to = lineEnd < 0 ? text.length : lineEnd;
    const block = `::: ${tag}\n${text.slice(lineStart, to)}\n:::`;
    return { text: text.slice(0, lineStart) + block + text.slice(to), cursor: lineStart + block.length };
  }
  const nl = text.indexOf("\n", start);
  const lineEnd = nl < 0 ? text.length : nl;
  const line = text.slice(lineStart, lineEnd);
  if (line.trim() === "") {
    const open = `::: ${tag}\n`;
    const block = `${open}\n:::`;
    return { text: text.slice(0, lineStart) + block + text.slice(lineEnd), cursor: lineStart + open.length };
  }
  const kept = line.replace(/\s+\{\.[a-z][a-z0-9-]*\}\s*$/, "").trimEnd();
  const styled = `${kept} ${tag}`;
  return { text: text.slice(0, lineStart) + styled + text.slice(lineEnd), cursor: lineStart + styled.length };
};

/** The style names a stylesheet's rules name (`.name` before a `{`), in order, each once. */
export const stylesheetNames = (css: string): string[] => {
  const selectors = css.replace(/\/\*[\s\S]*?(\*\/|$)/g, " ").replace(/\{[^}]*(\}|$)/g, " ");
  return [...new Set([...selectors.matchAll(/\.([a-z][a-z0-9-]*)/g)].map((m) => m[1]))];
};

const templates = (org: string) => `${base(org)}/statement-templates`;

/** The org's templates (it always has at least one), and the variables, columns, fonts… they can use. */
export const fetchTemplates = async (org: string) => json<TemplateList>(await fetch(templates(org)), "Couldn't load the templates.");

export const fetchTemplate = async (org: string, id: number) =>
  json<TemplateView>(await fetch(`${templates(org)}/${id}`), "Couldn't load the template.");

/** A new template (Forms unless `kind` says otherwise), or a copy of another (of its type). */
export const createTemplate = async (org: string, body: { name: string; copy_of?: number; kind?: TemplateKind }) =>
  json<TemplateView>(await send("POST", templates(org), body), "Couldn't create the template.");

/** Where a template downloads as a file (`<name>.template.json`, its logo and letterhead in it). */
export const templateExportUrl = (org: string, id: number) => `${templates(org)}/${id}/export`;

/**
 * A template from an exported file's text; it gets a numbered name if the org has one by its name.
 * Its logo and letterhead go into Documents / Branding (or use the org's copy of the same file);
 * `skipped` names any that couldn't, and why.
 */
export const importTemplate = async (org: string, fileText: string) => {
  let file: unknown;
  try {
    file = JSON.parse(fileText);
  } catch {
    throw new Error("That file isn't a template export (it isn't JSON).");
  }
  return json<TemplateView & { skipped: string[] }>(await send("POST", `${templates(org)}/import`, file), "Couldn't import the template.");
};

export const saveTemplate = async (org: string, id: number, settings: TemplateSettings) =>
  json<TemplateView>(await send("PUT", `${templates(org)}/${id}`, settings), "Couldn't save the template.");

export const deleteTemplate = async (org: string, id: number) =>
  json<void>(await send("DELETE", `${templates(org)}/${id}`), "Couldn't delete the template.");

const pdf = (org: string, account: number) => `${accounts(org)}/${account}`;

/** A statement period, YYYY-MM-DD. */
export type Period = { from: string; to: string };

/** What printing would show: the period, the account's balances (from all its rows), and whether a running balance can print. */
export type PrintSummary = {
  from: string | null;
  to: string | null;
  opening_cents: number | null;
  closing_cents: number | null;
  /** How many of the account's rows are dated in the period. */
  period_rows: number;
  /** The printed rows are exactly those. */
  rows_complete: boolean;
};

export const fetchPrintSummary = async (
  org: string,
  account: number,
  body: { rows: number[]; period: Period | null; date_basis: DateBasis },
) => json<PrintSummary>(await send("POST", `${pdf(org, account)}/pdf/summary`, body), "Couldn't work out the balances.");

const DATE_TOKENS = ["YYYY", "YY", "MMMM", "MMM", "MM", "M", "dddd", "ddd", "DD", "D"];
const MONTH_NAMES = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEKDAY_NAMES = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/**
 * `iso` (YYYY-MM-DD) in a template's date format, for the editor's example: the same rules as the
 * server's (statements-pdf `format_date`), which is what prints. Text in [brackets] prints as it is.
 * Null for a pattern with an unclosed bracket.
 */
export function formatDatePattern(iso: string, pattern: string): string | null {
  const [y, m, d] = iso.split("-").map(Number);
  const weekday = new Date(Date.UTC(y, m - 1, d)).getUTCDay();
  let out = "";
  let rest = pattern;
  while (rest) {
    if (rest.startsWith("[")) {
      const end = rest.indexOf("]");
      if (end < 0) return null;
      out += rest.slice(1, end);
      rest = rest.slice(end + 1);
      continue;
    }
    const token = DATE_TOKENS.find((t) => rest.startsWith(t));
    if (!token) {
      const c = String.fromCodePoint(rest.codePointAt(0)!);
      out += c;
      rest = rest.slice(c.length);
      continue;
    }
    const pad = (n: number) => String(n).padStart(2, "0");
    out += {
      YYYY: String(y).padStart(4, "0"),
      YY: pad(y % 100),
      MMMM: MONTH_NAMES[m - 1],
      MMM: MONTH_NAMES[m - 1].slice(0, 3),
      MM: pad(m),
      M: String(m),
      dddd: WEEKDAY_NAMES[weekday],
      ddd: WEEKDAY_NAMES[weekday].slice(0, 3),
      DD: pad(d),
      D: String(d),
    }[token];
    rest = rest.slice(token.length);
  }
  return out;
}

/** `#rrggbb` (lower case) from `#rgb` / `#rrggbb`, or null: as the server checks colours. */
export function normalizeColor(color: string): string | null {
  const hex = color.trim().replace(/^#/, "");
  if (!/^[0-9a-f]+$/i.test(hex)) return null;
  if (hex.length === 3) return `#${[...hex].map((c) => c + c).join("")}`.toLowerCase();
  if (hex.length === 6) return `#${hex}`.toLowerCase();
  return null;
}

/** White or black, whichever reads better on `fill` (as the PDF picks heading text: statements-pdf `contrast_text`). */
export function contrastText(fill: string): string {
  const hex = normalizeColor(fill) ?? "#ffffff";
  const channel = (i: number) => {
    const c = parseInt(hex.slice(1 + 2 * i, 3 + 2 * i), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  const l = 0.2126 * channel(0) + 0.7152 * channel(1) + 0.0722 * channel(2);
  return l > 0.179 ? "#000000" : "#ffffff";
}

/** `-123456` -> `−1,234.56` (for showing; [formatCents] is for editing) */
export const formatMoney = (cents: number) => {
  const abs = Math.abs(cents);
  const whole = String(Math.floor(abs / 100)).replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  const text = `${whole}.${String(abs % 100).padStart(2, "0")}`;
  return cents < 0 ? `−${text}` : text;
};

/** The file name from a Content-Disposition header (its UTF-8 form if there is one). */
function dispositionName(header: string | null, fallback: string) {
  const star = header?.match(/filename\*=UTF-8''([^;]+)/i);
  if (star) return decodeURIComponent(star[1]);
  return header?.match(/filename="([^"]+)"/i)?.[1] ?? fallback;
}

/**
 * Prints rows of the account (row ids, in order) as a PDF. `selection` says in words what they
 * are; `save` also keeps a copy in Documents (its id comes back).
 */
export async function printStatementPdf(
  org: string,
  account: number,
  body: {
    rows: number[];
    selection: string[];
    save: boolean;
    template_id: number | null;
    period: Period | null;
    date_basis?: DateBasis;
  },
) {
  const res = await send("POST", `${pdf(org, account)}/pdf`, body);
  if (!res.ok) await json<never>(res, "Couldn't make the PDF.");
  const id = res.headers.get("x-document-id");
  return {
    blob: await res.blob(),
    filename: dispositionName(res.headers.get("content-disposition"), "statement.pdf"),
    documentId: id ? Number(id) : null,
  };
}

/** Starts a download of `blob` as `filename`. */
export function downloadBlob(blob: Blob, filename: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

/** The day a row counts on, by `basis`: its date, or its effective date where it has one. */
export const dayOf = (r: Pick<OrgTransaction, "date" | "effective_date">, basis: DateBasis) =>
  basis === "effective" ? (r.effective_date ?? r.date) : r.date;

/**
 * The order rows happen in, by `basis`: by day, then the order they were stored (same-day rows
 * have no better order). Running balances run in it, so the grid shows rows in it too.
 */
export const ledgerOrder = (basis: DateBasis) => (a: OrgTransaction, b: OrgTransaction) =>
  dayOf(a, basis).localeCompare(dayOf(b, basis)) || a.id - b.id;

const basisKey = (org: string) => `statement-date-basis:${org}`;
const bases = new Map<string, Signal<DateBasis>>();

/**
 * Which date counts for the org's statement rows in this browser, shared by the grid's quick
 * filters and printing: the transaction date, or the effective date
 * where a row has one. Remembered per org.
 */
export function dateBasis(org: string): [Accessor<DateBasis>, (b: DateBasis) => void] {
  let signal = bases.get(org);
  if (!signal) {
    let start: DateBasis = "transaction";
    try {
      if (localStorage.getItem(basisKey(org)) === "effective") start = "effective";
    } catch {
      // storage blocked: the default
    }
    signal = createRoot(() => createSignal<DateBasis>(start));
    bases.set(org, signal);
  }
  const [get, set] = signal;
  return [
    get,
    (b) => {
      set(b);
      try {
        localStorage.setItem(basisKey(org), b);
      } catch {
        // just don't remember
      }
    },
  ];
}
