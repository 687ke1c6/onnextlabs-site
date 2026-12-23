import { createMemo, createSignal, createUniqueId, For, type JSX, onCleanup, onMount, Show } from "solid-js";
import { Portal } from "solid-js/web";
import Plus from "lucide-solid/icons/plus";
import Tag from "lucide-solid/icons/tag";
import X from "lucide-solid/icons/x";
import { cn } from "~/lib/utils";
import { useGridDensity } from "~/lib/view";

/** The same label always gets the same hue, so labels are easy to tell apart at a glance. */
function hue(name: string) {
  let h = 0;
  for (const c of name.toLowerCase()) h = (h * 31 + c.charCodeAt(0)) % 360;
  return h;
}

/** One label as a pill; with `onRemove`, a × takes it off. */
export function LabelPill(props: { name: string; onRemove?: () => void; disabled?: boolean; class?: string }) {
  const h = () => hue(props.name);
  const density = useGridDensity();
  return (
    <span
      class={cn(
        "inline-flex max-w-full items-center gap-1 whitespace-nowrap rounded-full border font-medium",
        // In a grid, as tight as its rows: compact keeps to one line, condensed also shrinks.
        { normal: "px-2 py-0.5 text-xs leading-4", compact: "px-2 py-0 text-xs leading-4", condensed: "px-1.5 py-0 text-[11px] leading-[13px]" }[density()],
        props.onRemove && "pr-1",
        props.class,
      )}
      style={{
        "background-color": `hsl(${h()} 70% 50% / 0.12)`,
        "border-color": `hsl(${h()} 60% 45% / 0.35)`,
      }}
    >
      <span class="truncate">{props.name}</span>
      <Show when={props.onRemove}>
        <button
          type="button"
          disabled={props.disabled}
          onClick={(e) => {
            e.stopPropagation();
            props.onRemove!();
          }}
          aria-label={`Remove ${props.name}`}
          title={`Remove ${props.name}`}
          class="inline-flex h-4 w-4 shrink-0 items-center justify-center rounded-full text-muted-foreground hover:bg-foreground/10 hover:text-foreground disabled:opacity-50"
        >
          <X size={10} />
        </button>
      </Show>
    </span>
  );
}

/** A row's labels as pills (— without any); past `max`, the rest as "+N". */
export function LabelPills(props: { labels: string[]; max?: number; wrap?: boolean }) {
  const density = useGridDensity();
  const shown = () => (props.max ? props.labels.slice(0, props.max) : props.labels);
  const more = () => props.labels.length - shown().length;
  return (
    <Show when={props.labels.length > 0} fallback={<span class="text-muted-foreground/50">—</span>}>
      <span
        class={cn("inline-flex min-w-0 items-center", density() === "condensed" ? "gap-0.5" : "gap-1", props.wrap ? "flex-wrap" : "overflow-hidden")}
        title={props.labels.join(", ")}
      >
        <For each={shown()}>{(l) => <LabelPill name={l} />}</For>
        <Show when={more() > 0}>
          <span class="shrink-0 text-xs text-muted-foreground">+{more()}</span>
        </Show>
      </span>
    </Show>
  );
}

/**
 * Chooses labels from the org's list: the chosen ones as pills (× takes one off), then a box to
 * type in that suggests the others. Enter adds the first suggestion, Backspace in the empty box
 * takes the last one off. With `onCreate`, a name not on the list can be added to it.
 */
export function LabelPicker(props: {
  /** Every label on the org's list. */
  all: string[];
  value: string[];
  onChange: (labels: string[]) => void;
  /** Adds a name to the org's list, then it's chosen. */
  onCreate?: (name: string) => Promise<void>;
  disabled?: boolean;
  id?: string;
  placeholder?: string;
  autofocus?: boolean;
}) {
  const listId = createUniqueId();
  const [text, setText] = createSignal("");
  const [open, setOpen] = createSignal(false);
  const [active, setActive] = createSignal(0);
  const [creating, setCreating] = createSignal(false);
  let input!: HTMLInputElement;
  let root!: HTMLDivElement;

  const has = (name: string) => props.value.some((v) => v.toLowerCase() === name.toLowerCase());
  const suggestions = createMemo(() => {
    const q = text().trim().toLowerCase();
    return props.all.filter((l) => !has(l) && (!q || l.toLowerCase().includes(q))).slice(0, 50);
  });
  /** The typed name, when it isn't on the list and can be added. */
  const newName = () => {
    const t = text().trim();
    return props.onCreate && t && !t.includes(",") && !props.all.some((l) => l.toLowerCase() === t.toLowerCase()) ? t : null;
  };
  const choices = () => suggestions().length + (newName() ? 1 : 0);

  const add = (name: string) => {
    if (!has(name)) props.onChange([...props.value, name]);
    setText("");
    setActive(0);
    input.focus();
  };
  const remove = (name: string) => props.onChange(props.value.filter((v) => v !== name));
  const create = async (name: string) => {
    setCreating(true);
    try {
      await props.onCreate!(name);
      add(name);
    } finally {
      setCreating(false);
    }
  };
  const choose = (i: number) => {
    const s = suggestions();
    if (i < s.length) add(s[i]);
    else if (newName()) void create(newName()!);
  };

  const onPointerDown = (e: PointerEvent) => {
    if (!root.contains(e.target as Node)) setOpen(false);
  };
  document.addEventListener("pointerdown", onPointerDown);
  onCleanup(() => document.removeEventListener("pointerdown", onPointerDown));
  onMount(() => {
    if (props.autofocus) {
      input.focus();
      setOpen(true);
    }
  });

  return (
    <div ref={root} class="relative">
      <div
        class={cn(
          "flex min-h-9 w-full flex-wrap items-center gap-1 rounded-md border border-input bg-background px-1.5 py-1 text-sm focus-within:ring-2 focus-within:ring-ring",
          props.disabled && "opacity-60",
        )}
        onClick={() => input.focus()}
      >
        <For each={props.value}>{(l) => <LabelPill name={l} onRemove={() => remove(l)} disabled={props.disabled} />}</For>
        <input
          ref={input}
          id={props.id}
          type="text"
          role="combobox"
          aria-expanded={open() && choices() > 0}
          aria-controls={listId}
          aria-autocomplete="list"
          autocomplete="off"
          disabled={props.disabled || creating()}
          value={text()}
          placeholder={props.value.length ? "" : (props.placeholder ?? "Add a label…")}
          onInput={(e) => {
            setText(e.currentTarget.value);
            setActive(0);
            setOpen(true);
          }}
          onFocus={() => setOpen(true)}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown" || e.key === "ArrowUp") {
              e.preventDefault();
              setOpen(true);
              const n = choices();
              if (n) setActive((a) => (a + (e.key === "ArrowDown" ? 1 : n - 1)) % n);
            } else if (e.key === "Enter") {
              if (open() && choices()) {
                e.preventDefault();
                choose(active());
              }
            } else if (e.key === "Backspace" && !text() && props.value.length) {
              remove(props.value[props.value.length - 1]);
            } else if (e.key === "Escape" && open()) {
              e.stopPropagation();
              setOpen(false);
            }
          }}
          class="h-7 min-w-24 flex-1 bg-transparent px-1 outline-none placeholder:text-muted-foreground"
        />
      </div>
      <Show when={open() && choices() > 0 && !props.disabled}>
        <ul
          id={listId}
          role="listbox"
          class="absolute left-0 right-0 top-full z-50 mt-1 max-h-56 overflow-y-auto rounded-md border border-border bg-background p-1 text-sm shadow-lg"
        >
          <For each={suggestions()}>
            {(l, i) => (
              <li
                role="option"
                aria-selected={active() === i()}
                onPointerDown={(e) => e.preventDefault()}
                onClick={() => add(l)}
                onPointerEnter={() => setActive(i())}
                class={cn("flex cursor-pointer items-center gap-2 rounded px-2 py-1.5", active() === i() && "bg-accent text-accent-foreground")}
              >
                <LabelPill name={l} />
              </li>
            )}
          </For>
          <Show when={newName()}>
            {(name) => (
              <li
                role="option"
                aria-selected={active() === suggestions().length}
                onPointerDown={(e) => e.preventDefault()}
                onClick={() => void create(name())}
                onPointerEnter={() => setActive(suggestions().length)}
                class={cn(
                  "flex cursor-pointer items-center gap-2 rounded px-2 py-1.5",
                  active() === suggestions().length && "bg-accent text-accent-foreground",
                )}
              >
                <Plus size={14} class="shrink-0 text-muted-foreground" />
                <span>
                  Add <strong class="font-medium">{name()}</strong> to the labels list
                </span>
              </li>
            )}
          </Show>
        </ul>
      </Show>
    </div>
  );
}

/**
 * A row's labels in a grid cell: pills, and for editors a button that opens a picker over the
 * grid (fixed in place, so the cell's overflow never clips it). Changes save as they're made.
 */
export function LabelsCell(props: {
  labels: string[];
  canEdit: boolean;
  all: string[];
  save: (labels: string[]) => Promise<void>;
  onCreate?: (name: string) => Promise<void>;
}) {
  const [at, setAt] = createSignal<{ top: number; left: number; width: number } | null>(null);
  const [busy, setBusy] = createSignal(false);
  const density = useGridDensity();
  let anchor!: HTMLButtonElement;
  const openPicker = (e: MouseEvent) => {
    e.stopPropagation();
    const r = anchor.getBoundingClientRect();
    const width = Math.max(260, r.width);
    setAt({ top: r.bottom + 4, left: Math.min(r.left, window.innerWidth - width - 8), width });
  };
  const change = async (labels: string[]) => {
    setBusy(true);
    try {
      await props.save(labels);
    } catch {
      // The page shows the error; the row keeps its labels.
    } finally {
      setBusy(false);
    }
  };
  const close = () => setAt(null);
  const onKey = (e: KeyboardEvent) => e.key === "Escape" && close();

  return (
    <Show when={props.canEdit} fallback={<LabelPills labels={props.labels} max={3} />}>
      <button
        ref={anchor}
        type="button"
        onClick={openPicker}
        aria-label={props.labels.length ? `Labels: ${props.labels.join(", ")}. Change them` : "Add labels"}
        title={props.labels.length ? props.labels.join(", ") : "Add labels"}
        class={cn(
          "group flex w-full min-w-0 items-center gap-1 rounded px-1 text-left hover:bg-accent/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
          // No taller than a row of text at the grid's density.
          { normal: "min-h-7", compact: "min-h-5", condensed: "min-h-0" }[density()],
        )}
      >
        <Show
          when={props.labels.length > 0}
          fallback={
            <span class="inline-flex items-center gap-1 text-xs text-muted-foreground/60 group-hover:text-muted-foreground">
              <Tag size={11} />
              <span class="opacity-0 group-hover:opacity-100">Add</span>
            </span>
          }
        >
          <LabelPills labels={props.labels} max={3} />
        </Show>
      </button>
      <Show when={at()}>
        {(pos) => (
          <Portal>
            {/* A see-through backdrop: a click outside closes the picker without reaching the grid. */}
            <div class="fixed inset-0 z-40" onClick={close} onKeyDown={onKey} />
            <div
              class="fixed z-50 rounded-lg border border-border bg-background p-2 shadow-xl"
              style={{ top: `${pos().top}px`, left: `${pos().left}px`, width: `${pos().width}px` }}
              onClick={(e) => e.stopPropagation()}
              onKeyDown={onKey}
            >
              <LabelPicker all={props.all} value={props.labels} onChange={change} onCreate={props.onCreate} disabled={busy()} autofocus />
              <p class="mt-1.5 px-0.5 text-[11px] text-muted-foreground">Changes save as you make them. Esc closes.</p>
            </div>
          </Portal>
        )}
      </Show>
    </Show>
  );
}

/** "RENT", "RENT and FEES", "RENT, FEES and 2 more": labels in a sentence. */
export function labelsInWords(labels: string[]): JSX.Element {
  if (labels.length <= 2) return labels.join(" and ");
  if (labels.length === 3) return `${labels[0]}, ${labels[1]} and ${labels[2]}`;
  return `${labels[0]}, ${labels[1]} and ${labels.length - 2} more`;
}
