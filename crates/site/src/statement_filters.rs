//! Quick filters, per organisation (`/portal/<org>/statements/filters`): named SQL expressions
//! (`filter_sql.rs`) in groups, each group belonging to one grid.
//!
//! On a grid, toggled filters in one group combine with OR and groups with AND (tax year 2024/25 or
//! 2025/26, and rent or utilities). The Statement grid's filters work on rows (`label = 'RENT'`,
//! `day() >= '2025-03-01'`), the Summary grid's on months (`closing < 0`). The grids send the
//! toggled filters with their request and the server applies them in SQL; this module keeps the
//! definitions. They're saved as a whole list, like label rules, and every expression is checked
//! against its grid's fields when saved.
//!
//! A label rename follows into the Statement grid's expressions (`label = 'Old'` becomes
//! `label = 'New'`, the rest as written), and a label a filter compares `label` with counts as
//! in use ([`using_label`]).
//!
//! API: GET (`read-statements`), PUT (`write-statements`).

use crate::db::{self, Db};
use std::{collections::HashSet, sync::Arc};

use axum::{
    extract::{Path as UrlPath, State},
    response::Response,
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use statements_pdf::DateBasis;

use crate::{
    api::{bad_request, db_error},
    auth::CurrentUser,
    filter_sql::{self, Grid},
    params,
    rbac::{self, Permission},
    AppState,
};

const MAX_GROUPS: usize = 20;
const MAX_FILTERS_PER_GROUP: usize = 50;
const MAX_NAME_CHARS: usize = 60;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route(
        "/api/orgs/{org}/statement-filters",
        get(get_filters).put(put_filters),
    )
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GroupJson {
    pub name: String,
    #[serde(default)]
    pub grid: Grid,
    #[serde(default)]
    pub filters: Vec<FilterJson>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct FilterJson {
    pub name: String,
    /// A SQLite `WHERE` expression over the group's grid's fields.
    pub expression: String,
}

#[derive(Deserialize)]
struct PutBody {
    groups: Vec<GroupJson>,
}

/// GET /api/orgs/{org}/statement-filters — the org's groups (every grid's), in order.
async fn get_filters(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath(slug): UrlPath<String>,
) -> Result<Json<Vec<GroupJson>>, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::ReadStatements).await?;
    Ok(Json(load(&state.db, org.id).await.map_err(db_error)?))
}

/// PUT /api/orgs/{org}/statement-filters — replace every group; returns them as saved.
async fn put_filters(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath(slug): UrlPath<String>,
    Json(body): Json<PutBody>,
) -> Result<Json<Vec<GroupJson>>, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::WriteStatements).await?;
    let groups = validate(body.groups)?;
    save(&state.db, org.id, &groups).await.map_err(db_error)?;
    tracing::info!(org = %org.slug, groups = groups.len(), user = user.id, "quick filters saved");
    Ok(Json(load(&state.db, org.id).await.map_err(db_error)?))
}

#[derive(Deserialize)]
struct GroupRow {
    id: i64,
    name: String,
    grid: String,
}

#[derive(Deserialize)]
struct FilterRow {
    group_id: i64,
    name: String,
    expression: String,
}

pub async fn load(db: &Db, org_id: i64) -> db::Result<Vec<GroupJson>> {
    let groups: Vec<GroupRow> = db::query_as(
        "SELECT id, name, grid FROM statement_filter_groups WHERE org_id = ? ORDER BY position, id",
    )
    .bind(org_id)
    .fetch_all(db)
    .await?;
    let filters: Vec<FilterRow> = db::query_as(
        "SELECT group_id, name, expression FROM statement_quick_filters
         WHERE org_id = ? ORDER BY position, id",
    )
    .bind(org_id)
    .fetch_all(db)
    .await?;
    Ok(groups
        .into_iter()
        .map(|g| GroupJson {
            grid: Grid::from_str(&g.grid),
            filters: filters
                .iter()
                .filter(|f| f.group_id == g.id)
                .map(|f| FilterJson {
                    name: f.name.clone(),
                    expression: f.expression.clone(),
                })
                .collect(),
            name: g.name,
        })
        .collect())
}

/// One transaction: the org's groups are replaced. Each group's filters find it as the newest
/// group (the batch is the only writer while it runs).
async fn save(db: &Db, org_id: i64, groups: &[GroupJson]) -> db::Result<()> {
    let mut batch = db::Batch::new();
    batch.push(
        "DELETE FROM statement_quick_filters WHERE org_id = ?",
        params![org_id],
    );
    batch.push(
        "DELETE FROM statement_filter_groups WHERE org_id = ?",
        params![org_id],
    );
    for (position, g) in groups.iter().enumerate() {
        batch.push(
            "INSERT INTO statement_filter_groups (org_id, position, name, grid) VALUES (?, ?, ?, ?)",
            params![org_id, position as i64, g.name.clone(), g.grid.as_str()],
        );
        for (position, f) in g.filters.iter().enumerate() {
            batch.push(
                "INSERT INTO statement_quick_filters (org_id, group_id, position, name, expression)
                 VALUES (?1, (SELECT max(id) FROM statement_filter_groups WHERE org_id = ?1),
                         ?2, ?3, ?4)",
                params![
                    org_id,
                    position as i64,
                    f.name.clone(),
                    f.expression.clone()
                ],
            );
        }
    }
    db::run(db, batch).await?;
    Ok(())
}

/// Checked and tidied (names and expressions trimmed), or a 400 naming the first problem: an
/// expression that can't be used says why and where.
fn validate(groups: Vec<GroupJson>) -> Result<Vec<GroupJson>, Response> {
    if groups.len() > MAX_GROUPS {
        return Err(bad_request(&format!("At most {MAX_GROUPS} groups.")));
    }
    let mut group_names = HashSet::new();
    let mut checked = Vec::with_capacity(groups.len());
    for (gi, mut g) in groups.into_iter().enumerate() {
        let where_g = format!("Group {}", gi + 1);
        g.name = name(&g.name).map_err(|e| bad_request(&format!("{where_g}: {e}.")))?;
        // Each grid edits its own groups, so names only need to differ within a grid.
        if !group_names.insert((g.grid, g.name.to_lowercase())) {
            return Err(bad_request(&format!(
                "{where_g}: there's already a group called {:?}.",
                g.name
            )));
        }
        let where_g = format!("Group {:?}", g.name);
        if g.filters.len() > MAX_FILTERS_PER_GROUP {
            return Err(bad_request(&format!(
                "{where_g}: at most {MAX_FILTERS_PER_GROUP} filters."
            )));
        }
        let mut names = HashSet::new();
        for (fi, f) in g.filters.iter_mut().enumerate() {
            f.name = name(&f.name)
                .map_err(|e| bad_request(&format!("{where_g}, filter {}: {e}.", fi + 1)))?;
            if !names.insert(f.name.to_lowercase()) {
                return Err(bad_request(&format!(
                    "{where_g}: there's already a filter called {:?}.",
                    f.name
                )));
            }
            f.expression = f.expression.trim().to_string();
            // Whether it can be used doesn't depend on the date basis.
            filter_sql::compile(&f.expression, g.grid.fields(), DateBasis::Transaction)
                .map_err(|e| bad_request(&format!("{where_g}, filter {:?}: {e}.", f.name)))?;
        }
        checked.push(g);
    }
    Ok(checked)
}

fn name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(format!(
            "give it a name of up to {MAX_NAME_CHARS} characters"
        ));
    }
    Ok(name.to_string())
}

/// How many of the org's Statement-grid filters compare `label` with `name` (any case).
pub async fn using_label(db: &Db, org_id: i64, name: &str) -> db::Result<usize> {
    Ok(statement_expressions(db, org_id)
        .await?
        .iter()
        .filter(|(_, e)| {
            filter_sql::label_names(e)
                .iter()
                .any(|n| n.eq_ignore_ascii_case(name))
        })
        .count())
}

/// The org's Statement-grid filters that compare `label` with `old`, rewritten to `new`: (filter id,
/// new expression), for a rename to save with the rest.
pub async fn renamed_label(
    db: &Db,
    org_id: i64,
    old: &str,
    new: &str,
) -> db::Result<Vec<(i64, String)>> {
    Ok(statement_expressions(db, org_id)
        .await?
        .into_iter()
        .filter_map(|(id, e)| Some((id, filter_sql::rename_label(&e, old, new)?)))
        .collect())
}

async fn statement_expressions(db: &Db, org_id: i64) -> db::Result<Vec<(i64, String)>> {
    #[derive(Deserialize)]
    struct Row {
        id: i64,
        expression: String,
    }
    let rows: Vec<Row> = db::query_as(
        "SELECT f.id, f.expression FROM statement_quick_filters f
         JOIN statement_filter_groups g ON g.id = f.group_id
         WHERE f.org_id = ? AND g.grid = 'statement'",
    )
    .bind(org_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|r| (r.id, r.expression)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn setup() -> (Db, i64) {
        let db = db::test_db().await;
        let org: i64 = db::query_scalar(
            "INSERT INTO organisations (slug, name) VALUES ('a', 'A') RETURNING id",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        (db, org)
    }

    fn filter(name: &str, expression: &str) -> FilterJson {
        FilterJson {
            name: name.into(),
            expression: expression.into(),
        }
    }

    fn group(name: &str, grid: Grid, filters: Vec<FilterJson>) -> GroupJson {
        GroupJson {
            name: name.into(),
            grid,
            filters,
        }
    }

    #[tokio::test]
    async fn saved_groups_come_back_tidied_and_in_order() {
        let (db, org) = setup().await;
        let groups = validate(vec![
            group(
                " Tax year ",
                Grid::Statement,
                vec![filter(
                    " 2025/26 ",
                    "  day() >= '2025-03-01' AND day() < '2026-03-01' ",
                )],
            ),
            group(
                "Overdrawn",
                Grid::Summary,
                vec![filter("Below zero", "closing < 0")],
            ),
        ])
        .unwrap();
        save(&db, org, &groups).await.unwrap();
        let loaded = load(&db, org).await.unwrap();
        assert_eq!(
            loaded,
            [
                group(
                    "Tax year",
                    Grid::Statement,
                    vec![filter(
                        "2025/26",
                        "day() >= '2025-03-01' AND day() < '2026-03-01'"
                    )]
                ),
                group(
                    "Overdrawn",
                    Grid::Summary,
                    vec![filter("Below zero", "closing < 0")]
                ),
            ]
        );
    }

    #[test]
    fn bad_filters_are_refused() {
        let refused = |groups: Vec<GroupJson>| validate(groups).is_err();
        // Each grid's own fields only.
        assert!(refused(vec![group(
            "G",
            Grid::Summary,
            vec![filter("F", "label = 'RENT'")]
        )]));
        assert!(refused(vec![group(
            "G",
            Grid::Statement,
            vec![filter("F", "closing < 0")]
        )]));
        assert!(refused(vec![group(
            "G",
            Grid::Statement,
            vec![filter("F", "label = ")]
        )]));
        assert!(refused(vec![group(
            "G",
            Grid::Statement,
            vec![filter("F", "")]
        )]));
        assert!(refused(vec![group(" ", Grid::Statement, vec![])]));
        assert!(refused(vec![
            group("G", Grid::Statement, vec![]),
            group("g", Grid::Statement, vec![])
        ]));
        // The same name in each grid is fine: each grid edits its own.
        assert!(validate(vec![
            group("Years", Grid::Statement, vec![]),
            group("years", Grid::Summary, vec![])
        ])
        .is_ok());
        assert!(refused(vec![group(
            "G",
            Grid::Statement,
            vec![filter("F", "true"), filter("f", "true")]
        )]));
    }

    #[test]
    fn what_the_migration_writes_can_be_used() {
        // Migration 0020's conversions of the old filters (with 0022's `type` -> `label`).
        for e in [
            "day() >= '2025-03-01' AND day() < '2026-03-01'",
            "day() >= '2025-03-01' AND day() <= '2026-02-28' AND label IN ('Rent', 'O''Brien fees')",
            "(description LIKE '%uber%' OR description LIKE '%50% off%')",
            "amount >= -100.5 AND amount <= 1000.0",
            "true",
        ] {
            filter_sql::compile(e, &filter_sql::STATEMENT, DateBasis::Transaction)
                .unwrap_or_else(|err| panic!("{e}: {err}"));
        }
    }

    #[tokio::test]
    async fn label_uses_and_renames_are_the_statement_grids() {
        let (db, org) = setup().await;
        let groups = validate(vec![
            group(
                "Kinds",
                Grid::Statement,
                vec![
                    filter("Fees", "label = 'fees' OR description LIKE '%fee%'"),
                    filter("Not fees", "label NOT IN ('Fees', 'Rent')"),
                    filter("Rent", "label = 'Rent'"),
                ],
            ),
            group(
                "Months",
                Grid::Summary,
                vec![filter("Big", "outgoing > 1000")],
            ),
        ])
        .unwrap();
        save(&db, org, &groups).await.unwrap();
        assert_eq!(using_label(&db, org, "FEES").await.unwrap(), 2);
        assert_eq!(using_label(&db, org, "Utilities").await.unwrap(), 0);
        let renamed = renamed_label(&db, org, "Fees", "Charges").await.unwrap();
        let expressions: Vec<&str> = renamed.iter().map(|(_, e)| e.as_str()).collect();
        assert_eq!(
            expressions,
            [
                "label = 'Charges' OR description LIKE '%fee%'",
                "label NOT IN ('Charges', 'Rent')"
            ]
        );
    }
}
