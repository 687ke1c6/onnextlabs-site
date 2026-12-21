import { createEffect, createMemo, createResource, createSignal, For, type JSX, Show, untrack } from "solid-js";
import { createStore, produce, reconcile, unwrap } from "solid-js/store";
import { Link, useParams } from "@tanstack/solid-router";
import ArrowLeft from "lucide-solid/icons/arrow-left";
import Eye from "lucide-solid/icons/eye";
import Loader2 from "lucide-solid/icons/loader-circle";
import Plus from "lucide-solid/icons/plus";
import Upload from "lucide-solid/icons/upload";
import { ReorderRow } from "~/components/Reorder";
import { Button } from "~/components/ui/button";
import { type DocumentItem, fetchAllDocuments, uploadDocument } from "~/lib/documents";
import { can } from "~/lib/orgs";
import { createReorder, moveItem } from "~/lib/reorder";
import {
  type BlockStyle,
  type ColumnKey,
  type FieldBlock,
  contrastText,
  labelStyle,
  MUTED,
  plainStyle,
  fetchOrgTransactions,
  formatDatePattern,
  normalizeColor,
  fetchTemplate,
  fetchTemplates,
  printStatementPdf,
  saveTemplate,
  stylesheetNames,
  applyStyle,
  writeOutTable,
  type TemplateSettings,
} from "~/lib/statements";
import { cn, selectValue, settled } from "~/lib/utils";
import { Allowed } from "~/routes/portal/Layout";
import { useOrg } from "~/routes/portal/org/OrgLayout";
import { BlockLook, NumberInput, TextField } from "~/routes/portal/org/TemplateControls";
import { type AccountState, useStatementAccount } from "~/routes/portal/org/StatementsShell";

const errorText = (e: unknown, fallback: string) => (e instanceof Error ? e.message : fallback);
const IMAGE = /\.(png|jpe?g|gif|svg|webp)$/i;
const PDF = /\.pdf$/i;
const place = (d: { folder: string; filename: string }) => [d.folder, d.filename].filter(Boolean).join(" / ");
/** Rows in the preview: about the account's latest ones (whole days, so a running balance can show). */
const PREVIEW_ROWS = 30;

const fieldClass =
  "h-9 w-full min-w-0 rounded-md border border-input bg-background px-3 text-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60";
/** A block with no caption and no box (statements-pdf BlockStyle's default). A new object each time. */
const plainBlock = (): BlockStyle => ({
  caption: "",
  caption_style: { ...plainStyle(), bold: true },
  box: { border_color: null, border_pt: 0.5, fill: null, padding_pt: 0 },
  gap_pt: 14,
});

/**
 * Until the template loads. New objects every time, none shared: the store's `reconcile` fills
 * the loaded template into these objects in place, so two places holding one object would stay
 * one (typing in one caption would change the other).
 */
const blank = (): TemplateSettings => ({
  name: "",
  kind: "forms",
  title: "",
  subtitle: "",
  blocks: [],
  footer: "",
  logo_document_id: null,
  letterhead_document_id: null,
  letterhead_every_page: true,
  margin_top_mm: 18,
  margin_bottom_mm: 22,
  margin_left_mm: 16,
  margin_right_mm: 16,
  columns: [],
  totals: {
    table_row: true,
    table_row_label: "Totals",
    subtotals: true,
    subtotal_label: "Subtotal",
    opening_row_label: "Balance brought forward",
  },
  show_summary: false,
  group_by_type: false,
  date_format: "DD MMM YYYY",
  font: "Libertinus Serif",
  logo_position: "right",
  logo_keep_aspect: true,
  table_heading_color: null,
  table_shading_color: null,
  text_styles: {
    title: { ...plainStyle(17), bold: true },
    subtitle: { ...plainStyle(10.5), color: MUTED },
    footer: { ...plainStyle(7.5), color: MUTED },
    table_heading_size: 9.5,
    table_rows_size: 9.5,
  },
  currency_symbol: "",
  body: "",
  stylesheet: "",
});

/** The Text section's rows. */
const TEXTS = [
  { key: "title", label: "Title", placeholder: "None, e.g. when the letterhead has one" },
  { key: "subtitle", label: "Subtitle", placeholder: "None, e.g. {account.name}" },
  { key: "footer", label: "Footer", placeholder: "None, e.g. Prepared for SARS" },
] as const;

/** The page's margins, in mm: the top and bottom can take a letterhead's; the sides leave room for the table. */
const MARGINS = [
  { key: "margin_top_mm", label: "Top", max: 150, hint: "Room for a letterhead's heading" },
  { key: "margin_right_mm", label: "Right", max: 60, hint: "" },
  { key: "margin_bottom_mm", label: "Bottom", max: 150, hint: "The footer sits in it" },
  { key: "margin_left_mm", label: "Left", max: 60, hint: "" },
] as const;

/** A copy without the store's proxies, to compare and send. */
const plain = (s: TemplateSettings): TemplateSettings => structuredClone(unwrap(s));

/** Where logos and letterheads uploaded from a template go in Documents. */
const BRANDING_FOLDER = "Branding";

/**
 * A picker (`children`) with an "Upload…" button beside it, for people who can add to Documents:
 * the file goes into Documents / Branding and comes back to be picked.
 */
function PickOrUpload(props: {
  accept: string;
  /** The file names it takes, e.g. images. */
  matches: RegExp;
  /** e.g. "an image (PNG, JPEG, GIF, SVG or WebP)". */
  kind: string;
  /** Largest file printing uses (statement_templates.rs MAX_LOGO_BYTES / MAX_LETTERHEAD_BYTES). */
  maxMb: number;
  onUploaded: (doc: DocumentItem) => Promise<void> | void;
  children: JSX.Element;
}) {
  const org = useOrg();
  const canUpload = can(org, "write-docs");
  const [progress, setProgress] = createSignal<number | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  let input!: HTMLInputElement;
  const pick = async (files: FileList | null) => {
    const file = files?.[0];
    input.value = "";
    if (!file) return;
    if (!props.matches.test(file.name)) {
      setError(`That isn't ${props.kind}.`);
      return;
    }
    // Printing leaves out a larger one, so don't take it.
    if (file.size > props.maxMb * 1024 * 1024) {
      setError(`That's too big: at most ${props.maxMb} MB.`);
      return;
    }
    setError(null);
    setProgress(0);
    try {
      const doc = await uploadDocument(org.slug, file, BRANDING_FOLDER, setProgress);
      await props.onUploaded(doc);
    } catch (e) {
      setError(errorText(e, "Couldn't upload it."));
    } finally {
      setProgress(null);
    }
  };
  return (
    <div class="flex flex-col gap-1">
      <div class="flex items-center gap-2">
        <div class="min-w-0 flex-1">{props.children}</div>
        <Show when={canUpload}>
          <input ref={input} type="file" accept={props.accept} class="hidden" onChange={(e) => void pick(e.currentTarget.files)} />
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={progress() !== null}
            onClick={() => input.click()}
            title={`Upload ${props.kind} to Documents / ${BRANDING_FOLDER} and use it`}
          >
            <Show when={progress() !== null} fallback={<Upload size={14} />}>
              <Loader2 size={14} class="animate-spin" />
            </Show>
            {progress() !== null ? `Uploading… ${Math.round(progress()! * 100)}%` : "Upload…"}
          </Button>
        </Show>
      </div>
      <Show when={error()}>
        <span class="text-xs text-red-500">{error()}</span>
      </Show>
    </div>
  );
}

function Section(props: { title: string; hint?: JSX.Element; children: JSX.Element }) {
  return (
    <section class="flex flex-col gap-3 rounded-xl border border-border p-4">
      <div>
        <h2 class="text-sm font-semibold">{props.title}</h2>
        <Show when={props.hint}>
          <p class="mt-0.5 text-xs text-muted-foreground">{props.hint}</p>
        </Show>
      </div>
      {props.children}
    </section>
  );
}

/**
 * Designs one of the org's statement templates. Text can use `{name}` variables: clicking one in
 * the list inserts it where the cursor was. "Save and preview" prints the latest rows of the
 * account the Statements pages show, with it, into a new tab.
 */
function Editor(props: { id: number; state: AccountState }) {
  // The bank account "Save and preview" prints: the one the Statements pages show, unless picked here.
  const [previewId, setPreviewId] = createSignal<number | null>(null);
  const previewAccount = () => {
    const list = settled(props.state.accounts) ?? [];
    return list.find((a) => a.id === previewId()) ?? props.state.account() ?? undefined;
  };
  const org = useOrg();
  const editable = can(org, "write-statements");
  // Picking a logo or letterhead lists Documents.
  const canPick = editable && can(org, "read-docs");

  const [loaded, { mutate }] = createResource(() => props.id, (id) => fetchTemplate(org.slug, id));
  const [choices] = createResource(() => org.slug, fetchTemplates);
  const [docs, { refetch: refetchDocs }] = createResource(() => (canPick ? org.slug : undefined), fetchAllDocuments);
  // An uploaded file is picked once the list has it (so the picker can show it).
  const useUploaded = async (doc: DocumentItem, field: "logo_document_id" | "letterhead_document_id") => {
    await refetchDocs();
    setS(field, doc.id);
  };
  const images = () => settled(docs)?.filter((d) => IMAGE.test(d.filename));
  const pdfs = () => settled(docs)?.filter((d) => PDF.test(d.filename));
  const variables = () => settled(choices)?.variables ?? [];
  const columnChoices = () => settled(choices)?.columns ?? [];
  const dateTokens = () => settled(choices)?.date_tokens ?? [];
  // What each part of a date format prints, for the date format's tooltip.
  const dateHelp = () =>
    dateTokens()
      .map((t) => `${t.name} ${t.label}`)
      .join(" · ") + ". Anything else prints as typed; [text in brackets] prints as it is.";
  const fonts = () => settled(choices)?.fonts ?? [];
  const logoPositions = () => settled(choices)?.logo_positions ?? [];
  const fontAbout = () => fonts().find((f) => f.name === s.font)?.label;
  // Today in the template's date format (null: an unclosed bracket).
  const today = new Date().toISOString().slice(0, 10);
  const dateExample = () => (s.date_format.trim() ? formatDatePattern(today, s.date_format) : "");

  const [s, setS] = createStore<TemplateSettings>(blank());
  // What was last loaded or saved, to tell when there are changes.
  const [saved, setSaved] = createSignal<string>("");
  const [busy, setBusy] = createSignal<"saving" | "preview" | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [notice, setNotice] = createSignal<string | null>(null);

  createEffect(() => {
    const l = settled(loaded);
    if (!l) return;
    const { logo: _l, letterhead: _h, id: _id, updated_at: _u, ...settings } = l;
    setS(reconcile(settings));
    // Untracked: reading the store here would re-run this on every edit, so nothing would ever
    // count as a change (and Save would stay disabled).
    setSaved(untrack(() => JSON.stringify(s)));
  });
  // Read through the store, not `plain` (`unwrap` isn't tracked, so this would never re-run and
  // Save would stay disabled). Stringifying the store reads every field, nested ones too.
  const dirty = createMemo(() => !!saved() && JSON.stringify(s) !== saved());
  const logoName = () => {
    const l = settled(loaded)?.logo;
    return l && settled(loaded)?.logo_document_id === s.logo_document_id ? place(l) : null;
  };
  const letterheadName = () => {
    const l = settled(loaded)?.letterhead;
    return l && settled(loaded)?.letterhead_document_id === s.letterhead_document_id ? place(l) : null;
  };

  // A Markdown template: its text and stylesheet stand in for the Text and Field blocks sections.
  const md = () => s.kind === "markdown";
  const builtinStyles = () => settled(choices)?.builtin_styles ?? [];
  const markdownBlocks = () => settled(choices)?.markdown_blocks ?? [];
  const styleProperties = () => settled(choices)?.style_properties ?? [];
  /** Every style the text can use: the built-in ones, then the stylesheet's. */
  const styleNames = createMemo(() => [...new Set([...builtinStyles().map((b) => b.name), ...stylesheetNames(s.stylesheet)])]);
  let bodyArea: HTMLTextAreaElement | undefined;
  let stylesheetArea: HTMLTextAreaElement | undefined;
  /** Style `name`, put in the Markdown text in the form that fits where the cursor is (applyStyle). */
  const styleText = (name: string) => {
    const el = bodyArea;
    if (!el || !editable) return;
    const { text, cursor } = applyStyle(el.value, el.selectionStart ?? el.value.length, el.selectionEnd ?? el.value.length, name);
    setS("body", text);
    queueMicrotask(() => {
      el.focus();
      el.setSelectionRange(cursor, cursor);
    });
  };
  /** A property, on a line of its own in the stylesheet where the cursor was (else at the end). */
  const insertProperty = (name: string) => {
    const el = stylesheetArea;
    if (!el || !editable) return;
    const start = el.selectionStart ?? el.value.length;
    const end = el.selectionEnd ?? start;
    const before = el.value.slice(0, start);
    const token = `${before === "" || before.endsWith("\n") ? "" : "\n"}  ${name}: `;
    setS("stylesheet", before + token + el.value.slice(end));
    queueMicrotask(() => {
      el.focus();
      el.setSelectionRange(start + token.length, start + token.length);
    });
  };

  // ---- variables: inserted where the cursor was in the last text field used ----
  let target: { el: HTMLInputElement | HTMLTextAreaElement; set: (v: string) => void } | null = null;
  const track = (set: (v: string) => void) => (e: FocusEvent) => {
    target = { el: e.currentTarget as HTMLInputElement | HTMLTextAreaElement, set };
  };
  const insert = (name: string) => insertText(`{${name}}`);
  /** `::: transactions` or `::: summary` written out as the built-in table, to change (writeOutTable). */
  const writeOut = (block: "transactions" | "summary") => {
    const el = bodyArea;
    const c = settled(choices);
    if (!el || !c || !editable) return;
    const table = block === "transactions" ? c.transactions_table : c.summary_table;
    const { text, cursor } = writeOutTable(el.value, block, table, el.selectionStart ?? el.value.length);
    setS("body", text);
    queueMicrotask(() => {
      el.focus();
      el.setSelectionRange(cursor, cursor);
    });
  };
  /** The variables of each kind of table, for the sidebar. */
  const tableVariables = () => [
    { title: "In a ::: transactions table", list: settled(choices)?.transactions_variables ?? [] },
    { title: "In a ::: summary table", list: settled(choices)?.summary_variables ?? [] },
  ];
  /** A `:::` block on a line of its own, in the Markdown text where the cursor was (else at the end). */
  const insertBlock = (block: string) => {
    if (!bodyArea || !editable) return;
    if (target?.el !== bodyArea) target = { el: bodyArea, set: (v) => setS("body", v) };
    const el = bodyArea;
    const at = el.selectionStart ?? el.value.length;
    const before = el.value.slice(0, at);
    insertText(`${before === "" || before.endsWith("\n") ? "" : "\n"}${block}\n`);
  };
  const insertText = (token: string) => {
    if (!target || !editable) return;
    const { el, set } = target;
    const start = el.selectionStart ?? el.value.length;
    const end = el.selectionEnd ?? start;
    set(el.value.slice(0, start) + token + el.value.slice(end));
    queueMicrotask(() => {
      el.focus();
      el.setSelectionRange(start + token.length, start + token.length);
    });
  };

  // Dragging blocks and columns into order (each block's fields have their own, below).
  const blockOrder = createReorder((from, to) => setS("blocks", produce((list) => moveItem(list, from, to))));
  const columnOrder = createReorder((from, to) => setS("columns", produce((list) => moveItem(list, from, to))));
  // A new field looks like the last one in its block.
  const addField = (b: number) => {
    const last = s.blocks[b].fields.at(-1);
    setS("blocks", b, "fields", (list) => [
      ...list,
      {
        label: "",
        value: "",
        label_style: last ? { ...last.label_style } : labelStyle(),
        value_style: last ? { ...last.value_style } : plainStyle(),
      },
    ]);
  };
  const addBlock = () =>
    setS("blocks", (list) => [
      ...list,
      { ...plainBlock(), figures: false, fields: [{ label: "", value: "", label_style: labelStyle(), value_style: plainStyle() }] } satisfies FieldBlock,
    ]);
  const unusedColumns = () => columnChoices().filter((c) => !s.columns.some((x) => x.key === c.key));
  const columnInfo = (key: ColumnKey) => columnChoices().find((c) => c.key === key);
  const hasBalance = () => s.columns.some((c) => c.key === "balance");

  // Numbers can't be blank or out of range (NumberInput), so there's nothing to check here first.
  const save = async () => {
    const view = await saveTemplate(org.slug, props.id, plain(s));
    mutate(view);
  };

  const run = async (kind: "saving" | "preview") => {
    setBusy(kind);
    setError(null);
    setNotice(null);
    // Open the tab now: browsers block windows opened after an await.
    const tab = kind === "preview" ? window.open("", "_blank") : null;
    try {
      await save();
      if (kind === "saving") {
        setNotice("Saved.");
        return;
      }
      const account = previewAccount()!;
      // Newest first. Every row from the day of the 30th newest on, oldest first.
      const all = await fetchOrgTransactions(org.slug, account.id);
      const from = all[Math.min(PREVIEW_ROWS, all.length) - 1]?.date;
      const rows = all.filter((r) => from && r.date >= from).reverse();
      const { blob } = await printStatementPdf(org.slug, account.id, {
        rows: rows.map((r) => r.id),
        selection: [`Preview: the latest ${rows.length} rows`],
        save: false,
        template_id: props.id,
        period: null,
      });
      const url = URL.createObjectURL(blob);
      if (tab) tab.location.href = url;
      else window.open(url, "_blank");
      setTimeout(() => URL.revokeObjectURL(url), 60_000);
    } catch (e) {
      tab?.close();
      setError(errorText(e, kind === "preview" ? "Couldn't make the preview." : "Couldn't save the template."));
    } finally {
      setBusy(null);
    }
  };

  const Check = (p: { label: string; hint?: string; value: boolean; onChange: (v: boolean) => void }) => (
    <label class="flex items-start gap-2 text-sm">
      <input type="checkbox" class="mt-0.5 h-4 w-4" checked={p.value} disabled={!editable} onChange={(e) => p.onChange(e.currentTarget.checked)} />
      <span>
        {p.label}
        <Show when={p.hint}>
          <span class="block text-xs text-muted-foreground">{p.hint}</span>
        </Show>
      </span>
    </label>
  );

  /** A colour that can be off: a checkbox, then a picker and its hex code. */
  const ColorField = (p: { label: string; hint: string; value: string | null; start: string; onChange: (v: string | null) => void }) => (
    <div class="flex flex-col gap-1">
      <label class="flex items-center gap-2 text-sm">
        <input
          type="checkbox"
          class="h-4 w-4"
          checked={p.value !== null}
          disabled={!editable}
          onChange={(e) => p.onChange(e.currentTarget.checked ? p.start : null)}
        />
        {p.label}
      </label>
      <Show when={p.value !== null}>
        <div class="flex items-center gap-2 pl-6">
          <input
            type="color"
            class="h-8 w-10 cursor-pointer rounded border border-input bg-background p-0.5 disabled:cursor-default"
            aria-label={`${p.label}: pick`}
            value={normalizeColor(p.value ?? "") ?? "#000000"}
            disabled={!editable}
            onInput={(e) => p.onChange(e.currentTarget.value)}
          />
          <input
            class={cn(fieldClass, "w-28 font-mono", normalizeColor(p.value ?? "") === null && "border-red-500")}
            aria-label={`${p.label}: hex code`}
            value={p.value ?? ""}
            maxLength={7}
            spellcheck={false}
            disabled={!editable}
            onInput={(e) => p.onChange(e.currentTarget.value)}
          />
        </div>
      </Show>
      <span class="pl-6 text-xs text-muted-foreground">{p.hint}</span>
    </div>
  );

  /** A text input that variables can be inserted into. */
  const VarInput = (p: { value: string; onInput: (v: string) => void; placeholder?: string; label?: string }) => (
    <input
      class={fieldClass}
      value={p.value}
      placeholder={p.placeholder}
      aria-label={p.label}
      disabled={!editable}
      onFocus={track(p.onInput)}
      onInput={(e) => p.onInput(e.currentTarget.value)}
    />
  );

  return (
    <div class="flex flex-col gap-4">
      <div class="sticky top-0 z-10 -mx-1 flex flex-wrap items-center gap-2 border-b border-border bg-background/95 px-1 py-3 backdrop-blur">
        <Link
          to="/portal/$org/banking"
          hash="templates"
          params={{ org: org.slug }}
          class="inline-flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground"
        >
          <ArrowLeft size={16} /> Templates
        </Link>
        <span class="text-muted-foreground">/</span>
        <h1 class="text-base font-semibold">{settled(loaded)?.name ?? "…"}</h1>
        <Show when={dirty()}>
          <span class="rounded-full bg-amber-500/15 px-2 py-0.5 text-xs text-amber-700 dark:text-amber-400">Unsaved changes</span>
        </Show>
        <Show when={notice() && !dirty()}>
          <span role="status" class="text-sm text-muted-foreground">
            {notice()}
          </span>
        </Show>
        <span class="flex-1" />
        <Show when={editable}>
          <Show when={(settled(props.state.accounts)?.length ?? 0) > 1}>
            <label class="flex items-center gap-2 text-sm text-muted-foreground">
              Preview with
              <select
                class="h-8 rounded-md border border-input bg-background px-2 text-sm text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                value={String(previewAccount()?.id ?? "")}
                onChange={(e) => setPreviewId(Number(e.currentTarget.value))}
                aria-label="Bank account to preview with"
              >
                <For each={settled(props.state.accounts) ?? []}>{(a) => <option value={String(a.id)}>{a.name}</option>}</For>
              </select>
            </label>
          </Show>
          <Button
            variant="outline"
            size="sm"
            disabled={!!busy() || !settled(loaded) || !previewAccount()}
            onClick={() => void run("preview")}
            title={
              previewAccount()
                ? `Saves, then prints about the latest ${PREVIEW_ROWS} rows of ${previewAccount()!.name} in a new tab`
                : "Create a bank account first"
            }
          >
            <Show when={busy() === "preview"} fallback={<Eye size={16} />}>
              <Loader2 size={16} class="animate-spin" />
            </Show>
            Save and preview
          </Button>
          <Button size="sm" disabled={!!busy() || !settled(loaded) || !dirty()} onClick={() => void run("saving")}>
            <Show when={busy() === "saving"}>
              <Loader2 size={16} class="animate-spin" />
            </Show>
            Save
          </Button>
        </Show>
      </div>

      <Show when={error()}>
        <p role="alert" class="text-sm text-red-500">{error()}</p>
      </Show>
      <Show when={loaded.error}>
        <p class="text-sm text-red-500">{errorText(loaded.error, "Couldn't load the template.")}</p>
      </Show>
      <Show when={!settled(loaded) && !loaded.error}>
        <div class="h-64 animate-pulse rounded-xl bg-secondary/40" />
      </Show>

      <Show when={settled(loaded)}>
        <div class="grid gap-6 lg:grid-cols-[minmax(0,1fr)_16rem]">
          <div class="flex min-w-0 flex-col gap-4">
            <Section title="Template">
              <label class="flex items-center gap-3">
                <span class="w-[4.5rem] shrink-0 text-xs text-muted-foreground">Name</span>
                <input class={cn(fieldClass, "h-8 max-w-sm")} value={s.name} disabled={!editable} onInput={(e) => setS("name", e.currentTarget.value)} />
              </label>
            </Section>

            <Show when={md()}>
              <Section
                title="Text"
                hint={
                  <>
                    The whole statement, as Markdown: # headings, **bold**, *italic*, lists and | tables |. A table whose heading row is empty (
                    <code>| | |</code>) prints its first column as labels and the rest as values. A paragraph, list item or table row whose
                    variables all come out empty is left out. The blocks, styles and variables on the right go in where the cursor is.
                    <span class="mt-1.5 block">
                      A style is always <code>{"{.name}"}</code> (a variable has no dot: <code>{"{account.name}"}</code>). Where it goes says what
                      it styles:
                    </span>
                    <span class="mt-1 grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5">
                      <code>{"Closing balance {.accent}"}</code>
                      <span>a whole heading, paragraph or table cell: at its end, after a space</span>
                      <code>{"Paid [in full]{.accent}"}</code>
                      <span>part of a line: right after the text, in [brackets]</span>
                      <code>{"::: {.panel}"}</code>
                      <span>several lines or blocks: on its own line above them, with ::: on its own line below</span>
                    </span>
                  </>
                }
              >
                <textarea
                  ref={bodyArea}
                  class="min-h-112 w-full resize-y rounded-md border border-input bg-background px-3 py-2 font-mono text-xs leading-relaxed focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60"
                  value={s.body}
                  spellcheck={false}
                  aria-label="Template text (Markdown)"
                  disabled={!editable}
                  onFocus={track((v) => setS("body", v))}
                  onInput={(e) => setS("body", e.currentTarget.value)}
                />
              </Section>

              <Section
                title="Styles"
                hint={
                  <>
                    Named looks for the text, in CSS: <code>{".name { property: value; }"}</code>, with the properties on the right. The text
                    puts things in them with <code>{"{.name}"}</code>. The built-in ones are used without asking
                    (# headings are in <code>.title</code>, table labels in <code>.label</code>, …); a rule for one changes only the properties it
                    gives. What a style doesn't give comes from around it, and its box (border, background, padding) is drawn around a block in
                    it, not a span.
                  </>
                }
              >
                <textarea
                  ref={stylesheetArea}
                  class="min-h-64 w-full resize-y rounded-md border border-input bg-background px-3 py-2 font-mono text-xs leading-relaxed focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60"
                  value={s.stylesheet}
                  spellcheck={false}
                  aria-label="Template styles (CSS)"
                  disabled={!editable}
                  onInput={(e) => setS("stylesheet", e.currentTarget.value)}
                />
                <details class="mt-2 text-xs">
                  <summary class="cursor-pointer text-muted-foreground">The built-in styles, as they start</summary>
                  <pre class="mt-1 overflow-x-auto rounded-md bg-secondary/40 px-3 py-2 font-mono">{settled(choices)?.builtin_css}</pre>
                </details>
              </Section>

              <Section
                title="Tables"
                hint={
                  <>
                    <code>::: transactions</code> and <code>::: summary</code> alone print the built-in tables. Follow either with a Markdown table
                    of your own, and a line of <code>:::</code> after it, to choose the columns (from the heading row), their alignment (from the{" "}
                    <code>|---:|</code> row) and the rows. In them, amounts print as figures, without the currency symbol.
                  </>
                }
              >
                <div class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
                  <span class="font-medium">A row with…</span>
                  <span class="font-medium">prints</span>
                  <code>{"{row.…}"}</code>
                  <span>once for each transaction (one such row; in a summary, {"{label.…}"} for each label)</span>
                  <code>{"{group.…}"}</code>
                  <span>
                    just above that row: at the start of each label; just below it: at the end of each (subtotals). With these rows, the
                    transactions are grouped by label (a row with several labels prints under each)
                  </span>
                  <span class="text-muted-foreground">neither</span>
                  <span>once, above or below all of them (e.g. the opening balance, totals)</span>
                </div>
                <p class="mt-2 text-xs text-muted-foreground">
                  A row whose variables all come out empty is left out, and so is a Balance column when no running balance can print (and a row
                  whose figures are only in it). A row with only its first cell filled in spans the table. <code>{"| … | {.name}"}</code> after a
                  row's last <code>|</code> styles the whole row; on the repeating row, several names take turns (
                  <code>{"{.grid-row .grid-row-alt}"}</code>, as the built-in banding does). Rows without their own style are in the built-in{" "}
                  <code>.grid-…</code> styles.
                </p>
                <Show when={editable}>
                  <div class="mt-3 flex flex-wrap gap-2">
                    <Button size="sm" variant="outline" onMouseDown={(e) => e.preventDefault()} onClick={() => writeOut("transactions")}>
                      Write out the transactions table
                    </Button>
                    <Button size="sm" variant="outline" onMouseDown={(e) => e.preventDefault()} onClick={() => writeOut("summary")}>
                      Write out the summary table
                    </Button>
                  </div>
                  <p class="mt-1 text-xs text-muted-foreground">
                    Puts the built-in table in the text in place of the first <code>::: transactions</code> (or <code>::: summary</code>) standing
                    alone, else where the cursor is, ready to change.
                  </p>
                </Show>
              </Section>
            </Show>

            <Show when={!md()}>
            <Section title="Text" hint="Variables work in all of these. The footer is followed by the provenance line and page number.">
              <div class="grid grid-cols-[4.5rem_minmax(0,1fr)] items-center gap-x-3 gap-y-2">
                <For each={TEXTS}>
                  {(x) => (
                    <>
                      <span class="text-xs text-muted-foreground">{x.label}</span>
                      <TextField
                        value={s[x.key]}
                        onInput={(v) => setS(x.key, v)}
                        onFocus={track((v) => setS(x.key, v))}
                        placeholder={x.placeholder}
                        what={x.label}
                        style={s.text_styles[x.key]}
                        onStyle={(patch) => setS("text_styles", x.key, patch)}
                        fonts={fonts()}
                        editable={editable}
                      />
                    </>
                  )}
                </For>
              </div>
            </Section>

            <Section
              title="Field blocks"
              hint={
                <>
                  Blocks of label / value rows near the top, one under the other: e.g. the account's details, then a summary of the balances.
                  A field whose value comes out empty is left out (balances are empty when the bank account has no starting balance), and so is
                  a block with none left. Figures like <code>{"{total.in}"}</code> and <code>{"{count}"}</code> are in the variables.
                </>
              }
            >
              <div class="flex flex-col gap-3">
                <For each={s.blocks}>
                  {(b, bi) => {
                    const fieldOrder = createReorder((from, to) => setS("blocks", bi(), "fields", produce((list) => moveItem(list, from, to))));
                    return (
                      <ReorderRow
                        reorder={blockOrder}
                        index={bi()}
                        count={s.blocks.length}
                        what="block"
                        editable={editable}
                        onRemove={() => setS("blocks", (list) => list.filter((_, j) => j !== bi()))}
                      >
                        <div class="flex flex-col gap-3 rounded-lg border border-border p-3">
                          <div class="flex flex-wrap items-center justify-between gap-2">
                            <h3 class="text-xs font-medium text-muted-foreground">Block {bi() + 1}</h3>
                            <Check
                              label="Values on the right, as figures"
                              value={b.figures}
                              onChange={(v) => setS("blocks", bi(), "figures", v)}
                            />
                          </div>
                          <BlockLook
                            block={b}
                            onChange={(patch) => setS("blocks", bi(), patch)}
                            onBox={(patch) => setS("blocks", bi(), "box", patch)}
                            onCaptionStyle={(patch) => setS("blocks", bi(), "caption_style", patch)}
                            onFocus={track((v) => setS("blocks", bi(), "caption", v))}
                            fonts={fonts()}
                            editable={editable}
                            what={`Block ${bi() + 1}`}
                            captionPlaceholder="None, e.g. Account details"
                          />
                          <div class="flex flex-col gap-2 border-t border-border pt-3">
                            <For each={b.fields}>
                              {(f, i) => (
                                <ReorderRow
                                  reorder={fieldOrder}
                                  index={i()}
                                  count={b.fields.length}
                                  what="field"
                                  editable={editable}
                                  onRemove={() => setS("blocks", bi(), "fields", (list) => list.filter((_, j) => j !== i()))}
                                >
                                  <div class="flex flex-wrap items-center gap-2">
                                    <TextField
                                      class="min-w-[12rem] flex-[2]"
                                      value={f.label}
                                      onInput={(v) => setS("blocks", bi(), "fields", i(), "label", v)}
                                      onFocus={track((v) => setS("blocks", bi(), "fields", i(), "label", v))}
                                      placeholder="Label"
                                      what={`Block ${bi() + 1} field ${i() + 1} label`}
                                      style={f.label_style}
                                      onStyle={(patch) => setS("blocks", bi(), "fields", i(), "label_style", patch)}
                                      fonts={fonts()}
                                      editable={editable}
                                    />
                                    <TextField
                                      class="min-w-[14rem] flex-[3]"
                                      value={f.value}
                                      onInput={(v) => setS("blocks", bi(), "fields", i(), "value", v)}
                                      onFocus={track((v) => setS("blocks", bi(), "fields", i(), "value", v))}
                                      placeholder={b.figures ? "Value, e.g. {total.in}" : "Value"}
                                      what={`Block ${bi() + 1} field ${i() + 1} value`}
                                      style={f.value_style}
                                      onStyle={(patch) => setS("blocks", bi(), "fields", i(), "value_style", patch)}
                                      fonts={fonts()}
                                      editable={editable}
                                    />
                                  </div>
                                </ReorderRow>
                              )}
                            </For>
                            <Show when={editable && b.fields.length < 20}>
                              <div>
                                <Button size="sm" variant="outline" onClick={() => addField(bi())}>
                                  <Plus size={14} /> Add field
                                </Button>
                              </div>
                            </Show>
                          </div>
                        </div>
                      </ReorderRow>
                    );
                  }}
                </For>
                <Show when={editable && s.blocks.length < 8}>
                  <div>
                    <Button size="sm" variant="outline" onClick={addBlock}>
                      <Plus size={14} /> Add block
                    </Button>
                  </div>
                </Show>
              </div>
            </Section>
            </Show>

            <Show when={!md()}>
            <Section
              title="Table columns"
              hint="Which columns the transactions table has, in order, and their headings. Amount is signed; Debit and Credit split it into money out and money in."
            >
              <div class="flex flex-col gap-2">
                <For each={s.columns}>
                  {(c, i) => (
                    <ReorderRow
                      reorder={columnOrder}
                      index={i()}
                      count={s.columns.length}
                      what="column"
                      editable={editable}
                      onRemove={() => setS("columns", (list) => list.filter((_, j) => j !== i()))}
                    >
                      <div class="flex flex-col gap-1">
                        <div class="flex items-center gap-2">
                          <span class="w-32 shrink-0 text-sm" title={columnInfo(c.key)?.hint}>
                            {columnInfo(c.key)?.label ?? c.key}
                          </span>
                          <input
                            class={fieldClass}
                            value={c.label}
                            placeholder={columnInfo(c.key)?.label}
                            aria-label={`Heading for ${columnInfo(c.key)?.label ?? c.key}`}
                            disabled={!editable}
                            onInput={(e) => setS("columns", i(), "label", e.currentTarget.value)}
                          />
                        </div>
                        <Show when={c.key === "balance"}>
                          <span class="pl-[8.5rem] text-xs text-muted-foreground">
                            Prints only when the bank account has a starting balance and every row in the period is printed (not grouped by label).
                          </span>
                        </Show>
                      </div>
                    </ReorderRow>
                  )}
                </For>
                <Show when={editable && unusedColumns().length > 0}>
                  <label class="flex items-center gap-2">
                    <Plus size={14} class="text-muted-foreground" />
                    <select
                      class={cn(fieldClass, "w-auto")}
                      value=""
                      onChange={(e) => {
                        const key = e.currentTarget.value as ColumnKey;
                        e.currentTarget.value = "";
                        const info = columnInfo(key);
                        if (info) setS("columns", (list) => [...list, { key, label: info.label }]);
                      }}
                      aria-label="Add a column"
                    >
                      <option value="">Add a column…</option>
                      <For each={unusedColumns()}>{(c) => <option value={c.key}>{`${c.label}: ${c.hint}`}</option>}</For>
                    </select>
                  </label>
                </Show>
              </div>
              <div class="flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-border pt-3 text-sm">
                <span class="text-xs text-muted-foreground">Text size (pt)</span>
                <label class="flex items-center gap-1.5">
                  Headings
                  <NumberInput
                    value={s.text_styles.table_heading_size}
                    min={5}
                    max={48}
                    step={0.5}
                    label="Column headings' size (pt)"
                    disabled={!editable}
                    onChange={(v) => setS("text_styles", "table_heading_size", v)}
                  />
                </label>
                <label class="flex items-center gap-1.5">
                  Rows
                  <NumberInput
                    value={s.text_styles.table_rows_size}
                    min={5}
                    max={48}
                    step={0.5}
                    label="Table rows' size (pt)"
                    disabled={!editable}
                    onChange={(v) => setS("text_styles", "table_rows_size", v)}
                  />
                </label>
              </div>
              <Check
                label="Group rows by label"
                hint="A heading for each label, then its rows; a row with several labels prints under each (no Labels or Balance column then)"
                value={s.group_by_type}
                onChange={(v) => setS("group_by_type", v)}
              />
            </Section>

            <Section title="Colours" hint="The transactions table's colours. Off means none: no fill, no shading.">
              <div class="grid gap-4 sm:grid-cols-2">
                <ColorField
                  label="Heading row"
                  hint="Its text turns white or black, whichever reads better."
                  value={s.table_heading_color}
                  start="#1f3b57"
                  onChange={(v) => setS("table_heading_color", v)}
                />
                <ColorField
                  label="Shade every other row"
                  hint="A light colour reads best."
                  value={s.table_shading_color}
                  start="#f5f5f5"
                  onChange={(v) => setS("table_shading_color", v)}
                />
              </div>
              {/* What the table will look like. */}
              <div class="overflow-hidden rounded-md border border-border text-xs" aria-hidden="true">
                <div
                  class="flex gap-6 px-3 py-1.5 font-semibold"
                  style={{
                    background: normalizeColor(s.table_heading_color ?? "") ?? "transparent",
                    color: s.table_heading_color && normalizeColor(s.table_heading_color) ? contrastText(s.table_heading_color) : undefined,
                    "border-bottom": s.table_heading_color ? undefined : "1px solid var(--color-border)",
                  }}
                >
                  <span class="w-20">Date</span>
                  <span class="flex-1">Description</span>
                  <span>Amount</span>
                </div>
                <For each={["01 Oct 2026", "02 Oct 2026", "03 Oct 2026", "04 Oct 2026"]}>
                  {(d, i) => (
                    <div
                      class="flex gap-6 bg-white px-3 py-1 text-black"
                      style={{ background: i() % 2 === 1 ? (normalizeColor(s.table_shading_color ?? "") ?? "#ffffff") : "#ffffff" }}
                    >
                      <span class="w-20">{d}</span>
                      <span class="flex-1">CARD PURCHASE</span>
                      <span class="font-mono">−{(120 + i() * 35).toFixed(2)}</span>
                    </div>
                  )}
                </For>
              </div>
            </Section>

            <Section title="Table totals" hint="Totals rows in the transactions table, and what they're called. Labels can use variables.">
              <div class="flex flex-col gap-2">
                <div class="flex flex-wrap items-center gap-2">
                  <label class="flex w-56 shrink-0 items-center gap-2 text-sm">
                    <input
                      type="checkbox"
                      class="h-4 w-4"
                      checked={s.totals.table_row}
                      disabled={!editable}
                      onChange={(e) => setS("totals", "table_row", e.currentTarget.checked)}
                    />
                    Totals row at the end
                  </label>
                  <div class="min-w-48 flex-1">
                    <Show when={s.totals.table_row}>
                      <VarInput value={s.totals.table_row_label} onInput={(v) => setS("totals", "table_row_label", v)} label="Totals row label" />
                    </Show>
                  </div>
                </div>
                <div class="flex flex-wrap items-center gap-2">
                  <label class="flex w-56 shrink-0 items-center gap-2 text-sm">
                    <input
                      type="checkbox"
                      class="h-4 w-4"
                      checked={s.totals.subtotals}
                      disabled={!editable}
                      onChange={(e) => setS("totals", "subtotals", e.currentTarget.checked)}
                    />
                    Subtotal after each label
                  </label>
                  <div class="min-w-48 flex-1">
                    <Show when={s.totals.subtotals}>
                      <VarInput value={s.totals.subtotal_label} onInput={(v) => setS("totals", "subtotal_label", v)} label="Subtotal label" />
                    </Show>
                  </div>
                </div>
                <Show when={s.totals.subtotals && !s.group_by_type}>
                  <p class="text-xs text-muted-foreground">Subtotals print only when rows are grouped by label (Table columns).</p>
                </Show>
                <Show when={hasBalance()}>
                  <label class="flex flex-wrap items-center gap-2">
                    <span class="w-56 shrink-0 text-sm">Opening balance row</span>
                    <div class="min-w-48 flex-1">
                      <VarInput
                        value={s.totals.opening_row_label}
                        onInput={(v) => setS("totals", "opening_row_label", v)}
                        label="Opening balance row label"
                      />
                    </div>
                  </label>
                  <p class="text-xs text-muted-foreground">The table's first row, with the opening balance, when the Balance column prints.</p>
                </Show>
                <div class="border-t border-border pt-3">
                  <Check
                    label="Totals by label"
                    hint="A table of rows, money in, out and net for each label (a row counts under each of its labels), before the transactions"
                    value={s.show_summary}
                    onChange={(v) => setS("show_summary", v)}
                  />
                </div>
              </div>
            </Section>
            </Show>

            <Section title="Logo and letterhead">
              <label class="flex flex-col gap-1">
                <span class="text-xs text-muted-foreground">Logo (an image in Documents)</span>
                <Show when={canPick} fallback={<span class="text-sm">{logoName() ?? <span class="text-muted-foreground">None</span>}</span>}>
                  <PickOrUpload
                    accept=".png,.jpg,.jpeg,.gif,.svg,.webp,image/png,image/jpeg,image/gif,image/svg+xml,image/webp"
                    matches={IMAGE}
                    kind="an image (PNG, JPEG, GIF, SVG or WebP)"
                    maxMb={5}
                    onUploaded={(doc) => useUploaded(doc, "logo_document_id")}
                  >
                    <select
                      class={fieldClass}
                      value={selectValue(s.logo_document_id ?? "", images())}
                      onChange={(e) => setS("logo_document_id", e.currentTarget.value ? Number(e.currentTarget.value) : null)}
                    >
                      <option value="">No logo</option>
                      <For each={images() ?? []}>{(d) => <option value={d.id}>{place(d)}</option>}</For>
                    </select>
                  </PickOrUpload>
                  <Show when={docs.error}>
                    <span class="text-xs text-red-500">Couldn't list Documents.</span>
                  </Show>
                  <Show when={images()?.length === 0}>
                    <span class="text-xs text-muted-foreground">
                      {can(org, "write-docs") ? "No images in Documents yet: upload one." : "No images in Documents yet: ask someone who can add documents to upload one."}
                    </span>
                  </Show>
                </Show>
              </label>
              <Show when={s.logo_document_id !== null && md()}>
                <span class="text-xs text-muted-foreground">
                  It prints where the text has <code>::: logo</code>, e.g. <code>::: logo right</code> or <code>::: logo left 20</code> (20 mm high).
                </span>
              </Show>
              <Show when={s.logo_document_id !== null && !md()}>
                {/* Not a <label>: the "Keep its proportions" checkbox below has its own. */}
                <div class="flex flex-col gap-1">
                  <span class="text-xs text-muted-foreground">Logo position</span>
                  <select
                    class={fieldClass}
                    aria-label="Logo position"
                    value={selectValue(s.logo_position, logoPositions())}
                    disabled={!editable}
                    onChange={(e) => setS("logo_position", e.currentTarget.value as TemplateSettings["logo_position"])}
                  >
                    <For each={logoPositions()}>{(p) => <option value={p.name}>{p.label}</option>}</For>
                  </select>
                  <Show
                    when={s.logo_position === "stretch"}
                    fallback={<span class="text-xs text-muted-foreground">It keeps its shape: the same height wherever it goes.</span>}
                  >
                    <label class="mt-1 flex items-start gap-2 text-sm">
                      <input
                        type="checkbox"
                        class="mt-0.5 h-4 w-4"
                        checked={s.logo_keep_aspect}
                        disabled={!editable}
                        onChange={(e) => setS("logo_keep_aspect", e.currentTarget.checked)}
                      />
                      <span>
                        Keep its proportions
                        <span class="block text-xs text-muted-foreground">
                          {s.logo_keep_aspect
                            ? "Its height follows the page's width, so a squarer logo comes out tall."
                            : "Off: it's stretched to the page's width at the usual logo height."}
                        </span>
                      </span>
                    </label>
                  </Show>
                </div>
              </Show>

              <label class="flex flex-col gap-1">
                <span class="text-xs text-muted-foreground">Letterhead (a PDF in Documents, drawn behind the pages)</span>
                <Show when={canPick} fallback={<span class="text-sm">{letterheadName() ?? <span class="text-muted-foreground">None</span>}</span>}>
                  <PickOrUpload
                    accept=".pdf,application/pdf"
                    matches={PDF}
                    kind="a PDF"
                    maxMb={10}
                    onUploaded={(doc) => useUploaded(doc, "letterhead_document_id")}
                  >
                    <select
                      class={fieldClass}
                      value={selectValue(s.letterhead_document_id ?? "", pdfs())}
                      onChange={(e) => setS("letterhead_document_id", e.currentTarget.value ? Number(e.currentTarget.value) : null)}
                    >
                      <option value="">No letterhead</option>
                      <For each={pdfs() ?? []}>{(d) => <option value={d.id}>{place(d)}</option>}</For>
                    </select>
                  </PickOrUpload>
                  <Show when={pdfs()?.length === 0}>
                    <span class="text-xs text-muted-foreground">
                      {can(org, "write-docs") ? "No PDFs in Documents yet: upload your letterhead." : "No PDFs in Documents yet: ask someone who can add documents to upload it."}
                    </span>
                  </Show>
                </Show>
              </label>
              <Show when={s.letterhead_document_id !== null}>
                <span class="text-xs text-muted-foreground">
                  Its first page goes behind the statement's first page. Make it the same paper size, and set the margins so the statement
                  clears it.
                </span>
                <div class="flex flex-wrap gap-x-4 gap-y-1 text-sm">
                  <label class="flex items-center gap-2">
                    <input
                      type="radio"
                      name="letterhead-pages"
                      class="h-4 w-4"
                      checked={s.letterhead_every_page}
                      disabled={!editable}
                      onChange={() => setS("letterhead_every_page", true)}
                    />
                    Every page <span class="text-xs text-muted-foreground">(its 2nd page, if it has one, on the rest)</span>
                  </label>
                  <label class="flex items-center gap-2">
                    <input
                      type="radio"
                      name="letterhead-pages"
                      class="h-4 w-4"
                      checked={!s.letterhead_every_page}
                      disabled={!editable}
                      onChange={() => setS("letterhead_every_page", false)}
                    />
                    First page only
                  </label>
                </div>
              </Show>
            </Section>

            <Section title="Page and formats">
              <div class="grid gap-3 sm:grid-cols-[minmax(0,1.2fr)_minmax(0,1fr)_6rem]">
                <label class="flex flex-col gap-1">
                  <span class="text-xs text-muted-foreground">Font</span>
                  <select
                    class={cn(fieldClass, "h-8")}
                    value={selectValue(s.font, fonts())}
                    disabled={!editable}
                    title={fontAbout()}
                    onChange={(e) => setS("font", e.currentTarget.value)}
                  >
                    <For each={fonts()}>{(f) => <option value={f.name}>{f.name}</option>}</For>
                  </select>
                </label>
                <label class="flex flex-col gap-1">
                  <span class="flex items-baseline justify-between gap-2 text-xs text-muted-foreground">
                    Date format
                    <Show when={dateExample()} fallback={<span class="text-red-500">A [ has no closing ]</span>}>
                      {(example) => <span class="truncate text-foreground">{example()}</span>}
                    </Show>
                  </span>
                  <input
                    class={cn(fieldClass, "h-8 font-mono")}
                    value={s.date_format}
                    maxLength={40}
                    placeholder="e.g. DD MMM YYYY"
                    spellcheck={false}
                    title={dateHelp()}
                    disabled={!editable}
                    onInput={(e) => setS("date_format", e.currentTarget.value)}
                  />
                </label>
                <label class="flex flex-col gap-1">
                  <span class="text-xs text-muted-foreground">Currency</span>
                  <input
                    class={cn(fieldClass, "h-8")}
                    value={s.currency_symbol}
                    maxLength={8}
                    placeholder="e.g. R"
                    title="Printed before balances and totals"
                    disabled={!editable}
                    onInput={(e) => setS("currency_symbol", e.currentTarget.value)}
                  />
                </label>
              </div>
              <div class="flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-border pt-3 text-sm">
                <span class="text-xs text-muted-foreground">Margins (mm)</span>
                <For each={MARGINS}>
                  {(m) => (
                    <label class="flex items-center gap-1.5" title={m.hint}>
                      {m.label}
                      <NumberInput
                        value={s[m.key]}
                        min={5}
                        max={m.max}
                        step={1}
                        label={`${m.label} margin (mm)`}
                        disabled={!editable}
                        onChange={(v) => setS(m.key, v)}
                      />
                    </label>
                  )}
                </For>
              </div>
            </Section>
          </div>

          <aside class="flex flex-col gap-2 self-start lg:sticky lg:top-16 lg:max-h-[calc(100vh-5rem)] lg:overflow-y-auto">
            <Show when={md()}>
              <h2 class="text-sm font-semibold">Blocks</h2>
              <p class="text-xs text-muted-foreground">
                Click one to put it in the text on its own line. <code>::: columns</code>, <code>{"::: {.name}"}</code> and <code>::: footer</code> hold what
                follows, up to a line of <code>:::</code>.
              </p>
              <ul class="flex flex-col gap-1">
                <For each={markdownBlocks()}>
                  {(b) => (
                    <li>
                      <button
                        type="button"
                        disabled={!editable}
                        onMouseDown={(e) => e.preventDefault()}
                        onClick={() => insertBlock(b.name)}
                        title={b.label}
                        class="w-full rounded-md px-2 py-1 text-left hover:bg-accent disabled:cursor-default disabled:hover:bg-transparent"
                      >
                        <code class="text-xs">{b.name}</code>
                        <span class="block text-xs text-muted-foreground">{b.label}</span>
                      </button>
                    </li>
                  )}
                </For>
              </ul>
              <h2 class="mt-2 text-sm font-semibold">Styles</h2>
              <p class="text-xs text-muted-foreground">
                Click one to style what's in the text where the cursor is: selected words, selected lines, the line the cursor is on, or a new
                block on an empty line.
              </p>
              <div class="flex flex-wrap gap-1">
                <For each={styleNames()}>
                  {(name) => (
                    <button
                      type="button"
                      disabled={!editable}
                      onMouseDown={(e) => e.preventDefault()}
                      onClick={() => styleText(name)}
                      title={builtinStyles().find((b) => b.name === name)?.label}
                      class="rounded-md border border-border px-1.5 py-0.5 hover:bg-accent disabled:cursor-default disabled:hover:bg-transparent"
                    >
                      <code class="text-xs">{`{.${name}}`}</code>
                    </button>
                  )}
                </For>
              </div>
              <h2 class="mt-2 text-sm font-semibold">CSS properties</h2>
              <p class="text-xs text-muted-foreground">What the styles can use. Click one to put it in the styles where the cursor is.</p>
              <ul class="flex flex-col gap-1">
                <For each={styleProperties()}>
                  {(p) => (
                    <li>
                      <button
                        type="button"
                        disabled={!editable}
                        onMouseDown={(e) => e.preventDefault()}
                        onClick={() => insertProperty(p.name)}
                        class="w-full rounded-md px-2 py-1 text-left hover:bg-accent disabled:cursor-default disabled:hover:bg-transparent"
                      >
                        <code class="text-xs">{p.name}</code>
                        <span class="block text-xs text-muted-foreground">{p.label}</span>
                      </button>
                    </li>
                  )}
                </For>
              </ul>
              <h2 class="mt-2 text-sm font-semibold">Variables</h2>
            </Show>
            <Show when={!md()}>
              <h2 class="text-sm font-semibold">Variables</h2>
            </Show>
            <p class="text-xs text-muted-foreground">
              Click one to put it where the cursor is in a text field. Type <code>{"{{"}</code> for a brace.
            </p>
            <ul class="flex flex-col gap-1">
              <For each={variables()}>
                {(v) => (
                  <li>
                    <button
                      type="button"
                      disabled={!editable}
                      // Keep the text field's cursor: don't take focus on mousedown.
                      onMouseDown={(e) => e.preventDefault()}
                      onClick={() => insert(v.name)}
                      title={v.label}
                      class="w-full rounded-md px-2 py-1 text-left hover:bg-accent disabled:cursor-default disabled:hover:bg-transparent"
                    >
                      <code class="text-xs">{`{${v.name}}`}</code>
                      <span class="block text-xs text-muted-foreground">{v.label}</span>
                    </button>
                  </li>
                )}
              </For>
            </ul>
            <Show when={md()}>
              <For each={tableVariables()}>
                {(group) => (
                  <>
                    <h2 class="mt-2 text-sm font-semibold">{group.title}</h2>
                    <ul class="flex flex-col gap-1">
                      <For each={group.list}>
                        {(v) => (
                          <li>
                            <button
                              type="button"
                              disabled={!editable}
                              onMouseDown={(e) => e.preventDefault()}
                              onClick={() => insert(v.name)}
                              title={v.label}
                              class="w-full rounded-md px-2 py-1 text-left hover:bg-accent disabled:cursor-default disabled:hover:bg-transparent"
                            >
                              <code class="text-xs">{`{${v.name}}`}</code>
                              <span class="block text-xs text-muted-foreground">{v.label}</span>
                            </button>
                          </li>
                        )}
                      </For>
                    </ul>
                  </>
                )}
              </For>
            </Show>
          </aside>
        </div>
      </Show>
    </div>
  );
}

/** /portal/<org>/banking/templates/<id>. Viewing needs `read-statements`; changes `write-statements`. */
export function TemplateEditorPage() {
  const org = useOrg();
  const params = useParams({ from: "/portal/$org/banking/templates/$template" });
  return (
    <Allowed when={can(org, "read-statements")}>
      <EditorWithAccounts id={() => Number(params().template)} />
    </Allowed>
  );
}

function EditorWithAccounts(props: { id: () => number }) {
  const state = useStatementAccount();
  return (
    <Show when={props.id()} keyed>
      {(id) => <Editor id={id} state={state} />}
    </Show>
  );
}
