import { createEffect, createResource, createSignal, For, on, Show } from "solid-js";
import { Link, useNavigate } from "@tanstack/solid-router";
import Copy from "lucide-solid/icons/copy";
import Download from "lucide-solid/icons/download";
import Loader2 from "lucide-solid/icons/loader-circle";
import Pencil from "lucide-solid/icons/pencil";
import Plus from "lucide-solid/icons/plus";
import Trash from "lucide-solid/icons/trash";
import Upload from "lucide-solid/icons/upload";
import X from "lucide-solid/icons/x";
import { DeleteDialog } from "~/components/DeleteDialog";
import { Button } from "~/components/ui/button";
import { Input } from "~/components/ui/input";
import { can } from "~/lib/orgs";
import {
  createTemplate,
  deleteTemplate,
  fetchTemplates,
  formatDate,
  importTemplate,
  type Template,
  type TemplateKind,
  templateExportUrl,
} from "~/lib/statements";
import { cn, settled } from "~/lib/utils";
import { useOrg } from "~/routes/portal/org/OrgLayout";
import type { AccountState } from "~/routes/portal/org/StatementsShell";

const errorText = (e: unknown, fallback: string) => (e instanceof Error ? e.message : fallback);
const ICON_BUTTON =
  "flex h-8 w-8 items-center justify-center rounded-md text-muted-foreground hover:bg-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring";

/** The types of template, for the new template dialog and the list. */
const KINDS: { kind: TemplateKind; label: string; hint: string }[] = [
  { kind: "forms", label: "Forms", hint: "A title, blocks of fields and a footer, set up field by field" },
  { kind: "markdown", label: "Markdown", hint: "The whole statement written as Markdown, with variables, styles and blocks for the table and logo" },
];

/** A name for a new template or a copy. */
function NewTemplateDialog(props: {
  /** null = closed; "new" = a new one; a template = a copy of it. */
  from: Template | "new" | null;
  onCreated: (id: number) => void;
  onClose: () => void;
}) {
  const org = useOrg();
  let dialog!: HTMLDialogElement;
  const [name, setName] = createSignal("");
  const [kind, setKind] = createSignal<TemplateKind>("forms");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  createEffect(
    on(
      () => props.from,
      (from) => {
        setError(null);
        setName(from && from !== "new" ? `${from.name} (copy)` : "");
        setKind("forms");
        if (from) dialog.showModal();
        else if (dialog.open) dialog.close();
      },
    ),
  );
  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    if (!name().trim() || busy()) return;
    setBusy(true);
    setError(null);
    try {
      const from = props.from;
      const t = await createTemplate(org.slug, from === "new" ? { name: name(), kind: kind() } : { name: name(), copy_of: from!.id });
      props.onCreated(t.id);
    } catch (err) {
      setError(errorText(err, "Couldn't create the template."));
    } finally {
      setBusy(false);
    }
  };
  return (
    <dialog
      ref={dialog}
      onClose={() => props.from && props.onClose()}
      class="m-auto w-[calc(100%-2rem)] max-w-md rounded-2xl border border-border bg-background p-0 text-foreground shadow-2xl backdrop:bg-black/60 backdrop:backdrop-blur-sm"
      aria-labelledby="new-template-title"
    >
      <form onSubmit={(e) => void submit(e)} class="flex flex-col gap-4 p-6">
        <div class="flex items-start justify-between gap-4">
          <h2 id="new-template-title" class="text-lg font-semibold tracking-tight">
            {props.from === "new" ? "New template" : `Copy ${props.from ? (props.from as Template).name : ""}`}
          </h2>
          <button
            type="button"
            onClick={() => dialog.close()}
            class="flex h-8 w-8 shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-accent-foreground"
            aria-label="Close"
          >
            <X size={18} />
          </button>
        </div>
        <label class="flex flex-col gap-1.5 text-sm">
          <span class="text-muted-foreground">Name</span>
          <Input value={name()} onInput={(e) => setName(e.currentTarget.value)} maxLength={100} required placeholder="e.g. Bank style" />
        </label>
        <Show when={props.from === "new"}>
          <fieldset class="flex flex-col gap-2 text-sm">
            <legend class="mb-1.5 text-muted-foreground">Type</legend>
            <For each={KINDS}>
              {(k) => (
                <label class="flex items-start gap-2">
                  <input type="radio" name="template-kind" class="mt-0.5 h-4 w-4" checked={kind() === k.kind} onChange={() => setKind(k.kind)} />
                  <span>
                    {k.label}
                    <span class="block text-xs text-muted-foreground">{k.hint}</span>
                  </span>
                </label>
              )}
            </For>
          </fieldset>
        </Show>
        <Show when={error()}>
          <p role="alert" class="text-sm text-red-500">{error()}</p>
        </Show>
        <div class="flex justify-end gap-2">
          <Button type="button" variant="ghost" onClick={() => dialog.close()} disabled={busy()}>
            Cancel
          </Button>
          <Button type="submit" disabled={busy() || !name().trim()}>
            <Show when={busy()}>
              <Loader2 size={16} class="animate-spin" />
            </Show>
            Create
          </Button>
        </div>
      </form>
    </dialog>
  );
}

/** The org's statement templates: create, copy, delete; each opens in the template editor. */
export function TemplatesSection(props: { state: AccountState }) {
  const org = useOrg();
  const editable = can(org, "write-statements");
  const navigate = useNavigate();
  const [list, { refetch }] = createResource(() => org.slug, fetchTemplates);
  const open = (id: number) => void navigate({ to: "/portal/$org/banking/templates/$template", params: { org: org.slug, template: String(id) } });
  const [creating, setCreating] = createSignal<Template | "new" | null>(null);
  const [deleting, setDeleting] = createSignal<Template | null>(null);
  const templates = () => settled(list)?.templates ?? [];
  // Importing a template file: it opens in the editor once it's in.
  const [importing, setImporting] = createSignal(false);
  const [importError, setImportError] = createSignal<string | null>(null);
  // An import that left out its logo or letterhead: say so here rather than opening it.
  const [partial, setPartial] = createSignal<{ id: number; name: string; skipped: string[] } | null>(null);
  let importInput!: HTMLInputElement;
  const importFile = async (file: File | undefined) => {
    importInput.value = "";
    if (!file) return;
    setImporting(true);
    setImportError(null);
    setPartial(null);
    try {
      const t = await importTemplate(org.slug, await file.text());
      if (t.skipped.length === 0) {
        open(t.id);
      } else {
        setPartial({ id: t.id, name: t.name, skipped: t.skipped });
        void refetch();
      }
    } catch (e) {
      setImportError(errorText(e, "Couldn't import the template."));
    } finally {
      setImporting(false);
    }
  };

  return (
    <section id="templates" class="flex scroll-mt-6 flex-col gap-4">
      <div class="flex flex-wrap items-end justify-between gap-3">
        <div>
        <h2 class="text-lg font-semibold tracking-tight">Statement templates</h2>
        <p class="mt-1 max-w-2xl text-sm text-muted-foreground">
          How statements print as PDF. Templates belong to the organisation: print any bank account with any of them, picking one when you
          print from the Statement grid. Each bank account remembers the last one used.
        </p>
        </div>
        <Show when={editable}>
          <div class="flex gap-2">
            <input
              ref={importInput}
              type="file"
              accept=".json,application/json"
              class="hidden"
              onChange={(e) => void importFile(e.currentTarget.files?.[0])}
            />
            <Button
              size="sm"
              variant="outline"
              disabled={importing()}
              onClick={() => importInput.click()}
              title="A template exported from here or another organisation; its logo and letterhead go into Documents / Branding"
            >
              <Show when={importing()} fallback={<Upload size={16} />}>
                <Loader2 size={16} class="animate-spin" />
              </Show>
              Import…
            </Button>
            <Button size="sm" onClick={() => setCreating("new")}>
              <Plus size={16} /> New template
            </Button>
          </div>
        </Show>
      </div>

      <Show when={importError()}>
        <p role="alert" class="text-sm text-red-500">{importError()}</p>
      </Show>
      <Show when={partial()}>
        {(p) => (
          <p role="status" class="rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-sm">
            Imported{" "}
            <Link
              to="/portal/$org/banking/templates/$template"
              params={{ org: org.slug, template: String(p().id) }}
              class="font-medium underline underline-offset-2"
            >
              {p().name}
            </Link>{" "}
            without {p().skipped.join(" or ")}. Pick one in the template if you want it.
          </p>
        )}
      </Show>
      <Show when={list.error}>
        <p class="text-sm text-red-500">{errorText(list.error, "Couldn't load the templates.")}</p>
      </Show>

      <div class="overflow-x-auto rounded-xl border border-border">
        <table class="w-full min-w-[36rem] text-sm">
          <thead class="border-b border-border bg-secondary/30 text-left text-xs text-muted-foreground">
            <tr>
              <th class="px-4 py-2.5 font-medium">Name</th>
              <th class="px-4 py-2.5 font-medium">Type</th>
              <th class="px-4 py-2.5 font-medium">Changed</th>
              <th class="w-40 px-2 py-2.5">
                <span class="sr-only">Actions</span>
              </th>
            </tr>
          </thead>
          <tbody>
            <For each={templates()}>
              {(t) => (
                <tr class="border-b border-border last:border-0 hover:bg-accent/30">
                  <td class="px-4 py-2.5">
                    <Link
                      to="/portal/$org/banking/templates/$template"
                      params={{ org: org.slug, template: String(t.id) }}
                      class="font-medium underline-offset-2 hover:underline"
                    >
                      {t.name}
                    </Link>
                  </td>
                  <td class="px-4 py-2.5 text-muted-foreground">{KINDS.find((k) => k.kind === t.kind)?.label ?? "Forms"}</td>
                  <td class="px-4 py-2.5 text-muted-foreground">{formatDate(t.updated_at)}</td>
                  <td class="px-2 py-1.5">
                    <div class="flex justify-end gap-1">
                      <button
                        type="button"
                        class={cn(ICON_BUTTON, "hover:text-accent-foreground")}
                        onClick={() => open(t.id)}
                        aria-label={`${editable ? "Edit" : "View"} ${t.name}`}
                        title={editable ? "Edit" : "View"}
                      >
                        <Pencil size={14} />
                      </button>
                      <a
                        class={cn(ICON_BUTTON, "hover:text-accent-foreground")}
                        href={templateExportUrl(org.slug, t.id)}
                        download=""
                        aria-label={`Export ${t.name}`}
                        title="Export to a file (its logo and letterhead in it)"
                      >
                        <Download size={14} />
                      </a>
                      <Show when={editable}>
                        <button
                          type="button"
                          class={cn(ICON_BUTTON, "hover:text-accent-foreground")}
                          onClick={() => setCreating(t)}
                          aria-label={`Copy ${t.name}`}
                          title="Copy"
                        >
                          <Copy size={14} />
                        </button>
                        <button
                          type="button"
                          class={cn(ICON_BUTTON, "hover:text-red-500")}
                          onClick={() => setDeleting(t)}
                          aria-label={`Delete ${t.name}`}
                          title="Delete"
                        >
                          <Trash size={14} />
                        </button>
                      </Show>
                    </div>
                  </td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </div>

      <NewTemplateDialog
        from={creating()}
        onCreated={(id) => {
          setCreating(null);
          open(id);
        }}
        onClose={() => setCreating(null)}
      />

      <DeleteDialog
        open={deleting() !== null}
        title={`Delete ${deleting()?.name ?? "template"}?`}
        note={<>Statements already printed with it aren't affected. If it's the last template, a new "Standard" one takes its place.</>}
        load={async () => {
          const id = deleting()!.id;
          const count = (settled(props.state.accounts) ?? []).filter((a) => a.last_template_id === id).length;
          return {
            blocked: false,
            effects: count ? [{ table: "statement_accounts", label: "bank accounts that last printed with it", action: "unlink" as const, count }] : [],
          };
        }}
        onConfirm={async () => {
          await deleteTemplate(org.slug, deleting()!.id);
          setDeleting(null);
          void refetch();
          props.state.reload();
        }}
        onClose={() => setDeleting(null)}
      />
    </section>
  );
}
