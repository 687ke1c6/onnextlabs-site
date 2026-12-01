import { createEffect, createSignal, createUniqueId, For, type JSX, onCleanup, Show } from "solid-js";
import { type BlockStyle, type BoxStyle, type Choice, normalizeColor, type TextStyle } from "~/lib/statements";
import { cn, selectValue } from "~/lib/utils";

// Compact controls for the template editor: text with its look on one line, boxes, numbers.

const inputClass =
  "h-8 rounded-md border border-input bg-background px-2 text-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60";

/**
 * A number field that only takes a number in range, on the step: while typing, each good number
 * is kept; leaving the field puts back the last good one. (So the store never holds a blank.)
 */
export function NumberInput(props: {
  value: number;
  min: number;
  max: number;
  step: number;
  onChange: (v: number) => void;
  label: string;
  disabled?: boolean;
  class?: string;
}) {
  let el!: HTMLInputElement;
  const fits = (v: number) =>
    Number.isFinite(v) && v >= props.min && v <= props.max && Math.abs(Math.round(v / props.step) * props.step - v) < 1e-9;
  // Not while typing: "9." is 9, and writing 9 back would eat the point.
  createEffect(() => {
    const v = String(props.value);
    if (document.activeElement !== el) el.value = v;
  });
  return (
    <input
      ref={el}
      type="number"
      min={props.min}
      max={props.max}
      step={props.step}
      class={cn(inputClass, "w-16 px-1.5 tabular-nums", props.class)}
      aria-label={props.label}
      title={`${props.label}: ${props.min} to ${props.max}`}
      disabled={props.disabled}
      onInput={(e) => {
        const v = e.currentTarget.valueAsNumber;
        if (fits(v)) props.onChange(v);
      }}
      onBlur={(e) => (e.currentTarget.value = String(props.value))}
    />
  );
}

/** A colour swatch that opens the colour picker. */
export function Swatch(props: { value: string; onChange: (v: string) => void; label: string; disabled?: boolean }) {
  return (
    <label
      class={cn(
        "relative block h-6 w-6 shrink-0 rounded border border-input shadow-sm",
        props.disabled ? "opacity-60" : "cursor-pointer hover:ring-2 hover:ring-ring/40",
      )}
      style={{ background: normalizeColor(props.value) ?? "#000000" }}
      title={`${props.label}: ${props.value}`}
    >
      <input
        type="color"
        class="absolute inset-0 h-full w-full cursor-pointer opacity-0 disabled:cursor-default"
        aria-label={props.label}
        value={normalizeColor(props.value) ?? "#000000"}
        disabled={props.disabled}
        onInput={(e) => props.onChange(e.currentTarget.value)}
      />
    </label>
  );
}

/** An icon button that's on or off (bold, italic). */
function Toggle(props: { on: boolean; onChange: (v: boolean) => void; label: string; disabled?: boolean; children: JSX.Element }) {
  return (
    <button
      type="button"
      aria-pressed={props.on}
      aria-label={props.label}
      title={props.label}
      disabled={props.disabled}
      onClick={() => props.onChange(!props.on)}
      class={cn(
        "flex h-7 w-7 shrink-0 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-accent-foreground disabled:opacity-60 disabled:hover:bg-transparent",
        props.on && "bg-accent text-foreground",
      )}
    >
      {props.children}
    </button>
  );
}

/**
 * A piece of text's look as a small chip (colour, size, B / I, the font when it isn't the
 * template's); clicking it opens a popover to change the font, size, colour, bold and italic.
 * Escape or a click outside closes it. `what` names the text for screen readers.
 */
export function StyleButton(props: {
  style: TextStyle;
  onChange: (patch: Partial<TextStyle>) => void;
  fonts: Choice[];
  editable: boolean;
  what: string;
}) {
  const id = createUniqueId();
  const [open, setOpen] = createSignal(false);
  let root!: HTMLDivElement;
  let button!: HTMLButtonElement;
  let panel: HTMLDivElement | undefined;
  const close = (refocus = false) => {
    setOpen(false);
    if (refocus) button.focus();
  };
  // Not on focus leaving: the colour picker's own window would close it.
  const onPointerDown = (e: PointerEvent) => {
    if (open() && !root.contains(e.target as Node)) close();
  };
  document.addEventListener("pointerdown", onPointerDown);
  onCleanup(() => document.removeEventListener("pointerdown", onPointerDown));
  const st = () => props.style;
  return (
    <div
      ref={root}
      class="relative shrink-0"
      onKeyDown={(e) => {
        if (open() && e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          close(true);
        }
      }}
    >
      <button
        ref={button}
        type="button"
        aria-haspopup="dialog"
        aria-expanded={open()}
        aria-controls={open() ? id : undefined}
        aria-label={`${props.what}: look (${st().font || "template font"}, ${st().size} pt${st().bold ? ", bold" : ""}${st().italic ? ", italic" : ""})`}
        title={props.editable ? "Font, size, colour, bold, italic" : undefined}
        onClick={() => {
          setOpen(!open());
          if (open()) queueMicrotask(() => panel?.querySelector<HTMLElement>("select, input, button")?.focus());
        }}
        class={cn(
          "flex h-6 max-w-[12rem] items-center gap-1.5 rounded px-1.5 text-xs text-muted-foreground hover:bg-accent hover:text-accent-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
          open() && "bg-accent text-accent-foreground",
        )}
      >
        <span class="h-2.5 w-2.5 shrink-0 rounded-full border border-black/10" style={{ background: normalizeColor(st().color) ?? "#000000" }} />
        <span class="tabular-nums">{st().size}</span>
        <Show when={st().bold}>
          <span class="font-serif font-bold text-foreground">B</span>
        </Show>
        <Show when={st().italic}>
          <span class="font-serif italic text-foreground">I</span>
        </Show>
        <Show when={st().font}>
          <span class="truncate">{st().font}</span>
        </Show>
      </button>
      <Show when={open()}>
        <div
          ref={panel}
          id={id}
          role="dialog"
          aria-label={`${props.what}: look`}
          class="absolute right-0 top-full z-30 mt-1 grid w-64 grid-cols-[3.5rem_minmax(0,1fr)] items-center gap-x-2 gap-y-2 rounded-lg border border-border bg-background p-3 text-sm text-foreground shadow-xl"
        >
          <span class="text-xs text-muted-foreground">Font</span>
          <select
            class={cn(inputClass, "w-full")}
            aria-label={`${props.what}: font`}
            value={selectValue(st().font, props.fonts)}
            disabled={!props.editable}
            onChange={(e) => props.onChange({ font: e.currentTarget.value })}
          >
            <option value="">Template font</option>
            <For each={props.fonts}>{(f) => <option value={f.name}>{f.name}</option>}</For>
          </select>
          <span class="text-xs text-muted-foreground">Size</span>
          <span class="flex items-center gap-1.5">
            <NumberInput
              value={st().size}
              min={5}
              max={48}
              step={0.5}
              label={`${props.what}: size (pt)`}
              disabled={!props.editable}
              onChange={(size) => props.onChange({ size })}
            />
            <span class="text-xs text-muted-foreground">pt</span>
          </span>
          <span class="text-xs text-muted-foreground">Colour</span>
          <span class="flex items-center gap-2">
            <Swatch value={st().color} label={`${props.what}: colour`} disabled={!props.editable} onChange={(color) => props.onChange({ color })} />
            <span class="font-mono text-xs text-muted-foreground">{st().color}</span>
          </span>
          <span class="text-xs text-muted-foreground">Style</span>
          <span class="flex items-center gap-1">
            <Toggle on={st().bold} label={`${props.what}: bold`} disabled={!props.editable} onChange={(bold) => props.onChange({ bold })}>
              <span class="font-serif text-sm font-bold">B</span>
            </Toggle>
            <Toggle on={st().italic} label={`${props.what}: italic`} disabled={!props.editable} onChange={(italic) => props.onChange({ italic })}>
              <span class="font-serif text-sm italic">I</span>
            </Toggle>
          </span>
        </div>
      </Show>
    </div>
  );
}

/**
 * Text and its look: a full-width input for the text (which may use variables: `onFocus` lets
 * the variable list insert into it), with its look as a chip on the right that opens the
 * style popover.
 */
export function TextField(props: {
  value: string;
  onInput: (v: string) => void;
  onFocus?: (e: FocusEvent) => void;
  placeholder?: string;
  /** Names it for screen readers, e.g. "Title". */
  what: string;
  style: TextStyle;
  onStyle: (patch: Partial<TextStyle>) => void;
  fonts: Choice[];
  editable: boolean;
  class?: string;
}) {
  return (
    <div
      class={cn(
        "flex min-w-0 items-center gap-1 rounded-md border border-input bg-background pr-1 focus-within:ring-2 focus-within:ring-ring",
        props.class,
      )}
    >
      <input
        class="h-8 min-w-0 flex-1 rounded-md bg-transparent px-2 text-sm outline-none disabled:opacity-60"
        style={{ "font-weight": props.style.bold ? 600 : 400, "font-style": props.style.italic ? "italic" : "normal" }}
        value={props.value}
        placeholder={props.placeholder}
        aria-label={props.what}
        disabled={!props.editable}
        onFocus={(e) => props.onFocus?.(e)}
        onInput={(e) => props.onInput(e.currentTarget.value)}
      />
      <StyleButton style={props.style} onChange={props.onStyle} fonts={props.fonts} editable={props.editable} what={props.what} />
    </div>
  );
}

/** A checkbox, then a colour swatch while it's on. */
function OptionalColor(props: {
  label: string;
  value: string | null;
  /** The colour it starts with when turned on. */
  start: string;
  onChange: (v: string | null) => void;
  editable: boolean;
}) {
  return (
    <span class="flex items-center gap-1.5">
      <label class="flex items-center gap-1.5">
        <input
          type="checkbox"
          class="h-4 w-4"
          checked={props.value !== null}
          disabled={!props.editable}
          onChange={(e) => props.onChange(e.currentTarget.checked ? props.start : null)}
        />
        {props.label}
      </label>
      <Show when={props.value !== null}>
        <Swatch value={props.value!} label={`${props.label} colour`} disabled={!props.editable} onChange={props.onChange} />
      </Show>
    </span>
  );
}

/**
 * A block's box on one line: a small picture of it, then its border (on or off, colour, thickness),
 * fill (on or off, colour) and padding.
 */
export function BoxField(props: { box: BoxStyle; onChange: (patch: Partial<BoxStyle>) => void; editable: boolean; what: string }) {
  const b = () => props.box;
  return (
    <div class="flex flex-wrap items-center gap-x-4 gap-y-2 text-sm">
      <div
        class="flex h-8 w-12 shrink-0 flex-col justify-center gap-1 rounded-sm"
        style={{
          border: b().border_color ? `${Math.max(1, b().border_pt * 1.33)}px solid ${b().border_color}` : "1px dashed var(--color-border)",
          background: b().fill ?? "transparent",
          padding: `0 ${Math.min(8, 2 + b().padding_pt / 4)}px`,
        }}
        aria-hidden="true"
        title="What the box looks like"
      >
        <span class="h-0.5 w-3/4 rounded bg-muted-foreground/50" />
        <span class="h-0.5 w-1/2 rounded bg-muted-foreground/50" />
      </div>
      <span class="flex items-center gap-1.5">
        <OptionalColor label="Border" value={b().border_color} start="#afafaf" editable={props.editable} onChange={(border_color) => props.onChange({ border_color })} />
        <Show when={b().border_color !== null}>
          <NumberInput
            value={b().border_pt}
            min={0.25}
            max={4}
            step={0.25}
            class="w-16"
            label={`${props.what} border thickness (pt)`}
            disabled={!props.editable}
            onChange={(border_pt) => props.onChange({ border_pt })}
          />
          <span class="text-xs text-muted-foreground">pt</span>
        </Show>
      </span>
      <OptionalColor label="Fill" value={b().fill} start="#f5f5f5" editable={props.editable} onChange={(fill) => props.onChange({ fill })} />
      <span class="flex items-center gap-1.5">
        Padding
        <NumberInput
          value={b().padding_pt}
          min={0}
          max={40}
          step={1}
          label={`${props.what} padding (pt)`}
          disabled={!props.editable}
          onChange={(padding_pt) => props.onChange({ padding_pt })}
        />
        <span class="text-xs text-muted-foreground">pt</span>
      </span>
    </div>
  );
}

/** How a block of label / value rows looks: caption, box, and the gap between labels and values. */
export function BlockLook(props: {
  block: BlockStyle;
  onChange: (patch: Partial<BlockStyle>) => void;
  onBox: (patch: Partial<BoxStyle>) => void;
  onCaptionStyle: (patch: Partial<TextStyle>) => void;
  onFocus?: (e: FocusEvent) => void;
  fonts: Choice[];
  editable: boolean;
  /** e.g. "Header fields". */
  what: string;
  captionPlaceholder: string;
}) {
  return (
    <div class="grid grid-cols-[4.5rem_minmax(0,1fr)] items-center gap-x-3 gap-y-2">
      <span class="text-xs text-muted-foreground">Caption</span>
      <TextField
        value={props.block.caption}
        onInput={(caption) => props.onChange({ caption })}
        onFocus={props.onFocus}
        placeholder={props.captionPlaceholder}
        what={`${props.what} caption`}
        style={props.block.caption_style}
        onStyle={props.onCaptionStyle}
        fonts={props.fonts}
        editable={props.editable}
      />
      <span class="text-xs text-muted-foreground">Box</span>
      <BoxField box={props.block.box} onChange={props.onBox} editable={props.editable} what={props.what} />
      <span class="text-xs text-muted-foreground">Gap</span>
      <span class="flex items-center gap-1.5 text-sm">
        <NumberInput
          value={props.block.gap_pt}
          min={0}
          max={200}
          step={1}
          label={`${props.what}: gap between labels and values (pt)`}
          disabled={!props.editable}
          onChange={(gap_pt) => props.onChange({ gap_pt })}
        />
        <span class="text-xs text-muted-foreground">pt between labels and values</span>
      </span>
    </div>
  );
}
