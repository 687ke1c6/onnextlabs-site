import { can } from "~/lib/orgs";
import { Allowed, PageHeader } from "~/routes/portal/Layout";
import { AccountsSection } from "~/routes/portal/org/Accounts";
import { useOrg } from "~/routes/portal/org/OrgLayout";
import { useStatementAccount } from "~/routes/portal/org/StatementsShell";
import { TemplatesSection } from "~/routes/portal/org/Templates";

/**
 * /portal/<org>/banking (from the Manage menu): the org's bank accounts and statement templates,
 * one section each (`#accounts`, `#templates`). Viewing needs `read-statements`; changes
 * `write-statements`.
 */
export function BankingPage() {
  const org = useOrg();
  return (
    <Allowed when={can(org, "read-statements")}>
      <BankingSections />
    </Allowed>
  );
}

function BankingSections() {
  const org = useOrg();
  const state = useStatementAccount();
  return (
    <>
      <PageHeader
        title="Bank accounts & templates"
        description={`The bank accounts ${org.name}'s statements are uploaded into, and the templates they print with.`}
      />
      <div class="mt-6 flex flex-col gap-10">
        <AccountsSection state={state} />
        <TemplatesSection state={state} />
      </div>
    </>
  );
}
