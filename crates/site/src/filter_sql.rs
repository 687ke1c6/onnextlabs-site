//! Quick filter expressions: a SQLite `WHERE` expression the user writes, checked before it runs.
//!
//! `label IN ('EXP', 'ABC') AND day() >= '2025-03-01'` is parsed with `sqlparser` (SQLite dialect),
//! then walked: only what's allowed here gets through, and it's written out again as SQL with every
//! value a bound parameter. The user's text never reaches the database as SQL, so it can't read
//! other tables, other organisations' rows, or anything else, however it's written.
//!
//! Allowed:
//! - **fields** from the grid's list ([`Fields`]), as bare names; each maps to fixed SQL. Unknown
//!   names are refused.
//! - **`label`**, a row's labels (a row has any number): `label = 'X'` is true when X is one of
//!   them, `label IN ('X', 'Y')` when either is, `label LIKE 'X%'` when one matches; `!=`, `NOT IN`
//!   and `NOT LIKE` when none does; `label IS NULL` when the row has no labels. `label` can't be
//!   used any other way.
//! - **values**: text in 'single' or "double" quotes (double quotes are text here, not names, as
//!   people expect), numbers, `true`/`false`, `null`.
//! - **operators**: `=` `==` `!=` `<>` `<` `<=` `>` `>=`, `AND` `OR` `NOT`, `+ - * / %`, `||`,
//!   `LIKE` / `NOT LIKE`, `IN (…)` / `NOT IN (…)`, `BETWEEN` / `NOT BETWEEN`, `IS [NOT] NULL`, and
//!   parentheses.
//! - **functions**: `coalesce`, `lower`, `upper`, `substr`, `length`, `abs`, `round`, `strftime`, and
//!   `day()`: the date a row counts on, which follows the effective-date toggle ([`DateBasis`]).
//!
//! Everything else (subqueries, other functions, `CASE`, casts, placeholders, other quoting) is refused
//! with the reason and where it is.
//!
//! API: `POST /api/orgs/{org}/statement-accounts/{id}/filter-check` tries an expression on a bank
//! account's rows (`read-statements`); `GET /api/statement-filter-fields` lists what expressions
//! can use, for the editor.
//!
//! **Comparisons are two-valued.** In SQL, comparing with a missing value is neither true nor false,
//! so `description != 'X'` would quietly leave out rows without one. Here every comparison is true or
//! false, and a negated one (`!=`, `NOT IN`, `NOT LIKE`, `NOT BETWEEN`, `NOT (…)`) is true for a
//! missing value: rows without labels *are* "not RENT". **Text comparisons ignore case**, as the
//! label and description filters always have.

use std::sync::Arc;

use axum::{
    extract::{Path as UrlPath, State},
    response::Response,
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use sqlparser::ast::{
    BinaryOperator, Expr, FunctionArg, FunctionArgExpr, FunctionArguments, InTarget,
    ObjectNamePart, Spanned, UnaryOperator, Value as SqlValue,
};
use sqlparser::dialect::SQLiteDialect;
use sqlparser::parser::Parser;
use sqlparser::tokenizer::{Location, Token};
use statements_pdf::DateBasis;

use crate::{
    api::{bad_request, db_error},
    auth::CurrentUser,
    db::{self, Value},
    rbac::{self, Permission},
    statement_accounts, statement_summary, AppState,
};

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/api/orgs/{org}/statement-accounts/{id}/filter-check",
            post(check),
        )
        .route("/api/statement-filter-fields", get(fields))
}

#[derive(Deserialize)]
struct CheckBody {
    expression: String,
    #[serde(default)]
    date_basis: DateBasis,
    /// Which grid's fields it uses (and what it's counted against: rows or months).
    #[serde(default)]
    grid: Grid,
}

/// The grids quick filters belong to; each has its own fields.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "lowercase")]
pub enum Grid {
    /// The Statement grid: rows.
    #[default]
    Statement,
    /// The Summary grid: months.
    Summary,
}

impl Grid {
    pub fn fields(self) -> &'static Fields {
        match self {
            Grid::Statement => &STATEMENT,
            Grid::Summary => &SUMMARY,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Grid::Statement => "statement",
            Grid::Summary => "summary",
        }
    }

    pub fn from_str(s: &str) -> Grid {
        if s == "summary" {
            Grid::Summary
        } else {
            Grid::Statement
        }
    }
}

/// Whether an expression can be used and, if it can, how many of the account's rows it matches
/// (of how many); if not, why.
#[derive(Serialize, Debug, PartialEq)]
struct CheckResult {
    valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    matches: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    total: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<FilterError>,
}

/// POST /api/orgs/{org}/statement-accounts/{id}/filter-check — `{expression, date_basis, grid}`:
/// the account's rows (or months, for the Summary grid) it matches, or why it can't be used (with
/// where). For the filter editor, as people type; a bad expression isn't an HTTP error.
async fn check(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath((slug, id)): UrlPath<(String, i64)>,
    Json(body): Json<CheckBody>,
) -> Result<Json<CheckResult>, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::ReadStatements).await?;
    let account = statement_accounts::find(&state.db, org.id, id).await?;
    let compiled = match compile(&body.expression, body.grid.fields(), body.date_basis) {
        Ok(c) => c,
        Err(error) => {
            return Ok(Json(CheckResult {
                valid: false,
                matches: None,
                total: None,
                error: Some(error),
            }))
        }
    };
    let result = match body.grid {
        Grid::Statement => count(&state.db, account.id, &compiled).await,
        Grid::Summary => {
            let all = statement_summary::months(&state.db, &account, body.date_basis, None).await;
            let matching =
                statement_summary::months(&state.db, &account, body.date_basis, Some(&compiled))
                    .await;
            all.and_then(|all| {
                matching.map(|m| CheckResult {
                    valid: true,
                    matches: Some(m.len() as i64),
                    total: Some(all.len() as i64),
                    error: None,
                })
            })
        }
    };
    Ok(Json(result.map_err(db_error)?))
}

/// How many of the account's rows `compiled` matches, of how many.
async fn count(db: &db::Db, account_id: i64, compiled: &Compiled) -> db::Result<CheckResult> {
    #[derive(Deserialize)]
    struct Counts {
        matches: i64,
        total: i64,
    }
    let mut q = db::query_as::<Counts>(db::Trusted(format!(
        "SELECT coalesce(sum({}), 0) AS matches, count(*) AS total
         FROM statement_transactions t WHERE t.account_id = ?",
        compiled.sql
    )));
    for p in &compiled.params {
        q = q.bind(p.clone());
    }
    let c = q.bind(account_id).fetch_one(db).await?;
    Ok(CheckResult {
        valid: true,
        matches: Some(c.matches),
        total: Some(c.total),
        error: None,
    })
}

#[derive(Serialize)]
struct FieldInfo {
    name: &'static str,
    about: &'static str,
}

#[derive(Serialize)]
struct FieldList {
    statement: Vec<FieldInfo>,
    summary: Vec<FieldInfo>,
    functions: Vec<FieldInfo>,
}

/// GET /api/statement-filter-fields — what expressions can use, for the editor.
async fn fields(_user: CurrentUser) -> Json<FieldList> {
    let info = |f: &Field| FieldInfo {
        name: f.name,
        about: f.about,
    };
    Json(FieldList {
        statement: STATEMENT.fields.iter().map(info).collect(),
        summary: SUMMARY.fields.iter().map(info).collect(),
        functions: FUNCTIONS
            .iter()
            .map(|&(name, about)| FieldInfo { name, about })
            .collect(),
    })
}

/// The functions expressions can use, for the editor.
const FUNCTIONS: [(&str, &str); 9] = [
    (
        "day()",
        "The date a row counts on: its effective date when \"Use effective dates\" is on, else its date",
    ),
    ("coalesce(a, b, …)", "The first of them that isn't null"),
    ("lower(text)", "In lower case"),
    ("upper(text)", "In upper case"),
    ("substr(text, start, length)", "Part of the text (start counts from 1)"),
    ("length(text)", "How many characters"),
    ("abs(number)", "Without its sign"),
    ("round(number, digits)", "Rounded (to whole numbers without digits)"),
    ("strftime(format, date)", "Part of a date, e.g. strftime('%Y', day()) is the year"),
];

/// Longest expression accepted, in characters.
pub const MAX_CHARS: usize = 1000;
/// How deeply expressions may nest.
const MAX_DEPTH: usize = 32;
/// How many values one expression may hold.
const MAX_VALUES: usize = 200;

/// What a field holds: decides how comparisons treat it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Compared ignoring case.
    Text,
    /// `YYYY-MM-DD` (or `YYYY-MM`) text, compared as written.
    Date,
    Number,
    Bool,
    /// A row's labels: only compared as the module docs say ([`label_exists`]).
    Labels,
}

/// A name an expression can use, and the SQL it stands for.
#[derive(Debug, Clone, Copy)]
pub struct Field {
    pub name: &'static str,
    pub sql: &'static str,
    pub kind: Kind,
    /// What it is, for the editor.
    pub about: &'static str,
}

/// The names a grid's expressions can use, and what `day()` means there.
pub struct Fields {
    pub fields: &'static [Field],
    /// `day()`'s SQL for each date basis; `None`: the grid has no `day()`.
    pub day: Option<(&'static str, &'static str)>,
}

impl Fields {
    fn get(&self, name: &str) -> Option<&Field> {
        self.fields
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(name))
    }

    fn day_sql(&self, basis: DateBasis) -> Option<&'static str> {
        self.day.map(|(transaction, effective)| match basis {
            DateBasis::Transaction => transaction,
            DateBasis::Effective => effective,
        })
    }
}

/// The Statement grid's fields: a row of `statement_transactions` as `t`.
pub const STATEMENT: Fields = Fields {
    fields: &[
        Field {
            name: "date",
            sql: "t.date",
            kind: Kind::Date,
            about: "The transaction date, e.g. '2025-03-01'",
        },
        Field {
            name: "effective_date",
            sql: "t.effective_date",
            kind: Kind::Date,
            about: "The effective date, where the row has one (else null)",
        },
        Field {
            name: "month",
            sql: "substr(coalesce(t.effective_date, t.date), 1, 7)",
            kind: Kind::Date,
            about: "The month the row belongs to, as the Month column shows it: its effective date's, else its date's, e.g. '2025-03'",
        },
        Field {
            name: "description",
            sql: "t.description",
            kind: Kind::Text,
            about: "The description",
        },
        Field {
            name: "label",
            sql: "",
            kind: Kind::Labels,
            about: "The row's labels: label = 'RENT' is true when RENT is one of them, label IN ('A', 'B') when either is, label IS NULL when it has none",
        },
        Field {
            name: "amount",
            sql: "(t.amount_cents / 100.0)",
            kind: Kind::Number,
            about: "The amount in rands: money in positive, money out negative",
        },
        Field {
            name: "amount_cents",
            sql: "t.amount_cents",
            kind: Kind::Number,
            about: "The amount in cents",
        },
        Field {
            name: "currency",
            sql: "t.currency",
            kind: Kind::Text,
            about: "The currency, e.g. 'ZAR'",
        },
        Field {
            name: "hand_added",
            sql: "t.hand_added",
            kind: Kind::Bool,
            about: "Added by hand (a split, or a Google Sheet row without an id): true or false",
        },
    ],
    day: Some(("t.date", "coalesce(t.effective_date, t.date)")),
};

/// The Summary grid's fields: a month of `statement_summary`'s table as `m`.
pub const SUMMARY: Fields = Fields {
    fields: &[
        Field {
            name: "month",
            sql: "m.month",
            kind: Kind::Date,
            about: "The month, e.g. '2025-03'",
        },
        Field {
            name: "incoming",
            sql: "(m.incoming_cents / 100.0)",
            kind: Kind::Number,
            about: "Money in during the month, in rands",
        },
        Field {
            name: "outgoing",
            sql: "(m.outgoing_cents / 100.0)",
            kind: Kind::Number,
            about: "Money out during the month, in rands (a positive number)",
        },
        Field {
            name: "net",
            sql: "(m.net_cents / 100.0)",
            kind: Kind::Number,
            about: "Incoming less outgoing, in rands",
        },
        Field {
            name: "opening",
            sql: "(m.opening_cents / 100.0)",
            kind: Kind::Number,
            about: "The balance at the start of the month (null without a starting balance)",
        },
        Field {
            name: "closing",
            sql: "(m.closing_cents / 100.0)",
            kind: Kind::Number,
            about: "The balance at the end of the month (null without a starting balance)",
        },
        Field {
            name: "rows",
            sql: "m.rows",
            kind: Kind::Number,
            about: "How many rows the month has",
        },
    ],
    day: None,
};

/// A quick filter toggled on a grid, as the page sends it.
#[derive(Deserialize, Clone, Debug)]
pub struct ToggledFilter {
    /// For messages.
    pub name: String,
    pub expression: String,
}

/// How many quick filters can be toggled at once.
const MAX_TOGGLED: usize = 200;

/// The toggled filters (by group) checked against `grid`'s fields and combined ([`combine`]); a 400
/// naming the first that can't be used.
pub fn compile_toggled(
    groups: &[Vec<ToggledFilter>],
    grid: Grid,
    basis: DateBasis,
) -> Result<Option<Compiled>, Response> {
    if groups.iter().map(Vec::len).sum::<usize>() > MAX_TOGGLED {
        return Err(bad_request(&format!(
            "At most {MAX_TOGGLED} quick filters can be on at once."
        )));
    }
    let compiled = groups
        .iter()
        .map(|group| {
            group
                .iter()
                .map(|f| {
                    compile(&f.expression, grid.fields(), basis).map_err(|e| {
                        bad_request(&format!(
                            "The quick filter {:?} can't be used: {e}. Edit it in Quick filters.",
                            f.name
                        ))
                    })
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(combine(compiled))
}

/// Toggled quick filters as one condition: within a group any of them (OR), across groups all
/// (AND). `None` when nothing is toggled.
pub fn combine(groups: Vec<Vec<Compiled>>) -> Option<Compiled> {
    let mut sql = Vec::new();
    let mut params = Vec::new();
    for group in groups.into_iter().filter(|g| !g.is_empty()) {
        let any: Vec<String> = group
            .into_iter()
            .map(|c| {
                params.extend(c.params);
                format!("coalesce({}, 0)", c.sql)
            })
            .collect();
        sql.push(format!("({})", any.join(" OR ")));
    }
    (!sql.is_empty()).then(|| Compiled {
        sql: format!("({})", sql.join(" AND ")),
        params,
    })
}

/// The label names an expression compares `label` with (`label = 'X'`, `label != 'X'`,
/// `label IN ('X', …)`), each with where its quoted text starts. Nothing for an expression that
/// doesn't parse.
fn label_literals(expression: &str) -> Vec<(String, Location)> {
    let dialect = SQLiteDialect {};
    let Ok(expr) = Parser::new(&dialect)
        .try_with_sql(expression)
        .and_then(|mut p| p.parse_expr())
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    collect_label_literals(&expr, &mut found);
    found
}

/// The bare name `label`.
fn is_label(e: &Expr) -> bool {
    matches!(e, Expr::Identifier(i) if i.quote_style.is_none() && i.value.eq_ignore_ascii_case("label"))
}

/// A text value as written: `'X'`, `"X"`.
fn text_literal(e: &Expr) -> Option<(String, Location)> {
    match e {
        Expr::Value(v) => match &v.value {
            SqlValue::SingleQuotedString(s) | SqlValue::DoubleQuotedString(s) => {
                Some((s.clone(), v.span.start))
            }
            _ => None,
        },
        Expr::Identifier(i) if i.quote_style == Some('"') => Some((i.value.clone(), i.span.start)),
        _ => None,
    }
}

fn collect_label_literals(e: &Expr, found: &mut Vec<(String, Location)>) {
    match e {
        Expr::BinaryOp { left, op, right } => {
            if matches!(op, BinaryOperator::Eq | BinaryOperator::NotEq) {
                for (field, value) in [(left, right), (right, left)] {
                    if is_label(field) {
                        found.extend(text_literal(value));
                    }
                }
            }
            collect_label_literals(left, found);
            collect_label_literals(right, found);
        }
        Expr::In {
            expr,
            target: InTarget::List(list),
            ..
        } if is_label(expr) => found.extend(list.iter().filter_map(text_literal)),
        Expr::Nested(inner) | Expr::UnaryOp { expr: inner, .. } => {
            collect_label_literals(inner, found)
        }
        _ => {}
    }
}

/// The labels `expression` compares `label` with, as written.
pub fn label_names(expression: &str) -> Vec<String> {
    label_literals(expression)
        .into_iter()
        .map(|(n, _)| n)
        .collect()
}

/// `expression` with every comparison of `label` with `old` (any case) comparing with `new`
/// instead, the rest exactly as written; `None` when it has none.
pub fn rename_label(expression: &str, old: &str, new: &str) -> Option<String> {
    // Byte offsets of the quoted values to replace, from their (1-based line, column) starts.
    let starts: Vec<usize> = label_literals(expression)
        .into_iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case(old))
        .filter_map(|(_, at)| byte_offset(expression, at))
        .collect();
    if starts.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(expression.len());
    let mut from = 0;
    for start in starts {
        let quote = expression[start..].chars().next()?;
        if quote != '\'' && quote != '"' {
            return None;
        }
        // The closing quote: the next one that isn't doubled.
        let rest = &expression[start + 1..];
        let mut end = None;
        let mut chars = rest.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            if c == quote {
                if chars.peek().map(|&(_, n)| n) == Some(quote) {
                    chars.next();
                } else {
                    end = Some(start + 1 + i + 1);
                    break;
                }
            }
        }
        let end = end?;
        out.push_str(&expression[from..start]);
        let doubled = format!("{quote}{quote}");
        out.push(quote);
        out.push_str(&new.replace(quote, &doubled));
        out.push(quote);
        from = end;
    }
    out.push_str(&expression[from..]);
    Some(out)
}

/// The byte offset of a 1-based (line, column-in-characters) location.
fn byte_offset(text: &str, at: Location) -> Option<usize> {
    if at.line == 0 {
        return None;
    }
    let mut line = 1;
    let mut column = 1;
    for (i, c) in text.char_indices() {
        if line == at.line && column == at.column {
            return Some(i);
        }
        if c == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    None
}

/// An expression made safe: SQL to put in a `WHERE` (parenthesised), and its values in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Compiled {
    pub sql: String,
    pub params: Vec<Value>,
}

impl Compiled {
    /// The SQL with numbered placeholders from `?{first}` on, for a query that numbers its own
    /// (`?1`, …): mixing numbered and plain `?` placeholders binds the wrong values. Every `?` in
    /// compiled SQL is a placeholder (values are always parameters; field SQL has none).
    pub fn numbered_from(&self, first: usize) -> String {
        let mut n = first;
        let mut out = String::with_capacity(self.sql.len() + 8);
        for c in self.sql.chars() {
            if c == '?' {
                out.push_str(&format!("?{n}"));
                n += 1;
            } else {
                out.push(c);
            }
        }
        out
    }
}

/// Why an expression can't be used, and where (1-based; `None` when it's about the whole of it).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FilterError {
    pub message: String,
    pub line: Option<u64>,
    pub column: Option<u64>,
}

impl std::fmt::Display for FilterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.line, self.column) {
            (Some(l), Some(c)) => write!(f, "{} (line {l}, column {c})", self.message),
            _ => f.write_str(&self.message),
        }
    }
}

fn error_at(message: impl Into<String>, at: Location) -> FilterError {
    let known = at.line > 0;
    FilterError {
        message: message.into(),
        line: known.then_some(at.line),
        column: known.then_some(at.column),
    }
}

fn error(message: impl Into<String>) -> FilterError {
    FilterError {
        message: message.into(),
        line: None,
        column: None,
    }
}

/// Checks `expression` against `fields` and writes it out as SQL, with `day()` (and fields that use
/// it) following `basis`.
pub fn compile(
    expression: &str,
    fields: &Fields,
    basis: DateBasis,
) -> Result<Compiled, FilterError> {
    if expression.trim().is_empty() {
        return Err(error("Write an expression, e.g. label = 'RENT'."));
    }
    if expression.chars().count() > MAX_CHARS {
        return Err(error(format!(
            "An expression can be at most {MAX_CHARS} characters."
        )));
    }
    let dialect = SQLiteDialect {};
    let mut parser = Parser::new(&dialect)
        .try_with_sql(expression)
        .map_err(|e| parse_error(&e.to_string()))?;
    let expr = parser
        .parse_expr()
        .map_err(|e| parse_error(&e.to_string()))?;
    let next = parser.peek_token();
    if next.token != Token::EOF {
        return Err(error_at(
            format!("Unexpected {} after the expression.", next.token),
            next.span.start,
        ));
    }
    let mut w = Writer {
        fields,
        basis,
        params: Vec::new(),
    };
    let (sql, _) = w.expr(&expr, 0)?;
    Ok(Compiled {
        sql,
        params: w.params,
    })
}

/// sqlparser's message, with its "at Line: 1, Column: 5" made a position.
fn parse_error(message: &str) -> FilterError {
    let message = message.trim_start_matches("sql parser error: ");
    let at = message.rfind(" at Line: ").and_then(|i| {
        let rest = &message[i + " at Line: ".len()..];
        let (line, col) = rest.split_once(", Column: ")?;
        Some((i, line.trim().parse().ok()?, col.trim().parse().ok()?))
    });
    match at {
        Some((i, line, column)) => FilterError {
            message: format!("Can't read it: {}.", message[..i].trim_end_matches('.')),
            line: Some(line),
            column: Some(column),
        },
        None => error(format!("Can't read it: {message}.")),
    }
}

struct Writer<'a> {
    fields: &'a Fields,
    basis: DateBasis,
    params: Vec<Value>,
}

/// What an expression gives, as far as comparisons care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Out {
    Text,
    Other,
}

impl Writer<'_> {
    /// `e` is the bare name of this grid's labels field.
    fn is_labels(&self, e: &Expr) -> bool {
        is_label(e)
            && self
                .fields
                .get("label")
                .is_some_and(|f| f.kind == Kind::Labels)
    }

    fn value(&mut self, v: Value, at: Location) -> Result<String, FilterError> {
        if self.params.len() >= MAX_VALUES {
            return Err(error_at(
                format!("An expression can hold at most {MAX_VALUES} values."),
                at,
            ));
        }
        self.params.push(v);
        Ok("?".into())
    }

    fn expr(&mut self, e: &Expr, depth: usize) -> Result<(String, Out), FilterError> {
        let at = e.span().start;
        if depth > MAX_DEPTH {
            return Err(error_at("The expression is nested too deeply.", at));
        }
        let d = depth + 1;
        Ok(match e {
            Expr::Identifier(ident) => match ident.quote_style {
                // Text, as people write it ("RENT"), not a quoted name.
                Some('"') => (self.value(ident.value.clone().into(), at)?, Out::Text),
                Some(_) => {
                    return Err(error_at("Put text in 'single' or \"double\" quotes.", at));
                }
                None => match self.fields.get(&ident.value) {
                    Some(f) if f.kind == Kind::Labels => {
                        return Err(error_at(LABEL_USE, at));
                    }
                    Some(f) => (
                        format!("({})", f.sql),
                        if f.kind == Kind::Text {
                            Out::Text
                        } else {
                            Out::Other
                        },
                    ),
                    None if ident.value.eq_ignore_ascii_case("day")
                        && self.fields.day.is_some() =>
                    {
                        (
                            format!("({})", self.fields.day_sql(self.basis).expect("checked")),
                            Out::Other,
                        )
                    }
                    None => return Err(error_at(self.unknown_name(&ident.value), at)),
                },
            },
            Expr::Value(v) => (self.literal(&v.value, at)?, Out::Other),
            Expr::Nested(inner) => {
                let (sql, out) = self.expr(inner, d)?;
                (format!("({sql})"), out)
            }
            Expr::UnaryOp { op, expr } => {
                let (sql, _) = self.expr(expr, d)?;
                match op {
                    // A missing value isn't true, so NOT of it is.
                    UnaryOperator::Not => (format!("(NOT coalesce({sql}, 0))"), Out::Other),
                    UnaryOperator::Minus => (format!("(-{sql})"), Out::Other),
                    UnaryOperator::Plus => (sql, Out::Other),
                    other => return Err(error_at(format!("{other} isn't allowed here."), at)),
                }
            }
            Expr::BinaryOp { left, op, right } => self.binary(left, op, right, d, at)?,
            // No labels / some.
            Expr::IsNull(inner) if self.is_labels(inner) => predicate(&label_exists("1"), true),
            Expr::IsNotNull(inner) if self.is_labels(inner) => predicate(&label_exists("1"), false),
            Expr::IsNull(inner) => (format!("({} IS NULL)", self.expr(inner, d)?.0), Out::Other),
            Expr::IsNotNull(inner) => (
                format!("({} IS NOT NULL)", self.expr(inner, d)?.0),
                Out::Other,
            ),
            Expr::Like {
                negated,
                any,
                expr,
                pattern,
                escape_char,
            } => {
                if *any || escape_char.is_some() {
                    return Err(error_at(
                        "LIKE ANY and ESCAPE aren't allowed; use % and _ in the pattern.",
                        at,
                    ));
                }
                if self.is_labels(expr) {
                    let (pattern, _) = self.expr(pattern, d)?;
                    return Ok(predicate(
                        &label_exists(&format!("l.name LIKE {pattern}")),
                        *negated,
                    ));
                }
                let (left, _) = self.expr(expr, d)?;
                let (pattern, _) = self.expr(pattern, d)?;
                // LIKE ignores case (for ASCII), as SQLite does by default.
                predicate(&format!("{left} LIKE {pattern}"), *negated)
            }
            Expr::In {
                expr,
                target,
                negated,
                ..
            } => {
                let InTarget::List(list) = target else {
                    return Err(error_at(
                        "IN needs a list of values, e.g. IN ('A', 'B').",
                        at,
                    ));
                };
                if self.is_labels(expr) {
                    let mut items = Vec::with_capacity(list.len());
                    for item in list {
                        items.push(self.expr(item, d)?.0);
                    }
                    if items.is_empty() {
                        return Err(error_at("IN needs at least one value.", at));
                    }
                    // The label names compare ignoring case (the column's collation).
                    return Ok(predicate(
                        &label_exists(&format!("l.name IN ({})", items.join(", "))),
                        *negated,
                    ));
                }
                let (left, out) = self.expr(expr, d)?;
                let mut items = Vec::with_capacity(list.len());
                let mut text = out == Out::Text;
                for item in list {
                    let (sql, o) = self.expr(item, d)?;
                    text |= o == Out::Text;
                    items.push(sql);
                }
                if items.is_empty() {
                    return Err(error_at("IN needs at least one value.", at));
                }
                predicate(
                    &format!("{} IN ({})", nocase(&left, text), items.join(", ")),
                    *negated,
                )
            }
            Expr::Between {
                expr,
                negated,
                low,
                high,
            } => {
                let (value, out) = self.expr(expr, d)?;
                let (low, lo) = self.expr(low, d)?;
                let (high, ho) = self.expr(high, d)?;
                let text = out == Out::Text || lo == Out::Text || ho == Out::Text;
                predicate(
                    &format!("{} BETWEEN {low} AND {high}", nocase(&value, text)),
                    *negated,
                )
            }
            Expr::Function(f) => self.function(f, d, at)?,
            Expr::Subquery(_) | Expr::Exists { .. } => {
                return Err(error_at("Subqueries aren't allowed.", at));
            }
            Expr::Case { .. } => return Err(error_at("CASE isn't allowed.", at)),
            Expr::Cast { .. } => return Err(error_at("Casts aren't allowed.", at)),
            Expr::CompoundIdentifier(_) => {
                return Err(error_at(
                    "Use a field's name on its own (no table name or dots).",
                    at,
                ));
            }
            other => {
                return Err(error_at(
                    format!("{} isn't allowed in a filter.", short(&other.to_string())),
                    at,
                ));
            }
        })
    }

    fn binary(
        &mut self,
        left: &Expr,
        op: &BinaryOperator,
        right: &Expr,
        d: usize,
        at: Location,
    ) -> Result<(String, Out), FilterError> {
        use BinaryOperator as B;
        // `label = X`: one of the row's labels is X (`!=`: none is).
        if matches!(op, B::Eq | B::NotEq) && (self.is_labels(left) || self.is_labels(right)) {
            if self.is_labels(left) && self.is_labels(right) {
                return Err(error_at(LABEL_USE, at));
            }
            let other = if self.is_labels(left) { right } else { left };
            let (value, _) = self.expr(other, d)?;
            return Ok(predicate(
                &label_exists(&format!("l.name = {value}")),
                matches!(op, B::NotEq),
            ));
        }
        let (l, lo) = self.expr(left, d)?;
        let (r, ro) = self.expr(right, d)?;
        let text = lo == Out::Text || ro == Out::Text;
        Ok(match op {
            B::And => (
                format!("(coalesce({l}, 0) AND coalesce({r}, 0))"),
                Out::Other,
            ),
            B::Or => (
                format!("(coalesce({l}, 0) OR coalesce({r}, 0))"),
                Out::Other,
            ),
            B::Eq => predicate(&format!("{} = {r}", nocase(&l, text)), false),
            // Not equal: true when either side is missing.
            B::NotEq => predicate(&format!("{} = {r}", nocase(&l, text)), true),
            B::Lt => predicate(&format!("{} < {r}", nocase(&l, text)), false),
            B::LtEq => predicate(&format!("{} <= {r}", nocase(&l, text)), false),
            B::Gt => predicate(&format!("{} > {r}", nocase(&l, text)), false),
            B::GtEq => predicate(&format!("{} >= {r}", nocase(&l, text)), false),
            B::Plus => (format!("({l} + {r})"), Out::Other),
            B::Minus => (format!("({l} - {r})"), Out::Other),
            B::Multiply => (format!("({l} * {r})"), Out::Other),
            B::Divide => (format!("({l} / {r})"), Out::Other),
            B::Modulo => (format!("({l} % {r})"), Out::Other),
            B::StringConcat => (format!("({l} || {r})"), Out::Text),
            other => return Err(error_at(format!("{other} isn't allowed here."), at)),
        })
    }

    fn function(
        &mut self,
        f: &sqlparser::ast::Function,
        d: usize,
        at: Location,
    ) -> Result<(String, Out), FilterError> {
        let name = match f.name.0.as_slice() {
            [ObjectNamePart::Identifier(i)] if i.quote_style.is_none() => i.value.to_lowercase(),
            _ => return Err(error_at("That isn't a function filters can use.", at)),
        };
        if f.filter.is_some()
            || f.over.is_some()
            || f.null_treatment.is_some()
            || !f.within_group.is_empty()
            || !matches!(f.parameters, FunctionArguments::None)
        {
            return Err(error_at(
                format!("{name}() can only be given plain arguments."),
                at,
            ));
        }
        let args: Vec<&Expr> = match &f.args {
            FunctionArguments::None => Vec::new(),
            FunctionArguments::List(list) => {
                if list.duplicate_treatment.is_some() || !list.clauses.is_empty() {
                    return Err(error_at(
                        format!("{name}() can only be given plain arguments."),
                        at,
                    ));
                }
                list.args
                    .iter()
                    .map(|a| match a {
                        FunctionArg::Unnamed(FunctionArgExpr::Expr(e)) => Ok(e),
                        _ => Err(error_at(
                            format!("{name}() can only be given plain arguments."),
                            at,
                        )),
                    })
                    .collect::<Result<_, _>>()?
            }
            FunctionArguments::Subquery(_) => {
                return Err(error_at("Subqueries aren't allowed.", at));
            }
        };
        // (allowed arguments, gives text)
        let (counts, text): (std::ops::RangeInclusive<usize>, bool) = match name.as_str() {
            "day" if self.fields.day.is_some() => (0..=0, false),
            "coalesce" => (1..=10, false),
            "lower" | "upper" => (1..=1, true),
            "substr" => (2..=3, true),
            "length" | "abs" => (1..=1, false),
            "round" => (1..=2, false),
            "strftime" => (2..=2, true),
            _ => {
                return Err(error_at(
                    format!(
                        "{name}() isn't a function filters can use. They can use {}.",
                        self.function_names()
                    ),
                    at,
                ));
            }
        };
        if !counts.contains(&args.len()) {
            let wanted = if counts.start() == counts.end() {
                counts.start().to_string()
            } else {
                format!("{} to {}", counts.start(), counts.end())
            };
            return Err(error_at(
                format!("{name}() takes {wanted} argument(s)."),
                at,
            ));
        }
        if name == "day" {
            return Ok((
                format!("({})", self.fields.day_sql(self.basis).expect("checked")),
                Out::Other,
            ));
        }
        let mut sql = Vec::with_capacity(args.len());
        let mut any_text = false;
        for a in args {
            let (s, o) = self.expr(a, d)?;
            any_text |= o == Out::Text;
            sql.push(s);
        }
        let out = if text || (name == "coalesce" && any_text) {
            Out::Text
        } else {
            Out::Other
        };
        Ok((format!("{name}({})", sql.join(", ")), out))
    }

    fn literal(&mut self, v: &SqlValue, at: Location) -> Result<String, FilterError> {
        match v {
            SqlValue::SingleQuotedString(s) | SqlValue::DoubleQuotedString(s) => {
                self.value(s.clone().into(), at)
            }
            SqlValue::Number(n, _) => {
                let n = n.to_string();
                if let Ok(i) = n.parse::<i64>() {
                    self.value(i.into(), at)
                } else if let Ok(f) = n.parse::<f64>() {
                    if !f.is_finite() {
                        return Err(error_at(format!("{n} isn't a number filters can use."), at));
                    }
                    self.value(f.into(), at)
                } else {
                    Err(error_at(format!("{n} isn't a number filters can use."), at))
                }
            }
            SqlValue::Boolean(b) => Ok(if *b { "1" } else { "0" }.into()),
            SqlValue::Null => Ok("NULL".into()),
            SqlValue::Placeholder(_) => Err(error_at(
                "Placeholders (? or $1) aren't allowed: write the value itself.",
                at,
            )),
            _ => Err(error_at("Put text in 'single' or \"double\" quotes.", at)),
        }
    }

    fn unknown_name(&self, name: &str) -> String {
        let mut names: Vec<&str> = self.fields.fields.iter().map(|f| f.name).collect();
        if self.fields.day.is_some() {
            names.push("day()");
        }
        format!(
            "There's no field {name:?}. Filters can use {}. (Text goes in quotes.)",
            names.join(", ")
        )
    }

    fn function_names(&self) -> &'static str {
        if self.fields.day.is_some() {
            "day(), coalesce, lower, upper, substr, length, abs, round and strftime"
        } else {
            "coalesce, lower, upper, substr, length, abs, round and strftime"
        }
    }
}

const LABEL_USE: &str = "label is a row's labels: compare it with = != IN LIKE or IS NULL, e.g. label = 'RENT' or label IN ('A', 'B').";

/// SQL that's true when one of row `t`'s labels meets `condition` (on `l.name`, which compares
/// ignoring case).
fn label_exists(condition: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM statement_transaction_labels tl JOIN statement_labels l ON l.id = tl.label_id
                 WHERE tl.transaction_id = t.id AND {condition})"
    )
}

/// `sql` as a true/false: a missing result is false, and negated it's true.
fn predicate(sql: &str, negated: bool) -> (String, Out) {
    let sql = if negated {
        format!("(NOT coalesce({sql}, 0))")
    } else {
        format!("coalesce({sql}, 0)")
    };
    (sql, Out::Other)
}

/// The left side of a comparison, compared ignoring case when text is involved.
fn nocase(sql: &str, text: bool) -> String {
    if text {
        format!("({sql} COLLATE NOCASE)")
    } else {
        sql.to_string()
    }
}

/// Up to 40 characters of `s`, for messages.
fn short(s: &str) -> String {
    let mut out: String = s.chars().take(40).collect();
    if s.chars().count() > 40 {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{self, Db};

    fn ok(e: &str) -> Compiled {
        compile(e, &STATEMENT, DateBasis::Transaction).unwrap_or_else(|err| panic!("{e}: {err}"))
    }

    fn refused(e: &str) -> FilterError {
        compile(e, &STATEMENT, DateBasis::Transaction).expect_err(e)
    }

    #[test]
    fn values_are_bound_never_written_into_the_sql() {
        let c = ok("label = 'EXP' OR description LIKE \"%uber%\"");
        assert_eq!(c.params, vec![Value::from("EXP"), Value::from("%uber%")]);
        assert!(
            !c.sql.contains("EXP") && !c.sql.contains("uber"),
            "{}",
            c.sql
        );
        // Whatever's in the quotes stays a value.
        let c = ok("description = 'x''); DROP TABLE users; --'");
        assert_eq!(c.params, vec![Value::from("x'); DROP TABLE users; --")]);
        assert!(!c.sql.contains("DROP"));
    }

    #[test]
    fn anything_beyond_the_fields_and_functions_is_refused() {
        for e in [
            "amount > (SELECT max(amount_cents) FROM statement_transactions)",
            "EXISTS (SELECT 1 FROM sessions)",
            "id IN (SELECT id FROM users)",
            "password = 'x'",
            "t.org_id = 2",
            "org_id = 2",
            "randomblob(1000000000) = 1",
            "load_extension('x') = 1",
            "CASE WHEN 1 THEN 1 END = 1",
            "CAST(amount AS TEXT) = '1'",
            "amount > ?",
            "label = `EXP`",
            "label = 'A'; DELETE FROM users",
            "count(*) > 1",
            "lower(label) OVER () = 'x'",
        ] {
            refused(e);
        }
        let err = refused("catgory = 'RENT'");
        assert!(err.message.contains("no field \"catgory\""), "{err}");
        assert_eq!((err.line, err.column), (Some(1), Some(1)));
        let err = refused("label = 'A' AND frobnicate(label) = 1");
        assert!(err.message.contains("frobnicate()"), "{err}");
        assert_eq!(err.column, Some(17));
        let err = refused("label = ");
        assert!(err.message.starts_with("Can't read it"), "{err}");
        assert!(refused(&"x".repeat(MAX_CHARS + 1))
            .message
            .contains("at most"));
        assert!(refused(&format!("{}1{}", "(".repeat(40), ")".repeat(40)))
            .message
            .contains("nested"));
    }

    #[test]
    fn renames_follow_into_label_comparisons_only() {
        let e = "label = 'Fees' OR (label IN (\"fees\", 'Rent') AND description = 'Fees')";
        assert_eq!(label_names(e), ["Fees", "fees", "Rent"]);
        assert_eq!(
            rename_label(e, "FEES", "O'Charges").as_deref(),
            Some(
                "label = 'O''Charges' OR (label IN (\"O'Charges\", 'Rent') AND description = 'Fees')"
            )
        );
        assert_eq!(rename_label(e, "Utilities", "X"), None);
        assert_eq!(
            rename_label("NOT label != 'A''s'", "A's", "B").as_deref(),
            Some("NOT label != 'B'")
        );
        // Lines and non-ASCII text before it.
        assert_eq!(
            rename_label(
                "description LIKE '%café%'\n  AND label = 'Fees'",
                "Fees",
                "Charges"
            )
            .as_deref(),
            Some("description LIKE '%café%'\n  AND label = 'Charges'")
        );
        assert!(label_names("label = ").is_empty());
    }

    #[test]
    fn placeholders_can_be_numbered_for_queries_that_number_theirs() {
        let c = ok("label IN ('A', 'B') AND amount > 1");
        assert_eq!(c.sql.matches('?').count(), 3);
        let n = c.numbered_from(4);
        assert!(
            n.contains("?4") && n.contains("?5") && n.contains("?6") && !n.contains("?7"),
            "{n}"
        );
    }

    #[test]
    fn toggled_filters_combine_or_within_a_group_and_across_groups() {
        assert_eq!(combine(vec![vec![], vec![]]), None);
        let c = |e: &str| ok(e);
        let both = combine(vec![
            vec![c("label = 'A'"), c("label = 'B'")],
            vec![],
            vec![c("amount > 5")],
        ])
        .unwrap();
        assert_eq!(
            both.params,
            vec![Value::from("A"), Value::from("B"), Value::from(5i64)]
        );
        assert!(
            both.sql.contains(" OR ") && both.sql.contains(" AND "),
            "{}",
            both.sql
        );
        // Summary fields aren't statement fields, and the other way round.
        assert!(compile("closing < 0", &SUMMARY, DateBasis::Transaction).is_ok());
        assert!(compile("closing < 0", &STATEMENT, DateBasis::Transaction).is_err());
        assert!(compile("label = 'A'", &SUMMARY, DateBasis::Transaction).is_err());
        assert!(compile("day() > '2025'", &SUMMARY, DateBasis::Transaction).is_err());
    }

    #[test]
    fn day_follows_the_effective_date_toggle() {
        let t = compile("day() >= '2025-03-01'", &STATEMENT, DateBasis::Transaction).unwrap();
        let e = compile("day >= '2025-03-01'", &STATEMENT, DateBasis::Effective).unwrap();
        assert!(
            t.sql.contains("(t.date)") && !t.sql.contains("effective"),
            "{}",
            t.sql
        );
        assert!(
            e.sql.contains("coalesce(t.effective_date, t.date)"),
            "{}",
            e.sql
        );
        assert!(refused("day(date) = '2025-03-01'")
            .message
            .contains("takes 0"));
    }

    /// Runs expressions against real rows.
    async fn matching(db: &Db, e: &str, basis: DateBasis) -> Vec<String> {
        let c = compile(e, &STATEMENT, basis).unwrap_or_else(|err| panic!("{e}: {err}"));
        let mut q = db::query_scalar(db::Trusted(format!(
            "SELECT t.description FROM statement_transactions t WHERE t.account_id = 1 AND {} ORDER BY t.id",
            c.sql
        )));
        for p in c.params {
            q = q.bind(p);
        }
        q.fetch_all(db).await.unwrap()
    }

    #[tokio::test]
    async fn expressions_select_the_rows_they_say() {
        let db = db::test_db().await;
        db::query("INSERT INTO organisations (id, slug, name) VALUES (1, 'a', 'A')")
            .execute(&db)
            .await
            .unwrap();
        db::query("INSERT INTO statement_accounts (id, org_id, name) VALUES (1, 1, 'Main')")
            .execute(&db)
            .await
            .unwrap();
        db::query(
            "INSERT INTO statement_transactions
                 (id, org_id, account_id, txn_id, date, effective_date, amount_cents, description, currency, hand_added)
             VALUES (1, 1, 1, 1, '2025-02-28', NULL, -1500, 'Uber trip', 'ZAR', 0),
                    (2, 1, 1, 2, '2025-03-01', '2025-02-28', -1000000, 'RENT MARCH', 'ZAR', 0),
                    (3, 1, 1, 3, '2025-03-02', NULL, 50000, 'Refund', 'ZAR', 1),
                    (4, 1, 1, 4, '2026-03-01', NULL, -2000, 'UBER EATS', 'ZAR', 0)",
        )
        .execute(&db)
        .await
        .unwrap();
        // Uber trip: EXP and Travel; RENT MARCH: Rent; Refund: none; UBER EATS: abc.
        for sql in [
            "INSERT INTO statement_labels (id, org_id, name) VALUES (1, 1, 'EXP'), (2, 1, 'Rent'), (3, 1, 'abc'), (4, 1, 'Travel')",
            "INSERT INTO statement_transaction_labels (transaction_id, label_id) VALUES (1, 1), (1, 4), (2, 2), (4, 3)",
        ] {
            db::query(sql).execute(&db).await.unwrap();
        }
        let t = DateBasis::Transaction;
        // A row with several labels matches each of them, and isn't "not" any of them.
        assert_eq!(matching(&db, "label = 'travel'", t).await, ["Uber trip"]);
        assert_eq!(
            matching(&db, "label != 'EXP'", t).await,
            ["RENT MARCH", "Refund", "UBER EATS"]
        );
        assert_eq!(
            matching(&db, "label LIKE 'r%' OR 'ABC' = label", t).await,
            ["RENT MARCH", "UBER EATS"]
        );
        assert_eq!(
            matching(&db, "label NOT LIKE 'r%' AND label IS NOT NULL", t).await,
            ["Uber trip", "UBER EATS"]
        );
        // label is only compared.
        for e in [
            "lower(label) = 'x'",
            "label || 'x' = 'y'",
            "label > 'A'",
            "label = label",
            "label",
        ] {
            assert!(
                refused(e).message.contains("label is a row's labels"),
                "{e}"
            );
        }
        // Your examples, with || and the year fixed.
        assert_eq!(
            matching(&db, "label = \"EXP\" OR label == \"ABC\"", t).await,
            ["Uber trip", "UBER EATS"]
        );
        assert_eq!(
            matching(&db, "date >= \"2025-03-01\" AND date < \"2026-03-01\"", t).await,
            ["RENT MARCH", "Refund"]
        );
        // A missing label is "not RENT"; text ignores case.
        assert_eq!(
            matching(&db, "label != 'rent'", t).await,
            ["Uber trip", "Refund", "UBER EATS"]
        );
        assert_eq!(
            matching(&db, "NOT (label IN ('rent', 'EXP'))", t).await,
            ["Refund", "UBER EATS"]
        );
        assert_eq!(matching(&db, "label IS NULL", t).await, ["Refund"]);
        assert_eq!(
            matching(&db, "description LIKE '%uber%'", t).await,
            ["Uber trip", "UBER EATS"]
        );
        // Amounts in rands, or cents.
        assert_eq!(
            matching(&db, "amount BETWEEN -20 AND 0", t).await,
            ["Uber trip", "UBER EATS"]
        );
        assert_eq!(
            matching(&db, "amount_cents > 0 AND hand_added", t).await,
            ["Refund"]
        );
        // month is the Month column's (the effective date's), whatever the toggle; day() follows
        // the toggle; coalesce spells a choice out.
        for basis in [t, DateBasis::Effective] {
            assert_eq!(
                matching(&db, "month = '2025-02'", basis).await,
                ["Uber trip", "RENT MARCH"]
            );
        }
        assert_eq!(
            matching(&db, "day() < '2025-03-01'", t).await,
            ["Uber trip"]
        );
        assert_eq!(
            matching(&db, "day() < '2025-03-01'", DateBasis::Effective).await,
            ["Uber trip", "RENT MARCH"]
        );
        assert_eq!(
            matching(&db, "coalesce(effective_date, date) < '2025-03-01'", t).await,
            ["Uber trip", "RENT MARCH"]
        );
        assert_eq!(
            matching(
                &db,
                "strftime('%Y', date) = '2026' OR lower(description) = 'refund'",
                t
            )
            .await,
            ["Refund", "UBER EATS"]
        );

        // What the editor shows as people label.
        let c = compile("description LIKE '%uber%'", &STATEMENT, t).unwrap();
        let r = count(&db, 1, &c).await.unwrap();
        assert_eq!((r.valid, r.matches, r.total), (true, Some(2), Some(4)));
        // Another account's rows never count.
        let r = count(&db, 2, &c).await.unwrap();
        assert_eq!((r.matches, r.total), (Some(0), Some(0)));
    }
}
