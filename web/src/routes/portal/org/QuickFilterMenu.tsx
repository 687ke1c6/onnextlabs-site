import { createMemo, createResource, createSignal, For, onCleanup, Show } from "solid-js";
import { Link } from "@tanstack/solid-router";
import Check from "lucide-solid/icons/check";
import ChevronLeft from "lucide-solid/icons/chevron-left";
import Ellipsis from "lucide-solid/icons/ellipsis";
import Settings2 from "lucide-solid/icons/settings-2";
import X from "lucide-solid/icons/x";
import { can } from "~/lib/orgs";
import { type Chip, fetchFilterGroups, type FilterGroup, type Grid, groupChips, type ToggledFilters, toggledFilters } from "~/lib/quickFilters";
import { cn, settled } from "~/lib/utils";
import { useOrg } from "~/routes/portal/org/OrgLayout";

/**
 * A grid's quick filters: its groups (the org's groups for `grid`), which toggles are on
 * (remembered per org and grid in this browser), and what to send for them. `ready` once the
 * groups have loaded (or failed to), so a grid's first request already carries its toggles.
 */
export function useQuickFilters(grid: Grid) {
  const org = useOrg();
  const [groups] = createResource(() => org.slug, fetchFilterGroups);
  const chipGroups = createMemo(() =>
    (settled(groups) ?? [])
      .filter((group) => group.grid === grid)
      .map((group) => ({ group, chips: groupChips(group) }))
      .filter((g) => g.chips.length > 0),
  );
  const key = grid === "statement" ? `quick-filters:${org.slug}` : `quick-filters:${org.slug}:${grid}`;
  const [active, setActive] = createSignal<Set<string>>(readActive(key));
  const set = (next: Set<string>) => {
    setActive(next);
    writeActive(key, next);
  };
  const toggle = (id: string) => {
    const next = new Set(active());
    if (next.has(id)) next.delete(id);
    else next.add(id);
    set(next);
  };
  // Toggles of filters that no longer exist (renamed, deleted) just drop out.
  const toggled = createMemo<ToggledFilters>(() => toggledFilters(chipGroups(), active()), [], {
    equals: (a, b) => JSON.stringify(a) === JSON.stringify(b),
  });
  return {
    groups,
    chipGroups,
    active,
    toggle,
    clear: () => set(new Set()),
    toggled,
    ready: () => settled(groups) !== undefined || !!groups.error,
  };
}

export type QuickFilters = ReturnType<typeof useQuickFilters>;

function readActive(key: string): Set<string> {
  try {
    const saved = JSON.parse(localStorage.getItem(key) ?? "[]");
    return new Set(Array.isArray(saved) ? saved.filter((x): x is string => typeof x === "string") : []);
  } catch {
    return new Set();
  }
}

function writeActive(key: string, active: Set<string>) {
  try {
    localStorage.setItem(key, JSON.stringify([...active]));
  } catch {
    // storage blocked: just don't remember
  }
}

/**
 * The quick filters, in a "⋯" menu by the grid's Columns button: the groups, each opening a
 * panel of its toggles. Within a group, toggled filters combine with OR; groups with AND. The
 * button shows how many are on. Toggles keep the menu open; Escape or a click outside closes it.
 */
export function QuickFilterMenu(props: {
  /** The grid it's for: "Edit quick filters" opens that grid's. */
  grid: Grid;
  groups: { group: FilterGroup; chips: Chip[] }[];
  active: Set<string>;
  onToggle: (id: string) => void;
  onClear: () => void;
}) {
  const org = useOrg();
  const [open, setOpen] = createSignal(false);
  // The group whose toggles are showing.
  const [shown, setShown] = createSignal<string | null>(null);
  let root!: HTMLDivElement;
  let button!: HTMLButtonElement;

  const activeChips = () => props.groups.flatMap((g) => g.chips.filter((c) => props.active.has(c.id)));
  const onIn = (g: { chips: Chip[] }) => g.chips.filter((c) => props.active.has(c.id)).length;
  const close = (refocus = false) => {
    setOpen(false);
    setShown(null);
    if (refocus) button.focus();
  };

  const onPointerDown = (e: PointerEvent) => {
    if (open() && !root.contains(e.target as Node)) close();
  };
  document.addEventListener("pointerdown", onPointerDown);
  onCleanup(() => document.removeEventListener("pointerdown", onPointerDown));

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || !open()) return;
    e.preventDefault();
    // Escape steps back: the group's panel first, then the menu.
    if (shown()) setShown(null);
    else close(true);
  };

  const panel = "absolute z-30 w-60 rounded-lg border border-border bg-background p-1 text-foreground shadow-xl";
  const item =
    "flex w-full items-center gap-2.5 rounded-md px-2.5 py-2 text-left text-sm outline-none transition-colors hover:bg-accent focus-visible:bg-accent";

  return (
    <div ref={root} class="relative" onKeyDown={onKeyDown}>
      <button
        ref={button}
        type="button"
        aria-haspopup="menu"
        aria-expanded={open()}
        aria-label="Quick filters"
        title={activeChips().length ? `Quick filters: ${activeChips().map((c) => c.label).join(", ")}` : "Quick filters"}
        onClick={() => (open() ? close() : setOpen(true))}
        class={cn(
          "relative inline-flex h-9 w-9 items-center justify-center rounded-md border text-sm hover:bg-accent hover:text-accent-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
          activeChips().length ? "border-primary text-foreground" : "border-input",
        )}
      >
        <Ellipsis size={16} />
        <Show when={activeChips().length}>
          <span class="absolute -right-1.5 -top-1.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-primary px-1 text-[10px] font-semibold text-primary-foreground">
            {activeChips().length}
          </span>
        </Show>
      </button>

      <Show when={open()}>
        <div role="menu" aria-label="Quick filters" class={cn(panel, "right-0 top-full mt-1")}>
          <p class="px-2.5 pb-1 pt-2 text-xs font-medium text-muted-foreground">Quick filters</p>
          <For
            each={props.groups}
            fallback={<p class="px-2.5 py-2 text-sm text-muted-foreground">None set up yet.</p>}
          >
            {(g) => (
              <div class="relative">
                <button
                  type="button"
                  role="menuitem"
                  aria-haspopup="menu"
                  aria-expanded={shown() === g.group.name}
                  onClick={() => setShown(shown() === g.group.name ? null : g.group.name)}
                  class={cn(item, shown() === g.group.name && "bg-accent")}
                >
                  <ChevronLeft size={14} class="text-muted-foreground" />
                  <span class="min-w-0 flex-1 truncate">{g.group.name}</span>
                  <Show when={onIn(g)}>
                    <span class="rounded-full bg-primary px-1.5 text-[10px] font-semibold text-primary-foreground">{onIn(g)}</span>
                  </Show>
                </button>
                {/* The group's toggles, to the left (the menu sits at the grid's right edge). */}
                <Show when={shown() === g.group.name}>
                  <div role="menu" aria-label={g.group.name} class={cn(panel, "right-full top-0 mr-1 max-h-80 overflow-y-auto")}>
                    <p class="px-2.5 pb-1 pt-2 text-xs font-medium text-muted-foreground">{g.group.name}</p>
                    <For each={g.chips}>
                      {(c) => (
                        <button
                          type="button"
                          role="menuitemcheckbox"
                          aria-checked={props.active.has(c.id)}
                          title={c.title}
                          onClick={() => props.onToggle(c.id)}
                          class={item}
                        >
                          <span
                            class={cn(
                              "flex h-4 w-4 shrink-0 items-center justify-center rounded border",
                              props.active.has(c.id) ? "border-primary bg-primary text-primary-foreground" : "border-input",
                            )}
                          >
                            <Show when={props.active.has(c.id)}>
                              <Check size={12} />
                            </Show>
                          </span>
                          <span class="min-w-0 flex-1 truncate">{c.label}</span>
                        </button>
                      )}
                    </For>
                  </div>
                </Show>
              </div>
            )}
          </For>
          <div role="separator" class="my-1 h-px bg-border" />
          <Show when={activeChips().length}>
            <button type="button" role="menuitem" onClick={props.onClear} class={item}>
              <X size={14} class="text-muted-foreground" /> Clear quick filters
            </button>
          </Show>
          <Show when={can(org, "write-statements")}>
            <Link
              to="/portal/$org/statements/filters"
              params={{ org: org.slug }}
              search={{ grid: props.grid }}
              role="menuitem"
              class={item}
              onClick={() => close()}
            >
              <Settings2 size={14} class="text-muted-foreground" /> Edit quick filters
            </Link>
          </Show>
        </div>
      </Show>
    </div>
  );
}
