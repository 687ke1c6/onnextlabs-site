//! Splits, deleting rows added by hand, and a row's effective date.
//!
//! A split moves part of a row's amount to other labels or another date (e.g. the utilities share of a rent
//! payment) by adding rows by hand: ordinary rows in `statement_transactions`, with `split_of` set
//! to the original row's `txn_id`. They sort, filter and total like any other row. A split's rows
//! add up to zero, so the account's balance never changes; the original row is never touched.
//!
//! A split is edited as a whole, from the original row: the rows sent replace the split's rows
//! (rows sent with their `id` are updated in place, keeping their attached documents). No rows
//! removes the split. A split's rows can't themselves be split.
//!
//! Rows added by hand (`hand_added`: split rows, and Google Sheet rows without an id) can be
//! deleted on their own with `write-statements`. Rows from bank statements can be deleted too,
//! with `delete-statement-rows`; uploading a statement containing one again brings it back,
//! unless an upload exclusion (`statement_exclusions`) leaves it out. Deleting a row takes its
//! split with it. A split row is removed by changing its split, so a split always adds up to
//! zero.
//!
//! Needs `write-statements`.

use crate::db::{self, Db};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use axum::{
    extract::{Path as UrlPath, State},
    http::StatusCode,
    response::Response,
    routing::{patch, put},
    Json, Router,
};
use serde::Deserialize;
use statements_core::{
    id::{amount_cents, format_cents, split_row_id},
    statement::{check_effective_date, check_iso_date},
};

use crate::{
    api::{bad_request, db_error, not_found},
    auth::CurrentUser,
    params,
    rbac::{self, Permission},
    statement_labels,
    statement_rows::{self, RowDetail},
    AppState,
};

/// More than this many rows in one split is almost certainly a mistake.
const MAX_SPLIT_ROWS: usize = 20;
const MAX_DESCRIPTION_CHARS: usize = 300;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/api/orgs/{org}/statement-transactions/{id}/split",
            put(put_split),
        )
        .route(
            "/api/orgs/{org}/statement-transactions/{id}/effective-date",
            patch(set_effective_date),
        )
}

/// One row of a split, as sent by the page.
#[derive(Deserialize, Debug, Clone)]
pub struct SplitRowInput {
    /// An existing row of this split (updated in place); absent for a new one.
    pub id: Option<i64>,
    pub date: String,
    pub effective_date: Option<String>,
    pub description: String,
    pub amount: String,
    /// Labels on the list (none: empty or absent).
    #[serde(default)]
    pub labels: Vec<String>,
}

#[derive(Deserialize)]
struct SplitBody {
    rows: Vec<SplitRowInput>,
}

#[derive(Debug)]
enum SplitError {
    NotFound,
    Invalid(String),
    Forbidden(&'static str),
    Db(db::Error),
}

impl From<db::Error> for SplitError {
    fn from(e: db::Error) -> Self {
        SplitError::Db(e)
    }
}

impl From<SplitError> for Response {
    fn from(e: SplitError) -> Self {
        match e {
            SplitError::NotFound => not_found("Row not found."),
            SplitError::Invalid(msg) => bad_request(&msg),
            SplitError::Forbidden(msg) => crate::api::error(StatusCode::FORBIDDEN, msg),
            SplitError::Db(e) => db_error(e),
        }
    }
}

/// PUT /api/orgs/{org}/statement-transactions/{id}/split — set the split of row `id`: its rows
/// become exactly the ones sent (none removes it). Returns the row's details.
async fn put_split(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath((slug, id)): UrlPath<(String, i64)>,
    Json(body): Json<SplitBody>,
) -> Result<Json<RowDetail>, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::WriteStatements).await?;
    let rows = body.rows.len();
    save_split(&state.db, org.id, id, body.rows).await?;
    tracing::info!(org = %org.slug, row = id, rows, user = user.id, "split saved");
    Ok(Json(statement_rows::detail(&state, &org, id).await?))
}

/// A split row, checked and ready to store.
struct CheckedRow {
    id: Option<i64>,
    date: String,
    effective_date: Option<String>,
    description: String,
    amount_cents: i64,
    labels: Vec<String>,
}

#[derive(Deserialize)]
struct Parent {
    account_id: i64,
    txn_id: i64,
    currency: String,
    split_of: Option<i64>,
}

#[derive(Deserialize)]
struct ExistingSplitRow {
    id: i64,
    txn_id: i64,
}

async fn save_split(
    db: &Db,
    org_id: i64,
    parent_id: i64,
    rows: Vec<SplitRowInput>,
) -> Result<(), SplitError> {
    let parent: Parent = db::query_as(
        "SELECT account_id, txn_id, currency, split_of FROM statement_transactions
         WHERE id = ? AND org_id = ?",
    )
    .bind(parent_id)
    .bind(org_id)
    .fetch_optional(db)
    .await?
    .ok_or(SplitError::NotFound)?;
    if parent.split_of.is_some() {
        return Err(SplitError::Invalid(
            "This row is part of a split. Change the split from its original row.".into(),
        ));
    }
    let existing: Vec<ExistingSplitRow> = db::query_as(
        "SELECT id, txn_id FROM statement_transactions WHERE account_id = ? AND split_of = ?",
    )
    .bind(parent.account_id)
    .bind(parent.txn_id)
    .fetch_all(db)
    .await?;
    let existing: HashMap<i64, i64> = existing.into_iter().map(|r| (r.id, r.txn_id)).collect();
    let rows = check_rows(db, org_id, &existing, rows).await?;

    let kept: HashSet<i64> = rows.iter().filter_map(|r| r.id).collect();
    // Ids stay with their rows; new rows take the first free position.
    let mut taken: HashSet<i64> = kept.iter().map(|id| existing[id]).collect();
    let mut next = 0u32;

    let mut batch = db::Batch::new();
    for (&id, _) in existing.iter().filter(|(id, _)| !kept.contains(id)) {
        batch.push(
            "DELETE FROM statement_transactions WHERE id = ?",
            params![id],
        );
    }
    for r in rows {
        let txn_id = match r.id {
            Some(id) => {
                batch.push(
                    "UPDATE statement_transactions
                     SET date = ?, effective_date = ?, description = ?, amount_cents = ?,
                         updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                     WHERE id = ? AND account_id = ? AND split_of = ?",
                    params![
                        r.date,
                        r.effective_date,
                        r.description,
                        r.amount_cents,
                        id,
                        parent.account_id,
                        parent.txn_id,
                    ],
                );
                existing[&id]
            }
            None => {
                let txn_id = loop {
                    let candidate = split_row_id(parent.txn_id, next);
                    next += 1;
                    if taken.insert(candidate) {
                        break candidate;
                    }
                };
                batch.push(
                    "INSERT INTO statement_transactions
                         (org_id, account_id, txn_id, date, amount_cents, description, currency,
                          effective_date, occurrence, split_of, hand_added)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, 0, ?, 1)",
                    params![
                        org_id,
                        parent.account_id,
                        txn_id,
                        r.date,
                        r.amount_cents,
                        r.description,
                        parent.currency.clone(),
                        r.effective_date,
                        parent.txn_id,
                    ],
                );
                txn_id
            }
        };
        // The row's labels: exactly the ones sent.
        batch.push(
            "DELETE FROM statement_transaction_labels WHERE transaction_id =
                 (SELECT id FROM statement_transactions WHERE account_id = ? AND txn_id = ?)",
            params![parent.account_id, txn_id],
        );
        batch.push(
            "INSERT OR IGNORE INTO statement_transaction_labels (transaction_id, label_id)
             SELECT t.id, l.id FROM statement_transactions t
             JOIN statement_labels l ON l.org_id = t.org_id
             JOIN json_each(?) j ON l.name = j.value
             WHERE t.account_id = ? AND t.txn_id = ?",
            params![
                serde_json::to_string(&r.labels).expect("names serialise"),
                parent.account_id,
                txn_id,
            ],
        );
    }
    db::run(db, batch).await?;
    Ok(())
}

/// Every row valid, ids belonging to this split, labels on the list (in its spelling), and the
/// amounts adding up to zero.
async fn check_rows(
    db: &Db,
    org_id: i64,
    existing: &HashMap<i64, i64>,
    rows: Vec<SplitRowInput>,
) -> Result<Vec<CheckedRow>, SplitError> {
    let invalid = |msg: String| Err(SplitError::Invalid(msg));
    if rows.len() > MAX_SPLIT_ROWS {
        return invalid(format!("A split can have at most {MAX_SPLIT_ROWS} rows."));
    }
    let mut seen = HashSet::new();
    let mut total = 0i64;
    let mut checked = Vec::with_capacity(rows.len());
    for (i, r) in rows.into_iter().enumerate() {
        let n = i + 1;
        if let Some(id) = r.id {
            if !existing.contains_key(&id) || !seen.insert(id) {
                return invalid(format!("Row {n} isn't part of this split."));
            }
        }
        let Ok(date) = check_iso_date(r.date.trim()) else {
            return invalid(format!("Row {n}: give a date."));
        };
        let effective_date = match r.effective_date.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(d) => match check_effective_date(&date, d) {
                Ok(d) => Some(d),
                Err(e) => return invalid(format!("Row {n}: the effective date isn't right: {e}.")),
            },
        };
        let description = r.description.trim().to_string();
        if description.is_empty()
            || description.chars().count() > MAX_DESCRIPTION_CHARS
            || description.chars().any(char::is_control)
        {
            return invalid(format!(
                "Row {n}: give a description of up to {MAX_DESCRIPTION_CHARS} characters."
            ));
        }
        let cents = match amount_cents(&r.amount) {
            Ok(0) => return invalid(format!("Row {n}: the amount can't be zero.")),
            Ok(c) => c,
            Err(_) => {
                return invalid(format!(
                    "Row {n}: the amount isn't a number (e.g. -1234.50)."
                ))
            }
        };
        total += cents;
        let mut labels = Vec::new();
        for t in r.labels.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
            match statement_labels::canonical_name(db, org_id, t).await? {
                Some(name) => {
                    statements_core::labels::add(&mut labels, &name);
                }
                None => return invalid(format!("Row {n}: {t:?} isn't on the labels list.")),
            }
        }
        if labels.len() > statement_labels::MAX_ROW_LABELS {
            return invalid(format!(
                "Row {n}: at most {} labels.",
                statement_labels::MAX_ROW_LABELS
            ));
        }
        checked.push(CheckedRow {
            id: r.id,
            date,
            effective_date,
            description,
            amount_cents: cents,
            labels,
        });
    }
    if total != 0 {
        return invalid(format!(
            "The rows add up to {}; a split's rows must add up to 0.",
            format_cents(total)
        ));
    }
    Ok(checked)
}

#[derive(Deserialize)]
struct DeletableRow {
    account_id: i64,
    txn_id: i64,
    hand_added: bool,
    split_of: Option<i64>,
}

/// DELETE /api/orgs/{org}/statement-transactions/{id} — delete a row, with its split's rows if
/// it has a split: one added by hand needs `write-statements`, one from a bank statement
/// `delete-statement-rows`. (Routed by `statement_rows`, with the row's other endpoints.)
pub async fn delete_row(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath((slug, id)): UrlPath<(String, i64)>,
) -> Result<StatusCode, Response> {
    let (org, perms) = rbac::org_access(&state.db, &user, &slug).await?;
    perms
        .require(Permission::WriteStatements)
        .or_else(|_| perms.require(Permission::DeleteStatementRows))?;
    let bank_rows = perms.has(Permission::DeleteStatementRows);
    let hand_added = perms.has(Permission::WriteStatements);
    let removed = delete_one(&state.db, org.id, id, hand_added, bank_rows).await?;
    tracing::info!(org = %org.slug, row = id, removed, user = user.id, "row deleted");
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes the row `id` and its split's rows, if the caller may (`hand_added`: rows added by
/// hand; `bank_rows`: rows from a bank statement); returns how many rows went.
async fn delete_one(
    db: &Db,
    org_id: i64,
    id: i64,
    hand_added: bool,
    bank_rows: bool,
) -> Result<usize, SplitError> {
    let row: DeletableRow = db::query_as(
        "SELECT account_id, txn_id, hand_added, split_of FROM statement_transactions
         WHERE id = ? AND org_id = ?",
    )
    .bind(id)
    .bind(org_id)
    .fetch_optional(db)
    .await?
    .ok_or(SplitError::NotFound)?;
    if row.split_of.is_some() {
        return Err(SplitError::Invalid(
            "This row is part of a split. Change or remove the split from its original row.".into(),
        ));
    }
    let allowed = if row.hand_added {
        hand_added
    } else {
        bank_rows
    };
    if !allowed {
        return Err(SplitError::Forbidden(if row.hand_added {
            "Deleting rows added by hand needs the write-statements permission."
        } else {
            "Deleting a row from a bank statement needs the delete-statement-rows permission."
        }));
    }
    let mut batch = db::Batch::new();
    let splits = batch.push(
        "DELETE FROM statement_transactions WHERE account_id = ? AND split_of = ?",
        params![row.account_id, row.txn_id],
    );
    batch.push(
        "DELETE FROM statement_transactions WHERE id = ?",
        params![id],
    );
    let results = db::run(db, batch).await?;
    Ok(results[splits].rows_affected as usize + 1)
}

#[derive(Deserialize)]
struct EffectiveDateBody {
    /// `YYYY-MM-DD`, or null / "" to clear it.
    effective_date: Option<String>,
}

/// PATCH /api/orgs/{org}/statement-transactions/{id}/effective-date — set or clear a row's
/// effective date (any row). Returns the row's details.
async fn set_effective_date(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath((slug, id)): UrlPath<(String, i64)>,
    Json(body): Json<EffectiveDateBody>,
) -> Result<Json<RowDetail>, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::WriteStatements).await?;
    let date = match body.effective_date.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(d) => {
            let row_date: String = db::query_scalar(
                "SELECT date FROM statement_transactions WHERE id = ? AND org_id = ?",
            )
            .bind(id)
            .bind(org.id)
            .fetch_optional(&state.db)
            .await
            .map_err(db_error)?
            .ok_or_else(|| not_found("Row not found."))?;
            Some(
                check_effective_date(&row_date, d)
                    .map_err(|e| bad_request(&format!("That effective date isn't right: {e}.")))?,
            )
        }
    };
    let updated = db::query(
        "UPDATE statement_transactions
         SET effective_date = ?, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ? AND org_id = ?",
    )
    .bind(date.clone())
    .bind(id)
    .bind(org.id)
    .execute(&state.db)
    .await
    .map_err(db_error)?
    .rows_affected();
    if updated == 0 {
        return Err(not_found("Row not found."));
    }
    tracing::info!(org = %org.slug, row = id, effective_date = ?date, user = user.id, "effective date set");
    Ok(Json(statement_rows::detail(&state, &org, id).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An org with a "Main" account, the types RENT and UTILITIES, and one statement row
    /// (+10000.00 RENT). Returns (db, org, parent row id, parent txn_id).
    async fn setup() -> (Db, i64, i64, i64) {
        let db = db::test_db().await;
        let org: i64 = db::query_scalar(
            "INSERT INTO organisations (slug, name) VALUES ('a', 'A') RETURNING id",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        let account: i64 = db::query_scalar(
            "INSERT INTO statement_accounts (org_id, name) VALUES (?, 'Main') RETURNING id",
        )
        .bind(org)
        .fetch_one(&db)
        .await
        .unwrap();
        db::query(
            "INSERT INTO statement_labels (org_id, name) VALUES (?1, 'RENT'), (?1, 'UTILITIES')",
        )
        .bind(org)
        .execute(&db)
        .await
        .unwrap();
        let parent: i64 = db::query_scalar(
            "INSERT INTO statement_transactions
                 (org_id, account_id, txn_id, date, amount_cents, description, currency)
             VALUES (?, ?, 77, '2025-06-02', 1000000, 'TENANT', 'ZAR') RETURNING id",
        )
        .bind(org)
        .bind(account)
        .fetch_one(&db)
        .await
        .unwrap();
        (db, org, parent, 77)
    }

    fn row(description: &str, amount: &str, label: Option<&str>) -> SplitRowInput {
        SplitRowInput {
            id: None,
            date: "2025-06-02".into(),
            effective_date: None,
            description: description.into(),
            amount: amount.into(),
            labels: label.map(|l| vec![l.into()]).unwrap_or_default(),
        }
    }

    async fn rows_of(db: &Db, account_parent: i64) -> Vec<statement_rows::SplitRow> {
        let account: i64 = db::query_scalar("SELECT id FROM statement_accounts")
            .fetch_one(db)
            .await
            .unwrap();
        statement_rows::split_rows(db, account, account_parent)
            .await
            .unwrap()
    }

    fn message(e: SplitError) -> String {
        match e {
            SplitError::Invalid(m) => m,
            SplitError::Forbidden(m) => m.to_string(),
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_split_adds_rows_that_add_up_to_zero() {
        let (db, org, parent, txn) = setup().await;
        let mut utilities = row("Utilities payment", "4,726.16", Some("utilities"));
        utilities.effective_date = Some("2025-05-31".into());
        save_split(
            &db,
            org,
            parent,
            vec![
                row("Split out utilities from rent", "-4726.16", Some("RENT")),
                utilities,
            ],
        )
        .await
        .unwrap();

        let rows = rows_of(&db, txn).await;
        let got: Vec<_> = rows
            .iter()
            .map(|r| {
                (
                    r.amount_cents,
                    r.labels.first().map(String::as_str),
                    r.effective_date.as_deref(),
                    r.currency.as_str(),
                )
            })
            .collect();
        // Amounts in cents; the list's spelling of the label.
        assert_eq!(
            got,
            [
                (-472_616, Some("RENT"), None, "ZAR"),
                (472_616, Some("UTILITIES"), Some("2025-05-31"), "ZAR")
            ]
        );
        assert_eq!(rows[0].txn_id, split_row_id(txn, 0));
        assert_eq!(rows[1].txn_id, split_row_id(txn, 1));
        // Saved again with other labels: exactly those.
        let mut both = row("Split out utilities from rent", "-4726.16", Some("RENT"));
        both.id = Some(rows[0].id);
        both.labels.push("utilities".into());
        let mut none = row("Utilities payment", "4726.16", None);
        none.id = Some(rows[1].id);
        save_split(&db, org, parent, vec![both, none])
            .await
            .unwrap();
        let rows = rows_of(&db, txn).await;
        assert_eq!(rows[0].labels, ["RENT", "UTILITIES"]);
        assert!(rows[1].labels.is_empty());

        // What "Send to Google Sheets" adds after the row.
        let account: i64 = db::query_scalar("SELECT id FROM statement_accounts")
            .fetch_one(&db)
            .await
            .unwrap();
        let sent = crate::statements::split_rows_of(&db, account, &[txn, 12345])
            .await
            .unwrap();
        let sent: Vec<_> = sent.iter().map(|t| (t.split_of, t.amount_cents)).collect();
        assert_eq!(sent, [(Some(txn), -472_616), (Some(txn), 472_616)]);
    }

    #[tokio::test]
    async fn bad_splits_are_refused() {
        let (db, org, parent, _) = setup().await;
        let err = |rows| async { message(save_split(&db, org, parent, rows).await.unwrap_err()) };
        assert!(err(vec![row("A", "-1", None), row("B", "2", None)])
            .await
            .contains("add up to 1.00"));
        assert!(err(vec![row("A", "-1", Some("NOPE")), row("B", "1", None)])
            .await
            .contains("isn't on the labels list"));
        assert!(err(vec![row("A", "0", None)])
            .await
            .contains("can't be zero"));
        assert!(err(vec![row(" ", "-1", None), row("B", "1", None)])
            .await
            .contains("Row 1: give a description"));
        let mut bad_date = row("A", "-1", None);
        bad_date.date = "2025-02-30".into();
        assert!(err(vec![bad_date, row("B", "1", None)])
            .await
            .contains("Row 1: give a date"));
        let mut stranger = row("A", "-1", None);
        stranger.id = Some(parent);
        assert!(err(vec![stranger, row("B", "1", None)])
            .await
            .contains("isn't part of this split"));
        assert!(matches!(
            save_split(&db, org + 1, parent, vec![]).await,
            Err(SplitError::NotFound)
        ));
    }

    #[tokio::test]
    async fn editing_keeps_ids_and_removing_all_rows_removes_the_split() {
        let (db, org, parent, txn) = setup().await;
        save_split(
            &db,
            org,
            parent,
            vec![row("A", "-100", None), row("B", "100", None)],
        )
        .await
        .unwrap();
        let before = rows_of(&db, txn).await;

        // Keep A (changed), drop B, add C and D.
        let mut a = row("A changed", "-300", Some("RENT"));
        a.id = Some(before[0].id);
        save_split(
            &db,
            org,
            parent,
            vec![a, row("C", "100", None), row("D", "200", None)],
        )
        .await
        .unwrap();
        let after = rows_of(&db, txn).await;
        assert_eq!(after.len(), 3);
        assert_eq!(
            (after[0].id, after[0].txn_id),
            (before[0].id, before[0].txn_id)
        );
        assert_eq!(after[0].description, "A changed");
        // B's position is free again, so C takes it.
        assert_eq!(after[1].txn_id, split_row_id(txn, 1));
        assert_eq!(after[2].txn_id, split_row_id(txn, 2));

        // A split row can't be split itself.
        let err = save_split(&db, org, after[0].id, vec![]).await.unwrap_err();
        assert!(message(err).contains("part of a split"));

        save_split(&db, org, parent, vec![]).await.unwrap();
        assert!(rows_of(&db, txn).await.is_empty());
    }

    #[tokio::test]
    async fn splits_outlive_their_statement_and_link_up_again() {
        let (db, org, parent, txn) = setup().await;
        save_split(
            &db,
            org,
            parent,
            vec![row("A", "-1", None), row("B", "1", None)],
        )
        .await
        .unwrap();
        // The statement is deleted (its row with it), then saved again.
        db::query("DELETE FROM statement_transactions WHERE id = ?")
            .bind(parent)
            .execute(&db)
            .await
            .unwrap();
        assert_eq!(rows_of(&db, txn).await.len(), 2);
        db::query(
            "INSERT INTO statement_transactions (org_id, account_id, txn_id, date, amount_cents, description, currency)
             SELECT ?, id, ?, '2025-06-02', 1000000, 'TENANT', 'ZAR' FROM statement_accounts",
        )
        .bind(org)
        .bind(txn)
        .execute(&db)
        .await
        .unwrap();
        let again: i64 = db::query_scalar("SELECT id FROM statement_transactions WHERE txn_id = ?")
            .bind(txn)
            .fetch_one(&db)
            .await
            .unwrap();
        // Editing from the new row sees the same split.
        save_split(&db, org, again, vec![]).await.unwrap();
        assert!(rows_of(&db, txn).await.is_empty());
    }

    #[tokio::test]
    async fn deleting_rows_needs_the_right_permission_and_takes_their_split() {
        let (db, org, bank_row, _) = setup().await;
        // A bank row needs delete-statement-rows; write-statements isn't enough.
        let err = delete_one(&db, org, bank_row, true, false)
            .await
            .unwrap_err();
        assert!(message(err).contains("delete-statement-rows"));

        // A row added by hand in a Google Sheet, which has been split.
        let hand: i64 = db::query_scalar(
            "INSERT INTO statement_transactions
                 (org_id, account_id, txn_id, date, amount_cents, description, currency, hand_added)
             SELECT ?, id, 88, '2025-06-30', -5000, 'Hand', 'ZAR', 1 FROM statement_accounts
             RETURNING id",
        )
        .bind(org)
        .fetch_one(&db)
        .await
        .unwrap();
        save_split(
            &db,
            org,
            hand,
            vec![row("A", "-1", None), row("B", "1", None)],
        )
        .await
        .unwrap();
        let split_row = rows_of(&db, 88).await[0].id;
        let err = delete_one(&db, org, split_row, true, true)
            .await
            .unwrap_err();
        assert!(message(err).contains("part of a split"));
        assert!(matches!(
            delete_one(&db, org + 1, hand, true, true).await,
            Err(SplitError::NotFound)
        ));
        // A hand-added row needs write-statements.
        let err = delete_one(&db, org, hand, false, true).await.unwrap_err();
        assert!(message(err).contains("write-statements"));

        assert_eq!(delete_one(&db, org, hand, true, false).await.unwrap(), 3);
        let left: Vec<i64> = db::query_scalar("SELECT id FROM statement_transactions")
            .fetch_all(&db)
            .await
            .unwrap();
        assert_eq!(left, [bank_row]);

        // With delete-statement-rows, a bank row (and its split) can go.
        save_split(
            &db,
            org,
            bank_row,
            vec![row("A", "-1", None), row("B", "1", None)],
        )
        .await
        .unwrap();
        assert_eq!(
            delete_one(&db, org, bank_row, false, true).await.unwrap(),
            3
        );
        assert_eq!(
            db::query_scalar::<i64>("SELECT count(*) FROM statement_transactions")
                .fetch_one(&db)
                .await
                .unwrap(),
            0
        );
    }
}
