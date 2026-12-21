//! The Summary grid: a bank account's rows month by month (`POST /api/orgs/{org}/statement-summary`,
//! `read-statements`).
//!
//! One row per month from the account's first month to its last, empty months included, by the day
//! each row counts on (the date basis, the user's "Use effective dates" choice): money in, money
//! out, net, and the balance at the start and end of the month when the account has a starting
//! balance. The balances use the same arithmetic as the Statement grid's (all the account's rows,
//! the starting balance at the start of its date), so opening + incoming − outgoing = closing on
//! every month.
//!
//! **Splits.** A split moves part of a row to other labels or another month, not money in or out. Its
//! rows count on the side of the row they split: a R10,000 payment split into R4,726 utilities
//! still shows R10,000 out (not R4,726 in and R14,726 out), and with effective dates the R4,726 moves
//! from one month's outgoing to another's.
//!
//! The Summary grid's quick filters work on these months (`filter_sql::SUMMARY`), not on rows, so
//! the months' figures never change with them.

use std::sync::Arc;

use axum::{
    extract::{Path as UrlPath, State},
    response::Response,
    routing::post,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use statements_pdf::DateBasis;

use crate::{
    api::db_error,
    auth::CurrentUser,
    db::{self, Db},
    filter_sql::{self, Compiled, Grid, ToggledFilter},
    rbac::{self, Permission},
    statement_accounts::{self, Account},
    AppState,
};

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/orgs/{org}/statement-summary", post(summary))
}

/// A month of the summary. Amounts in cents; `outgoing_cents` is positive.
#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct Month {
    /// `YYYY-MM`
    pub month: String,
    pub incoming_cents: i64,
    pub outgoing_cents: i64,
    pub net_cents: i64,
    pub rows: i64,
    /// The balance at the start and end of the month; `None` without a starting balance.
    pub opening_cents: Option<i64>,
    pub closing_cents: Option<i64>,
}

/// The SQL for the day a row counts on, by basis (fixed text, never the user's).
fn day_sql(basis: DateBasis) -> &'static str {
    match basis {
        DateBasis::Transaction => "t.date",
        DateBasis::Effective => "coalesce(t.effective_date, t.date)",
    }
}

/// The account's months, newest first, those `filter` (Summary fields) lets through.
pub async fn months(
    db: &Db,
    account: &Account,
    basis: DateBasis,
    filter: Option<&Compiled>,
) -> db::Result<Vec<Month>> {
    // ?1 the account, ?2 / ?3 its starting balance and date; the filter's values follow (?4, …).
    let sql = format!(
        "WITH r AS (
             SELECT {day} AS day, t.amount_cents AS cents,
                    coalesce(p.amount_cents, t.amount_cents) >= 0 AS incoming_side
             FROM statement_transactions t
             LEFT JOIN statement_transactions p
                 ON t.split_of IS NOT NULL AND p.account_id = t.account_id AND p.txn_id = t.split_of
             WHERE t.account_id = ?1
         ),
         bounds AS (SELECT min(substr(day, 1, 7)) AS lo, max(substr(day, 1, 7)) AS hi FROM r),
         months(month) AS (
             SELECT lo FROM bounds WHERE lo IS NOT NULL
             UNION ALL
             SELECT strftime('%Y-%m', months.month || '-01', '+1 month') FROM months, bounds
             WHERE months.month < bounds.hi
         ),
         per AS (
             SELECT substr(day, 1, 7) AS month,
                    sum(CASE WHEN incoming_side THEN cents ELSE 0 END) AS incoming_cents,
                    -sum(CASE WHEN incoming_side THEN 0 ELSE cents END) AS outgoing_cents,
                    count(*) AS rows
             FROM r GROUP BY 1
         ),
         totals AS (
             SELECT months.month,
                    coalesce(per.incoming_cents, 0) AS incoming_cents,
                    coalesce(per.outgoing_cents, 0) AS outgoing_cents,
                    coalesce(per.incoming_cents, 0) - coalesce(per.outgoing_cents, 0) AS net_cents,
                    coalesce(per.rows, 0) AS rows,
                    sum(coalesce(per.incoming_cents, 0) - coalesce(per.outgoing_cents, 0))
                        OVER (ORDER BY months.month ROWS UNBOUNDED PRECEDING) AS through
             FROM months LEFT JOIN per ON per.month = months.month
         ),
         start AS (
             SELECT ?2 AS cents, (SELECT coalesce(sum(cents), 0) FROM r WHERE day < ?3) AS before
         )
         SELECT m.month, m.incoming_cents, m.outgoing_cents, m.net_cents, m.rows,
                m.opening_cents, m.closing_cents
         FROM (
             SELECT totals.month, totals.incoming_cents, totals.outgoing_cents, totals.net_cents,
                    totals.rows,
                    start.cents + totals.through - totals.net_cents - start.before AS opening_cents,
                    start.cents + totals.through - start.before AS closing_cents
             FROM totals, start
         ) AS m
         WHERE {filter}
         ORDER BY m.month DESC",
        day = day_sql(basis),
        filter = filter.map_or_else(|| "1".to_string(), |f| f.numbered_from(4)),
    );
    let mut q = db::query_as::<Month>(db::Trusted(sql))
        .bind(account.id)
        .bind(account.opening_balance_cents)
        .bind(account.opening_balance_date.clone());
    for p in filter.map(|f| f.params.clone()).unwrap_or_default() {
        q = q.bind(p);
    }
    q.fetch_all(db).await
}

#[derive(Deserialize)]
struct SummaryBody {
    account: i64,
    /// The toggled quick filters, by group (Summary grid's).
    #[serde(default)]
    filters: Vec<Vec<ToggledFilter>>,
    #[serde(default)]
    date_basis: DateBasis,
}

#[derive(Serialize)]
struct SummaryResponse {
    months: Vec<Month>,
}

/// POST /api/orgs/{org}/statement-summary — `{account, filters, date_basis}`: the account's months,
/// newest first, those the toggled quick filters let through.
async fn summary(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath(slug): UrlPath<String>,
    Json(body): Json<SummaryBody>,
) -> Result<Json<SummaryResponse>, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::ReadStatements).await?;
    let account = statement_accounts::find(&state.db, org.id, body.account).await?;
    let filter = filter_sql::compile_toggled(&body.filters, Grid::Summary, body.date_basis)?;
    Ok(Json(SummaryResponse {
        months: months(&state.db, &account, body.date_basis, filter.as_ref())
            .await
            .map_err(db_error)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter_sql::SUMMARY;

    async fn setup(opening: Option<(i64, &str)>) -> (Db, Account) {
        let db = db::test_db().await;
        db::query("INSERT INTO organisations (id, slug, name) VALUES (1, 'a', 'A')")
            .execute(&db)
            .await
            .unwrap();
        db::query(
            "INSERT INTO statement_accounts (id, org_id, name, opening_balance_cents, opening_balance_date)
             VALUES (1, 1, 'Main', ?, ?)",
        )
        .bind(opening.map(|o| o.0))
        .bind(opening.map(|o| o.1.to_string()))
        .execute(&db)
        .await
        .unwrap();
        // January: R500 in, R100 out. February: nothing. March: rent R10,000 out, split so that
        // R4,726 of it counts as utilities on 28 February (its effective date).
        db::query(
            "INSERT INTO statement_transactions
                 (org_id, account_id, txn_id, date, effective_date, amount_cents, description, currency, split_of, hand_added)
             VALUES (1, 1, 1, '2025-01-05', NULL, 50000, 'In', 'ZAR', NULL, 0),
                    (1, 1, 2, '2025-01-20', NULL, -10000, 'Out', 'ZAR', NULL, 0),
                    (1, 1, 3, '2025-03-01', NULL, -1000000, 'Rent', 'ZAR', NULL, 0),
                    (1, 1, 4, '2025-03-01', NULL, 472600, 'Rent part', 'ZAR', 3, 1),
                    (1, 1, 5, '2025-03-01', '2025-02-28', -472600, 'Utilities part', 'ZAR', 3, 1)",
        )
        .execute(&db)
        .await
        .unwrap();
        let account = statement_accounts::find(&db, 1, 1).await.unwrap();
        (db, account)
    }

    /// (month, incoming, outgoing, rows, opening, closing)
    type Figures<'a> = (&'a str, i64, i64, i64, Option<i64>, Option<i64>);

    fn figures(months: &[Month]) -> Vec<Figures<'_>> {
        months
            .iter()
            .map(|m| {
                (
                    m.month.as_str(),
                    m.incoming_cents,
                    m.outgoing_cents,
                    m.rows,
                    m.opening_cents,
                    m.closing_cents,
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn months_add_up_and_splits_stay_on_their_side() {
        // R1,000 at the start of 1 February.
        let (db, account) = setup(Some((100_000, "2025-02-01"))).await;
        let t = months(&db, &account, DateBasis::Transaction, None)
            .await
            .unwrap();
        // Newest first; February is there with nothing in it; the split doesn't count as money in.
        assert_eq!(
            figures(&t),
            [
                ("2025-03", 0, 1_000_000, 3, Some(100_000), Some(-900_000)),
                ("2025-02", 0, 0, 0, Some(100_000), Some(100_000)),
                ("2025-01", 50_000, 10_000, 2, Some(60_000), Some(100_000)),
            ]
        );
        for m in &t {
            assert_eq!(m.net_cents, m.incoming_cents - m.outgoing_cents);
            assert_eq!(
                m.opening_cents.unwrap() + m.net_cents,
                m.closing_cents.unwrap()
            );
        }
        // With effective dates, the utilities share moves to February's outgoing.
        let e = months(&db, &account, DateBasis::Effective, None)
            .await
            .unwrap();
        assert_eq!(
            figures(&e),
            [
                ("2025-03", 0, 527_400, 2, Some(-372_600), Some(-900_000)),
                ("2025-02", 0, 472_600, 1, Some(100_000), Some(-372_600)),
                ("2025-01", 50_000, 10_000, 2, Some(60_000), Some(100_000)),
            ]
        );
    }

    #[tokio::test]
    async fn no_starting_balance_no_balances_and_filters_pick_months() {
        let (db, account) = setup(None).await;
        let all = months(&db, &account, DateBasis::Transaction, None)
            .await
            .unwrap();
        assert!(all
            .iter()
            .all(|m| m.opening_cents.is_none() && m.closing_cents.is_none()));
        let f = filter_sql::compile(
            "outgoing > 50 AND month >= '2025-01'",
            &SUMMARY,
            DateBasis::Transaction,
        )
        .unwrap();
        let some = months(&db, &account, DateBasis::Transaction, Some(&f))
            .await
            .unwrap();
        assert_eq!(
            some.iter().map(|m| m.month.as_str()).collect::<Vec<_>>(),
            ["2025-03", "2025-01"]
        );
        // Balances are null here, so a balance filter matches nothing (rather than failing).
        let f = filter_sql::compile("closing < 0", &SUMMARY, DateBasis::Transaction).unwrap();
        assert!(months(&db, &account, DateBasis::Transaction, Some(&f))
            .await
            .unwrap()
            .is_empty());
    }
}
