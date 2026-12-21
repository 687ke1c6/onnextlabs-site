//! The org's statement labels, and the labels on rows.
//!
//! A row has any number of labels from the org's list (`statement_transaction_labels`, by the
//! label's id). Label rules ([`crate::statements`]) only ever add labels; people add and take
//! them off a row, or many rows at once, here. Label rules keep a label's *name*, as do quick
//! filters (`label = 'X'`): renaming a label renames it there too, in one transaction. A label a
//! row, rule or quick filter uses can't be deleted.
//!
//! Names ignore case ("FEES" and "Fees" are the same label) and can't contain a comma (Google
//! Sheets keep a row's labels in one cell, comma-separated).

use crate::db::Db;
use std::{collections::HashMap, sync::Arc};

use axum::{
    extract::{Path as UrlPath, State},
    http::StatusCode,
    response::Response,
    routing::{get, patch, post},
    Json, Router,
};
use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    api::{bad_request, db_error, error, not_found},
    auth::CurrentUser,
    db, params,
    rbac::{self, Permission},
    statement_filters, AppState,
};

const MAX_LABEL_CHARS: usize = 100;
const MAX_LABELS: i64 = 500;
/// How many labels one row can have.
pub const MAX_ROW_LABELS: usize = 50;
/// How many rows one bulk change can touch.
const MAX_BULK_ROWS: usize = 10_000;

/// SQL for the labels of the row `t` (a `statement_transactions` alias), as a JSON array of names
/// in name order; read it with [`labels_json`]. A macro, for `concat!`; [`LABELS_OF_T`] otherwise.
macro_rules! labels_of_t {
    () => {
        "(SELECT json_group_array(name) FROM (
            SELECT l.name FROM statement_transaction_labels tl
            JOIN statement_labels l ON l.id = tl.label_id
            WHERE tl.transaction_id = t.id ORDER BY l.name COLLATE NOCASE))"
    };
}
pub(crate) use labels_of_t;

/// [`labels_of_t!`].
pub const LABELS_OF_T: &str = labels_of_t!();

/// Reads [`LABELS_OF_T`]'s JSON text (or null) as names.
pub fn labels_json<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let text: Option<String> = Option::deserialize(d)?;
    match text {
        None => Ok(Vec::new()),
        Some(t) => serde_json::from_str(&t).map_err(serde::de::Error::custom),
    }
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/api/orgs/{org}/statement-labels",
            get(list_labels).post(create_label),
        )
        .route(
            "/api/orgs/{org}/statement-labels/{id}",
            patch(rename_label).delete(delete_label),
        )
        .route(
            "/api/orgs/{org}/statement-transactions/labels",
            post(change_rows),
        )
}

#[derive(Serialize, Deserialize)]
pub struct LabelInfo {
    id: i64,
    name: String,
    /// Rows and rules using it.
    rows: i64,
    rules: i64,
}

pub async fn org_labels(db: &Db, org_id: i64) -> db::Result<Vec<LabelInfo>> {
    db::query_as(
        "SELECT s.id, s.name,
                (SELECT count(*) FROM statement_transaction_labels tl
                 WHERE tl.label_id = s.id) AS rows,
                (SELECT count(*) FROM statement_label_rules r
                 WHERE r.org_id = s.org_id AND r.label = s.name) AS rules
         FROM statement_labels s WHERE s.org_id = ? ORDER BY s.name COLLATE NOCASE",
    )
    .bind(org_id)
    .fetch_all(db)
    .await
}

/// The list's own spelling of `name` (matched ignoring case), if it's on the list.
pub async fn canonical_name(db: &Db, org_id: i64, name: &str) -> db::Result<Option<String>> {
    db::query_scalar("SELECT name FROM statement_labels WHERE org_id = ? AND name = ?")
        .bind(org_id)
        .bind(name.trim())
        .fetch_optional(db)
        .await
}

/// `names` in the list's spelling, each once; a 400 naming the first that isn't on the list.
pub async fn canonical_names(
    db: &Db,
    org_id: i64,
    names: &[String],
) -> Result<Vec<String>, Response> {
    let mut out = Vec::new();
    for name in names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
        let found = canonical_name(db, org_id, name)
            .await
            .map_err(db_error)?
            .ok_or_else(|| {
                bad_request(&format!(
                    "{name:?} isn't on the labels list. Add it under Label rules first."
                ))
            })?;
        statements_core::labels::add(&mut out, &found);
    }
    if out.len() > MAX_ROW_LABELS {
        return Err(bad_request(&format!(
            "A row can have at most {MAX_ROW_LABELS} labels."
        )));
    }
    Ok(out)
}

/// `name` in the list's spelling, adding it to the list if it isn't there (a statement's own
/// labels, e.g. a Google Sheet export's). Refused if it isn't a valid name or the list is full.
pub async fn ensure_label(db: &Db, org_id: i64, name: &str) -> Result<String, Response> {
    if let Some(existing) = canonical_name(db, org_id, name).await.map_err(db_error)? {
        return Ok(existing);
    }
    let name = clean_name(name).map_err(|_| {
        bad_request(&format!(
            "The statement's label {name:?} isn't a valid label name."
        ))
    })?;
    if label_count(db, org_id).await? >= MAX_LABELS {
        return Err(bad_request("At most 500 labels."));
    }
    db::query("INSERT OR IGNORE INTO statement_labels (org_id, name) VALUES (?, ?)")
        .bind(org_id)
        .bind(&name)
        .execute(db)
        .await
        .map_err(db_error)?;
    Ok(canonical_name(db, org_id, &name)
        .await
        .map_err(db_error)?
        .unwrap_or(name))
}

async fn label_count(db: &Db, org_id: i64) -> Result<i64, Response> {
    db::query_scalar("SELECT count(*) FROM statement_labels WHERE org_id = ?")
        .bind(org_id)
        .fetch_one(db)
        .await
        .map_err(db_error)
}

fn clean_name(raw: &str) -> Result<String, Response> {
    let name = raw.trim();
    if name.is_empty()
        || name.chars().count() > MAX_LABEL_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(bad_request(
            "Give the label a name of up to 100 characters.",
        ));
    }
    if name.contains(statements_core::labels::SEPARATOR) {
        return Err(bad_request("A label's name can't contain a comma."));
    }
    Ok(name.to_owned())
}

fn taken() -> Response {
    error(
        StatusCode::CONFLICT,
        "There's already a label with that name.",
    )
}

/// GET /api/orgs/{org}/statement-labels
async fn list_labels(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath(slug): UrlPath<String>,
) -> Result<Json<Vec<LabelInfo>>, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::ReadStatements).await?;
    Ok(Json(org_labels(&state.db, org.id).await.map_err(db_error)?))
}

#[derive(Deserialize)]
struct NameBody {
    name: String,
}

/// POST /api/orgs/{org}/statement-labels
async fn create_label(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath(slug): UrlPath<String>,
    Json(body): Json<NameBody>,
) -> Result<(StatusCode, Json<Vec<LabelInfo>>), Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::WriteStatements).await?;
    let name = clean_name(&body.name)?;
    if label_count(&state.db, org.id).await? >= MAX_LABELS {
        return Err(bad_request("At most 500 labels."));
    }
    match db::query("INSERT INTO statement_labels (org_id, name) VALUES (?, ?)")
        .bind(org.id)
        .bind(&name)
        .execute(&state.db)
        .await
    {
        Ok(_) => {}
        Err(e) if e.is_unique_violation() => return Err(taken()),
        Err(e) => return Err(db_error(e)),
    }
    tracing::info!(org = %org.slug, %name, user = user.id, "statement label added");
    Ok((
        StatusCode::CREATED,
        Json(org_labels(&state.db, org.id).await.map_err(db_error)?),
    ))
}

/// PATCH /api/orgs/{org}/statement-labels/{id} — rename it on the list, in every rule and every
/// quick filter (rows hold it by id).
async fn rename_label(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath((slug, id)): UrlPath<(String, i64)>,
    Json(body): Json<NameBody>,
) -> Result<Json<Vec<LabelInfo>>, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::WriteStatements).await?;
    let name = clean_name(&body.name)?;
    let renamed = rename(&state.db, org.id, id, &name).await;
    match renamed {
        Ok(Some(old)) => {
            tracing::info!(org = %org.slug, from = %old, to = %name, user = user.id, "statement label renamed")
        }
        Ok(None) => return Err(not_found("Label not found.")),
        Err(e) if e.is_unique_violation() => return Err(taken()),
        Err(e) => return Err(db_error(e)),
    }
    Ok(Json(org_labels(&state.db, org.id).await.map_err(db_error)?))
}

/// The old name, or None if there's no such label in the org.
async fn rename(db: &Db, org_id: i64, id: i64, name: &str) -> db::Result<Option<String>> {
    // Quick filters compare `label` with the old name inside their expressions: they're rewritten
    // here (only those comparisons, the rest as written) and saved with the rest.
    let Some(current): Option<String> =
        db::query_scalar("SELECT name FROM statement_labels WHERE id = ? AND org_id = ?")
            .bind(id)
            .bind(org_id)
            .fetch_optional(db)
            .await?
    else {
        return Ok(None);
    };
    let filters = statement_filters::renamed_label(db, org_id, &current, name).await?;
    // One batch: rules and quick filters move to the new name first (matching the old name by
    // subquery), then the label itself. With no such label, nothing matches and nothing changes.
    let mut batch = db::Batch::new();
    let old = batch.push(
        "SELECT name FROM statement_labels WHERE id = ? AND org_id = ?",
        params![id, org_id],
    );
    batch.push(
        "UPDATE statement_label_rules SET label = ?1
         WHERE org_id = ?2 AND label = (SELECT name FROM statement_labels WHERE id = ?3 AND org_id = ?2)",
        params![name, org_id, id],
    );
    for (filter, expression) in filters {
        batch.push(
            "UPDATE statement_quick_filters SET expression = ? WHERE id = ? AND org_id = ?",
            params![expression, filter, org_id],
        );
    }
    batch.push(
        "UPDATE statement_labels SET name = ?1 WHERE id = ?3 AND org_id = ?2",
        params![name, org_id, id],
    );
    let mut results = db::run(db, batch).await?;
    Ok(results
        .swap_remove(old)
        .into_first()
        .and_then(db::Value::into_string))
}

/// DELETE /api/orgs/{org}/statement-labels/{id} — only if no row, rule or quick filter uses it.
async fn delete_label(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath((slug, id)): UrlPath<(String, i64)>,
) -> Result<Json<Vec<LabelInfo>>, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::WriteStatements).await?;
    let labels = org_labels(&state.db, org.id).await.map_err(db_error)?;
    let l = labels
        .iter()
        .find(|l| l.id == id)
        .ok_or_else(|| not_found("Label not found."))?;
    let filters = statement_filters::using_label(&state.db, org.id, &l.name)
        .await
        .map_err(db_error)?;
    if l.rows > 0 || l.rules > 0 || filters > 0 {
        let mut uses = Vec::new();
        let count =
            |n: i64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        if l.rows > 0 {
            uses.push(count(l.rows, "row", "rows"));
        }
        if l.rules > 0 {
            uses.push(count(l.rules, "rule", "rules"));
        }
        if filters > 0 {
            uses.push(count(filters as i64, "quick filter", "quick filters"));
        }
        return Err(error(
            StatusCode::CONFLICT,
            &format!(
                "{} is used by {}. Change those first.",
                l.name,
                uses.join(" and ")
            ),
        ));
    }
    db::query("DELETE FROM statement_labels WHERE id = ? AND org_id = ?")
        .bind(id)
        .bind(org.id)
        .execute(&state.db)
        .await
        .map_err(db_error)?;
    tracing::info!(org = %org.slug, name = %l.name, user = user.id, "statement label deleted");
    Ok(Json(org_labels(&state.db, org.id).await.map_err(db_error)?))
}

// ---- labels on rows ----

#[derive(Deserialize)]
pub struct RowLabelsBody {
    /// Labels on the list: the row's labels from now on (empty: none).
    labels: Vec<String>,
}

#[derive(Serialize)]
pub struct RowLabelsResult {
    labels: Vec<String>,
}

/// PATCH /api/orgs/{org}/statement-transactions/{id} — set a row's labels.
/// (Routed by `statement_rows`, with the row's other endpoints.)
pub async fn set_row_labels(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath((slug, id)): UrlPath<(String, i64)>,
    Json(body): Json<RowLabelsBody>,
) -> Result<Json<RowLabelsResult>, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::WriteStatements).await?;
    let labels = canonical_names(&state.db, org.id, &body.labels).await?;
    if !set_labels(&state.db, org.id, id, &labels)
        .await
        .map_err(db_error)?
    {
        return Err(not_found("Row not found."));
    }
    tracing::info!(org = %org.slug, row = id, ?labels, user = user.id, "row labels set");
    let labels = row_labels(&state.db, org.id, &[id])
        .await
        .map_err(db_error)?
        .remove(&id)
        .unwrap_or_default();
    Ok(Json(RowLabelsResult { labels }))
}

/// Makes `labels` (names on the org's list) exactly row `row_id`'s labels; false if the org has
/// no such row.
pub async fn set_labels(db: &Db, org_id: i64, row_id: i64, labels: &[String]) -> db::Result<bool> {
    let names = serde_json::to_string(labels).expect("names serialise");
    let mut batch = db::Batch::new();
    let found = batch.push(
        "SELECT count(*) FROM statement_transactions WHERE id = ? AND org_id = ?",
        params![row_id, org_id],
    );
    batch.push(
        "DELETE FROM statement_transaction_labels
         WHERE transaction_id = (SELECT id FROM statement_transactions WHERE id = ?1 AND org_id = ?2)",
        params![row_id, org_id],
    );
    batch.push(
        "INSERT OR IGNORE INTO statement_transaction_labels (transaction_id, label_id)
         SELECT t.id, l.id FROM statement_transactions t
         JOIN statement_labels l ON l.org_id = t.org_id
         JOIN json_each(?3) j ON l.name = j.value
         WHERE t.id = ?1 AND t.org_id = ?2",
        params![row_id, org_id, names],
    );
    batch.push(
        "UPDATE statement_transactions SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ? AND org_id = ?",
        params![row_id, org_id],
    );
    let mut results = db::run(db, batch).await?;
    Ok(results
        .swap_remove(found)
        .into_first()
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        > 0)
}

/// The labels of the org's rows `ids` (rows without any are left out), in name order.
pub async fn row_labels(
    db: &Db,
    org_id: i64,
    ids: &[i64],
) -> db::Result<HashMap<i64, Vec<String>>> {
    let ids = serde_json::to_string(ids).expect("ids serialise");
    let pairs: Vec<(i64, String)> = db::query_as(
        "SELECT t.id, l.name FROM statement_transactions t
         JOIN json_each(?) j ON t.id = j.value
         JOIN statement_transaction_labels tl ON tl.transaction_id = t.id
         JOIN statement_labels l ON l.id = tl.label_id
         WHERE t.org_id = ?
         ORDER BY t.id, l.name COLLATE NOCASE",
    )
    .bind(ids)
    .bind(org_id)
    .fetch_all(db)
    .await?;
    let mut out: HashMap<i64, Vec<String>> = HashMap::new();
    for (id, name) in pairs {
        out.entry(id).or_default().push(name);
    }
    Ok(out)
}

#[derive(Deserialize)]
struct BulkBody {
    /// Row ids (`statement_transactions.id`).
    rows: Vec<i64>,
    #[serde(default)]
    add: Vec<String>,
    #[serde(default)]
    remove: Vec<String>,
}

#[derive(Serialize)]
struct BulkResult {
    /// Each row's labels after the change, by row id (rows of other orgs are left out).
    rows: HashMap<i64, Vec<String>>,
}

/// POST /api/orgs/{org}/statement-transactions/labels — `{rows, add, remove}`: adds labels to
/// many rows and takes labels off them, in one transaction.
async fn change_rows(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath(slug): UrlPath<String>,
    Json(body): Json<BulkBody>,
) -> Result<Json<BulkResult>, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::WriteStatements).await?;
    if body.rows.len() > MAX_BULK_ROWS {
        return Err(bad_request(&format!(
            "At most {MAX_BULK_ROWS} rows can be changed at once."
        )));
    }
    let add = canonical_names(&state.db, org.id, &body.add).await?;
    let remove = canonical_names(&state.db, org.id, &body.remove).await?;
    change_labels(&state.db, org.id, &body.rows, &add, &remove)
        .await
        .map_err(db_error)?;
    tracing::info!(org = %org.slug, rows = body.rows.len(), ?add, ?remove, user = user.id, "row labels changed");
    Ok(Json(BulkResult {
        rows: row_labels(&state.db, org.id, &body.rows)
            .await
            .map_err(db_error)?,
    }))
}

/// Adds `add` to the org's rows `rows` and takes `remove` off them (names on the list).
pub async fn change_labels(
    db: &Db,
    org_id: i64,
    rows: &[i64],
    add: &[String],
    remove: &[String],
) -> db::Result<()> {
    let rows = serde_json::to_string(rows).expect("ids serialise");
    let add = serde_json::to_string(add).expect("names serialise");
    let remove = serde_json::to_string(remove).expect("names serialise");
    let mut batch = db::Batch::new();
    batch.push(
        "DELETE FROM statement_transaction_labels
         WHERE transaction_id IN (SELECT t.id FROM statement_transactions t
                                  JOIN json_each(?1) j ON t.id = j.value WHERE t.org_id = ?2)
           AND label_id IN (SELECT l.id FROM statement_labels l
                            JOIN json_each(?3) j ON l.name = j.value WHERE l.org_id = ?2)",
        params![rows.clone(), org_id, remove],
    );
    batch.push(
        "INSERT OR IGNORE INTO statement_transaction_labels (transaction_id, label_id)
         SELECT t.id, l.id FROM statement_transactions t
         JOIN json_each(?1) r ON t.id = r.value
         JOIN statement_labels l ON l.org_id = t.org_id
         JOIN json_each(?3) j ON l.name = j.value
         WHERE t.org_id = ?2",
        params![rows.clone(), org_id, add],
    );
    batch.push(
        "UPDATE statement_transactions SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE org_id = ?2 AND id IN (SELECT value FROM json_each(?1))",
        params![rows, org_id],
    );
    db::run(db, batch).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_trimmed_and_bounded() {
        assert_eq!(clean_name("  FEES ").unwrap(), "FEES");
        assert!(clean_name("  ").is_err());
        assert!(clean_name(&"x".repeat(101)).is_err());
        assert!(clean_name("A\u{7}B").is_err());
        assert!(clean_name("Rent, utilities").is_err());
    }

    async fn exec(db: &Db, sql: &'static str) {
        db::query(sql).execute(db).await.unwrap();
    }

    async fn rules(db: &Db) -> Vec<String> {
        db::query_scalar("SELECT label FROM statement_label_rules ORDER BY org_id")
            .fetch_all(db)
            .await
            .unwrap()
    }

    /// Two orgs, each with an account and the label Fees (ids 1 and 2); org 1 also has Rent (3).
    async fn setup() -> Db {
        let db = db::test_db().await;
        exec(
            &db,
            "INSERT INTO organisations (id, slug, name) VALUES (1, 'a', 'A'), (2, 'b', 'B')",
        )
        .await;
        exec(&db, "INSERT INTO statement_accounts (id, org_id, name) VALUES (1, 1, 'Main'), (2, 2, 'Main')").await;
        exec(
            &db,
            "INSERT INTO statement_labels (id, org_id, name) VALUES (1, 1, 'Fees'), (2, 2, 'Fees'), (3, 1, 'Rent')",
        )
        .await;
        exec(&db, "INSERT INTO statement_transactions (id, org_id, account_id, txn_id, date, amount_cents, description, currency)
                   VALUES (1, 1, 1, 1, '2026-01-01', 100, 'x', 'ZAR'),
                          (2, 1, 1, 2, '2026-01-01', 100, 'y', 'ZAR'),
                          (3, 2, 2, 1, '2026-01-01', 100, 'x', 'ZAR')").await;
        db
    }

    #[tokio::test]
    async fn rename_moves_rules_and_only_in_its_org() {
        let db = setup().await;
        exec(
            &db,
            "INSERT INTO statement_label_rules (org_id, account_id, position, label, contains)
                   VALUES (1, 1, 0, 'Fees', '[]'), (2, 2, 0, 'Fees', '[]')",
        )
        .await;
        set_labels(&db, 1, 1, &["Fees".into()]).await.unwrap();

        assert_eq!(
            rename(&db, 1, 1, "Charges").await.unwrap(),
            Some("Fees".into())
        );
        assert_eq!(rules(&db).await, ["Charges", "Fees"]);
        // Rows hold the label by id: the row has the new name.
        assert_eq!(row_labels(&db, 1, &[1]).await.unwrap()[&1], ["Charges"]);

        // Another org's id, or none at all: nothing found, nothing changed.
        assert_eq!(rename(&db, 1, 2, "Other").await.unwrap(), None);
        assert_eq!(rename(&db, 1, 99, "Other").await.unwrap(), None);

        // A name taken in the org fails and rolls the whole rename back.
        let err = rename(&db, 1, 1, "rent").await.unwrap_err();
        assert!(err.is_unique_violation());
        assert_eq!(rules(&db).await, ["Charges", "Fees"]);
    }

    #[tokio::test]
    async fn rename_follows_into_quick_filters_in_its_org_only() {
        let db = setup().await;
        exec(
            &db,
            "INSERT INTO statement_filter_groups (id, org_id, position, name, grid)
                   VALUES (1, 1, 0, 'G', 'statement'), (2, 2, 0, 'G', 'statement')",
        )
        .await;
        exec(
            &db,
            r#"INSERT INTO statement_quick_filters (org_id, group_id, position, name, expression)
                     VALUES (1, 1, 0, 'Both', 'label IN (''Rent'', ''Fees'')'),
                            (1, 1, 1, 'Rent', 'label = ''Rent'''),
                            (2, 2, 0, 'Theirs', 'label = ''Fees''')"#,
        )
        .await;

        rename(&db, 1, 1, "Charges").await.unwrap();
        let expressions: Vec<String> = db::query_scalar(
            "SELECT expression FROM statement_quick_filters ORDER BY org_id, position",
        )
        .fetch_all(&db)
        .await
        .unwrap();
        assert_eq!(
            expressions,
            [
                "label IN ('Rent', 'Charges')",
                "label = 'Rent'",
                "label = 'Fees'"
            ]
        );
    }

    #[tokio::test]
    async fn rows_get_their_labels_set_added_and_taken_off_within_their_org() {
        let db = setup().await;
        // Set: exactly these (names as on the list), and only on the org's own rows.
        assert!(set_labels(&db, 1, 1, &["Fees".into(), "Rent".into()])
            .await
            .unwrap());
        assert!(!set_labels(&db, 1, 3, &["Fees".into()]).await.unwrap());
        assert!(!set_labels(&db, 2, 1, &["Fees".into()]).await.unwrap());
        assert_eq!(row_labels(&db, 1, &[1, 2, 3]).await.unwrap().len(), 1);
        assert_eq!(
            row_labels(&db, 1, &[1]).await.unwrap()[&1],
            ["Fees", "Rent"]
        );
        set_labels(&db, 1, 1, &["Rent".into()]).await.unwrap();
        assert_eq!(row_labels(&db, 1, &[1]).await.unwrap()[&1], ["Rent"]);

        // Many rows at once: Fees added to both (row 3 is another org's: untouched), Rent taken off.
        change_labels(&db, 1, &[1, 2, 3], &["Fees".into()], &["Rent".into()])
            .await
            .unwrap();
        let now = row_labels(&db, 1, &[1, 2]).await.unwrap();
        assert_eq!(
            (now[&1].as_slice(), now[&2].as_slice()),
            (&["Fees".to_string()][..], &["Fees".to_string()][..])
        );
        assert!(row_labels(&db, 2, &[3]).await.unwrap().is_empty());

        // The list's counts follow.
        let fees = org_labels(&db, 1).await.unwrap();
        assert_eq!((fees[0].name.as_str(), fees[0].rows), ("Fees", 2));
    }
}
