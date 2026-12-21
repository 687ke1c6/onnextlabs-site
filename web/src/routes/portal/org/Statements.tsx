import { createEffect, createMemo, createResource, createSignal, For, Match, on, Show, Switch } from "solid-js";
import { Link, useNavigate } from "@tanstack/solid-router";
import CircleCheck from "lucide-solid/icons/circle-check";
import FileSpreadsheet from "lucide-solid/icons/file-spreadsheet";
import FolderOpen from "lucide-solid/icons/folder-open";
import Info from "lucide-solid/icons/info";
import Loader2 from "lucide-solid/icons/loader-circle";
import TriangleAlert from "lucide-solid/icons/triangle-exclamation-point";
import UploadCloud from "lucide-solid/icons/cloud-upload";
import X from "lucide-solid/icons/x";
import type { ColumnDef } from "@tanstack/solid-table";
import { DataGrid, distinct, type GridColumnMeta, pickFilter } from "~/components/DataGrid";
import { Button } from "~/components/ui/button";
import { can } from "~/lib/orgs";
import {
  fetchFormats,
  fetchUploads,
  formatAmount,
  formatDate,
  formatPeriod,
  createLabel,
  fetchLabels,
  type Account,
  type IdCheck,
  type Preview,
  previewStatement,
  saveStatement,
  type UploadSummary,
  updateAccount,
} from "~/lib/statements";
import { cn, settled } from "~/lib/utils";
import { Allowed } from "~/routes/portal/Layout";
import { Coverage } from "~/routes/portal/org/Coverage";
import { ExclusionsSection } from "~/routes/portal/org/Exclusions";
import { useOrg } from "~/routes/portal/org/OrgLayout";
import { Fact, TransactionsTable } from "~/routes/portal/org/StatementParts";
import { type AccountState, StatementsShell } from "~/routes/portal/org/StatementsShell";

const errorText = (e: unknown, fallback: string) => (e instanceof Error ? e.message : fallback);

/** Drop a statement, see what it holds, then save it (optionally with a copy in Documents). */
/**
 * How the account number the statement states compares with the account it's going into.
 * A mismatch doesn't stop the save; it's there to catch the wrong account being selected.
 * When the account has no identifier yet, the stated number can be given to it.
 */
function AccountCheckBanner(props: {
  preview: Preview;
  onSwitch: (id: number) => void;
  onSetIdentifier: (identifier: string) => Promise<void>;
}) {
  const p = () => props.preview;
  const stated = () => p().account_number ?? "";
  const [setting, setSetting] = createSignal(false);
  const [setError, setSetError] = createSignal<string | null>(null);
  const setIdentifier = async () => {
    setSetError(null);
    setSetting(true);
    try {
      await props.onSetIdentifier(stated());
    } catch (e) {
      setSetError(errorText(e, "Couldn't save the bank account."));
    } finally {
      setSetting(false);
    }
  };
  return (
    <Switch>
      <Match when={p().account_check === "match"}>
        <p class="mt-4 flex items-start gap-2 rounded-lg bg-emerald-500/10 p-3 text-sm">
          <CircleCheck size={16} class="mt-0.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
          <span>
            The statement is for account <span class="font-mono">{stated()}</span>, which matches{" "}
            <span class="font-medium">{p().account.name}</span>.
          </span>
        </p>
      </Match>
      <Match when={p().account_check === "mismatch"}>
        <div class="mt-4 flex items-start gap-2 rounded-lg border border-amber-500/40 bg-amber-500/10 p-3 text-sm">
          <TriangleAlert size={16} class="mt-0.5 shrink-0 text-amber-600 dark:text-amber-400" />
          <div class="flex-1">
            <p>
              The statement is for account <span class="font-mono font-medium">{stated()}</span>, but{" "}
              <span class="font-medium">{p().account.name}</span>'s identifier is{" "}
              <span class="font-mono font-medium">{p().account.identifier}</span>.
            </p>
            <Show
              when={p().suggested_account}
              fallback={<p class="mt-1 text-muted-foreground">You can still save it here; check it's the right bank account first.</p>}
            >
              {(other) => (
                <div class="mt-2 flex flex-wrap items-center gap-2">
                  <span class="text-muted-foreground">
                    <span class="font-medium text-foreground">{other().name}</span> has that identifier.
                  </span>
                  <Button size="sm" variant="outline" class="h-7" onClick={() => props.onSwitch(other().id)}>
                    Switch to {other().name}
                  </Button>
                </div>
              )}
            </Show>
          </div>
        </div>
      </Match>
      <Match when={p().account_check === "no_identifier"}>
        <div class="mt-4 flex items-start gap-2 rounded-lg bg-secondary/30 p-3 text-sm text-muted-foreground">
          <Info size={16} class="mt-0.5 shrink-0" />
          <div class="flex-1">
            <p>
              The statement is for account <span class="font-mono text-foreground">{stated()}</span>.{" "}
              <span class="font-medium text-foreground">{p().account.name}</span> has no identifier, so it can't be checked.
            </p>
            <Show
              when={p().suggested_account}
              fallback={
                <div class="mt-2 flex flex-wrap items-center gap-2">
                  <Button size="sm" variant="outline" class="h-7" disabled={setting()} onClick={() => void setIdentifier()}>
                    <Show when={setting()}>
                      <Loader2 size={14} class="animate-spin" />
                    </Show>
                    Set {p().account.name}'s identifier to <span class="font-mono">{stated()}</span>
                  </Button>
                  <span>so later statements are checked against it.</span>
                </div>
              }
            >
              {(other) => (
                <div class="mt-2 flex flex-wrap items-center gap-2">
                  <span>
                    <span class="font-medium text-foreground">{other().name}</span> has that identifier.
                  </span>
                  <Button size="sm" variant="outline" class="h-7" onClick={() => props.onSwitch(other().id)}>
                    Switch to {other().name}
                  </Button>
                </div>
              )}
            </Show>
            <Show when={setError()}>{(msg) => <p class="mt-1 text-destructive">{msg()}</p>}</Show>
          </div>
        </div>
      </Match>
      <Match when={p().account_check === "not_stated"}>
        <p class="mt-4 flex items-start gap-2 rounded-lg bg-secondary/30 p-3 text-sm text-muted-foreground">
          <Info size={16} class="mt-0.5 shrink-0" />
          <span>This statement doesn't state an account number, so it can't be checked against the bank account.</span>
        </p>
      </Match>
    </Switch>
  );
}

/**
 * A Google Sheet export states its rows' ids. Rows get new ids computed from them either way; the
 * stated ones are checked to show the import read the sheet as it was written.
 */
function IdCheckBanner(props: { check: IdCheck; newLabels: string[] }) {
  const c = () => props.check;
  const matched = () => c().current + c().n8n_matched + c().n8n_reformatted;
  const total = () => matched() + c().mismatched.length;
  const lines = (ls: number[]) => (ls.length > 12 ? `${ls.slice(0, 12).join(", ")} and ${ls.length - 12} more` : ls.join(", "));
  return (
    <div
      class={cn(
        "mt-4 flex items-start gap-2 rounded-lg p-3 text-sm",
        c().mismatched.length ? "border border-amber-500/40 bg-amber-500/10" : "bg-secondary/30 text-muted-foreground",
      )}
    >
      <Show when={c().mismatched.length} fallback={<CircleCheck size={16} class="mt-0.5 shrink-0 text-emerald-600 dark:text-emerald-400" />}>
        <TriangleAlert size={16} class="mt-0.5 shrink-0 text-amber-600 dark:text-amber-400" />
      </Show>
      <div class="flex-1 space-y-1">
        <p>
          {matched()} of {total()} ids in the sheet match their rows
          <Show when={c().n8n_matched + c().n8n_reformatted > 0}>
            {" "}
            ({c().n8n_matched + c().n8n_reformatted} old n8n ids
            <Show when={c().n8n_reformatted > 0}>, {c().n8n_reformatted} of them once the amount is written as it was hashed</Show>)
          </Show>
          . Every row gets a new id computed from it.
        </p>
        <Show when={c().mismatched.length}>
          <p>
            {c().mismatched.length} {c().mismatched.length === 1 ? "row was" : "rows were"} edited after its id was made (lines{" "}
            {lines(c().mismatched.map((m) => m.line))}); saved as the sheet has them now.
          </p>
        </Show>
        <Show when={c().no_id.length}>
          <p>
            {c().no_id.length} {c().no_id.length === 1 ? "row was" : "rows were"} added to the sheet by hand (no id; lines {lines(c().no_id)}). They're
            imported as they are, and can be deleted later.
          </p>
        </Show>
        <p class="text-muted-foreground">
          Labels from the sheet are added to the rows' labels
          <Show when={props.newLabels.length}>, and {props.newLabels.join(", ")} will be added to the labels list</Show>.
        </p>
      </div>
    </div>
  );
}

function UploadPanel(props: {
  account: () => Account;
  onSaved: (accountId: number) => void;
  onSwitch: (id: number) => void;
  /** The account itself changed (e.g. its identifier was set from the preview). */
  onAccountChanged: () => void;
  /** The account's saved statements, for the coverage timeline. */
  uploads: () => AccountUploads | undefined;
  /** Changes when the exclusions are saved: an open statement is previewed again. */
  exclusionsVersion: () => number;
}) {
  const org = useOrg();
  const navigate = useNavigate();
  let fileInput!: HTMLInputElement;

  const [file, setFile] = createSignal<File | null>(null);
  const [preview, setPreview] = createSignal<Preview | null>(null);
  // Labels chosen in the preview, by row id: those rows are saved with exactly these labels.
  const [picks, setPicks] = createSignal<Record<number, string[]>>({});
  const [labelList, { mutate: setLabelList }] = createResource(() => org.slug, fetchLabels);
  const [formats] = createResource(fetchFormats);
  // The list's labels and the file's new ones (they join the list when it's saved).
  const labelNames = () => {
    const names = (settled(labelList) ?? []).map((l) => l.name);
    for (const l of preview()?.new_labels ?? []) if (!names.some((n) => n.toLowerCase() === l.toLowerCase())) names.push(l);
    return names;
  };
  const addLabel = async (name: string) => {
    setLabelList(await createLabel(org.slug, name));
  };
  // The preview's rows with the picks applied, as they'll be saved.
  const shownRows = createMemo(() => {
    const p = preview();
    if (!p) return [];
    const chosen = picks();
    return p.transactions.map((t) =>
      t.txn_id in chosen ? { ...t, labels: chosen[t.txn_id] } : t,
    );
  });
  const [busy, setBusy] = createSignal<"reading" | "saving" | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [dragging, setDragging] = createSignal(false);

  const reset = () => {
    setFile(null);
    setPreview(null);
    setPicks({});
    setError(null);
    if (fileInput) fileInput.value = "";
  };

  const read = async (f: File) => {
    setError(null);
    setPreview(null);
    setFile(f);
    setBusy("reading");
    try {
      const p = await previewStatement(org.slug, f, props.account().id);
      setPicks({});
      setPreview(p);
    } catch (e) {
      setError(errorText(e, "Couldn't read that statement."));
      setFile(null);
    } finally {
      setBusy(null);
    }
  };
  const pick = async (files: FileList | null | undefined) => {
    const f = files?.[0];
    if (f) await read(f);
  };
  // A different account picked (in the header, or "Switch to…") with a statement open: preview
  // it again for that account (its rules, stored rows and identifier check).
  createEffect(
    on(
      () => props.account().id,
      () => {
        const f = file();
        if (f && preview()) void read(f);
      },
      { defer: true },
    ),
  );

  // Exclusions saved with a statement open: preview it again, to leave out what they now match.
  createEffect(
    on(
      props.exclusionsVersion,
      () => {
        const f = file();
        if (f && preview()) void read(f);
      },
      { defer: true },
    ),
  );

  // Give the account the identifier the statement states, then check the statement again.
  const setIdentifier = async (identifier: string) => {
    const a = props.account();
    await updateAccount(org.slug, a.id, a.name, identifier);
    props.onAccountChanged();
    const f = file();
    if (f) await read(f);
  };

  const save = async () => {
    const f = file();
    if (!f || busy()) return;
    setError(null);
    setBusy("saving");
    try {
      const saved = await saveStatement(org.slug, f, props.account().id, picks());
      props.onSaved(saved.account_id);
      void navigate({ to: "/portal/$org/statements/$upload", params: { org: org.slug, upload: String(saved.id) } });
    } catch (e) {
      setError(errorText(e, "Couldn't save the statement."));
    } finally {
      setBusy(null);
    }
  };

  return (
    <section class="mt-6">
      <Show
        when={preview()}
        fallback={
          <>
            <button
              type="button"
              onClick={() => fileInput.click()}
              onDragEnter={(e) => {
                e.preventDefault();
                setDragging(true);
              }}
              onDragOver={(e) => {
                e.preventDefault();
                if (e.dataTransfer) e.dataTransfer.dropEffect = "copy";
              }}
              onDragLeave={(e) => {
                if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDragging(false);
              }}
              onDrop={(e) => {
                e.preventDefault();
                setDragging(false);
                void pick(e.dataTransfer?.files);
              }}
              disabled={!!busy()}
              class={cn(
                "flex w-full flex-col items-center justify-center gap-2 rounded-xl border-2 border-dashed px-4 py-10 text-center transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                dragging() ? "border-ring bg-accent/60" : "border-border hover:bg-accent/40",
              )}
            >
              <Show
                when={busy() === "reading"}
                fallback={
                  <>
                    <UploadCloud size={28} class="text-muted-foreground" />
                    <span class="text-sm font-medium">Drop a bank statement here, or click to choose</span>
                    <span class="text-xs text-muted-foreground">CSV or PDF. Nothing is saved until you confirm.</span>
                    <Show when={settled(formats)}>
                      {(list) => (
                        <span class="mt-1 flex flex-wrap justify-center gap-1.5">
                          <For each={list()}>
                            {(f) => (
                              <span class="rounded-full border border-border bg-background px-2 py-0.5 text-[11px] text-muted-foreground" title={f.id}>
                                {f.name}
                              </span>
                            )}
                          </For>
                        </span>
                      )}
                    </Show>
                  </>
                }
              >
                <Loader2 size={28} class="animate-spin text-muted-foreground" />
                <span class="text-sm font-medium">Reading {file()?.name}…</span>
              </Show>
            </button>
            <input
              ref={fileInput}
              type="file"
              accept=".csv,text/csv,.pdf,application/pdf"
              class="hidden"
              onChange={(e) => void pick(e.currentTarget.files)}
            />
          </>
        }
      >
        {(p) => (
          <div class="rounded-xl border border-border p-5">
            <div class="flex items-start justify-between gap-4">
              <div class="flex min-w-0 items-center gap-3">
                <FileSpreadsheet size={20} class="shrink-0 text-muted-foreground" />
                <div class="min-w-0">
                  <h2 class="truncate text-base font-medium">{p().filename}</h2>
                  <p class="text-xs text-muted-foreground">Review it, then save.</p>
                </div>
              </div>
              <button
                type="button"
                onClick={reset}
                disabled={!!busy()}
                class="flex h-8 w-8 shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-accent-foreground disabled:opacity-50"
                aria-label="Discard this statement"
                title="Discard"
              >
                <X size={18} />
              </button>
            </div>

            <dl class="mt-4 grid grid-cols-2 gap-4 sm:grid-cols-4">
              <Fact label="Format" value={p().format_name} />
              <Fact label="Account in the file" value={p().account_number ?? "Not stated"} />
              <Fact label="Period" value={formatPeriod(p().first_date, p().last_date)} />
              <Fact label="Rows" value={`${p().rows} (${shownRows().filter((t) => t.labels.length).length} labelled)`} />
            </dl>
            <Show when={props.uploads()?.account === p().account.id ? props.uploads() : undefined}>
              {(saved) => (
                <div class="mt-4 rounded-lg border border-border p-3">
                  <p class="mb-2 text-xs font-medium">Where it lands in {p().account.name}</p>
                  <Coverage
                    uploads={saved().list}
                    pending={{ label: p().filename, first_date: p().first_date, last_date: p().last_date }}
                  />
                </div>
              )}
            </Show>
            <AccountCheckBanner preview={p()} onSwitch={props.onSwitch} onSetIdentifier={setIdentifier} />
            <Show when={p().id_check}>{(check) => <IdCheckBanner check={check()} newLabels={p().new_labels} />}</Show>
            <p class="mt-3 text-sm text-muted-foreground">
              {p().new} new {p().new === 1 ? "row" : "rows"}
              <Show when={p().existing > 0}>
                {", "}
                {p().existing} already saved (they'll be updated, never duplicated)
              </Show>
              .
            </p>

            <Show when={p().excluded.length > 0}>
              <details class="mt-3 rounded-lg border border-border p-3 text-sm">
                <summary class="cursor-pointer text-muted-foreground">
                  <span class="font-medium text-foreground">
                    {p().excluded.length} {p().excluded.length === 1 ? "line" : "lines"} left out
                  </span>{" "}
                  by {p().account.name}'s upload exclusions: {p().excluded.length === 1 ? "it isn't" : "they aren't"} saved.
                </summary>
                <ul class="mt-2 flex flex-col gap-1">
                  <For each={p().excluded}>
                    {(t) => (
                      <li class="flex items-baseline gap-3 text-muted-foreground">
                        <span class="w-24 shrink-0 whitespace-nowrap">{formatDate(t.date)}</span>
                        <span class="min-w-0 flex-1 whitespace-pre-wrap break-words line-through decoration-muted-foreground/50">{t.description}</span>
                        <span class="shrink-0 whitespace-nowrap font-mono tabular-nums">{formatAmount(t.amount_cents)}</span>
                        <Show when={t.stored}>
                          <span class="shrink-0 text-xs text-amber-600 dark:text-amber-400" title="Saved before the exclusion existed: it stays until deleted. Use ▶ on the exclusion below to see and delete saved rows it matches.">
                            saved earlier
                          </span>
                        </Show>
                      </li>
                    )}
                  </For>
                </ul>
              </details>
            </Show>

            <p class="mt-3 text-xs text-muted-foreground">
              Change any row's labels below before saving. Rules only ever add labels, so later saves won't take these off.
            </p>
            <div class="mt-2 max-h-[28rem] overflow-y-auto">
              <TransactionsTable
                rows={shownRows()}
                showStored
                labels={labelNames()}
                onLabels={(t, labels) => setPicks((all) => ({ ...all, [t.txn_id]: labels }))}
                onCreateLabel={addLabel}
              />
            </div>

            {/* The file is always kept in Documents (privately), so every row can be traced back to it. */}
            <p class="mt-5 flex items-start gap-2 rounded-lg bg-secondary/20 p-3 text-sm text-muted-foreground">
              <FolderOpen size={16} class="mt-0.5 shrink-0" />
              <Show
                when={p().existing_document}
                fallback={
                  <span>
                    A copy of the file is saved to{" "}
                    <span class="font-medium text-foreground">Documents / {p().documents_folder.split("/").join(" / ")}</span>, visible to
                    members who can read documents.
                  </span>
                }
              >
                {(doc) => (
                  <span>
                    This file is already in Documents (
                    <span class="font-medium text-foreground">
                      {[...(doc().folder ? doc().folder.split("/") : []), doc().filename].join(" / ")}
                    </span>
                    ), so the statement will point to it rather than saving another copy.
                  </span>
                )}
              </Show>
            </p>

            <div class="mt-5 flex flex-wrap items-center justify-end gap-2">
              <Button variant="ghost" onClick={reset} disabled={!!busy()}>
                Discard
              </Button>
              <Button onClick={save} disabled={!!busy() || p().rows === 0} title={p().rows === 0 ? "Every line is excluded: nothing to save" : undefined}>
                <Show when={busy() === "saving"}>
                  <Loader2 size={16} class="animate-spin" />
                </Show>
                {p().account_check === "mismatch" ? `Save to ${p().account.name} anyway` : `Save to ${p().account.name}`}
              </Button>
            </div>
          </div>
        )}
      </Show>
      <Show when={error()}>
        <p role="alert" class="mt-3 text-sm text-red-500">{error()}</p>
      </Show>
    </section>
  );
}

type UploadMeta = GridColumnMeta<UploadSummary>;

function UploadLink(props: { upload: UploadSummary }) {
  const org = useOrg();
  return (
    <Link
      to="/portal/$org/statements/$upload"
      params={{ org: org.slug, upload: String(props.upload.id) }}
      class="block max-w-[18rem] truncate font-medium underline-offset-2 hover:underline focus-visible:outline-none focus-visible:underline"
      title={props.upload.filename}
    >
      {props.upload.filename}
    </Link>
  );
}

const uploadColumns: ColumnDef<UploadSummary, any>[] = [
  {
    accessorKey: "filename",
    header: "File",
    cell: (c) => <UploadLink upload={c.row.original} />,
    enableHiding: false,
  },
  {
    id: "period",
    accessorFn: (u) => u.first_date ?? "",
    header: "Period",
    cell: (c) => (
      <span class="whitespace-nowrap text-muted-foreground">{formatPeriod(c.row.original.first_date, c.row.original.last_date)}</span>
    ),
    meta: { width: "w-56" } satisfies UploadMeta,
  },
  {
    id: "format",
    accessorFn: (u) => u.format_name,
    header: "Format",
    cell: (c) => (
      <span class="whitespace-nowrap text-muted-foreground" title={c.row.original.format}>
        {c.row.original.format_name}
      </span>
    ),
    filterFn: pickFilter,
    meta: { width: "w-64", pick: { options: (rows) => distinct(rows, (u) => u.format_name) } } satisfies UploadMeta,
  },
  {
    accessorKey: "rows_parsed",
    header: "Rows",
    cell: (c) => <span class="tabular-nums">{c.getValue<number>()}</span>,
    meta: { width: "w-20", align: "right" } satisfies UploadMeta,
  },
  {
    accessorKey: "rows_new",
    header: "New",
    cell: (c) => <span class="tabular-nums text-muted-foreground">{c.getValue<number>()}</span>,
    meta: { width: "w-20", align: "right", label: "New rows" } satisfies UploadMeta,
  },
  {
    accessorKey: "rows_updated",
    header: "Updated",
    cell: (c) => <span class="tabular-nums text-muted-foreground">{c.getValue<number>()}</span>,
    meta: { width: "w-24", align: "right", label: "Already saved rows" } satisfies UploadMeta,
  },
  {
    id: "uploaded_by",
    accessorFn: (u) => u.uploaded_by ?? "",
    header: "Saved by",
    cell: (c) => <span class="truncate text-muted-foreground">{c.row.original.uploaded_by ?? "—"}</span>,
    filterFn: pickFilter,
    meta: {
      width: "w-40",
      pick: { options: (rows) => distinct(rows, (u) => u.uploaded_by), emptyLabel: "Unknown" },
    } satisfies UploadMeta,
  },
  {
    accessorKey: "uploaded_at",
    header: "Saved",
    cell: (c) => <span class="whitespace-nowrap text-muted-foreground">{formatDate(c.getValue<string>())}</span>,
    meta: { width: "w-32" } satisfies UploadMeta,
  },
];

type AccountUploads = { account: number; list: UploadSummary[] };

/** The picked account's saved statements (undefined while loading or for another account). */
function useAccountUploads(acct: AccountState) {
  const org = useOrg();
  // Each result carries its account, so one account's statements never show under another.
  const [uploads] = createResource(
    () => {
      const a = acct.account();
      return a ? { account: a.id } : undefined;
    },
    async ({ account }): Promise<AccountUploads> => ({ account, list: await fetchUploads(org.slug, account) }),
  );
  const current = () => {
    const data = settled(uploads);
    const a = acct.account();
    return data && a && data.account === a.id ? data : undefined;
  };
  return { current, error: () => uploads.error ?? acct.accounts.error };
}

function UploadsList(props: { uploads: ReturnType<typeof useAccountUploads> }) {
  const org = useOrg();
  const navigate = useNavigate();
  const current = props.uploads.current;
  const error = props.uploads.error;

  return (
    <section class="mt-8 flex min-h-0 flex-1 flex-col">
      <h2 class="mb-3 text-sm font-medium">Saved statements</h2>
      <Show when={error()}>
        <p class="text-sm text-red-500">{errorText(error(), "Couldn't load statements.")}</p>
      </Show>
      <Show when={current()?.list.length === 0}>
        <p class="rounded-xl border border-dashed border-border px-6 py-10 text-center text-sm text-muted-foreground">
          No statements saved yet.
        </p>
      </Show>
      <Show when={current()?.list.length ? current() : undefined}>
        {(data) => (
          <div class="mb-4 rounded-xl border border-border p-4">
            <Coverage
              uploads={data().list}
              onOpen={(u) => void navigate({ to: "/portal/$org/statements/$upload", params: { org: org.slug, upload: String(u.id) } })}
            />
          </div>
        )}
      </Show>
      {/* Keyed: a new account starts with fresh filters and paging. */}
      <Show when={current()?.list.length ? current() : undefined} keyed>
        {(data) => (
          <DataGrid
            rows={data.list}
            columns={uploadColumns}
            initialSorting={[{ id: "uploaded_at", desc: true }]}
            search={(u, q) => [u.filename, u.uploaded_by ?? ""].some((v) => v.toLowerCase().includes(q))}
            searchPlaceholder="Search file, who saved it"
            storageKey="statements-uploads-columns"
            defaultHidden={["rows_new", "rows_updated"]}
            noun={["statement", "statements"]}
          />
        )}
      </Show>
    </section>
  );
}

function Uploads() {
  const org = useOrg();
  return (
    // Fills the window's height, so only the grid's rows scroll (see `pageHasGrid`).
    <StatementsShell fill>
      {(acct, account) => {
        const uploads = useAccountUploads(acct);
        const [exclusionsVersion, setExclusionsVersion] = createSignal(0);
        return (
          <>
            <Show when={can(org, "write-statements")}>
              <UploadPanel
                account={account}
                uploads={uploads.current}
                exclusionsVersion={exclusionsVersion}
                onSwitch={(id) => acct.pick(id)}
                onAccountChanged={() => acct.reload()}
                onSaved={(id) => {
                  acct.pick(id);
                  acct.reload(); // its row and statement counts changed
                }}
              />
            </Show>
            <ExclusionsSection account={account()} onChanged={() => setExclusionsVersion((v) => v + 1)} />
            <UploadsList uploads={uploads} />
          </>
        );
      }}
    </StatementsShell>
  );
}

/** /portal/<org>/statements/uploads. Needs `read-statements`; uploading needs `write-statements`. */
export function UploadsPage() {
  const org = useOrg();
  return (
    <Allowed when={can(org, "read-statements")}>
      <Uploads />
    </Allowed>
  );
}
