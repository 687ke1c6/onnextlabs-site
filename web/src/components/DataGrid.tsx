import { createEffect, createMemo, createSignal, For, type JSX, on, onCleanup, onMount, Show } from "solid-js";
import { Dynamic, Portal } from "solid-js/web";
import {
  type ColumnDef,
  type ColumnFiltersState,
  createSolidTable,
  type FilterFn,
  flexRender,
  getCoreRowModel,
  getFilteredRowModel,
  getPaginationRowModel,
  getSortedRowModel,
  type Row,
  type SortingState,
  type VisibilityState,
} from "@tanstack/solid-table";
import ArrowDown from "lucide-solid/icons/arrow-down";
import ArrowUp from "lucide-solid/icons/arrow-up";
import ArrowUpDown from "lucide-solid/icons/arrow-up-down";
import Blinds from "lucide-solid/icons/blinds";
import Check from "lucide-solid/icons/check";
import ChevronLeft from "lucide-solid/icons/chevron-left";
import ChevronRight from "lucide-solid/icons/chevron-right";
import Columns3 from "lucide-solid/icons/columns-3";
import Funnel from "lucide-solid/icons/funnel";
import MoveHorizontal from "lucide-solid/icons/move-horizontal";
import Rows2 from "lucide-solid/icons/rows-2";
import Rows3 from "lucide-solid/icons/rows-3";
import Rows4 from "lucide-solid/icons/rows-4";
import Search from "lucide-solid/icons/search";
import X from "lucide-solid/icons/x";
import { Button } from "~/components/ui/button";
import { Input } from "~/components/ui/input";
import { Menu, menuItemClass, MenuSeparator } from "~/components/ui/menu";
import { cn } from "~/lib/utils";
import {
  gridMounted,
  gridUnmounted,
  DENSITIES,
  type Density,
  GridDensity,
  rememberedDensity,
  setWideGrids,
  wideGridMounted,
  wideGridUnmounted,
  wideGrids,
} from "~/lib/view";

/** Header filter value meaning "rows where this column is empty". */
export const EMPTY = "\u0000empty";
/** "All" is a page size larger than any list, so paging maths keeps working unchanged. */
const ALL_ROWS = Number.MAX_SAFE_INTEGER;
const PAGE_SIZES = [25, 50, 100, 250, 500, ALL_ROWS];

export const SELECT =
  "h-9 rounded-md border border-input bg-background px-3 text-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring";

export type FilterOption = { value: string; label: string };

/** What a grid shows: every row passing its filters and search (all pages), in its order, and
 * those filters in words (e.g. `Type: RENT or FEES`, `Search: "woolworths"`). */
export type GridView<T> = { rows: T[]; filters: string[] };

/** Per-column settings, in `columnDef.meta`. */
export type GridColumnMeta<T> = {
  /** Tailwind width class for the column. */
  width?: string;
  align?: "right";
  /** Name in the column picker (defaults to the header). */
  label?: string;
  /**
   * A header filter: tick any of these options (built from every row, so ticking one never
   * hides the others); a row matches if its value is any ticked one. `EMPTY` matches blanks;
   * `emptyLabel` adds that choice.
   */
  pick?: { options: (rows: T[]) => FilterOption[]; emptyLabel?: string };
};

const meta = <T,>(m: unknown) => (m ?? {}) as GridColumnMeta<T>;

/** Filter for `pick` columns: the ticked values (`EMPTY` for blanks); none ticked = all rows. */
// `any`: shared by every row type.
export const pickFilter: FilterFn<any> = (row, id, ticked: string[]) => {
  if (!ticked?.length) return true;
  const v = row.getValue<unknown>(id);
  const text = v == null ? "" : String(v);
  return ticked.includes(text === "" ? EMPTY : text);
};

/**
 * Filter for `pick` columns whose value is a list (e.g. a row's labels): a row matches if any of its
 * values is ticked, or it has none and `EMPTY` is ticked; none ticked = all rows.
 */
export const pickAnyFilter: FilterFn<any> = (row, id, ticked: string[]) => {
  if (!ticked?.length) return true;
  const values = (row.getValue<unknown>(id) ?? []) as string[];
  return values.length === 0 ? ticked.includes(EMPTY) : values.some((v) => ticked.includes(v));
};

/** Distinct values of every row's list `get`, as options, alphabetical (ignoring case). */
export function distinctMany<T>(rows: T[], get: (row: T) => string[]) {
  const values = [...new Set(rows.flatMap(get))];
  values.sort((a, b) => a.localeCompare(b, undefined, { sensitivity: "base" }));
  return values.map((v) => ({ value: v, label: v }));
}

/** Distinct non-empty values of `get`, as options, in `sort` order (alphabetical by default). */
export function distinct<T>(rows: T[], get: (row: T) => string | null | undefined, sort?: (a: string, b: string) => number) {
  const values = [...new Set(rows.map(get).filter((v): v is string => !!v))];
  values.sort(sort ?? ((a, b) => a.localeCompare(b)));
  return values.map((v) => ({ value: v, label: v }));
}

type GridApi = {
  filterValue: <V>(id: string, empty: V) => V;
  setFilter: (id: string, value: unknown) => void;
};

export function DataGrid<T>(props: {
  rows: T[];
  columns: ColumnDef<T, any>[];
  initialSorting?: SortingState;
  /** Matches a row against the search box (lowercased query, never empty). */
  search: (row: T, query: string) => boolean;
  searchPlaceholder: string;
  /** Remembers the column picker per browser under this key. */
  storageKey: string;
  /** Columns hidden until the user shows them. */
  defaultHidden?: string[];
  /**
   * Extra figures for the status bar, given the rows that pass the filters and whether any
   * filter or search is active (e.g. a sum, shown only when filtering).
   */
  status?: (rows: T[], filtering: boolean) => JSX.Element;
  /**
   * Show the status bar: counts, paging and the density / Wide view switches (density is per grid). Without it every
   * row is shown (no paging) and the grid doesn't widen the page.
   */
  statusBar?: boolean;
  /** Extra switches for the status bar, before the grid's own (see `ToggleButton`). */
  statusToggles?: JSX.Element;
  /** e.g. ["row", "rows"]. */
  noun: [string, string];
  /**
   * Clicking a row (not a control in it) calls this, e.g. to open its details. Clicking one of
   * several selected rows keeps them selected and passes them as `selection`; clicking any other
   * row clears the selection (`selection` is then empty).
   */
  onRowClick?: (row: T, selection: T[]) => void;
  /** A row's identity for the drag selection, so it survives the rows being updated (default: the row object). */
  rowKey?: (row: T) => unknown;
  /** The rows selected by dragging (in the grid's order), each time that changes. */
  onSelectionChange?: (rows: T[]) => void;
  /** Controls beside the status bar's "n selected", given the selected rows (e.g. to edit them). */
  selectionActions?: (rows: T[]) => JSX.Element;
  /** Highlights a row, e.g. the one whose details are open. */
  isSelected?: (row: T) => boolean;
  /** Extra classes for a row that isn't selected (background and hover), e.g. to mark rows with something attached. */
  rowClass?: (row: T) => string | undefined;
  /**
   * Bands rows by group (e.g. month): consecutive rows with the same key share a background, and
   * the background alternates each time the key changes, in the order the grid shows them.
   * With a status bar, a "Shading" switch there turns it on and off (on until turned off).
   */
  bandBy?: (row: T) => string;
  /** Extra controls at the end of the toolbar, after Columns (e.g. a page's own filter menu). */
  toolbarEnd?: JSX.Element;
  /** Given a way to read what the grid shows (e.g. to print exactly that). */
  viewRef?: (view: () => GridView<T>) => void;
}) {
  const [sorting, setSorting] = createSignal<SortingState>(props.initialSorting ?? []);
  const [filters, setFilters] = createSignal<ColumnFiltersState>([]);
  const [query, setQuery] = createSignal("");
  const [visibility, setVisibility] = createSignal<VisibilityState>(initialVisibility(props.storageKey, props.defaultHidden ?? []));
  const [pagination, setPagination] = createSignal({
    pageIndex: 0,
    pageSize: props.statusBar ? initialPageSize(props.storageKey) : ALL_ROWS,
  });
  const firstPage = () => setPagination((p) => ({ ...p, pageIndex: 0 }));
  let searchInput!: HTMLInputElement;
  onMount(gridMounted);
  onCleanup(gridUnmounted);
  if (props.statusBar) {
    onMount(wideGridMounted);
    onCleanup(wideGridUnmounted);
  }
  // Each grid has its own density, set from its status bar; grids without one stay normal.
  const [density, setDensity] = props.statusBar
    ? rememberedDensity(props.storageKey)
    : ([() => "normal" as Density, (_: Density) => {}] as const);
  // Sorting by clicking headers is a status-bar setting, off until turned on (then a header click
  // sorts; off, clicking a filterable header opens its filter). Grids without a status bar sort.
  const [sortable, setSortableFlag] = props.statusBar
    ? rememberedFlag(`${props.storageKey}:sortable`, false)
    : ([() => true, (_: boolean) => {}] as const);
  // Banding by `bandBy` is a status-bar setting too, remembered per grid; on by default.
  const [shaded, setShaded] = props.statusBar
    ? rememberedFlag(`${props.storageKey}:shaded`, true)
    : ([() => true, (_: boolean) => {}] as const);
  const setSortable = (on: boolean) => {
    setSortableFlag(on);
    // Off: back to the grid's own order.
    if (!on) setSorting(props.initialSorting ?? []);
  };
  // Compact and condensed both keep each row to one line; condensed also shrinks it.
  const compact = () => density() !== "normal";
  const condensed = () => density() === "condensed";

  const table = createSolidTable<T>({
    get data() {
      return props.rows;
    },
    get columns() {
      return props.columns;
    },
    state: {
      get sorting() {
        return sorting();
      },
      get columnFilters() {
        return filters();
      },
      get globalFilter() {
        return query();
      },
      get columnVisibility() {
        return visibility();
      },
      get pagination() {
        return pagination();
      },
    },
    onSortingChange: setSorting,
    onColumnFiltersChange: (u) => {
      setFilters(u);
      firstPage();
    },
    onGlobalFilterChange: (u) => {
      setQuery(u);
      firstPage();
    },
    onColumnVisibilityChange: (u) => {
      const next = typeof u === "function" ? u(visibility()) : u;
      setVisibility(next);
      try {
        localStorage.setItem(props.storageKey, JSON.stringify(next));
      } catch {
        // storage blocked: just don't remember
      }
    },
    onPaginationChange: (u) => {
      const next = typeof u === "function" ? u(pagination()) : u;
      if (next.pageSize !== pagination().pageSize) {
        try {
          localStorage.setItem(`${props.storageKey}:page-size`, String(next.pageSize));
        } catch {
          // storage blocked: just don't remember
        }
      }
      setPagination(next);
    },
    globalFilterFn: (row: Row<T>, _id, value: string) => {
      const q = value.trim().toLowerCase();
      return !q || props.search(row.original, q);
    },
    enableMultiSort: true,
    isMultiSortEvent: (e) => (e as MouseEvent).shiftKey,
    getCoreRowModel: getCoreRowModel(),
    getFilteredRowModel: getFilteredRowModel(),
    getSortedRowModel: getSortedRowModel(),
    getPaginationRowModel: getPaginationRowModel(),
  });

  const pageRows = createMemo(() => table.getRowModel().rows);
  /** Ids of the rows in every other band (see `bandBy`). */
  const banded = createMemo(() => {
    const out = new Set<string>();
    const key = props.bandBy;
    if (!key || !shaded()) return out;
    let prev: string | undefined;
    let on = false;
    for (const r of pageRows()) {
      const k = key(r.original);
      if (prev !== undefined && k !== prev) on = !on;
      prev = k;
      if (on) out.add(r.id);
    }
    return out;
  });

  const api: GridApi = {
    filterValue: <V,>(id: string, empty: V) => (filters().find((f) => f.id === id)?.value as V) ?? empty,
    setFilter: (id, value) => table.getColumn(id)?.setFilterValue(value),
  };

  const filtered = () => table.getFilteredRowModel().rows.map((r) => r.original);
  props.viewRef?.(() => ({
    rows: table.getPrePaginationRowModel().rows.map((r) => r.original),
    filters: [
      ...(query().trim() ? [`Search: “${query().trim()}”`] : []),
      ...filters().flatMap((f) => {
        const col = table.getColumn(f.id);
        if (!col) return [];
        const m = meta<T>(col.columnDef.meta);
        const name = m.label ?? String(col.columnDef.header);
        const values = Array.isArray(f.value) ? (f.value as string[]) : [String(f.value)];
        const options = m.pick?.options(props.rows) ?? [];
        const labels = values.map((v) => (v === EMPTY ? (m.pick?.emptyLabel ?? "blank") : (options.find((o) => o.value === v)?.label ?? v)));
        return labels.length ? [`${name}: ${labels.join(" or ")}`] : [];
      }),
    ],
  }));
  const anyFilter = () => !!query() || filters().length > 0;
  const clearAll = () => {
    setQuery("");
    setFilters([]);
    firstPage();
  };
  const count = (n: number) => `${n} ${n === 1 ? props.noun[0] : props.noun[1]}`;
  const firstShown = () => (filtered().length === 0 ? 0 : pagination().pageIndex * pagination().pageSize + 1);
  const lastShown = () => Math.min(filtered().length, (pagination().pageIndex + 1) * pagination().pageSize);

  // Selecting rows by dragging over them (grids with a status bar): the status bar's figures are
  // then for those rows. A plain click on a row, or a click anywhere outside the rows and the
  // status bar (or anything marked `data-keeps-selection`, e.g. a panel editing the selected rows),
  // clears it. Dragging past the top or bottom of the table scrolls it. Rows that go (deleted, or
  // filtered out) drop out of it.
  const keyOf = (r: T) => (props.rowKey ? props.rowKey(r) : r);
  const [selected, setSelected] = createSignal<ReadonlySet<unknown>>(new Set());
  const selectedRows = createMemo(
    () => {
      const s = selected();
      return s.size ? table.getPrePaginationRowModel().rows.map((r) => r.original).filter((r) => s.has(keyOf(r))) : [];
    },
    [],
    { equals: (a, b) => a.length === b.length && a.every((r, i) => r === b[i]) },
  );
  createEffect(on(selectedRows, (rows) => props.onSelectionChange?.(rows), { defer: true }));
  const isRowSelected = (r: T) => selected().has(keyOf(r));
  const clearSelection = () => {
    if (selected().size) setSelected(new Set());
  };
  let scroller!: HTMLDivElement;
  let head!: HTMLTableSectionElement;
  let body!: HTMLTableSectionElement;
  let statusBar: HTMLDivElement | undefined;
  /** A drag in progress: where it started (row index on the page) and the pointer. */
  let drag: { anchor: number; moved: boolean; x: number; y: number; frame: number } | null = null;
  /** The drag just ended on another row: the click that follows isn't a row click. */
  let dragged = false;
  const isControl = (t: EventTarget | null) => !!(t as HTMLElement | null)?.closest("a, button, select, input, label, textarea");
  const selectRange = (a: number, b: number) => {
    const [lo, hi] = a < b ? [a, b] : [b, a];
    setSelected(new Set(pageRows().slice(lo, hi + 1).map((r) => keyOf(r.original))));
  };
  /** The page index of the row under the pointer, its height kept within the visible rows. */
  const rowAt = (x: number, y: number) => {
    const box = scroller.getBoundingClientRect();
    const top = head.getBoundingClientRect().bottom + 1;
    const bottom = Math.min(box.bottom, body.getBoundingClientRect().bottom) - 1;
    const left = Math.min(Math.max(x, box.left + 1), box.right - 1);
    const tr = document.elementFromPoint(left, Math.min(Math.max(y, top), bottom))?.closest<HTMLElement>("tr[data-row]");
    return tr && body.contains(tr) ? Number(tr.dataset.row) : null;
  };
  const dragStep = () => {
    if (!drag) return;
    const box = scroller.getBoundingClientRect();
    const top = head.getBoundingClientRect().bottom;
    const over = drag.y < top ? drag.y - top : drag.y > box.bottom ? drag.y - box.bottom : 0;
    if (over) scroller.scrollTop += Math.max(-40, Math.min(40, over / 2));
    const i = rowAt(drag.x, drag.y);
    if (i !== null && (drag.moved || i !== drag.anchor)) {
      drag.moved = true;
      selectRange(drag.anchor, i);
    }
    drag.frame = requestAnimationFrame(dragStep);
  };
  const startDrag = (e: MouseEvent, index: number) => {
    if (!props.statusBar || e.button !== 0 || isControl(e.target)) return;
    e.preventDefault(); // no text selection while dragging
    drag = { anchor: index, moved: false, x: e.clientX, y: e.clientY, frame: requestAnimationFrame(dragStep) };
  };
  const onMove = (e: MouseEvent) => {
    if (!drag) return;
    drag.x = e.clientX;
    drag.y = e.clientY;
  };
  const onUp = () => {
    if (!drag) return;
    cancelAnimationFrame(drag.frame);
    dragged = drag.moved;
    drag = null;
    // A click follows only when it ends on the row it started on; otherwise nothing resets this.
    setTimeout(() => (dragged = false));
  };
  const onDown = (e: MouseEvent) => {
    const t = e.target as Node;
    if (body?.contains(t) || statusBar?.contains(t) || (t as HTMLElement).closest?.("[data-keeps-selection]")) return;
    clearSelection();
  };
  if (props.statusBar) {
    onMount(() => {
      document.addEventListener("mousemove", onMove);
      document.addEventListener("mouseup", onUp);
      document.addEventListener("mousedown", onDown);
    });
    onCleanup(() => {
      if (drag) cancelAnimationFrame(drag.frame);
      document.removeEventListener("mousemove", onMove);
      document.removeEventListener("mouseup", onUp);
      document.removeEventListener("mousedown", onDown);
    });
  }

  return (
    // Fills the space the page leaves it (see `pageHasGrid`); only the table area scrolls.
    <div class="flex min-h-[24rem] flex-1 flex-col gap-3">
      {/* Toolbar */}
      <div class="flex flex-wrap items-center gap-2">
        {/* Search: a magnifying glass that slides open on hover or focus, and stays open while
            it holds text. */}
        <div
          class={cn(
            "group relative h-9 max-w-full shrink-0 transition-[width] duration-200 ease-out",
            query() ? "w-72" : "w-9 hover:w-72 focus-within:w-72",
          )}
        >
          <Search size={16} class="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-muted-foreground" />
          <Input
            ref={searchInput}
            class={cn(
              "h-9 pl-9 pr-8 transition-[border-color,background-color] duration-200",
              // Closed: just the icon. The border, background and placeholder fade in as it opens.
              !query() &&
                "cursor-pointer border-transparent bg-transparent placeholder:text-transparent group-focus-within:cursor-text group-focus-within:border-input group-focus-within:bg-background/60 group-focus-within:placeholder:text-muted-foreground group-hover:cursor-text group-hover:border-input group-hover:bg-background/60 group-hover:placeholder:text-muted-foreground",
            )}
            value={query()}
            onInput={(e) => table.setGlobalFilter(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key !== "Escape") return;
              if (query()) table.setGlobalFilter("");
              else e.currentTarget.blur();
            }}
            placeholder={props.searchPlaceholder}
            aria-label="Search"
            title={query() ? undefined : "Search"}
          />
          <Show when={query()}>
            <button
              type="button"
              onClick={() => {
                table.setGlobalFilter("");
                searchInput.focus();
              }}
              class="absolute right-1 top-1/2 flex h-7 w-7 -translate-y-1/2 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
              aria-label="Clear search"
              title="Clear search"
            >
              <X size={14} />
            </button>
          </Show>
        </div>
        {/* Right-aligned, so nothing shifts as the search opens. */}
        <div class="ml-auto flex items-center gap-2">
          <Show when={anyFilter()}>
            <Button variant="ghost" size="sm" onClick={clearAll}>
              <X size={16} /> Clear
            </Button>
          </Show>
          <Menu
            label="Columns"
            title="Show or hide columns"
            trigger={
              <>
                <Columns3 size={16} /> Columns
              </>
            }
            triggerClass="inline-flex h-9 items-center gap-2 rounded-md border border-input px-3 text-sm font-medium hover:bg-accent hover:text-accent-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
            class="bottom-auto left-auto right-0 top-full mb-0 mt-1 w-56"
          >
            <For each={table.getAllLeafColumns().filter((c) => c.getCanHide())}>
              {(col) => (
                <button
                  type="button"
                  role="menuitemcheckbox"
                  aria-checked={col.getIsVisible()}
                  onClick={() => col.toggleVisibility()}
                  class={menuItemClass}
                >
                  <Tick on={col.getIsVisible()} />
                  <span class="truncate">{meta<T>(col.columnDef.meta).label ?? String(col.columnDef.header)}</span>
                </button>
              )}
            </For>
          </Menu>
          {props.toolbarEnd}
        </div>
      </div>

      {/* Table */}
      <div ref={scroller} class="min-h-0 flex-1 overflow-auto rounded-xl border border-border">
        <GridDensity.Provider value={density}>
          <table
            class={cn(
              "w-full min-w-[44rem]",
              compact() && "table-fixed",
              // Condensed: everything in a cell at 11px, including bits that set their own size
              // (type pills, dropdowns), and shorter dropdowns.
              condensed() ? "text-[11px] [&_td_*]:text-[11px]! [&_td_select]:h-[18px]! [&_td_select]:py-0!" : "text-sm",
            )}
          >
            {/* Pinned while the rows scroll; opaque so rows don't show through. */}
            <thead ref={head} class="sticky top-0 z-10 bg-background text-left text-xs text-muted-foreground shadow-[inset_0_-1px_0_var(--color-border)]">
              <For each={table.getHeaderGroups()}>
                {(group) => (
                  <tr class="bg-secondary/30">
                    <For each={group.headers}>
                      {(h) => {
                        const m = meta<T>(h.column.columnDef.meta);
                        const sorted = () => h.column.getIsSorted();
                        return (
                          <th
                            class={cn(condensed() ? "px-3 py-1" : "px-4 py-2", "font-medium", m.width, m.align === "right" && "text-right")}
                            aria-sort={sortable() ? (sorted() === "asc" ? "ascending" : sorted() === "desc" ? "descending" : "none") : undefined}
                          >
                            <Show
                              when={sortable()}
                              fallback={
                                // Not sorting: the header is its filter (when it has one), or just its name.
                                <Show
                                  when={m.pick}
                                  fallback={<span>{flexRender(h.column.columnDef.header, h.getContext()) as JSX.Element}</span>}
                                >
                                  {(pick) => (
                                    <HeaderFilter
                                      name={m.label ?? String(h.column.columnDef.header)}
                                      options={pick().options(props.rows)}
                                      emptyLabel={pick().emptyLabel}
                                      value={api.filterValue<string[]>(h.column.id, [])}
                                      onChange={(v) => api.setFilter(h.column.id, v.length ? v : undefined)}
                                      label={flexRender(h.column.columnDef.header, h.getContext()) as JSX.Element}
                                    />
                                  )}
                                </Show>
                              }
                            >
                              <div class={cn("inline-flex items-center gap-1", m.align === "right" && "flex-row-reverse")}>
                                <button
                                  type="button"
                                  onClick={h.column.getToggleSortingHandler()}
                                  title="Sort (shift-click to sort by more than one column)"
                                  class={cn(
                                    "inline-flex items-center gap-1 rounded hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                                    sorted() && "text-foreground",
                                  )}
                                >
                                  {flexRender(h.column.columnDef.header, h.getContext()) as JSX.Element}
                                  <SortIcon dir={sorted()} index={h.column.getSortIndex()} multi={sorting().length > 1} />
                                </button>
                                <Show when={m.pick}>
                                  {(pick) => (
                                    <HeaderFilter
                                      name={m.label ?? String(h.column.columnDef.header)}
                                      options={pick().options(props.rows)}
                                      emptyLabel={pick().emptyLabel}
                                      value={api.filterValue<string[]>(h.column.id, [])}
                                      onChange={(v) => api.setFilter(h.column.id, v.length ? v : undefined)}
                                    />
                                  )}
                                </Show>
                              </div>
                            </Show>
                          </th>
                        );
                      }}
                    </For>
                  </tr>
                )}
              </For>
            </thead>
            <tbody ref={body}>
              <For
                each={pageRows()}
                fallback={
                  <tr>
                    <td colspan={table.getVisibleLeafColumns().length} class="px-4 py-10 text-center text-muted-foreground">
                      Nothing matches.{" "}
                      <button type="button" class="underline hover:text-foreground" onClick={clearAll}>
                        Clear the filters
                      </button>
                    </td>
                  </tr>
                }
              >
                {(row, i) => (
                  <tr
                    data-row={i()}
                    class={cn(
                      "border-b border-border last:border-0",
                      isRowSelected(row.original)
                        ? "bg-sky-500/15 hover:bg-sky-500/20 dark:bg-sky-400/20 dark:hover:bg-sky-400/25"
                        : props.isSelected?.(row.original)
                        ? "bg-accent/60"
                        : (props.rowClass?.(row.original) ?? (banded().has(row.id) ? "bg-secondary hover:bg-accent" : "hover:bg-accent/30")),
                      props.onRowClick && "cursor-pointer",
                    )}
                    onMouseDown={(e) => startDrag(e, i())}
                    onClick={(e) => {
                      // Controls in a cell (a type dropdown, a link) do their own thing.
                      if (isControl(e.target)) return;
                      // A drag that came back to its first row selected rows: that's not a click.
                      if (dragged) return;
                      const several = selectedRows().length > 1 && isRowSelected(row.original);
                      if (!several) clearSelection();
                      props.onRowClick?.(row.original, several ? selectedRows() : []);
                    }}
                  >
                    <For each={row.getVisibleCells()}>
                      {(cell) => (
                        <td
                          class={cn(
                            "align-top",
                            condensed() ? "px-3 py-0.5" : compact() ? "px-4 py-1.5" : "px-4 py-2",
                            meta<T>(cell.column.columnDef.meta).align === "right" && "text-right",
                          )}
                          // Compact cuts long text off; hovering shows all of it.
                          title={compact() && typeof cell.getValue() === "string" ? (cell.getValue() as string) : undefined}
                        >
                          <Show when={compact()} fallback={flexRender(cell.column.columnDef.cell, cell.getContext()) as JSX.Element}>
                            <div class="truncate [&_*]:whitespace-nowrap!">
                              {flexRender(cell.column.columnDef.cell, cell.getContext()) as JSX.Element}
                            </div>
                          </Show>
                        </td>
                      )}
                    </For>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </GridDensity.Provider>
      </div>

      {/* Status bar: what's shown (and its sum when filtering), paging, view switches. It sticks
          to the bottom of the window, so the figures stay in view while scrolling. */}
      <Show when={props.statusBar}>
        <div
          ref={statusBar}
          role="status"
          class="sticky bottom-0 z-20 flex flex-wrap items-center gap-x-3 gap-y-1 rounded-md border border-border bg-background/95 px-2 py-0.5 text-[11px] leading-5 text-muted-foreground shadow-sm backdrop-blur"
        >
          <div class="flex min-w-0 flex-wrap items-center gap-x-2.5">
            <Show
              when={selectedRows().length}
              fallback={
                <span class="tabular-nums">
                  {filtered().length === props.rows.length ? count(props.rows.length) : `${filtered().length} of ${count(props.rows.length)}`}
                </span>
              }
            >
              <span class="flex items-center gap-1 rounded bg-sky-500/15 pl-1.5 font-medium text-foreground tabular-nums dark:bg-sky-400/20">
                {count(selectedRows().length)} selected
                <button
                  type="button"
                  onClick={clearSelection}
                  class="flex h-5 w-5 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-accent-foreground"
                  aria-label="Clear the selection"
                  title="Clear the selection"
                >
                  <X size={11} />
                </button>
              </span>
              {props.selectionActions?.(selectedRows())}
            </Show>
            {props.status?.(selectedRows().length ? selectedRows() : filtered(), anyFilter() || selectedRows().length > 0)}
          </div>
          <div class="flex flex-wrap items-center gap-1.5 sm:ml-auto">
            <label class="flex items-center gap-1">
              Per page
              <select class={cn(SELECT, "h-5 rounded px-1 text-[11px]")} value={pagination().pageSize} onChange={(e) => table.setPageSize(Number(e.currentTarget.value))}>
                <For each={PAGE_SIZES}>{(n) => <option value={n}>{n === ALL_ROWS ? "All" : n}</option>}</For>
              </select>
            </label>
            <span class="tabular-nums">
              {firstShown()}–{lastShown()} of {filtered().length}
            </span>
            <Button variant="ghost" size="sm" class="h-5 rounded px-1" onClick={() => table.previousPage()} disabled={!table.getCanPreviousPage()} aria-label="Previous page">
              <ChevronLeft size={12} />
            </Button>
            <Button variant="ghost" size="sm" class="h-5 rounded px-1" onClick={() => table.nextPage()} disabled={!table.getCanNextPage()} aria-label="Next page">
              <ChevronRight size={12} />
            </Button>
          </div>
          <div class="flex items-center gap-1 sm:border-l sm:border-border sm:pl-2">
            {props.statusToggles}
            <ToggleButton
              label="Sort"
              hint={sortable() ? "Clicking a column header sorts by it. Turn off to filter by clicking headers instead." : "Turn on to sort by clicking column headers"}
              icon={ArrowUpDown}
              on={sortable()}
              onChange={setSortable}
            />
            <Show when={props.bandBy}>
              <ToggleButton label="Shading" hint="Shade every other group of rows (e.g. month)" icon={Blinds} on={shaded()} onChange={setShaded} />
            </Show>
            <DensityButton density={density()} onChange={setDensity} />
            <ToggleButton label="Wide" hint="Use the full width of the window" icon={MoveHorizontal} on={wideGrids()} onChange={setWideGrids} />
          </div>
        </div>
      </Show>
    </div>
  );
}

const DENSITY: Record<Density, { label: string; icon: typeof Rows3; hint: string }> = {
  normal: { label: "Normal", icon: Rows2, hint: "Rows wrap to fit their text" },
  compact: { label: "Compact", icon: Rows3, hint: "One line per row, all the same height" },
  condensed: { label: "Condensed", icon: Rows4, hint: "One line per row, smaller text" },
};

/** This grid's row density: each click moves to the next of normal, compact, condensed. */
function DensityButton(props: { density: Density; onChange: (d: Density) => void }) {
  const d = () => DENSITY[props.density];
  const next = () => DENSITIES[(DENSITIES.indexOf(props.density) + 1) % DENSITIES.length];
  return (
    <button
      type="button"
      title={`${d().hint}. Click for ${DENSITY[next()].label.toLowerCase()}.`}
      aria-label={`Row density: ${d().label}. Click for ${DENSITY[next()].label.toLowerCase()}.`}
      onClick={() => props.onChange(next())}
      class={cn(
        "inline-flex h-5 items-center gap-1 rounded px-1.5 text-[11px] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
        props.density === "normal" ? "text-muted-foreground hover:bg-accent/60 hover:text-foreground" : "bg-accent text-foreground",
      )}
    >
      <Dynamic component={d().icon} size={12} />
      {d().label}
    </button>
  );
}

/** A menu row's checkbox (filter choices, the column picker). */
function Tick(p: { on: boolean }) {
  return (
    <span
      class={cn(
        "flex h-4 w-4 shrink-0 items-center justify-center rounded border",
        p.on ? "border-primary bg-primary text-primary-foreground" : "border-input",
      )}
    >
      <Show when={p.on}>
        <Check size={12} />
      </Show>
    </span>
  );
}

/** A quiet on/off button for view settings: muted when off, lightly highlighted when on. */
/** An on/off switch for a grid's status bar. */
export function ToggleButton(props: {
  label: string;
  hint: string;
  icon: typeof Rows3;
  on: boolean;
  onChange: (on: boolean) => void;
}) {
  return (
    <button
      type="button"
      aria-pressed={props.on}
      title={props.hint}
      onClick={() => props.onChange(!props.on)}
      class={cn(
        "inline-flex h-5 items-center gap-1 rounded px-1.5 text-[11px] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
        props.on ? "bg-accent text-foreground" : "text-muted-foreground hover:bg-accent/60 hover:text-foreground",
      )}
    >
      <props.icon size={12} />
      {props.label}
    </button>
  );
}

/** An on/off setting for this browser under `key` ("1" / "0"), `initial` until set. */
function rememberedFlag(key: string, initial: boolean) {
  let start = initial;
  try {
    const saved = localStorage.getItem(key);
    if (saved === "1" || saved === "0") start = saved === "1";
  } catch {
    // storage blocked: use the default
  }
  const [get, set] = createSignal(start);
  const update = (on: boolean) => {
    set(on);
    try {
      localStorage.setItem(key, on ? "1" : "0");
    } catch {
      // just don't remember
    }
  };
  return [get, update] as const;
}

/** Rows per page last chosen for this grid (`<storageKey>:page-size`), or 50. */
function initialPageSize(key: string): number {
  try {
    const saved = Number(localStorage.getItem(`${key}:page-size`));
    if (PAGE_SIZES.includes(saved)) return saved;
  } catch {
    // fall back to the default
  }
  return 50;
}

function initialVisibility(key: string, hidden: string[]): VisibilityState {
  try {
    const saved = JSON.parse(localStorage.getItem(key) ?? "null");
    if (saved && typeof saved === "object") return saved;
  } catch {
    // fall back to the defaults
  }
  return Object.fromEntries(hidden.map((id) => [id, false]));
}

function SortIcon(props: { dir: false | "asc" | "desc"; index: number; multi: boolean }) {
  return (
    <span class="inline-flex items-center">
      <Show when={props.dir} fallback={<ArrowUpDown size={12} class="opacity-40" />}>
        <Show when={props.dir === "asc"} fallback={<ArrowDown size={12} />}>
          <ArrowUp size={12} />
        </Show>
        <Show when={props.multi && props.index >= 0}>
          <span class="ml-0.5 text-[10px]">{props.index + 1}</span>
        </Show>
      </Show>
    </span>
  );
}

/**
 * Funnel button in a column header: a popover to tick any number of values (or blanks). It
 * stays open while ticking; Escape, Tab or a click outside closes it. "All" clears the ticks.
 * Positioned against the viewport in a portal, so the table's scroll box can't clip it.
 */
function HeaderFilter(props: {
  name: string;
  options: FilterOption[];
  emptyLabel?: string;
  /** Ticked values; empty = no filter. */
  value: string[];
  onChange: (value: string[]) => void;
  /** The column's name, shown in the button (the whole header opens the filter). */
  label?: JSX.Element;
}) {
  const [pos, setPos] = createSignal<{ top: number; left: number } | null>(null);
  let button!: HTMLButtonElement;
  let panel: HTMLDivElement | undefined;

  const items = () => Array.from(panel?.querySelectorAll<HTMLElement>('[role^="menuitem"]') ?? []);
  const close = (refocus = false) => {
    setPos(null);
    if (refocus) button.focus();
  };
  const open = () => {
    const r = button.getBoundingClientRect();
    const width = 224;
    setPos({ top: r.bottom + 4, left: Math.max(8, Math.min(r.left, window.innerWidth - width - 8)) });
    queueMicrotask(() => items()[0]?.focus());
  };
  const ticked = (v: string) => props.value.includes(v);
  const toggle = (v: string) => props.onChange(ticked(v) ? props.value.filter((x) => x !== v) : [...props.value, v]);

  const onPointerDown = (e: PointerEvent) => {
    const t = e.target as Node;
    if (pos() && !panel?.contains(t) && !button.contains(t)) close();
  };
  const onViewportChange = (e: Event) => {
    if (pos() && !(e.type === "scroll" && panel?.contains(e.target as Node))) close();
  };
  document.addEventListener("pointerdown", onPointerDown);
  window.addEventListener("resize", onViewportChange);
  window.addEventListener("scroll", onViewportChange, true);
  onCleanup(() => {
    document.removeEventListener("pointerdown", onPointerDown);
    window.removeEventListener("resize", onViewportChange);
    window.removeEventListener("scroll", onViewportChange, true);
  });

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      close(true);
      return;
    }
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp" && e.key !== "Home" && e.key !== "End") return;
    e.preventDefault();
    const list = items();
    const at = list.indexOf(document.activeElement as HTMLElement);
    const next =
      e.key === "Home" ? 0
      : e.key === "End" ? list.length - 1
      : e.key === "ArrowDown" ? (at + 1) % list.length
      : (at - 1 + list.length) % list.length;
    list[next]?.focus();
  };

  const names = createMemo(() =>
    props.value.map((v) => (v === EMPTY ? props.emptyLabel : props.options.find((o) => o.value === v)?.label) ?? v),
  );
  const label = () =>
    props.value.length === 0
      ? `Filter by ${props.name.toLowerCase()}`
      : `${props.name}: ${props.value.length > 3 ? `${props.value.length} selected` : names().join(", ")}`;

  const Choice = (o: { value: string; children: JSX.Element }) => (
    <button type="button" role="menuitemcheckbox" aria-checked={ticked(o.value)} onClick={() => toggle(o.value)} class={menuItemClass}>
      <Tick on={ticked(o.value)} />
      <span class="truncate">{o.children}</span>
    </button>
  );

  return (
    <>
      <button
        ref={button}
        type="button"
        aria-haspopup="menu"
        aria-expanded={!!pos()}
        aria-label={label()}
        title={label()}
        onClick={() => (pos() ? close() : open())}
        class={cn(
          "flex h-6 min-w-6 items-center justify-center gap-0.5 rounded px-1 hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
          props.label !== undefined && "-mx-1 gap-1",
          props.value.length > 0 && "bg-accent text-foreground",
        )}
      >
        <Show when={props.label !== undefined}>
          <span>{props.label}</span>
        </Show>
        <Funnel size={12} class={cn(props.label !== undefined && props.value.length === 0 && "opacity-50")} />
        <Show when={props.value.length > 0}>
          <span class="text-[10px] font-semibold tabular-nums">{props.value.length}</span>
        </Show>
      </button>
      <Show when={pos()}>
        {(p) => (
          <Portal>
            <div
              ref={panel}
              role="menu"
              aria-label={`Filter by ${props.name.toLowerCase()}`}
              onKeyDown={onKeyDown}
              style={{ top: `${p().top}px`, left: `${p().left}px` }}
              // Portalled to <body>, outside the portal's `.light` theme scope, so carry it along.
              class={cn(
                "fixed z-50 w-56 overflow-hidden rounded-lg border border-border bg-background text-left text-sm font-normal text-foreground shadow-xl",
                button.closest(".light") && "light",
              )}
            >
              <div class="max-h-72 overflow-y-auto p-1">
                <button
                  type="button"
                  role="menuitemradio"
                  aria-checked={props.value.length === 0}
                  onClick={() => props.onChange([])}
                  class={menuItemClass}
                >
                  <Tick on={props.value.length === 0} />
                  <span>All</span>
                </button>
                <Show when={props.emptyLabel}>
                  <Choice value={EMPTY}>
                    <span class="text-muted-foreground">{props.emptyLabel}</span>
                  </Choice>
                </Show>
                <Show when={props.options.length > 0}>
                  <MenuSeparator />
                </Show>
                <For each={props.options}>{(o) => <Choice value={o.value}>{o.label}</Choice>}</For>
              </div>
            </div>
          </Portal>
        )}
      </Show>
    </>
  );
}
