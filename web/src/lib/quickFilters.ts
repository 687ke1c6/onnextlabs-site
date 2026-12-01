import { json, send } from "~/lib/orgs";
import type { DateBasis } from "~/lib/statements";

/**
 * Quick filters: named SQL expressions in groups, per organisation. A group belongs to one grid:
 * the Statement grid's filters work on rows (`type = 'RENT'`), the Summary grid's on months
 * (`closing < 0`). Toggled filters in one group combine with OR, groups with AND. The grids send
 * the toggled filters with their request; the server checks them and applies them in SQL.
 */
export type Grid = "statement" | "summary";

export type FilterGroup = {
  name: string;
  grid: Grid;
  filters: QuickFilter[];
};

export type QuickFilter = {
  name: string;
  /** A SQLite WHERE expression over the grid's fields, e.g. `type IN ('EXP', 'ABC') AND day() >= '2025-03-01'`. */
  expression: string;
};

const url = (org: string) => `/api/orgs/${encodeURIComponent(org)}/statement-filters`;

export const fetchFilterGroups = async (org: string) => json<FilterGroup[]>(await fetch(url(org)), "Couldn't load the quick filters.");

/** Replaces every group (every grid's); returns them as saved. */
export const saveFilterGroups = async (org: string, groups: FilterGroup[]) =>
  json<FilterGroup[]>(await send("PUT", url(org), { groups }), "Couldn't save the quick filters.");

/** Where an expression went wrong (1-based), if the server could tell. */
export type FilterError = { message: string; line: number | null; column: number | null };

/** Whether an expression can be used and, if so, how many of the account's rows (or months) it matches. */
export type FilterCheck = { valid: true; matches: number; total: number } | { valid: false; error: FilterError };

export const checkFilter = async (org: string, account: number, body: { expression: string; grid: Grid; date_basis: DateBasis }) =>
  json<FilterCheck>(
    await send("POST", `/api/orgs/${encodeURIComponent(org)}/statement-accounts/${account}/filter-check`, body),
    "Couldn't check the expression.",
  );

export type FieldInfo = { name: string; about: string };
export type FilterFields = { statement: FieldInfo[]; summary: FieldInfo[]; functions: FieldInfo[] };

/** What expressions can use, per grid, and the functions. */
export const fetchFilterFields = async () => json<FilterFields>(await fetch("/api/statement-filter-fields"), "Couldn't load the fields.");

/** A toggle in a grid's quick filter menu. */
export type Chip = {
  /** Stable across visits: the group's and filter's names. */
  id: string;
  label: string;
  /** The expression, for the tooltip. */
  title: string;
  filter: QuickFilter;
};

export const groupChips = (group: FilterGroup): Chip[] =>
  group.filters.map((f) => ({ id: `${group.name}\u001f${f.name}`, label: f.name, title: f.expression, filter: f }));

/** What a grid sends for its toggled filters: by group, only groups with something toggled. */
export type ToggledFilters = { name: string; expression: string }[][];

export const toggledFilters = (groups: { chips: Chip[] }[], active: Set<string>): ToggledFilters =>
  groups
    .map((g) => g.chips.filter((c) => active.has(c.id)).map((c) => ({ name: c.filter.name, expression: c.filter.expression })))
    .filter((fs) => fs.length > 0);

/** The toggled filters in words, e.g. "Tax year: 2024/25 or 2025/26", for printing. */
export const toggledInWords = (groups: { group: FilterGroup; chips: Chip[] }[], active: Set<string>): string[] =>
  groups
    .map((g) => ({ name: g.group.name, on: g.chips.filter((c) => active.has(c.id)).map((c) => c.label) }))
    .filter((g) => g.on.length > 0)
    .map((g) => `${g.name}: ${g.on.join(" or ")}`);
