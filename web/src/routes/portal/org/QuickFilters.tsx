import { createEffect, createResource, createSignal, For, on, onCleanup, Show, untrack } from "solid-js";
import { createStore, reconcile } from "solid-js/store";
import { Link, useSearch } from "@tanstack/solid-router";
import ArrowLeft from "lucide-solid/icons/arrow-left";
import ArrowDown from "lucide-solid/icons/arrow-down";
import ArrowUp from "lucide-solid/icons/arrow-up";
import Loader2 from "lucide-solid/icons/loader-circle";
import Plus from "lucide-solid/icons/plus";
import X from "lucide-solid/icons/x";
import { Button } from "~/components/ui/button";
import { can } from "~/lib/orgs";
import {
  checkFilter,
  fetchFilterFields,
  fetchFilterGroups,
  type FilterCheck,
  type FilterGroup,
  type Grid,
  saveFilterGroups,
} from "~/lib/quickFilters";
import { type Account, dateBasis } from "~/lib/statements";
import { cn, settled } from "~/lib/utils";
import { Allowed } from "~/routes/portal/Layout";
import { useOrg } from "~/routes/portal/org/OrgLayout";
import { type AccountState, StatementsShell } from "~/routes/portal/org/StatementsShell";

const errorText = (e: unknown, fallback: string) => (e instanceof Error ? e.message : fallback);

type DraftFilter = { key: number; name: string; expression: string };
type DraftGroup = { key: number; name: string; filters: DraftFilter[] };

let nextKey = 0;
const blankFilter = (): DraftFilter => ({ key: ++nextKey, name: "", expression: "" });
const toDraft = (g: FilterGroup): DraftGroup => ({
  key: ++nextKey,
  name: g.name,
  filters: g.filters.map((f) => ({ key: ++nextKey, name: f.name, expression: f.expression })),
});
const toGroup = (grid: Grid) => (d: DraftGroup): FilterGroup => ({
  name: d.name,
  grid,
  filters: d.filters.map((f) => ({ name: f.name, expression: f.expression })),
});

const GRIDS: Record<Grid, { label: string; tab: string; what: string; intro: string }> = {
  statement: {
    label: "Statement grid",
    tab: "Statement",
    what: "rows",
    intro:
      "They pick rows, e.g. label IN ('RENT', 'UTILITIES'), description LIKE '%uber%' or day() >= '2025-03-01' AND day() < '2026-03-01'. day() is a row's date, or its effective date when the grid's Effective dates switch is on.",
  },
  summary: {
    label: "Summary grid",
    tab: "Summary",
    what: "months",
    intro: "They pick months, e.g. month >= '2025-03' AND month < '2026-03', or closing < 0.",
  },
};
const EXAMPLES: Record<Grid, string> = {
  statement: "e.g. label IN ('RENT', 'UTILITIES') AND day() >= '2025-03-01'",
  summary: "e.g. month >= '2025-03' AND closing < 0",
};

const fieldClass =
  "h-9 w-full min-w-0 rounded-md border border-input bg-background px-2 text-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60";

/** Moves item `i` of `list` by `by` places. */
const moved = <T,>(list: T[], i: number, by: number) => {
  const j = i + by;
  if (j < 0 || j >= list.length) return list;
  const next = [...list];
  [next[i], next[j]] = [next[j], next[i]];
  return next;
};

function MoveButtons(props: { index: number; count: number; disabled: boolean; label: string; onMove: (by: number) => void }) {
  const btn =
    "flex h-7 w-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-accent-foreground disabled:opacity-30";
  return (
    <>
      <button type="button" class={btn} disabled={props.disabled || props.index === 0} onClick={() => props.onMove(-1)} aria-label={`Move ${props.label} up`}>
        <ArrowUp size={14} />
      </button>
      <button
        type="button"
        class={btn}
        disabled={props.disabled || props.index === props.count - 1}
        onClick={() => props.onMove(1)}
        aria-label={`Move ${props.label} down`}
      >
        <ArrowDown size={14} />
      </button>
    </>
  );
}

/**
 * Whether an expression can be used, checked on the server as it's typed (after a pause): how
 * many of the bank account's rows (or months) it matches, or what's wrong and where.
 */
function ExpressionCheck(props: { expression: string; grid: Grid; account: Account | null | undefined }) {
  const org = useOrg();
  const [basis] = dateBasis(org.slug);
  const [result, setResult] = createSignal<FilterCheck | null>(null);
  const [failed, setFailed] = createSignal<string | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let run = 0;
  createEffect(
    on(
      () => [props.expression.trim(), props.grid, props.account?.id, basis()] as const,
      ([expression, grid, account, date_basis]) => {
        clearTimeout(timer);
        setFailed(null);
        if (!expression || account === undefined) {
          setResult(null);
          return;
        }
        const mine = ++run;
        timer = setTimeout(async () => {
          try {
            const r = await checkFilter(org.slug, account, { expression, grid, date_basis });
            if (mine === run) setResult(r);
          } catch (e) {
            if (mine === run) setFailed(errorText(e, "Couldn't check it."));
          }
        }, 400);
      },
    ),
  );
  onCleanup(() => clearTimeout(timer));
  const what = () => GRIDS[props.grid].what;
  return (
    <p class="min-h-4 text-xs">
      <Show when={failed()}>
        <span class="text-red-500">{failed()}</span>
      </Show>
      <Show when={!failed() && result()}>
        {(r) => {
          const check = r();
          return check.valid ? (
            <span class="text-muted-foreground">
              Matches {check.matches.toLocaleString()} of {check.total.toLocaleString()} {what()}
              {props.account ? ` in ${props.account.name}` : ""}.
            </span>
          ) : (
            <span class="text-red-500">
              {check.error.message}
              {check.error.line !== null ? ` (line ${check.error.line}, column ${check.error.column})` : ""}
            </span>
          );
        }}
      </Show>
    </p>
  );
}

/** The quick filters of one grid (opened from its "⋯" menu). The other grid's are kept as they are. */
function FiltersEditor(props: { state: AccountState; grid: Grid }) {
  const org = useOrg();
  const editable = () => can(org, "write-statements");
  const [loaded] = createResource(() => org.slug, fetchFilterGroups);
  const [fields] = createResource(fetchFilterFields);

  const grid = props.grid;
  const info = GRIDS[grid];
  // A store, so typing changes fields in place (inputs keep focus).
  const [groups, setGroups] = createStore<DraftGroup[]>([]);
  // The other grid's groups: saved back unchanged (saving replaces every group).
  const [others, setOthers] = createSignal<FilterGroup[]>([]);
  const [saved, setSaved] = createSignal("[]");
  const reset = (list: FilterGroup[]) => {
    const mine = list.filter((g) => g.grid === grid);
    setGroups(reconcile(mine.map(toDraft)));
    setOthers(list.filter((g) => g.grid !== grid));
    setSaved(JSON.stringify(mine));
  };
  // The saved groups, once: later refreshes don't overwrite edits.
  const [ready, setReady] = createSignal(false);
  createEffect(() => {
    const l = settled(loaded);
    if (l && !untrack(ready)) {
      reset(l);
      setReady(true);
    }
  });
  // Read through the store (not `unwrap`), so every field is tracked and edits re-check this.
  const current = () => JSON.stringify(groups.map(toGroup(grid)));
  const dirty = () => current() !== saved();

  const [saving, setSaving] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  const [notice, setNotice] = createSignal<string | null>(null);

  const save = async () => {
    setSaving(true);
    setError(null);
    setNotice(null);
    try {
      const mine = groups.map(toGroup(grid));
      // The Statement grid's groups first, as they were.
      reset(await saveFilterGroups(org.slug, grid === "statement" ? [...mine, ...others()] : [...others(), ...mine]));
      setNotice("Saved.");
    } catch (e) {
      setError(errorText(e, "Couldn't save the quick filters."));
    } finally {
      setSaving(false);
    }
  };

  const addGroup = () => setGroups(groups.length, { key: ++nextKey, name: "", filters: [blankFilter()] });

  // Field names are inserted where the cursor was in the last expression used.
  let target: { el: HTMLTextAreaElement; set: (v: string) => void } | null = null;
  const insert = (text: string) => {
    if (!target || !editable()) return;
    const { el, set } = target;
    const start = el.selectionStart ?? el.value.length;
    const end = el.selectionEnd ?? start;
    set(el.value.slice(0, start) + text + el.value.slice(end));
    queueMicrotask(() => {
      el.focus();
      el.setSelectionRange(start + text.length, start + text.length);
    });
  };

  const FieldList = (p: { title: string; items: { name: string; about: string }[] }) => (
    <div>
      <h3 class="mb-1 text-xs font-medium uppercase tracking-wide text-muted-foreground">{p.title}</h3>
      <ul class="flex flex-col">
        <For each={p.items}>
          {(f) => (
            <li>
              <button
                type="button"
                disabled={!editable()}
                // Keep the expression's cursor: don't take focus on mousedown.
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => insert(f.name)}
                title={f.about}
                class="w-full rounded-md px-2 py-1 text-left hover:bg-accent disabled:cursor-default disabled:hover:bg-transparent"
              >
                <code class="text-xs">{f.name}</code>
                <span class="block text-xs text-muted-foreground">{f.about}</span>
              </button>
            </li>
          )}
        </For>
      </ul>
    </div>
  );

  return (
    <div class="mt-6 flex flex-col gap-4">
      <div class="flex flex-wrap items-center gap-2">
        <Link
          to={grid === "summary" ? "/portal/$org/statements/summary" : "/portal/$org/statements"}
          params={{ org: org.slug }}
          class="inline-flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground"
        >
          <ArrowLeft size={16} /> {info.tab}
        </Link>
        <span class="text-muted-foreground">/</span>
        <h2 class="text-base font-semibold">Quick filters for the {info.label}</h2>
      </div>
      <p class="max-w-3xl text-sm text-muted-foreground">
        Toggles in the {info.label}'s "⋯" menu, for every bank account. Each is a SQLite expression, like a WHERE clause. {info.intro}{" "}
        Toggled filters in a group show what matches any of them; in different groups, what matches all the groups.
      </p>

      <Show when={loaded.error}>
        <p class="text-sm text-red-500">{errorText(loaded.error, "Couldn't load the quick filters.")}</p>
      </Show>
      <Show when={!ready() && !loaded.error}>
        <div class="h-32 animate-pulse rounded-xl bg-secondary/40" />
      </Show>

      <Show when={ready()}>
        <div class="grid gap-6 lg:grid-cols-[minmax(0,1fr)_17rem]">
          <div class="flex min-w-0 flex-col gap-4">
            <Show
              when={groups.length > 0}
              fallback={
                <div class="rounded-xl border border-dashed border-border px-6 py-10 text-center">
                  <p class="text-sm text-muted-foreground">No quick filters yet.</p>
                  <Show when={editable()}>
                    <div class="mt-4 flex flex-wrap justify-center gap-2">
                      <Button variant="outline" size="sm" onClick={() => addGroup()}>
                        <Plus size={16} /> Add a group
                      </Button>
                    </div>
                  </Show>
                </div>
              }
            >
              <ol class="flex flex-col gap-4">
                <For each={groups}>
                  {(g, gi) => (
                    <li class="rounded-xl border border-border p-4">
                      <div class="flex flex-wrap items-end gap-3">
                        <label class="flex min-w-48 flex-1 flex-col gap-1">
                          <span class="text-xs text-muted-foreground">Group</span>
                          <input
                            class={fieldClass}
                            placeholder="e.g. Tax year, Household"
                            value={g.name}
                            disabled={!editable()}
                            onInput={(e) => setGroups(gi(), "name", e.currentTarget.value)}
                          />
                        </label>
                        <Show when={editable()}>
                          <div class="flex items-center">
                            <MoveButtons
                              index={gi()}
                              count={groups.length}
                              disabled={saving()}
                              label="group"
                              onMove={(by) => setGroups((all) => moved(all, gi(), by))}
                            />
                            <button
                              type="button"
                              onClick={() => setGroups((all) => all.filter((x) => x.key !== g.key))}
                              class="flex h-7 w-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-red-500"
                              aria-label="Remove group"
                              title="Remove group"
                            >
                              <X size={14} />
                            </button>
                          </div>
                        </Show>
                      </div>

                      <ol class="mt-3 flex flex-col gap-3">
                        <For each={g.filters}>
                          {(f, fi) => {
                            const set = (expression: string) => setGroups(gi(), "filters", fi(), "expression", expression);
                            return (
                              <li class="flex flex-col gap-1 rounded-lg bg-secondary/20 p-3">
                                <div class="flex flex-wrap items-start gap-2">
                                  <input
                                    class={cn(fieldClass, "w-48 shrink-0")}
                                    placeholder="Name, e.g. Rent"
                                    aria-label="Filter name"
                                    value={f.name}
                                    disabled={!editable()}
                                    onInput={(e) => setGroups(gi(), "filters", fi(), "name", e.currentTarget.value)}
                                  />
                                  <textarea
                                    class={cn(fieldClass, "h-auto min-w-64 flex-1 py-1.5 font-mono text-xs")}
                                    rows={2}
                                    spellcheck={false}
                                    placeholder={EXAMPLES[grid]}
                                    aria-label={`Expression for ${f.name || "this filter"}`}
                                    value={f.expression}
                                    disabled={!editable()}
                                    onFocus={(e) => (target = { el: e.currentTarget, set })}
                                    onInput={(e) => set(e.currentTarget.value)}
                                  />
                                  <Show when={editable()}>
                                    <div class="flex items-center">
                                      <MoveButtons
                                        index={fi()}
                                        count={g.filters.length}
                                        disabled={saving()}
                                        label="filter"
                                        onMove={(by) => setGroups(gi(), "filters", (all) => moved(all, fi(), by))}
                                      />
                                      <button
                                        type="button"
                                        onClick={() => setGroups(gi(), "filters", (all) => all.filter((x) => x.key !== f.key))}
                                        class="flex h-7 w-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-red-500"
                                        aria-label="Remove filter"
                                        title="Remove filter"
                                      >
                                        <X size={14} />
                                      </button>
                                    </div>
                                  </Show>
                                </div>
                                <div class="pl-0 sm:pl-[12.5rem]">
                                  <ExpressionCheck expression={f.expression} grid={grid} account={props.state.account()} />
                                </div>
                              </li>
                            );
                          }}
                        </For>
                      </ol>
                      <Show when={editable()}>
                        <Button
                          variant="ghost"
                          size="sm"
                          class="mt-2"
                          onClick={() => setGroups(gi(), "filters", g.filters.length, blankFilter())}
                          disabled={g.filters.length >= 50}
                        >
                          <Plus size={14} /> Add filter
                        </Button>
                      </Show>
                    </li>
                  )}
                </For>
              </ol>
            </Show>
          </div>

          <aside class="flex flex-col gap-4 self-start lg:sticky lg:top-4">
            <p class="text-xs text-muted-foreground">
              Click a name to put it where the cursor is in an expression. Text goes in quotes; comparisons of text ignore case; a row
              without labels counts as "not" any label. label = 'X' is true when X is one of a row's labels.
            </p>
            <Show when={settled(fields)}>
              {(f) => (
                <>
                  <FieldList title="Fields" items={grid === "summary" ? f().summary : f().statement} />
                  <FieldList
                    title="Functions"
                    // day() is the Statement grid's (months have no day).
                    items={grid === "summary" ? f().functions.filter((x) => x.name !== "day()") : f().functions}
                  />
                </>
              )}
            </Show>
          </aside>
        </div>

        <Show when={editable()}>
          <div class="sticky bottom-0 -mx-1 flex flex-wrap items-center gap-2 border-t border-border bg-background/95 px-1 py-3 backdrop-blur">
            <Show when={groups.length > 0}>
              <Button variant="outline" size="sm" onClick={() => addGroup()} disabled={groups.length + others().length >= 20}>
                <Plus size={16} /> Add group
              </Button>
            </Show>
            <div class="flex-1" />
            <Show when={error()}>
              <p role="alert" class="text-sm text-red-500">{error()}</p>
            </Show>
            <Show when={notice() && !dirty()}>
              <p role="status" class="text-sm text-muted-foreground">{notice()}</p>
            </Show>
            <Show when={dirty()}>
              <Button variant="ghost" size="sm" onClick={() => reset(JSON.parse(saved()))} disabled={saving()}>
                Discard changes
              </Button>
            </Show>
            <Button size="sm" onClick={save} disabled={!dirty() || saving()}>
              <Show when={saving()}>
                <Loader2 size={16} class="animate-spin" />
              </Show>
              Save quick filters
            </Button>
          </div>
        </Show>
      </Show>
    </div>
  );
}

/**
 * /portal/<org>/statements/filters?grid=…: one grid's quick filters, opened from its "⋯" menu. Viewing
 * needs `read-statements`; changes `write-statements`.
 */
export function QuickFiltersPage() {
  const org = useOrg();
  const search = useSearch({ from: "/portal/$org/statements/filters" });
  return (
    <Allowed when={can(org, "read-statements")}>
      <StatementsShell>
        {(state) => (
          // Keyed: switching grids starts the editor afresh.
          <Show when={search().grid ?? "statement"} keyed>
            {(grid) => <FiltersEditor state={state} grid={grid} />}
          </Show>
        )}
      </StatementsShell>
    </Allowed>
  );
}
