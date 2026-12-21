//! Statement templates: how statements print as PDF. They belong to the org, and any account
//! prints with any of them; the print dialog picks one (the account remembers the last).
//!
//! There are two types ([`TemplateKind`]), picked when a template is made. A Forms template lays
//! the statement out from the settings below. A Markdown template is written as Markdown instead
//! (its `body`, with named styles in its CSS `stylesheet`: see `statements_pdf::markdown` and
//! `statements_pdf::stylesheet`), and shares the page, logo,
//! letterhead, table and format settings.
//!
//! A Forms template sets the statement's text (title, subtitle, header fields, footer: all may use
//! `{name}` variables, checked here when saved) and how each piece of it looks, the header fields'
//! and summary's blocks, a logo (an image in Documents), a letterhead (a PDF in Documents drawn
//! behind the pages, on every page or the first only), margins, which columns and sections print,
//! and how dates and money look. Pages are A4. Every org has at least one: listing them makes
//! "Standard" if there are none.
//!
//! A template can be exported as a file (`<name>.template.json`, see [`TemplateFile`]) and imported
//! into any org. Its logo and letterhead go in the file too, and come back as documents in
//! Documents / Branding (or the org's own copy of the same file, if it has one).
//!
//! API: list, get and export need `read-statements`; create, import, save and delete
//! `write-statements`.

use crate::db::{self, Db};
use std::sync::Arc;

use axum::{
    extract::{DefaultBodyLimit, Path as UrlPath, State},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use statements_pdf::{
    markdown, stylesheet, vars, Column, ColumnKey, Field, FieldBlock, TextStyles, TotalsOptions,
};

use crate::{
    api::{bad_request, db_error, error, not_found},
    auth::CurrentUser,
    documents,
    orgs::Org,
    rbac::{self, Permission},
    AppState,
};

pub const MAX_LOGO_BYTES: usize = 5 * 1024 * 1024;
pub const MAX_LETTERHEAD_BYTES: usize = 10 * 1024 * 1024;
/// An imported template file: its logo and letterhead in base64 (a third bigger), and the rest.
const MAX_IMPORT_BYTES: usize = (MAX_LOGO_BYTES + MAX_LETTERHEAD_BYTES) / 3 * 4 + 1024 * 1024;
/// Where an imported template's logo and letterhead go in Documents.
const BRANDING_FOLDER: &str = "Branding";
const LOGO_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "svg", "webp"];
/// Top and bottom margins, in mm.
const MARGINS_MM: std::ops::RangeInclusive<u32> = 5..=150;
/// The left and right margins, in mm (narrower: the table needs the width).
const SIDE_MARGINS_MM: std::ops::RangeInclusive<u32> = 5..=60;
const MAX_BLOCKS: usize = 8;
/// In one block.
const MAX_FIELDS: usize = 20;
const MAX_COLUMN_LABEL: usize = 40;
const STANDARD: &str = "Standard";
/// Longest Markdown template text, in characters.
const MAX_BODY: usize = 20_000;

/// The columns a [`Row`] is read from.
const COLUMNS: &str = "id, name, title, subtitle, blocks, footer, logo_document_id,
                       letterhead_document_id, letterhead_every_page, margin_top_mm,
                       margin_bottom_mm, margin_left_mm, margin_right_mm, columns, totals,
                       show_summary, group_by_type, date_format, font, logo_position,
                       logo_keep_aspect, table_heading_color, table_shading_color, text_styles,
                       currency_symbol, kind, body, stylesheet, updated_at";

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/api/orgs/{org}/statement-templates",
            get(list).post(create),
        )
        .route(
            "/api/orgs/{org}/statement-templates/import",
            post(import).layer(DefaultBodyLimit::max(MAX_IMPORT_BYTES)),
        )
        .route(
            "/api/orgs/{org}/statement-templates/{id}",
            get(get_one).put(save).delete(remove),
        )
        .route(
            "/api/orgs/{org}/statement-templates/{id}/export",
            get(export),
        )
}

/// How a template lays the statement out.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum TemplateKind {
    /// From its settings: title, field blocks, footer (statement.typ).
    #[default]
    Forms,
    /// From its Markdown text and named styles (markdown.typ).
    Markdown,
}

impl TemplateKind {
    fn name(self) -> &'static str {
        match self {
            TemplateKind::Forms => "forms",
            TemplateKind::Markdown => "markdown",
        }
    }
}

/// What a template sets (everything but its id).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Settings {
    pub name: String,
    /// Set when it's made; saving doesn't change it.
    #[serde(default)]
    pub kind: TemplateKind,
    pub title: String,
    pub subtitle: String,
    /// Blocks of label / value rows near the top, one under the other.
    pub blocks: Vec<FieldBlock>,
    pub footer: String,
    pub logo_document_id: Option<i64>,
    pub letterhead_document_id: Option<i64>,
    pub letterhead_every_page: bool,
    pub margin_top_mm: u32,
    pub margin_bottom_mm: u32,
    pub margin_left_mm: u32,
    pub margin_right_mm: u32,
    /// The transaction table's columns, in order, with their headings.
    pub columns: Vec<Column>,
    /// Which totals print, their labels, and how the summary looks.
    pub totals: TotalsOptions,
    /// The totals by category table.
    pub show_summary: bool,
    pub group_by_type: bool,
    /// How dates print, e.g. `DD MMM YYYY` (`statements_pdf::format_date`).
    pub date_format: String,
    /// One of `statements_pdf::FONTS`' families.
    pub font: String,
    /// Where the logo goes: `left`, `center`, `right` or `stretch` (across the page;
    /// `statements_pdf::LOGO_POSITIONS`).
    pub logo_position: String,
    /// Across the page: keep the logo's proportions, or fill the width at the usual height.
    pub logo_keep_aspect: bool,
    /// The transaction table's heading row fill (`#rrggbb`); none: no fill.
    pub table_heading_color: Option<String>,
    /// Every other row's fill; none: no shading.
    pub table_shading_color: Option<String>,
    /// How the title, subtitle and footer look, and the table's text sizes.
    pub text_styles: TextStyles,
    pub currency_symbol: String,
    /// A Markdown template's text (statements_pdf::markdown); '' for Forms.
    #[serde(default)]
    pub body: String,
    /// A Markdown template's named styles, as CSS (statements_pdf::stylesheet); '' for Forms.
    #[serde(default)]
    pub stylesheet: String,
}

impl Settings {
    /// A new template's settings.
    pub fn new(name: &str) -> Settings {
        Settings {
            name: name.into(),
            kind: TemplateKind::Forms,
            title: "Statement".into(),
            subtitle: "{account.name}".into(),
            blocks: statements_pdf::starter_blocks(),
            footer: String::new(),
            logo_document_id: None,
            letterhead_document_id: None,
            letterhead_every_page: true,
            margin_top_mm: 18,
            margin_bottom_mm: 22,
            margin_left_mm: 16,
            margin_right_mm: 16,
            columns: statements_pdf::starter_columns(),
            totals: TotalsOptions::default(),
            show_summary: false,
            group_by_type: false,
            date_format: "DD MMM YYYY".into(),
            font: statements_pdf::DEFAULT_FONT.into(),
            logo_position: statements_pdf::DEFAULT_LOGO_POSITION.into(),
            logo_keep_aspect: true,
            table_heading_color: Some("#1f3b57".into()),
            table_shading_color: Some("#f5f5f5".into()),
            text_styles: statements_pdf::starter_text_styles(),
            currency_symbol: "R".into(),
            body: String::new(),
            stylesheet: String::new(),
        }
    }

    /// A new Markdown template's settings: the starter text and styles, and a new template's
    /// page, table and formats.
    pub fn markdown(name: &str) -> Settings {
        Settings {
            kind: TemplateKind::Markdown,
            body: markdown::STARTER_BODY.into(),
            stylesheet: stylesheet::STARTER_CSS.into(),
            ..Settings::new(name)
        }
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct Template {
    pub id: i64,
    #[serde(flatten)]
    pub settings: Settings,
    pub updated_at: String,
}

/// A template as stored (header fields, columns, totals and styles as JSON).
#[derive(Deserialize)]
struct Row {
    id: i64,
    name: String,
    title: String,
    subtitle: String,
    blocks: String,
    footer: String,
    logo_document_id: Option<i64>,
    letterhead_document_id: Option<i64>,
    letterhead_every_page: bool,
    margin_top_mm: u32,
    margin_bottom_mm: u32,
    margin_left_mm: u32,
    margin_right_mm: u32,
    columns: String,
    totals: String,
    show_summary: bool,
    group_by_type: bool,
    date_format: String,
    font: String,
    logo_position: String,
    logo_keep_aspect: bool,
    table_heading_color: Option<String>,
    table_shading_color: Option<String>,
    text_styles: String,
    currency_symbol: String,
    kind: String,
    body: String,
    stylesheet: String,
    updated_at: String,
}

impl From<Row> for Template {
    fn from(r: Row) -> Template {
        Template {
            id: r.id,
            settings: Settings {
                name: r.name,
                kind: if r.kind == "markdown" {
                    TemplateKind::Markdown
                } else {
                    TemplateKind::Forms
                },
                title: r.title,
                subtitle: r.subtitle,
                blocks: serde_json::from_str(&r.blocks).unwrap_or_default(),
                footer: r.footer,
                logo_document_id: r.logo_document_id,
                letterhead_document_id: r.letterhead_document_id,
                letterhead_every_page: r.letterhead_every_page,
                margin_top_mm: r.margin_top_mm,
                margin_bottom_mm: r.margin_bottom_mm,
                margin_left_mm: r.margin_left_mm,
                margin_right_mm: r.margin_right_mm,
                columns: serde_json::from_str(&r.columns).unwrap_or_default(),
                totals: serde_json::from_str(&r.totals).unwrap_or_default(),
                show_summary: r.show_summary,
                group_by_type: r.group_by_type,
                date_format: r.date_format,
                font: r.font,
                logo_position: r.logo_position,
                logo_keep_aspect: r.logo_keep_aspect,
                table_heading_color: r.table_heading_color,
                table_shading_color: r.table_shading_color,
                text_styles: serde_json::from_str(&r.text_styles).unwrap_or_default(),
                currency_symbol: r.currency_symbol,
                body: r.body,
                stylesheet: r.stylesheet,
            },
            updated_at: r.updated_at,
        }
    }
}

/// The template, if it's the org's.
pub async fn find(db: &Db, org_id: i64, id: i64) -> db::Result<Option<Template>> {
    let row: Option<Row> = db::query_as(db::Trusted(format!(
        "SELECT {COLUMNS} FROM statement_templates WHERE id = ? AND org_id = ?"
    )))
    .bind(id)
    .bind(org_id)
    .fetch_optional(db)
    .await?;
    Ok(row.map(Template::from))
}

/// The org's templates by name, making "Standard" first if it has none.
pub async fn all(db: &Db, org_id: i64) -> db::Result<Vec<Template>> {
    let read = || async {
        let rows: Vec<Row> = db::query_as(db::Trusted(format!(
            "SELECT {COLUMNS} FROM statement_templates WHERE org_id = ? ORDER BY name"
        )))
        .bind(org_id)
        .fetch_all(db)
        .await?;
        db::Result::Ok(rows.into_iter().map(Template::from).collect::<Vec<_>>())
    };
    let list = read().await?;
    if !list.is_empty() {
        return Ok(list);
    }
    // Two first visits at once both try; the name is unique, so one wins.
    insert(db, org_id, &Settings::new(STANDARD), true).await?;
    read().await
}

/// The template to print with: `wanted` if it's the org's, else the account's last one, else the
/// org's first.
pub async fn for_printing(
    db: &Db,
    org_id: i64,
    wanted: Option<i64>,
    last: Option<i64>,
) -> Result<Template, Response> {
    if let Some(id) = wanted {
        return find(db, org_id, id)
            .await
            .map_err(db_error)?
            .ok_or_else(|| not_found("That template isn't in this organisation."));
    }
    if let Some(id) = last {
        if let Some(t) = find(db, org_id, id).await.map_err(db_error)? {
            return Ok(t);
        }
    }
    all(db, org_id)
        .await
        .map_err(db_error)?
        .into_iter()
        .next()
        .ok_or_else(|| error(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong."))
}

async fn insert(
    db: &Db,
    org_id: i64,
    s: &Settings,
    ignore_existing: bool,
) -> db::Result<Option<i64>> {
    let sql = if ignore_existing {
        "INSERT OR IGNORE INTO statement_templates"
    } else {
        "INSERT INTO statement_templates"
    };
    db::query_scalar(db::Trusted(format!(
        "{sql}
             (org_id, name, title, subtitle, blocks, footer, logo_document_id,
              letterhead_document_id, letterhead_every_page, margin_top_mm, margin_bottom_mm,
              margin_left_mm, margin_right_mm, columns, totals, show_summary, group_by_type,
              date_format, font, logo_position, logo_keep_aspect, table_heading_color,
              table_shading_color, text_styles, currency_symbol, kind, body, stylesheet)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         RETURNING id"
    )))
    .bind(org_id)
    .bind(&s.name)
    .bind(&s.title)
    .bind(&s.subtitle)
    .bind(serde_json::to_string(&s.blocks).expect("blocks serialise"))
    .bind(&s.footer)
    .bind(s.logo_document_id)
    .bind(s.letterhead_document_id)
    .bind(s.letterhead_every_page)
    .bind(s.margin_top_mm)
    .bind(s.margin_bottom_mm)
    .bind(s.margin_left_mm)
    .bind(s.margin_right_mm)
    .bind(serde_json::to_string(&s.columns).expect("columns serialise"))
    .bind(serde_json::to_string(&s.totals).expect("totals serialise"))
    .bind(s.show_summary)
    .bind(s.group_by_type)
    .bind(&s.date_format)
    .bind(&s.font)
    .bind(&s.logo_position)
    .bind(s.logo_keep_aspect)
    .bind(&s.table_heading_color)
    .bind(&s.table_shading_color)
    .bind(serde_json::to_string(&s.text_styles).expect("text styles serialise"))
    .bind(&s.currency_symbol)
    .bind(s.kind.name())
    .bind(&s.body)
    .bind(&s.stylesheet)
    .fetch_optional(db)
    .await
}

#[derive(Serialize)]
pub struct DocumentPlace {
    folder: String,
    filename: String,
}

/// A template with where its logo and letterhead are in Documents, for the editor to show.
#[derive(Serialize)]
struct TemplateView {
    #[serde(flatten)]
    template: Template,
    logo: Option<DocumentPlace>,
    letterhead: Option<DocumentPlace>,
}

async fn view(db: &Db, org_id: i64, template: Template) -> Result<TemplateView, Response> {
    let place = async |id: Option<i64>| -> Result<Option<DocumentPlace>, Response> {
        Ok(match id {
            Some(id) => documents::find_in_org(db, org_id, id)
                .await?
                .map(|(folder, filename)| DocumentPlace { folder, filename }),
            None => None,
        })
    };
    let logo = place(template.settings.logo_document_id).await?;
    let letterhead = place(template.settings.letterhead_document_id).await?;
    Ok(TemplateView {
        template,
        logo,
        letterhead,
    })
}

#[derive(Serialize)]
struct Choice {
    name: &'static str,
    label: &'static str,
}

#[derive(Serialize)]
struct ColumnChoice {
    key: &'static str,
    /// Its usual heading.
    label: &'static str,
    /// What it shows.
    hint: &'static str,
}

#[derive(Serialize)]
struct TemplateList {
    templates: Vec<Template>,
    /// The `{name}` variables text can use, with what each prints.
    variables: Vec<Choice>,
    /// The columns a template's table can have.
    columns: Vec<ColumnChoice>,
    /// The parts of a date format, with what each prints.
    date_tokens: Vec<Choice>,
    /// The fonts a template can use (`name` the family, `label` what it's like).
    fonts: Vec<Choice>,
    /// Where a logo can go.
    logo_positions: Vec<Choice>,
    /// Markdown templates' `:::` blocks (`name` how it's written, `label` what it does).
    markdown_blocks: Vec<Choice>,
    /// The styles every Markdown template has, with what uses them.
    builtin_styles: Vec<Choice>,
    /// How the built-in styles look unless a template's stylesheet says otherwise (CSS).
    builtin_css: &'static str,
    /// The CSS properties a stylesheet can use, with their values.
    style_properties: Vec<Choice>,
    /// The variables of a Markdown template's own `::: transactions` table: each transaction's
    /// (`row.*`) and each category's when grouped (`group.*`).
    transactions_variables: Vec<Choice>,
    /// The variables of a Markdown template's own `::: summary` table: each category's.
    summary_variables: Vec<Choice>,
    /// What `::: transactions` and `::: summary` alone print, as a table to write out and change.
    transactions_table: &'static str,
    summary_table: &'static str,
}

/// GET /api/orgs/{org}/statement-templates
async fn list(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath(slug): UrlPath<String>,
) -> Result<Json<TemplateList>, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::ReadStatements).await?;
    let choices = |list: &[(&'static str, &'static str)]| {
        list.iter()
            .map(|&(name, label)| Choice { name, label })
            .collect()
    };
    Ok(Json(TemplateList {
        templates: all(&state.db, org.id).await.map_err(db_error)?,
        variables: choices(&vars::VARIABLES),
        columns: statements_pdf::COLUMN_KEYS
            .iter()
            .map(|&(key, label, hint)| ColumnChoice {
                key: key.name(),
                label,
                hint,
            })
            .collect(),
        date_tokens: choices(&statements_pdf::DATE_TOKENS),
        fonts: choices(&statements_pdf::FONTS),
        logo_positions: choices(&statements_pdf::LOGO_POSITIONS),
        markdown_blocks: choices(&markdown::BLOCKS),
        builtin_styles: choices(&stylesheet::BUILTIN_STYLES),
        builtin_css: stylesheet::BUILTIN_CSS,
        style_properties: choices(&stylesheet::PROPERTIES),
        transactions_variables: vars::ROW_VARIABLES
            .iter()
            .chain(vars::GROUP_VARIABLES.iter())
            .map(|&(name, label)| Choice { name, label })
            .collect(),
        summary_variables: choices(&vars::CATEGORY_VARIABLES),
        transactions_table: markdown::TRANSACTIONS_TABLE,
        summary_table: markdown::SUMMARY_TABLE,
    }))
}

/// GET /api/orgs/{org}/statement-templates/{id}
async fn get_one(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath((slug, id)): UrlPath<(String, i64)>,
) -> Result<Json<TemplateView>, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::ReadStatements).await?;
    let t = find(&state.db, org.id, id)
        .await
        .map_err(db_error)?
        .ok_or_else(|| not_found("Template not found."))?;
    Ok(Json(view(&state.db, org.id, t).await?))
}

#[derive(Deserialize)]
struct CreateBody {
    name: String,
    /// Start from a copy of this template rather than a new template's settings.
    #[serde(default)]
    copy_of: Option<i64>,
    /// A new template's type (a copy keeps its original's).
    #[serde(default)]
    kind: TemplateKind,
}

/// POST /api/orgs/{org}/statement-templates — a new template, or a copy of another. Returns it.
async fn create(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath(slug): UrlPath<String>,
    Json(body): Json<CreateBody>,
) -> Result<(StatusCode, Json<TemplateView>), Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::WriteStatements).await?;
    let mut s = match body.copy_of {
        Some(id) => {
            find(&state.db, org.id, id)
                .await
                .map_err(db_error)?
                .ok_or_else(|| not_found("Template not found."))?
                .settings
        }
        None => match body.kind {
            TemplateKind::Forms => Settings::new(""),
            TemplateKind::Markdown => Settings::markdown(""),
        },
    };
    s.name = body.name;
    let s = check(&state.db, org.id, s).await?;
    let id = insert(&state.db, org.id, &s, false)
        .await
        .map_err(|e| conflict(&e).unwrap_or_else(|| db_error(e)))?
        .ok_or_else(|| error(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong."))?;
    tracing::info!(org = %org.slug, template = id, name = %s.name, user = user.id, "statement template created");
    let t = find(&state.db, org.id, id)
        .await
        .map_err(db_error)?
        .ok_or_else(|| not_found("Template not found."))?;
    Ok((StatusCode::CREATED, Json(view(&state.db, org.id, t).await?)))
}

/// PUT /api/orgs/{org}/statement-templates/{id}
async fn save(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath((slug, id)): UrlPath<(String, i64)>,
    Json(body): Json<Settings>,
) -> Result<Json<TemplateView>, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::WriteStatements).await?;
    let stored = find(&state.db, org.id, id)
        .await
        .map_err(db_error)?
        .ok_or_else(|| not_found("Template not found."))?;
    // Its type stays what it was made as.
    let body = Settings {
        kind: stored.settings.kind,
        ..body
    };
    let s = check(&state.db, org.id, body).await?;
    if let Some(doc) = s.letterhead_document_id {
        // Read it now, so a PDF that can't be used is turned away here rather than at printing.
        letterhead(&state, &org, doc).await?;
    }
    db::query(
        "UPDATE statement_templates SET
             name = ?, title = ?, subtitle = ?, blocks = ?, footer = ?,
             logo_document_id = ?, letterhead_document_id = ?, letterhead_every_page = ?,
             margin_top_mm = ?, margin_bottom_mm = ?, margin_left_mm = ?, margin_right_mm = ?,
             columns = ?, totals = ?, show_summary = ?, group_by_type = ?,
             date_format = ?, font = ?, logo_position = ?, logo_keep_aspect = ?,
             table_heading_color = ?, table_shading_color = ?, text_styles = ?,
             currency_symbol = ?, body = ?, stylesheet = ?,
             updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ?",
    )
    .bind(&s.name)
    .bind(&s.title)
    .bind(&s.subtitle)
    .bind(serde_json::to_string(&s.blocks).expect("blocks serialise"))
    .bind(&s.footer)
    .bind(s.logo_document_id)
    .bind(s.letterhead_document_id)
    .bind(s.letterhead_every_page)
    .bind(s.margin_top_mm)
    .bind(s.margin_bottom_mm)
    .bind(s.margin_left_mm)
    .bind(s.margin_right_mm)
    .bind(serde_json::to_string(&s.columns).expect("columns serialise"))
    .bind(serde_json::to_string(&s.totals).expect("totals serialise"))
    .bind(s.show_summary)
    .bind(s.group_by_type)
    .bind(&s.date_format)
    .bind(&s.font)
    .bind(&s.logo_position)
    .bind(s.logo_keep_aspect)
    .bind(&s.table_heading_color)
    .bind(&s.table_shading_color)
    .bind(serde_json::to_string(&s.text_styles).expect("text styles serialise"))
    .bind(&s.currency_symbol)
    .bind(&s.body)
    .bind(&s.stylesheet)
    .bind(id)
    .execute(&state.db)
    .await
    .map_err(|e| conflict(&e).unwrap_or_else(|| db_error(e)))?;
    tracing::info!(org = %org.slug, template = id, user = user.id, "statement template saved");
    let t = find(&state.db, org.id, id)
        .await
        .map_err(db_error)?
        .ok_or_else(|| not_found("Template not found."))?;
    Ok(Json(view(&state.db, org.id, t).await?))
}

/// What an exported template file holds: what it is, its format's version, the template's
/// settings (without document ids: they're another org's), and its logo and letterhead files.
#[derive(Serialize, Deserialize)]
struct TemplateFile {
    kind: String,
    version: u32,
    template: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    logo: Option<EmbeddedFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    letterhead: Option<EmbeddedFile>,
}

/// A file in a template file: its name and its bytes, in base64.
#[derive(Serialize, Deserialize, Clone, Debug)]
struct EmbeddedFile {
    filename: String,
    data: String,
}

/// Which of a template's files an [`EmbeddedFile`] is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum FileRole {
    Logo,
    Letterhead,
}

impl FileRole {
    fn name(self) -> &'static str {
        match self {
            FileRole::Logo => "logo",
            FileRole::Letterhead => "letterhead",
        }
    }

    /// Whether a document by this name can be this file.
    fn takes(self, filename: &str) -> bool {
        match self {
            FileRole::Logo => logo_extension(filename).is_some(),
            FileRole::Letterhead => is_pdf(filename),
        }
    }

    fn max_bytes(self) -> usize {
        match self {
            FileRole::Logo => MAX_LOGO_BYTES,
            FileRole::Letterhead => MAX_LETTERHEAD_BYTES,
        }
    }
}

/// A file ready to become a document: a plain file name, its bytes, and their SHA-256 (hex).
#[derive(Debug)]
struct Unpacked {
    filename: String,
    bytes: Vec<u8>,
    sha256: String,
}

impl EmbeddedFile {
    /// Its name (without any folders) and bytes, checked for `role`; `Err` says why it can't be
    /// used.
    fn unpack(&self, role: FileRole) -> Result<Unpacked, String> {
        let filename = self
            .filename
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .trim()
            .to_string();
        if !role.takes(&filename) {
            return Err(match role {
                FileRole::Logo => "it isn't an image".into(),
                FileRole::Letterhead => "it isn't a PDF".into(),
            });
        }
        // Base64 is a third bigger than the file: don't decode one that's clearly too big.
        if self.data.len() / 4 * 3 > role.max_bytes() + 3 {
            return Err("it's too big".into());
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(self.data.trim())
            .map_err(|_| "it can't be read".to_string())?;
        if bytes.is_empty() {
            return Err("it's empty".into());
        }
        if bytes.len() > role.max_bytes() {
            return Err("it's too big".into());
        }
        if role == FileRole::Letterhead {
            statements_pdf::pdf_page_count(&bytes)?;
        }
        let sha256 = hex::encode(Sha256::digest(&bytes));
        Ok(Unpacked {
            filename,
            bytes,
            sha256,
        })
    }
}

/// The org's document with these bytes that can be `role` (the oldest), if it has one.
async fn same_document(
    db: &Db,
    org_id: i64,
    sha256: &str,
    role: FileRole,
) -> db::Result<Option<i64>> {
    #[derive(Deserialize)]
    struct Doc {
        id: i64,
        filename: String,
    }
    let docs: Vec<Doc> = db::query_as(
        "SELECT id, filename FROM documents WHERE org_id = ? AND sha256 = ? ORDER BY id",
    )
    .bind(org_id)
    .bind(sha256)
    .fetch_all(db)
    .await?;
    Ok(docs
        .into_iter()
        .find(|d| role.takes(&d.filename))
        .map(|d| d.id))
}

/// The document to use for an imported file: the org's own copy if it has one, else a new one in
/// Documents / Branding (when the user can add documents). `Err` says why there's none.
async fn place_file(
    state: &AppState,
    org: &Org,
    user_id: i64,
    can_add: bool,
    file: &EmbeddedFile,
    role: FileRole,
) -> Result<i64, String> {
    let file = file.unpack(role)?;
    if let Some(id) = same_document(&state.db, org.id, &file.sha256, role)
        .await
        .map_err(|_| "it couldn't be looked up".to_string())?
    {
        return Ok(id);
    }
    if !can_add {
        return Err("you can't add documents".into());
    }
    documents::save_bytes(
        state,
        org,
        user_id,
        BRANDING_FOLDER,
        &file.filename,
        None,
        file.bytes.into(),
        false,
    )
    .await
    .map(|(id, _, _)| id)
    .map_err(|_| "it couldn't be saved".to_string())
}

/// The template's document `id` as a file to put in an export, if it can be read.
async fn embed(
    state: &AppState,
    org: &Org,
    id: Option<i64>,
    role: FileRole,
) -> Option<EmbeddedFile> {
    let (folder, filename) = documents::find_in_org(&state.db, org.id, id?)
        .await
        .ok()??;
    match documents::read_bytes(state, org, &folder, &filename, role.max_bytes()).await {
        Ok(bytes) => Some(EmbeddedFile {
            filename,
            data: base64::engine::general_purpose::STANDARD.encode(&bytes),
        }),
        Err(_) => {
            tracing::warn!(org = %org.slug, document = id, role = role.name(), "template file couldn't be read; exporting without it");
            None
        }
    }
}

const FILE_KIND: &str = "onnextlabs-statement-template";
/// Raise when a file's meaning changes (not for new settings: missing ones are filled in).
const FILE_VERSION: u32 = 1;

impl TemplateFile {
    fn of(mut s: Settings) -> TemplateFile {
        s.logo_document_id = None;
        s.letterhead_document_id = None;
        TemplateFile {
            kind: FILE_KIND.into(),
            version: FILE_VERSION,
            template: serde_json::to_value(&s).expect("settings serialise"),
            logo: None,
            letterhead: None,
        }
    }

    /// The template in it, without a logo or letterhead. Settings the file doesn't have (from an
    /// older export) are a new template's. `Err` says what's wrong with the file.
    fn settings(self) -> Result<Settings, String> {
        if self.kind != FILE_KIND {
            return Err("that isn't a statement template file".into());
        }
        if self.version > FILE_VERSION {
            return Err("it was exported by a newer version of the site".into());
        }
        let serde_json::Value::Object(given) = self.template else {
            return Err("it has no template in it".into());
        };
        let serde_json::Value::Object(mut merged) =
            serde_json::to_value(Settings::new("")).expect("settings serialise")
        else {
            unreachable!("settings serialise to an object");
        };
        for (key, value) in given {
            if merged.contains_key(&key) {
                merged.insert(key, value);
            }
        }
        let mut s: Settings = serde_json::from_value(serde_json::Value::Object(merged))
            .map_err(|e| format!("its template can't be read ({e})"))?;
        s.logo_document_id = None;
        s.letterhead_document_id = None;
        if s.name.trim().is_empty() {
            s.name = "Imported template".into();
        }
        Ok(s)
    }
}

/// GET /api/orgs/{org}/statement-templates/{id}/export — the template as a file to download.
async fn export(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath((slug, id)): UrlPath<(String, i64)>,
) -> Result<Response, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::ReadStatements).await?;
    let t = find(&state.db, org.id, id)
        .await
        .map_err(db_error)?
        .ok_or_else(|| not_found("Template not found."))?;
    let name = file_name(&t.settings.name);
    let logo = embed(&state, &org, t.settings.logo_document_id, FileRole::Logo).await;
    let letterhead = embed(
        &state,
        &org,
        t.settings.letterhead_document_id,
        FileRole::Letterhead,
    )
    .await;
    let file = TemplateFile {
        logo,
        letterhead,
        ..TemplateFile::of(t.settings)
    };
    let body = serde_json::to_vec_pretty(&file).expect("file serialises");
    let mut response = (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        body,
    )
        .into_response();
    if let Ok(v) = HeaderValue::from_str(&documents::content_disposition(&name)) {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(response)
}

/// `<name>.template.json`, without characters a file name can't have.
fn file_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .collect();
    format!("{}.template.json", safe.trim())
}

/// What importing made: the template, and its files that couldn't come with it (and why).
#[derive(Serialize)]
struct Imported {
    #[serde(flatten)]
    view: TemplateView,
    skipped: Vec<String>,
}

/// POST /api/orgs/{org}/statement-templates/import — a template from an exported file (the body).
/// It keeps its name, or gets "Name (2)" and so on if the org has one by that name. Its logo and
/// letterhead become documents in Documents / Branding, or use the org's copy of the same file;
/// one that can't (not readable, or the user can't add documents) is left off and named in
/// `skipped`. Returns it.
async fn import(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath(slug): UrlPath<String>,
    Json(mut file): Json<TemplateFile>,
) -> Result<(StatusCode, Json<Imported>), Response> {
    let (org, perms) = rbac::org_access(&state.db, &user, &slug).await?;
    perms.require(Permission::WriteStatements)?;
    let files = [
        (file.logo.take(), FileRole::Logo),
        (file.letterhead.take(), FileRole::Letterhead),
    ];
    let s = file
        .settings()
        .map_err(|e| bad_request(&format!("That file can't be imported: {e}.")))?;
    let mut s = check(&state.db, org.id, s).await?;
    // Only once the template is known to be good, so a bad one leaves no documents behind.
    let can_add = perms.has(Permission::WriteDocs);
    let mut skipped = Vec::new();
    for (embedded, role) in files {
        let Some(embedded) = embedded else { continue };
        match place_file(&state, &org, user.id, can_add, &embedded, role).await {
            Ok(id) => match role {
                FileRole::Logo => s.logo_document_id = Some(id),
                FileRole::Letterhead => s.letterhead_document_id = Some(id),
            },
            Err(why) => skipped.push(format!("the {} ({why})", role.name())),
        }
    }
    let id = insert_with_free_name(&state.db, org.id, s)
        .await
        .map_err(db_error)?
        .ok_or_else(conflict_named)?;
    tracing::info!(org = %org.slug, template = id, user = user.id, skipped = skipped.len(), "statement template imported");
    let t = find(&state.db, org.id, id)
        .await
        .map_err(db_error)?
        .ok_or_else(|| not_found("Template not found."))?;
    Ok((
        StatusCode::CREATED,
        Json(Imported {
            view: view(&state.db, org.id, t).await?,
            skipped,
        }),
    ))
}

/// Inserts `s` under its name, or the first of "Name (2)", "Name (3)"… the org doesn't have.
/// `None` if they're all taken.
async fn insert_with_free_name(db: &Db, org_id: i64, mut s: Settings) -> db::Result<Option<i64>> {
    // Room for " (99)" within the name's 100 characters.
    let base: String = s.name.chars().take(94).collect();
    for n in 1..=99 {
        if n > 1 {
            s.name = format!("{} ({n})", base.trim_end());
        }
        match insert(db, org_id, &s, false).await {
            Err(e) if e.is_unique_violation() => continue,
            other => return other,
        }
    }
    Ok(None)
}

fn conflict_named() -> Response {
    error(
        StatusCode::CONFLICT,
        "There are already templates with that name and its numbered copies.",
    )
}

/// DELETE /api/orgs/{org}/statement-templates/{id} — accounts that last used it forget it.
async fn remove(
    user: CurrentUser,
    State(state): State<Arc<AppState>>,
    UrlPath((slug, id)): UrlPath<(String, i64)>,
) -> Result<StatusCode, Response> {
    let org = rbac::authorize(&state.db, &user, &slug, Permission::WriteStatements).await?;
    let t = find(&state.db, org.id, id)
        .await
        .map_err(db_error)?
        .ok_or_else(|| not_found("Template not found."))?;
    db::query("DELETE FROM statement_templates WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .map_err(db_error)?;
    tracing::warn!(org = %org.slug, template = id, name = %t.settings.name, user = user.id, "statement template deleted");
    Ok(StatusCode::NO_CONTENT)
}

fn conflict(e: &db::Error) -> Option<Response> {
    e.is_unique_violation().then(|| {
        error(
            StatusCode::CONFLICT,
            "There's already a template with that name.",
        )
    })
}

/// Trimmed and within limits; text whose variables all exist; a logo that's an image and a
/// letterhead that's a PDF, both in the org's Documents. (Whether the letterhead can be read is
/// checked by [`letterhead`].)
pub async fn check(db: &Db, org_id: i64, s: Settings) -> Result<Settings, Response> {
    let s = check_text(s)?;
    if let Some(id) = s.logo_document_id {
        let (_, filename) = documents::find_in_org(db, org_id, id)
            .await?
            .ok_or_else(|| bad_request("That logo isn't in Documents."))?;
        logo_extension(&filename).ok_or_else(|| {
            bad_request("The logo must be an image: PNG, JPEG, GIF, SVG or WebP.")
        })?;
    }
    if let Some(id) = s.letterhead_document_id {
        let (_, filename) = documents::find_in_org(db, org_id, id)
            .await?
            .ok_or_else(|| bad_request("That letterhead isn't in Documents."))?;
        if !is_pdf(&filename) {
            return Err(bad_request("The letterhead must be a PDF."));
        }
    }
    Ok(s)
}

/// A piece of text's look, checked and tidied; `what` names it in the error.
fn style(st: &mut statements_pdf::TextStyle, what: &str) -> Result<(), Response> {
    st.check()
        .map_err(|e| bad_request(&format!("The look of {what}: {e}.")))
}

/// The checks that don't need the database.
fn check_text(mut s: Settings) -> Result<Settings, Response> {
    let text = |value: &str, what: &str, max: usize| -> Result<String, Response> {
        let v = value.trim();
        if v.chars().count() > max || v.chars().any(char::is_control) {
            return Err(bad_request(&format!(
                "The {what} can be at most {max} characters, on one line."
            )));
        }
        vars::check(v).map_err(|e| bad_request(&format!("In the {what}: {e}.")))?;
        Ok(v.to_string())
    };
    s.name = text(&s.name, "name", 100)?;
    if s.name.is_empty() {
        return Err(bad_request("Give the template a name."));
    }
    // May be blank: a letterhead may already say what the document is.
    s.title = text(&s.title, "title", 120)?;
    s.subtitle = text(&s.subtitle, "subtitle", 200)?;
    s.footer = text(&s.footer, "footer", 300)?;
    s.text_styles
        .check()
        .map_err(|e| bad_request(&format!("The look of {e}.")))?;
    if s.blocks.len() > MAX_BLOCKS {
        return Err(bad_request(&format!(
            "A template can have at most {MAX_BLOCKS} blocks of fields."
        )));
    }
    for (b_at, b) in s.blocks.iter_mut().enumerate() {
        let nb = b_at + 1;
        b.caption = text(&b.caption, &format!("caption of block {nb}"), 60)?;
        b.check()
            .map_err(|e| bad_request(&format!("Block {nb}'s look: {e}.")))?;
        let mut fields = Vec::with_capacity(b.fields.len());
        for (i, f) in b.fields.iter().enumerate() {
            let n = i + 1;
            let label = text(&f.label, &format!("label of block {nb}'s field {n}"), 60)?;
            let value = text(&f.value, &format!("value of block {nb}'s field {n}"), 200)?;
            let mut f = Field {
                label,
                value,
                ..f.clone()
            };
            style(
                &mut f.label_style,
                &format!("block {nb}'s field {n}'s label"),
            )?;
            style(
                &mut f.value_style,
                &format!("block {nb}'s field {n}'s value"),
            )?;
            if !f.label.is_empty() || !f.value.is_empty() {
                fields.push(f);
            }
        }
        if fields.len() > MAX_FIELDS {
            return Err(bad_request(&format!(
                "A block can have at most {MAX_FIELDS} fields."
            )));
        }
        b.fields = fields;
    }
    let mut seen = std::collections::HashSet::new();
    for c in &mut s.columns {
        if !seen.insert(c.key) {
            return Err(bad_request(&format!(
                "The {} column is in the table twice.",
                c.key.label()
            )));
        }
        let label = c.label.trim();
        if label.chars().count() > MAX_COLUMN_LABEL || label.chars().any(char::is_control) {
            return Err(bad_request(&format!(
                "Column headings can be at most {MAX_COLUMN_LABEL} characters, on one line."
            )));
        }
        c.label = if label.is_empty() {
            c.key.label()
        } else {
            label
        }
        .to_string();
    }
    let t = &mut s.totals;
    t.table_row_label = text(&t.table_row_label, "totals row's label", 60)?;
    t.subtotal_label = text(&t.subtotal_label, "subtotal label", 60)?;
    t.opening_row_label = text(&t.opening_row_label, "opening balance row's label", 60)?;
    // Balance and type columns can drop out at printing, so something else must stay.
    if !s
        .columns
        .iter()
        .any(|c| !matches!(c.key, ColumnKey::Balance | ColumnKey::Type))
    {
        return Err(bad_request(
            "The table needs a column besides Category and Balance, e.g. Date or Description.",
        ));
    }
    s.currency_symbol = text(&s.currency_symbol, "currency symbol", 8)?;
    s.date_format = s.date_format.trim().to_string();
    statements_pdf::check_date_format(&s.date_format)
        .map_err(|e| bad_request(&format!("The date format: {e}.")))?;
    if !statements_pdf::FONTS.iter().any(|(f, _)| *f == s.font) {
        return Err(bad_request("Pick one of the fonts."));
    }
    // Colours: #rgb or #rrggbb, kept as #rrggbb; blank is none.
    for (color, what) in [
        (&mut s.table_heading_color, "heading row colour"),
        (&mut s.table_shading_color, "row shading colour"),
    ] {
        *color = match color.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(c) => Some(statements_pdf::normalize_color(c).ok_or_else(|| {
                bad_request(&format!(
                    "The {what} must be a colour like #1f3b57 (or none)."
                ))
            })?),
        };
    }
    if !statements_pdf::LOGO_POSITIONS
        .iter()
        .any(|(p, _)| *p == s.logo_position)
    {
        return Err(bad_request(
            "The logo goes left, centred, right or across the page.",
        ));
    }
    for (mm, what) in [(s.margin_top_mm, "top"), (s.margin_bottom_mm, "bottom")] {
        if !MARGINS_MM.contains(&mm) {
            return Err(bad_request(&format!(
                "The {what} margin is {} to {} mm.",
                MARGINS_MM.start(),
                MARGINS_MM.end()
            )));
        }
    }
    for (mm, what) in [(s.margin_left_mm, "left"), (s.margin_right_mm, "right")] {
        if !SIDE_MARGINS_MM.contains(&mm) {
            return Err(bad_request(&format!(
                "The {what} margin is {} to {} mm.",
                SIDE_MARGINS_MM.start(),
                SIDE_MARGINS_MM.end()
            )));
        }
    }
    if s.kind == TemplateKind::Markdown {
        check_markdown(&mut s)?;
    }
    Ok(s)
}

/// A Markdown template's stylesheet and its text (it prints with its styles: see
/// `statements_pdf::markdown::check`).
fn check_markdown(s: &mut Settings) -> Result<(), Response> {
    if s.body.chars().count() > MAX_BODY {
        return Err(bad_request(&format!(
            "The text can be at most {MAX_BODY} characters."
        )));
    }
    s.body = s.body.replace("\r\n", "\n");
    s.stylesheet = s.stylesheet.replace("\r\n", "\n");
    let styles = stylesheet::parse(&s.stylesheet)
        .map_err(|e| bad_request(&format!("In the styles, {e}.")))?;
    markdown::check(&s.body, &styles).map_err(|e| bad_request(&format!("In the text, {e}.")))
}

/// The image type of a logo file, from its name.
pub fn logo_extension(filename: &str) -> Option<String> {
    let ext = filename.rsplit_once('.')?.1.to_ascii_lowercase();
    LOGO_EXTENSIONS.contains(&ext.as_str()).then_some(ext)
}

fn is_pdf(filename: &str) -> bool {
    filename
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("pdf"))
}

/// The letterhead document's bytes and page count, or why it can't be used.
pub async fn letterhead(
    state: &AppState,
    org: &Org,
    doc: i64,
) -> Result<(Vec<u8>, usize), Response> {
    let (folder, filename) = documents::find_in_org(&state.db, org.id, doc)
        .await?
        .ok_or_else(|| bad_request("That letterhead isn't in Documents."))?;
    let bytes = documents::read_bytes(state, org, &folder, &filename, MAX_LETTERHEAD_BYTES).await?;
    let pages = statements_pdf::pdf_page_count(&bytes)
        .map_err(|why| bad_request(&format!("The letterhead can't be used: {why}.")))?;
    Ok((bytes.to_vec(), pages))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn org(db: &Db, slug: &str) -> i64 {
        db::query_scalar("INSERT INTO organisations (slug, name) VALUES (?, ?) RETURNING id")
            .bind(slug)
            .bind(slug)
            .fetch_one(db)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn every_org_gets_standard_and_templates_stay_in_their_org() {
        let db = db::test_db().await;
        let (a, b) = (org(&db, "a").await, org(&db, "b").await);
        let list = all(&db, a).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].settings, Settings::new("Standard"));
        // Listing again doesn't make another.
        assert_eq!(all(&db, a).await.unwrap().len(), 1);

        let theirs = all(&db, b).await.unwrap()[0].id;
        assert!(find(&db, a, theirs).await.unwrap().is_none());
        assert!(for_printing(&db, a, Some(theirs), None).await.is_err());
        // An account's last template from elsewhere (or deleted) falls back to the org's first.
        assert_eq!(
            for_printing(&db, a, None, Some(theirs)).await.unwrap().id,
            list[0].id
        );

        // Deleting a template clears it from the accounts that last used it.
        let account: i64 = db::query_scalar(
            "INSERT INTO statement_accounts (org_id, name, last_template_id) VALUES (?, 'Main', ?) RETURNING id",
        )
        .bind(a)
        .bind(list[0].id)
        .fetch_one(&db)
        .await
        .unwrap();
        db::query("DELETE FROM statement_templates WHERE id = ?")
            .bind(list[0].id)
            .execute(&db)
            .await
            .unwrap();
        let last: Option<i64> =
            db::query_scalar("SELECT last_template_id FROM statement_accounts WHERE id = ?")
                .bind(account)
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(last, None);
    }

    #[tokio::test]
    async fn templates_round_trip() {
        let db = db::test_db().await;
        let a = org(&db, "a").await;
        let s = Settings::new("Bank");
        let id = insert(&db, a, &s, false).await.unwrap().unwrap();
        assert_eq!(find(&db, a, id).await.unwrap().unwrap().settings, s);
        assert!(
            insert(&db, a, &Settings::new("bank"), false).await.is_err(),
            "names are unique ignoring case"
        );
    }

    #[tokio::test]
    async fn logos_must_be_images_and_letterheads_pdfs() {
        let db = db::test_db().await;
        let a = org(&db, "a").await;
        let doc = |name: &'static str| {
            db::query_scalar::<i64>("INSERT INTO documents (org_id, folder, filename, size) VALUES (?, '', ?, 1) RETURNING id")
                .bind(a)
                .bind(name)
        };
        let png = doc("logo.PNG").fetch_one(&db).await.unwrap();
        let pdf = doc("letterhead.pdf").fetch_one(&db).await.unwrap();
        let with = |logo, letterhead| Settings {
            logo_document_id: logo,
            letterhead_document_id: letterhead,
            ..Settings::new("T")
        };
        assert!(check(&db, a, with(Some(png), Some(pdf))).await.is_ok());
        assert!(check(&db, a, with(Some(pdf), None)).await.is_err());
        assert!(check(&db, a, with(None, Some(png))).await.is_err());
    }

    /// The JSON migration 0020 gives bank-style templates for `column`.
    fn migrated_bank_json(column: &str) -> &'static str {
        let sql =
            include_str!("../../../migrations/0020_statements_cents_and_filter_expressions.sql");
        sql.split(&format!("SET {column} = '"))
            .nth(1)
            .and_then(|rest| rest.split('\'').next())
            .unwrap_or_else(|| panic!("the migration sets bank templates' {column}"))
    }

    #[test]
    fn bank_templates_migrate_to_a_new_templates_look() {
        let text: TextStyles = serde_json::from_str(migrated_bank_json("text_styles")).unwrap();
        assert_eq!(text, statements_pdf::starter_text_styles());
        // And '{}', the columns' default, is what the standard layout printed.
        let plain: TextStyles = serde_json::from_str("{}").unwrap();
        assert_eq!(plain.title.size, 18.0);
    }

    #[tokio::test]
    async fn the_migration_makes_blocks_of_the_header_fields_and_summary() {
        // A bank-style template as 0019 stored it: its header fields and summary without styles.
        let (db, pool) = db::test_db_before(20).await;
        let a = org(&db, "a").await;
        let fields = r#"[{"label":"Account holder","value":"{account.holder}"},{"label":"Account number","value":"{account.number}"}]"#;
        let totals = r#"{"summary":[{"key":"opening_balance","label":"Opening balance"},{"key":"closing_balance","label":"Closing balance"}],"summary_title":"Summary","table_row":true,"table_row_label":"Totals","subtotals":true,"subtotal_label":"Subtotal","opening_row_label":"Balance brought forward"}"#;
        for (name, layout) in [("Bank", "bank"), ("Plain", "standard")] {
            db::query(r#"INSERT INTO statement_templates (org_id, name, layout, header_fields, totals, columns)
                 VALUES (?, ?, ?, ?, ?, '[{"key":"date","label":"Date"}]')"#)
                .bind(a)
                .bind(name)
                .bind(layout)
                .bind(fields)
                .bind(totals)
                .execute(&db)
                .await
                .unwrap();
        }
        db::migrate_rest(&pool).await;
        let all = all(&db, a).await.unwrap();
        let bank = &all
            .iter()
            .find(|t| t.settings.name == "Bank")
            .unwrap()
            .settings;
        let plain = &all
            .iter()
            .find(|t| t.settings.name == "Plain")
            .unwrap()
            .settings;
        // Bank style: the fields in a grey box with bold values; then the summary in a shaded
        // panel under its heading, as variables on the right, the closing balance bold.
        let starter = &statements_pdf::starter_blocks()[0];
        let [details, summary] = bank.blocks.as_slice() else {
            panic!("two blocks: {:?}", bank.blocks);
        };
        assert_eq!(
            (&details.frame, details.gap_pt),
            (&starter.frame, starter.gap_pt)
        );
        assert!(!details.figures && details.caption.is_empty());
        assert!(details
            .fields
            .iter()
            .all(|f| f.value_style.bold && !f.label_style.bold));
        assert_eq!(details.fields[1].label, "Account number", "in order");
        assert_eq!(summary.caption, "Summary");
        assert_eq!(summary.frame.fill.as_deref(), Some("#f5f5f5"));
        assert!(summary.figures);
        assert_eq!(
            summary
                .fields
                .iter()
                .map(|f| (f.label.as_str(), f.value.as_str(), f.value_style.bold))
                .collect::<Vec<_>>(),
            [
                ("Opening balance", "{balance.opening}", false),
                ("Closing balance", "{balance.closing}", true)
            ]
        );
        assert_eq!(bank.text_styles, statements_pdf::starter_text_styles());
        assert_eq!(
            bank.totals,
            TotalsOptions::default(),
            "no summary left in it"
        );
        // Standard: plain text and no boxes, as it printed; the summary's heading all the same.
        assert!(plain.blocks[0].fields.iter().all(|f| !f.value_style.bold));
        assert_eq!(plain.blocks[0].frame, statements_pdf::BoxStyle::default());
        assert_eq!(plain.blocks[1].caption, "Summary");
        assert!(plain.blocks[1].frame.fill.is_none());
        // Both still check out as they are.
        for s in [bank, plain] {
            if let Err(e) = check_text(s.clone()) {
                panic!(
                    "{}: {:?}",
                    s.name,
                    axum::body::to_bytes(e.into_body(), 1000).await
                );
            }
        }
    }

    #[tokio::test]
    async fn templates_export_and_import() {
        let db = db::test_db().await;
        let a = org(&db, "a").await;
        let mut s = Settings::new("Bank");
        s.logo_document_id = Some(7);
        s.letterhead_document_id = Some(8);
        s.blocks[0].fields[0].value_style.italic = true;
        s.text_styles.title.size = 30.0;
        let file = TemplateFile::of(s.clone());
        // No logo or letterhead in the file.
        assert_eq!(file.template["logo_document_id"], serde_json::Value::Null);
        assert_eq!(
            file.template["letterhead_document_id"],
            serde_json::Value::Null
        );
        // Through JSON and back: everything else as it was.
        let text = serde_json::to_string(&file).unwrap();
        let back: TemplateFile = serde_json::from_str(&text).unwrap();
        let imported = back.settings().unwrap();
        assert_eq!(
            imported,
            Settings {
                logo_document_id: None,
                letterhead_document_id: None,
                ..s.clone()
            }
        );
        // Imported twice: the second gets a number.
        let first = insert_with_free_name(&db, a, imported.clone())
            .await
            .unwrap()
            .unwrap();
        let second = insert_with_free_name(&db, a, imported)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            find(&db, a, first).await.unwrap().unwrap().settings.name,
            "Bank"
        );
        assert_eq!(
            find(&db, a, second).await.unwrap().unwrap().settings.name,
            "Bank (2)"
        );

        // An older file without some settings: a new template's fill in; unknown ones are ignored.
        let old: TemplateFile = serde_json::from_value(serde_json::json!({
            "kind": FILE_KIND,
            "version": 1,
            "template": { "name": "Old", "title": "Hello", "layout": "bank", "paper": "a4" }
        }))
        .unwrap();
        let old = old.settings().unwrap();
        assert_eq!((old.name.as_str(), old.title.as_str()), ("Old", "Hello"));
        assert_eq!(old.columns, Settings::new("").columns);

        // Not a template file, a newer one, or one that doesn't read.
        let file = |v: serde_json::Value| {
            serde_json::from_value::<TemplateFile>(v)
                .unwrap()
                .settings()
        };
        assert!(
            file(serde_json::json!({"kind": "something", "version": 1, "template": {}})).is_err()
        );
        assert!(
            file(serde_json::json!({"kind": FILE_KIND, "version": 2, "template": {}})).is_err()
        );
        assert!(
            file(serde_json::json!({"kind": FILE_KIND, "version": 1, "template": []})).is_err()
        );
        assert!(file(
            serde_json::json!({"kind": FILE_KIND, "version": 1, "template": {"columns": 5}})
        )
        .is_err());
        // A blank name gets one.
        assert_eq!(
            file(serde_json::json!({"kind": FILE_KIND, "version": 1, "template": {"name": " "}}))
                .unwrap()
                .name,
            "Imported template"
        );
        assert_eq!(file_name("A/B: \"x\""), "A-B- -x-.template.json");
    }

    #[tokio::test]
    async fn template_files_carry_the_logo_and_letterhead() {
        let b64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
        let file = |name: &str, bytes: &[u8]| EmbeddedFile {
            filename: name.into(),
            data: b64(bytes),
        };
        // A logo: any image, its name without folders.
        let logo = file("../brand/Logo.PNG", b"not really a png")
            .unpack(FileRole::Logo)
            .unwrap();
        assert_eq!(logo.filename, "Logo.PNG");
        assert_eq!(logo.bytes, b"not really a png");
        assert_eq!(
            logo.sha256,
            hex::encode(Sha256::digest(b"not really a png"))
        );
        // Refused: the wrong kind, empty, too big, not base64, a letterhead that isn't a real PDF.
        assert!(file("logo.pdf", b"x").unpack(FileRole::Logo).is_err());
        assert!(file("logo.png", b"").unpack(FileRole::Logo).is_err());
        assert!(file("logo.png", &vec![0; MAX_LOGO_BYTES + 1])
            .unpack(FileRole::Logo)
            .is_err());
        assert!(EmbeddedFile {
            filename: "logo.png".into(),
            data: "not base64!".into()
        }
        .unpack(FileRole::Logo)
        .is_err());
        assert!(file("letterhead.pdf", b"%PDF-nope")
            .unpack(FileRole::Letterhead)
            .is_err());
        assert!(file("letterhead.png", b"x")
            .unpack(FileRole::Letterhead)
            .is_err());

        // The org's own copy of the same bytes is used, if it's the right kind of file.
        let db = db::test_db().await;
        let a = org(&db, "a").await;
        let doc = |name: &'static str, sha: String| {
            db::query_scalar::<i64>("INSERT INTO documents (org_id, folder, filename, size, sha256) VALUES (?, 'Branding', ?, 1, ?) RETURNING id")
                .bind(a)
                .bind(name)
                .bind(sha)
        };
        let as_pdf = doc("odd.pdf", logo.sha256.clone())
            .fetch_one(&db)
            .await
            .unwrap();
        let as_png = doc("logo.png", logo.sha256.clone())
            .fetch_one(&db)
            .await
            .unwrap();
        assert!(as_pdf < as_png);
        assert_eq!(
            same_document(&db, a, &logo.sha256, FileRole::Logo)
                .await
                .unwrap(),
            Some(as_png)
        );
        assert_eq!(
            same_document(&db, a, &"0".repeat(64), FileRole::Logo)
                .await
                .unwrap(),
            None
        );
        // Not another org's.
        let b = org(&db, "b").await;
        assert_eq!(
            same_document(&db, b, &logo.sha256, FileRole::Logo)
                .await
                .unwrap(),
            None
        );

        // In the file: only when there's one; an older file without them still reads.
        let plain = serde_json::to_value(TemplateFile::of(Settings::new("T"))).unwrap();
        assert!(plain.get("logo").is_none() && plain.get("letterhead").is_none());
        let with: TemplateFile = serde_json::from_value(serde_json::json!({
            "kind": FILE_KIND, "version": 1, "template": {},
            "logo": {"filename": "logo.png", "data": b64(b"png")}
        }))
        .unwrap();
        assert_eq!(with.logo.unwrap().filename, "logo.png");
        assert!(with.letterhead.is_none());
    }

    #[tokio::test]
    async fn markdown_templates_round_trip_and_export() {
        let db = db::test_db().await;
        let a = org(&db, "a").await;
        let s = check_text(Settings::markdown("Letter")).unwrap();
        assert_eq!(s.kind, TemplateKind::Markdown);
        let id = insert(&db, a, &s, false).await.unwrap().unwrap();
        assert_eq!(find(&db, a, id).await.unwrap().unwrap().settings, s);
        // Through a file and back: still Markdown, its text and styles with it.
        let back = serde_json::from_str::<TemplateFile>(
            &serde_json::to_string(&TemplateFile::of(s.clone())).unwrap(),
        )
        .unwrap()
        .settings()
        .unwrap();
        assert_eq!(
            (back.kind, &back.body, &back.stylesheet),
            (s.kind, &s.body, &s.stylesheet)
        );
        // An older file, from before there were types, is Forms.
        let old: TemplateFile = serde_json::from_value(serde_json::json!({
            "kind": FILE_KIND, "version": 1, "template": { "name": "Old" }
        }))
        .unwrap();
        assert_eq!(old.settings().unwrap().kind, TemplateKind::Forms);
    }

    #[test]
    fn markdown_text_and_styles_are_checked() {
        let bad = |f: fn(&mut Settings)| {
            let mut s = Settings::markdown("M");
            f(&mut s);
            check_text(s).is_err()
        };
        assert!(!bad(|_| {}));
        assert!(bad(|s| s.body = "Hello {nobody}".into()));
        assert!(bad(|s| s.body = "::: nope".into()));
        assert!(bad(|s| s.body = "Hi {.nostyle}".into()));
        // A table of its own after ::: transactions or ::: summary.
        assert!(!bad(|s| {
            s.body = format!(
                "::: transactions\n{}:::\n\n::: summary\n{}:::",
                markdown::TRANSACTIONS_TABLE,
                markdown::SUMMARY_TABLE
            )
        }));
        assert!(bad(
            |s| s.body = "::: transactions\n| A |\n|---|\n| x |\n:::".into()
        ));
        assert!(bad(|s| s.body = "Paid {row.date}".into()));
        assert!(bad(|s| s.body = "x".repeat(MAX_BODY + 1)));
        assert!(bad(|s| s.stylesheet = ".Body Text { color: #000 }".into()));
        assert!(bad(|s| s.stylesheet.push_str(".accent { color: blue }")));
        assert!(bad(|s| s.stylesheet.push_str(".panel { padding: 99pt }")));
        assert!(bad(
            |s| s.stylesheet = "x".repeat(statements_pdf::stylesheet::MAX_STYLESHEET + 1)
        ));
        // A style the text uses has to be in the stylesheet (or built in).
        assert!(bad(|s| s.stylesheet = String::new()));
        assert!(!bad(|s| s.body = "# Hi {.muted}".into()));
        // The error says it's the styles, and names the line.
        let mut s = Settings::markdown("M");
        s.stylesheet = ".a {\r\n  colour: #000;\r\n}".into();
        let e = check_text(s).unwrap_err();
        let body = futures_util::FutureExt::now_or_never(axum::body::to_bytes(e.into_body(), 1000))
            .unwrap()
            .unwrap();
        let body = String::from_utf8_lossy(&body);
        assert!(body.contains("In the styles, line 2"), "{body}");
        // The error names the line.
        let mut s = Settings::markdown("M");
        s.body = "ok\r\n\r\n{nobody}".into();
        let e = check_text(s).unwrap_err();
        let body = futures_util::FutureExt::now_or_never(axum::body::to_bytes(e.into_body(), 1000))
            .unwrap()
            .unwrap();
        assert!(String::from_utf8_lossy(&body).contains("line 3"));
        // A Forms template's text isn't looked at.
        let mut s = Settings::new("F");
        s.body = "{nobody}".into();
        assert!(check_text(s).is_ok());
    }

    #[test]
    fn text_is_checked() {
        let base = || Settings::new("  Bank style ");
        let ok = check_text(base()).unwrap();
        assert_eq!(ok.name, "Bank style");
        let bad = |f: fn(&mut Settings)| {
            let mut s = base();
            f(&mut s);
            check_text(s).is_err()
        };
        assert!(!bad(|s| s.title = " ".into()));
        assert!(bad(|s| s.title = "For {acount.holder}".into()));
        assert!(bad(|s| s.footer = "50% {off".into()));
        assert!(bad(|s| s.date_format = "no date here".into()));
        assert!(bad(|s| s.font = "Comic Sans MS".into()));
        assert!(bad(|s| s.logo_position = "top".into()));
        assert!(bad(|s| s.table_heading_color = Some("navy".into())));
        // Every look is checked: blocks, the title's, each field's and each figure's.
        assert!(bad(|s| s.blocks[0].frame.border_color = Some("grey".into())));
        assert!(bad(|s| s.blocks[0].frame.padding_pt = 41));
        assert!(bad(|s| s.blocks[1].gap_pt = 201));
        assert!(bad(|s| s.blocks[1].frame.border_pt = 9.0));
        assert!(bad(|s| s.text_styles.title.size = 49.0));
        assert!(bad(|s| s.text_styles.footer.font = "Comic Sans MS".into()));
        assert!(bad(|s| s.text_styles.table_rows_size = 9.25));
        assert!(bad(|s| s.blocks[0].fields[0].value_style.size = f64::NAN));
        assert!(bad(
            |s| s.blocks[0].fields[2].label_style.color = "blue".into()
        ));
        assert!(bad(|s| s.blocks[1].fields[0].value_style.size = 2.0));
        assert!(bad(|s| s.blocks[0].caption = "For {nobody}".into()));
        assert!(bad(|s| s.blocks[1].fields[0].value = "{nope}".into()));
        assert!(bad(|s| s.blocks = vec![FieldBlock::default(); 9]));
        // Colours are tidied wherever they are.
        let mut s = base();
        s.blocks[0].fields[0].label_style.color = "ABC".into();
        s.blocks[1].frame.fill = Some(" ".into());
        let tidy = check_text(s).unwrap();
        assert_eq!(tidy.blocks[0].fields[0].label_style.color, "#aabbcc");
        assert_eq!(tidy.blocks[1].frame.fill, None);
        let tidy = check_text(Settings {
            table_heading_color: Some(" #ABC ".into()),
            table_shading_color: Some("".into()),
            ..base()
        })
        .unwrap();
        assert_eq!(
            (
                tidy.table_heading_color.as_deref(),
                tidy.table_shading_color
            ),
            (Some("#aabbcc"), None)
        );
        assert!(bad(|s| s.date_format = "[DD".into()));
        assert_eq!(
            check_text(Settings {
                date_format: " DD/MM/YYYY ".into(),
                ..base()
            })
            .unwrap()
            .date_format,
            "DD/MM/YYYY"
        );
        assert!(bad(|s| s.margin_bottom_mm = 2));
        assert!(bad(|s| s.margin_left_mm = 4));
        assert!(bad(|s| s.margin_right_mm = 61));
        assert!(bad(|s| s.blocks[0].fields.push(Field::new("X", "{nope}"))));
        assert!(bad(|s| s.blocks[0].fields = vec![Field::new("X", "y"); 21]));
        assert!(bad(|s| s.columns.push(Column {
            key: ColumnKey::Date,
            label: "Again".into()
        })));
        assert!(bad(|s| s.columns.retain(|c| c.key == ColumnKey::Balance)));
        assert!(bad(|s| s.columns[0].label = "x".repeat(41)));
        // A blank heading becomes the usual one.
        let mut s = base();
        s.columns[2].label = "  ".into();
        assert_eq!(check_text(s).unwrap().columns[2].label, "Debit");
        assert!(bad(|s| s.totals.table_row_label = "Total {nope}".into()));
        // Empty rows are dropped.
        let mut s = base();
        s.blocks[0].fields.push(Field::new(" ", ""));
        assert_eq!(check_text(s).unwrap().blocks[0].fields.len(), 6);
    }
}
