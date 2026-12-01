import { createMemo, createResource, Show } from "solid-js";
import { Link } from "@tanstack/solid-router";
import type { ColumnDef } from "@tanstack/solid-table";
import CalendarClock from "lucide-solid/icons/calendar-clock";
import { DataGrid, type GridColumnMeta, ToggleButton } from "~/components/DataGrid";
import { can } from "~/lib/orgs";
import { dateBasis, fetchSummary, formatMoney, type SummaryMonth } from "~/lib/statements";
import { cn, settled } from "~/lib/utils";
import { Allowed } from "~/routes/portal/Layout";
import { useOrg } from "~/routes/portal/org/OrgLayout";
import { QuickFilterMenu, useQuickFilters } from "~/routes/portal/org/QuickFilterMenu";
import { type AccountState, StatementsShell } from "~/routes/portal/org/StatementsShell";

type Meta = GridColumnMeta<SummaryMonth>;

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/** "2025-03" -> "Mar 2025". */
const monthLabel = (m: string) => `${MONTHS[Number(m.slice(5, 7)) - 1]} ${m.slice(0, 4)}`;

/** An amount in cents, right-aligned; money in green; "—" when there's none. */
const money = (cents: number | null, opts: { positive?: boolean; muted?: boolean } = {}) =>
  cents === null ? (
    <span class="text-muted-foreground/50">—</span>
  ) : (
    <span
      class={cn(
        "whitespace-nowrap font-mono tabular-nums",
        opts.muted && "text-muted-foreground",
        opts.positive && cents > 0 && "text-emerald-600 dark:text-emerald-400",
      )}
    >
      {formatMoney(cents)}
    </span>
  );

const moneyColumn = (
  id: keyof SummaryMonth,
  header: string,
  opts: { positive?: boolean; muted?: boolean } = {},
): ColumnDef<SummaryMonth, any> => ({
  id,
  accessorFn: (m) => m[id],
  header,
  cell: (c) => money(c.getValue<number | null>(), opts),
  sortingFn: "basic",
  meta: { width: "w-36", align: "right" } satisfies Meta,
});

const columnsFor = (withBalances: boolean): ColumnDef<SummaryMonth, any>[] => [
  {
    accessorKey: "month",
    header: "Month",
    cell: (c) => <span class="whitespace-nowrap">{monthLabel(c.getValue<string>())}</span>,
    meta: { width: "w-32" } satisfies Meta,
  },
  moneyColumn("incoming_cents", "Incoming", { positive: true }),
  moneyColumn("outgoing_cents", "Outgoing"),
  moneyColumn("net_cents", "Net", { positive: true }),
  ...(withBalances ? [moneyColumn("opening_cents", "Opening", { muted: true }), moneyColumn("closing_cents", "Closing")] : []),
  {
    accessorKey: "rows",
    header: "Rows",
    cell: (c) => <span class="tabular-nums text-muted-foreground">{c.getValue<number>().toLocaleString()}</span>,
    meta: { width: "w-20", align: "right" } satisfies Meta,
  },
];

/** The shown months' totals, for the status bar. */
function Totals(props: { months: SummaryMonth[] }) {
  const sum = (key: "incoming_cents" | "outgoing_cents" | "net_cents") => props.months.reduce((s, m) => s + m[key], 0);
  return (
    <span class="flex flex-wrap items-center gap-x-3">
      <span>
        In <span class="font-semibold tabular-nums text-emerald-600 dark:text-emerald-400">{formatMoney(sum("incoming_cents"))}</span>
      </span>
      <span>
        Out <span class="font-semibold tabular-nums text-foreground">{formatMoney(sum("outgoing_cents"))}</span>
      </span>
      <span>
        Net <span class="font-semibold tabular-nums text-foreground">{formatMoney(sum("net_cents"))}</span>
      </span>
    </span>
  );
}

function SummaryView(props: { acct: AccountState }) {
  const org = useOrg();
  // Shared with the Statement grid and printing; here it decides which month a row is in.
  const [basis, setBasis] = dateBasis(org.slug);
  const qf = useQuickFilters("summary");
  // Each result carries its account, so months from the previous account never show under the new one.
  const [data] = createResource(
    () => {
      const a = props.acct.account();
      if (!a || !qf.ready()) return undefined;
      return {
        account: a.id,
        opening: `${a.opening_balance_cents}@${a.opening_balance_date}`,
        filters: qf.toggled(),
        date_basis: basis(),
      };
    },
    async ({ account, filters, date_basis }) => ({
      account,
      filtered: filters.length > 0,
      months: (await fetchSummary(org.slug, { account, filters, date_basis })).months,
    }),
  );
  const current = () => {
    const d = settled(data);
    const a = props.acct.account();
    return d && a && d.account === a.id ? d : undefined;
  };
  const hasBalance = createMemo(() => {
    const a = props.acct.account();
    return !!a && a.opening_balance_cents !== null && !!a.opening_balance_date;
  });
  // Rebuilt when the account or its balances change (columns differ), keeping the rest.
  const gridKey = createMemo(() => (current() ? `${current()!.account}:${hasBalance()}` : undefined));

  return (
    <div class="mt-3 flex min-h-0 flex-1 flex-col">
      <Show when={data.error ?? props.acct.accounts.error}>
        {(e) => <p class="text-sm text-red-500">{e() instanceof Error ? (e() as Error).message : "Couldn't load the summary."}</p>}
      </Show>
      <Show when={props.acct.account() && !current() && !data.error}>
        <div class="h-64 animate-pulse rounded-xl bg-secondary/40" />
      </Show>
      <Show when={current() && !hasBalance()}>
        <p class="mb-2 text-xs text-muted-foreground">
          Opening and closing balances show once the bank account has a starting balance (
          <Link to="/portal/$org/banking" hash="accounts" params={{ org: org.slug }} class="underline underline-offset-2 hover:text-foreground">
            Manage → Bank accounts &amp; templates
          </Link>
          ).
        </p>
      </Show>
      <Show when={gridKey()} keyed>
        {(_key) => (
          <Show
            when={(current()?.months.length ?? 0) > 0 || current()?.filtered}
            fallback={
              <section class="rounded-xl border border-dashed border-border px-6 py-14 text-center">
                <h2 class="text-base font-medium">No transactions yet</h2>
                <p class="mt-1 text-sm text-muted-foreground">Months appear here once a statement is saved.</p>
              </section>
            }
          >
            <DataGrid
              rows={current()?.months ?? []}
              columns={columnsFor(hasBalance())}
              initialSorting={[{ id: "month", desc: true }]}
              search={(m, q) => [m.month, monthLabel(m.month)].some((v) => v.toLowerCase().includes(q))}
              searchPlaceholder="Search month, e.g. Mar 2025"
              storageKey="statement-summary-columns"
              noun={["month", "months"]}
              status={(shown) => <Totals months={shown} />}
              statusBar
              statusToggles={
                <ToggleButton
                  label="Effective dates"
                  hint={
                    basis() === "effective"
                      ? "On: a row with an effective date counts in that day's month, for the totals and the balances. Click to use transaction dates."
                      : "Off: rows count in their transaction date's month. Click to count a row with an effective date in that day's month instead."
                  }
                  icon={CalendarClock}
                  on={basis() === "effective"}
                  onChange={(on) => setBasis(on ? "effective" : "transaction")}
                />
              }
              toolbarEnd={<QuickFilterMenu grid="summary" groups={qf.chipGroups()} active={qf.active()} onToggle={qf.toggle} onClear={qf.clear} />}
              // Shading by year.
              bandBy={(m) => m.month.slice(0, 4)}
            />
          </Show>
        )}
      </Show>
    </div>
  );
}

/** /portal/<org>/statements/summary: the chosen bank account month by month. Needs `read-statements`. */
export function SummaryPage() {
  const org = useOrg();
  return (
    <Allowed when={can(org, "read-statements")}>
      {/* Fills the window's height, so only the grid's rows scroll. */}
      <StatementsShell fill>{(acct) => <SummaryView acct={acct} />}</StatementsShell>
    </Allowed>
  );
}
