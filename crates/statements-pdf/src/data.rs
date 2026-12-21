//! What a template gets in `/data.json`. Everything is ready to print: dates and amounts are
//! formatted strings, and totals are worked out here (in cents), so templates only lay them out.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{markdown, stylesheet, vars};

/// The statement as the template sees it.
#[derive(Serialize, Debug, Clone)]
pub struct StatementData {
    /// The day it was made, `YYYY-MM-DD` (also Typst's `datetime.today()`).
    pub generated: String,
    /// The day it was made, for printing, e.g. `22 Nov 2026`.
    pub generated_label: String,
    /// Title, subtitle and footer, with their variables filled in.
    pub title: String,
    pub subtitle: String,
    pub footer: String,
    /// The template's blocks of label / value rows, filled in. Rows whose value came out empty
    /// are left out (e.g. `Account number` for an account without one, a balance for one without
    /// a starting balance), and blocks left with no rows.
    pub blocks: Vec<FieldBlock>,
    /// Who made it, from what. Every statement prints it, and a template can't change it.
    pub provenance: String,
    pub organisation: String,
    pub account: AccountInfo,
    pub currency: String,
    /// The statement period (`None` only with no rows and no period given).
    pub period: Option<Period>,
    /// What was chosen to print, in words (e.g. `Tax year: 2024/25`, `Label: RENT`). Empty: everything.
    pub selection: Vec<String>,
    pub options: Options,
    /// The logo's asset name (e.g. `logo.png`), if there is one.
    pub logo: Option<String>,
    /// A PDF drawn behind the pages (e.g. the organisation's letterhead), if there is one.
    pub letterhead: Option<Letterhead>,
    /// Of the printed rows (amounts without the currency symbol).
    pub totals: Totals,
    /// The account's balance at the start and end of the period, with the currency symbol, if
    /// the account has a starting balance.
    pub balances: Option<Balances>,
    /// Totals for each label (a row with several labels counts under each), then `No label`.
    pub by_type: Vec<TypeTotal>,
    /// The rows, in one group (`name: None`) or grouped by label (`options.group_by_type`; a row with
    /// several labels prints under each).
    pub groups: Vec<Group>,
    /// Some rows were added by hand rather than coming from a bank statement (they're marked).
    pub has_hand_added: bool,
    /// The heading row's text colour on its fill: white or black, whichever reads better (`None`
    /// without a fill).
    pub heading_text: Option<String>,
    /// A Markdown template's text, laid out by `markdown.typ` (only for one).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub markdown: Option<markdown::Body>,
}

/// A header field: a label and its value (which may use `{name}` variables), each in its own
/// style.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Field {
    pub label: String,
    pub value: String,
    #[serde(default = "TextStyle::label")]
    pub label_style: TextStyle,
    #[serde(default)]
    pub value_style: TextStyle,
}

impl Field {
    /// A field with the usual look: a muted label, a plain value.
    pub fn new(label: &str, value: &str) -> Field {
        Field {
            label: label.into(),
            value: value.into(),
            label_style: TextStyle::label(),
            value_style: TextStyle::default(),
        }
    }
}

#[derive(Serialize, Debug, Clone, Default)]
pub struct AccountInfo {
    pub name: String,
    /// The identifier, e.g. the bank account number.
    pub number: Option<String>,
    pub holder: Option<String>,
    pub product: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct Period {
    pub from: String,
    pub to: String,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Balances {
    /// With the currency symbol, e.g. `R 40,957.20`.
    pub opening: String,
    pub closing: String,
    /// Without it, for table columns, e.g. `40,957.20`.
    pub opening_amount: String,
    pub closing_amount: String,
    pub opening_negative: bool,
    pub closing_negative: bool,
}

/// The fonts a template can use: (family, what it's like). The first is the default.
pub const FONTS: [(&str, &str); 5] = [
    ("Libertinus Serif", "A book serif (the default)"),
    (
        "Liberation Sans",
        "Sans serif, the shapes and widths of Arial / Helvetica",
    ),
    (
        "Liberation Serif",
        "Serif, the shapes and widths of Times New Roman",
    ),
    ("New Computer Modern", "The LaTeX look"),
    ("DejaVu Sans Mono", "Monospaced, like a typewriter"),
];

/// Where a template's logo goes: (name, label). `right` is the default.
pub const LOGO_POSITIONS: [(&str, &str); 4] = [
    ("left", "Left (the title goes right)"),
    ("center", "Centred, above the title"),
    ("right", "Right (the title on the left)"),
    ("stretch", "Left to right, across the page, above the title"),
];

/// The logo's position unless a template says otherwise.
pub const DEFAULT_LOGO_POSITION: &str = "right";

/// A colour as `#rrggbb` (lower case), from `#rgb` or `#rrggbb` (any case, the `#` optional);
/// `None` if it isn't one.
pub fn normalize_color(color: &str) -> Option<String> {
    let hex = color.trim().trim_start_matches('#');
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let full = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => hex.to_string(),
        _ => return None,
    };
    Some(format!("#{}", full.to_ascii_lowercase()))
}

/// White or black text, whichever reads better on `fill` (`#rrggbb`): by the fill's relative
/// luminance (WCAG), against the crossover where both contrast equally.
pub fn contrast_text(fill: &str) -> Option<&'static str> {
    let hex = normalize_color(fill)?;
    let channel = |i: usize| {
        let c = u8::from_str_radix(&hex[1 + 2 * i..3 + 2 * i], 16).ok()? as f64 / 255.0;
        Some(if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        })
    };
    let l = 0.2126 * channel(0)? + 0.7152 * channel(1)? + 0.0722 * channel(2)?;
    // (1.05) / (l + 0.05) = (l + 0.05) / 0.05  =>  l ≈ 0.179
    Some(if l > 0.179 { "#000000" } else { "#ffffff" })
}

/// Muted text (labels, the subtitle, the footer): a dark grey.
pub const MUTED: &str = "#5f5f5f";

/// How a piece of text looks. Without a font (`""`) it's in the template's font.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct TextStyle {
    /// One of [`FONTS`]' families, or `""` for the template's font.
    pub font: String,
    /// In points, in half points (see [`TEXT_SIZES_PT`]).
    pub size: f64,
    /// `#rrggbb`.
    pub color: String,
    pub bold: bool,
    pub italic: bool,
}

/// Text sizes a template can give, in points (in half points: 9.5 is fine).
pub const TEXT_SIZES_PT: std::ops::RangeInclusive<f64> = 5.0..=48.0;

impl Default for TextStyle {
    /// Plain black text at the usual size.
    fn default() -> Self {
        TextStyle::plain(9.5)
    }
}

impl TextStyle {
    pub fn plain(size: f64) -> Self {
        TextStyle {
            font: String::new(),
            size,
            color: "#000000".into(),
            bold: false,
            italic: false,
        }
    }

    pub fn muted(size: f64) -> Self {
        TextStyle {
            color: MUTED.into(),
            ..TextStyle::plain(size)
        }
    }

    pub fn bold(size: f64) -> Self {
        TextStyle {
            bold: true,
            ..TextStyle::plain(size)
        }
    }

    /// A label's usual look: muted, at the usual size.
    pub fn label() -> Self {
        TextStyle::muted(9.5)
    }

    /// Checks it, and tidies its colour to `#rrggbb`; `Err` says what's wrong.
    pub fn check(&mut self) -> Result<(), String> {
        if !self.font.is_empty() && !FONTS.iter().any(|(f, _)| *f == self.font) {
            return Err("pick one of the fonts".into());
        }
        if !TEXT_SIZES_PT.contains(&self.size) || (self.size * 2.0).fract() != 0.0 {
            return Err(format!(
                "a text size is {} to {} pt, in half points",
                TEXT_SIZES_PT.start(),
                TEXT_SIZES_PT.end()
            ));
        }
        self.color =
            normalize_color(&self.color).ok_or("a text colour is a colour like #5f5f5f")?;
        Ok(())
    }
}

/// A box around a block: an optional border (its colour and thickness), an optional fill, and
/// padding inside.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct BoxStyle {
    /// `#rrggbb`; `None`: no border.
    pub border_color: Option<String>,
    /// The border's thickness, in points (see [`BORDER_PT`]).
    pub border_pt: f64,
    /// `#rrggbb`; `None`: no fill.
    pub fill: Option<String>,
    /// Space inside, in points (at most [`MAX_PADDING_PT`]).
    pub padding_pt: u32,
}

/// Border thicknesses, in points, in quarter points.
pub const BORDER_PT: std::ops::RangeInclusive<f64> = 0.25..=4.0;
/// Most padding inside a box, in points.
pub const MAX_PADDING_PT: u32 = 40;
/// Most space between a block's labels and values, in points.
pub const MAX_GAP_PT: u32 = 200;

impl Default for BoxStyle {
    /// No box: no border, no fill, no padding.
    fn default() -> Self {
        BoxStyle {
            border_color: None,
            border_pt: 0.5,
            fill: None,
            padding_pt: 0,
        }
    }
}

impl BoxStyle {
    /// Checks it, and tidies its colours to `#rrggbb` (a blank one is none).
    pub fn check(&mut self) -> Result<(), String> {
        for color in [&mut self.border_color, &mut self.fill] {
            *color = match color.as_deref().map(str::trim) {
                None | Some("") => None,
                Some(c) => Some(normalize_color(c).ok_or("a colour is like #afafaf (or none)")?),
            };
        }
        if !BORDER_PT.contains(&self.border_pt) || (self.border_pt * 4.0).fract() != 0.0 {
            return Err(format!(
                "a border is {} to {} pt thick, in quarter points",
                BORDER_PT.start(),
                BORDER_PT.end()
            ));
        }
        if self.padding_pt > MAX_PADDING_PT {
            return Err(format!("padding is 0 to {MAX_PADDING_PT} pt"));
        }
        Ok(())
    }
}

/// A block of label / value rows near the top (e.g. the account's details, or a summary of the
/// balances): a caption, its box, the gap between labels and values, and the rows. Blocks stack,
/// one under the other.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct FieldBlock {
    /// May use `{name}` variables ([`build`] fills them in); empty: none.
    pub caption: String,
    pub caption_style: TextStyle,
    #[serde(rename = "box")]
    pub frame: BoxStyle,
    /// In points (at most [`MAX_GAP_PT`]).
    pub gap_pt: u32,
    /// The values are figures: lined up on the right of their column, in even-width digits.
    pub figures: bool,
    pub fields: Vec<Field>,
}

impl Default for FieldBlock {
    /// No caption, no box, no rows.
    fn default() -> Self {
        FieldBlock {
            caption: String::new(),
            caption_style: TextStyle::bold(9.5),
            frame: BoxStyle::default(),
            gap_pt: 14,
            figures: false,
            fields: Vec::new(),
        }
    }
}

impl FieldBlock {
    /// Checks its look (not its text); `Err` says what's wrong.
    pub fn check(&mut self) -> Result<(), String> {
        self.caption_style.check()?;
        self.frame.check()?;
        if self.gap_pt > MAX_GAP_PT {
            return Err(format!(
                "the gap between labels and values is 0 to {MAX_GAP_PT} pt"
            ));
        }
        Ok(())
    }
}

/// The blocks a new template starts with: the account's details in a thin grey box, values in
/// bold; then a summary of the balances and totals in a shaded panel, the closing balance in bold.
pub fn starter_blocks() -> Vec<FieldBlock> {
    let field = |label: &str, value: &str, bold: bool| {
        let mut f = Field::new(label, value);
        f.value_style.bold = bold;
        f
    };
    vec![
        FieldBlock {
            frame: BoxStyle {
                border_color: Some("#afafaf".into()),
                border_pt: 0.5,
                fill: None,
                padding_pt: 9,
            },
            gap_pt: 12,
            fields: vec![
                field("Account holder", "{account.holder}", true),
                field("Account number", "{account.number}", true),
                field("Product name", "{account.product}", true),
                field(
                    "Transaction date range",
                    "{period.from} - {period.to}",
                    true,
                ),
                field("Opening balance", "{balance.opening}", true),
                field("Available balance", "{balance.closing}", true),
            ],
            ..FieldBlock::default()
        },
        FieldBlock {
            caption: "Summary".into(),
            frame: BoxStyle {
                fill: Some("#f5f5f5".into()),
                padding_pt: 9,
                ..BoxStyle::default()
            },
            gap_pt: 12,
            figures: true,
            fields: vec![
                field("Opening balance", "{balance.opening}", false),
                field("Money in", "{total.in}", false),
                field("Money out", "{total.out}", false),
                field("Closing balance", "{balance.closing}", true),
                field("Transactions", "{count}", false),
            ],
            ..FieldBlock::default()
        },
    ]
}

/// How the title, subtitle and footer look, and the transaction table's text sizes.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct TextStyles {
    pub title: TextStyle,
    pub subtitle: TextStyle,
    /// The footer text (the provenance line and page number take its font, size and colour).
    pub footer: TextStyle,
    /// The transaction table's heading row, in points.
    pub table_heading_size: f64,
    /// Its rows (and its group and total rows), in points.
    pub table_rows_size: f64,
}

impl Default for TextStyles {
    fn default() -> Self {
        TextStyles {
            title: TextStyle::bold(18.0),
            subtitle: TextStyle::muted(11.0),
            footer: TextStyle::muted(8.0),
            table_heading_size: 9.5,
            table_rows_size: 9.5,
        }
    }
}

impl TextStyles {
    /// Checks them; `Err` says what's wrong, and where.
    pub fn check(&mut self) -> Result<(), String> {
        for (style, what) in [
            (&mut self.title, "title"),
            (&mut self.subtitle, "subtitle"),
            (&mut self.footer, "footer"),
        ] {
            style.check().map_err(|e| format!("the {what}: {e}"))?;
        }
        for (size, what) in [
            (self.table_heading_size, "column headings"),
            (self.table_rows_size, "table rows"),
        ] {
            TextStyle {
                size,
                ..TextStyle::default()
            }
            .check()
            .map_err(|e| format!("the {what}: {e}"))?;
        }
        Ok(())
    }
}

/// The text styles a new template starts with.
pub fn starter_text_styles() -> TextStyles {
    TextStyles {
        title: TextStyle::bold(17.0),
        subtitle: TextStyle::muted(10.5),
        footer: TextStyle::muted(7.5),
        ..TextStyles::default()
    }
}

/// The font unless a template says otherwise.
pub const DEFAULT_FONT: &str = FONTS[0].0;

/// How dates print unless a template says otherwise: `4 Oct 2026`. See [`format_date`].
pub const DEFAULT_DATE_FORMAT: &str = "D MMM YYYY";

/// The parts of a date pattern ([`format_date`]), longest first, with what each prints (for the
/// template editor).
pub const DATE_TOKENS: [(&str, &str); 10] = [
    ("YYYY", "2026"),
    ("YY", "26"),
    ("MMMM", "October"),
    ("MMM", "Oct"),
    ("MM", "10"),
    ("M", "10 (no leading zero)"),
    ("dddd", "Sunday"),
    ("ddd", "Sun"),
    ("DD", "04"),
    ("D", "4"),
];

const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAY_NAMES: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// Longest date pattern accepted, in characters.
pub const MAX_DATE_FORMAT_CHARS: usize = 40;

/// A pattern's pieces: tokens, and literal text (anything else, or text in `[brackets]`).
enum Piece<'a> {
    Token(&'a str),
    Text(&'a str),
}

fn pieces(pattern: &str) -> Result<Vec<Piece<'_>>, String> {
    let mut out = Vec::new();
    let mut rest = pattern;
    while !rest.is_empty() {
        if let Some(inner) = rest.strip_prefix('[') {
            let end = inner
                .find(']')
                .ok_or("a [ has no closing ] (text in brackets prints as it is)")?;
            out.push(Piece::Text(&inner[..end]));
            rest = &inner[end + 1..];
        } else if let Some((token, _)) = DATE_TOKENS.iter().find(|(t, _)| rest.starts_with(t)) {
            out.push(Piece::Token(token));
            rest = &rest[token.len()..];
        } else {
            let len = rest.chars().next().map_or(1, char::len_utf8);
            out.push(Piece::Text(&rest[..len]));
            rest = &rest[len..];
        }
    }
    Ok(out)
}

/// Whether `pattern` can be used: not too long, on one line, brackets closed, and at least one
/// part of a date in it.
pub fn check_date_format(pattern: &str) -> Result<(), String> {
    if pattern.trim().is_empty() {
        return Err("give a date format, e.g. DD MMM YYYY".into());
    }
    if pattern.chars().count() > MAX_DATE_FORMAT_CHARS || pattern.chars().any(char::is_control) {
        return Err(format!(
            "a date format can be at most {MAX_DATE_FORMAT_CHARS} characters, on one line"
        ));
    }
    if !pieces(pattern)?
        .iter()
        .any(|p| matches!(p, Piece::Token(_)))
    {
        return Err("a date format needs a day, month or year in it (e.g. DD, MMM, YYYY)".into());
    }
    Ok(())
}

/// `2026-10-04` in `pattern`: `YYYY` `YY` year, `MMMM` `MMM` `MM` `M` month, `DD` `D` day,
/// `dddd` `ddd` weekday; anything else (or text in `[brackets]`) prints as it is. A date that isn't
/// `YYYY-MM-DD`, or a pattern that can't be used, gives the date back as it is.
pub fn format_date(iso: &str, pattern: &str) -> String {
    let parts: Vec<&str> = iso.split('-').collect();
    let [y, m, d] = parts.as_slice() else {
        return iso.to_string();
    };
    let (Ok(year), Ok(month @ 1..=12), Ok(day @ 1..=31)) =
        (y.parse::<i64>(), m.parse::<usize>(), d.parse::<u32>())
    else {
        return iso.to_string();
    };
    if y.len() != 4 {
        return iso.to_string();
    }
    let Ok(pieces) = pieces(pattern) else {
        return iso.to_string();
    };
    let weekday = || {
        // Sakamoto's method: 0 = Sunday.
        const T: [i64; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let y = if month < 3 { year - 1 } else { year };
        (y + y / 4 - y / 100 + y / 400 + T[month - 1] + day as i64).rem_euclid(7) as usize
    };
    let mut out = String::new();
    for p in pieces {
        match p {
            Piece::Text(t) => out.push_str(t),
            Piece::Token(t) => out.push_str(&match t {
                "YYYY" => format!("{year:04}"),
                "YY" => format!("{:02}", year.rem_euclid(100)),
                "MMMM" => MONTH_NAMES[month - 1].to_string(),
                "MMM" => MONTH_NAMES[month - 1][..3].to_string(),
                "MM" => format!("{month:02}"),
                "M" => month.to_string(),
                "dddd" => WEEKDAY_NAMES[weekday()].to_string(),
                "ddd" => WEEKDAY_NAMES[weekday()][..3].to_string(),
                "DD" => format!("{day:02}"),
                _ => day.to_string(),
            }),
        }
    }
    out
}

#[derive(Serialize, Debug, Clone)]
pub struct Options {
    /// The transaction table's columns, in order. [`build`] leaves out `balance` unless a
    /// running balance can print, and the labels column when grouped by label.
    pub columns: Vec<Column>,
    /// Group the rows by label (stored under its old name).
    pub group_by_type: bool,
    pub summary: bool,
    /// Set by [`build`]: the `balance` column prints (the account has balances, the rows are the
    /// whole period, in date order, and aren't grouped).
    pub running_balance: bool,
    /// Space kept clear at the top and bottom of every page (e.g. for a letterhead), in mm.
    pub margin_top_mm: u32,
    pub margin_bottom_mm: u32,
    /// Space kept clear at the left and right of every page, in mm.
    pub margin_left_mm: u32,
    pub margin_right_mm: u32,
    /// How dates print ([`format_date`]), e.g. `DD MMM YYYY`.
    pub date_format: String,
    /// One of [`FONTS`]' families.
    pub font: String,
    /// Where the logo goes: one of [`LOGO_POSITIONS`].
    pub logo_position: String,
    /// The transaction table's heading row fill, `#rrggbb`; `None`: no fill.
    pub table_heading_color: Option<String>,
    /// How the title, subtitle and footer look, and the table's text sizes.
    pub text_styles: TextStyles,
    /// Every other row's fill, `#rrggbb`; `None`: no shading.
    pub table_shading_color: Option<String>,
    /// Across the page (`stretch`): keep its proportions (its height follows the width), or fill
    /// the width at the usual logo height.
    pub logo_keep_aspect: bool,
    /// Printed before balances and totals in variables, e.g. `R`. May be empty.
    pub currency_symbol: String,
    /// Which totals print, and their labels ([`build`] fills in the labels' variables).
    pub totals: TotalsOptions,
}

/// The transaction table's totals, and what they're called. Labels may use `{name}` variables.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct TotalsOptions {
    /// A totals row at the end of the transaction table.
    pub table_row: bool,
    pub table_row_label: String,
    /// A subtotal row after each label's rows, when grouped by label.
    pub subtotals: bool,
    pub subtotal_label: String,
    /// The first row of the table when a running balance prints.
    pub opening_row_label: String,
}

impl Default for TotalsOptions {
    fn default() -> Self {
        TotalsOptions {
            table_row: true,
            table_row_label: "Totals".into(),
            subtotals: true,
            subtotal_label: "Subtotal".into(),
            opening_row_label: "Balance brought forward".into(),
        }
    }
}

/// A column of the transaction table: what it shows, and its heading.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Column {
    pub key: ColumnKey,
    pub label: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ColumnKey {
    Date,
    /// The effective date, where it differs from the date.
    EffectiveDate,
    Description,
    /// The row's labels, comma-separated (stored as `type`, its old name).
    #[serde(rename = "type")]
    Labels,
    /// Signed: money in positive, money out negative.
    Amount,
    /// Money out, without its sign.
    Debit,
    /// Money in.
    Credit,
    /// The running balance after the row.
    Balance,
}

/// Every column, with its usual heading and what it shows (for the template editor).
pub const COLUMN_KEYS: [(ColumnKey, &str, &str); 8] = [
    (ColumnKey::Date, "Date", "The transaction date"),
    (
        ColumnKey::EffectiveDate,
        "Effective",
        "The effective date, where it differs from the date",
    ),
    (ColumnKey::Description, "Description", "The description"),
    (
        ColumnKey::Labels,
        "Labels",
        "The row's labels (left out when grouped by label)",
    ),
    (
        ColumnKey::Amount,
        "Amount",
        "Money in positive, money out negative",
    ),
    (
        ColumnKey::Debit,
        "Debit",
        "Money out, without its minus sign",
    ),
    (ColumnKey::Credit, "Credit", "Money in"),
    (
        ColumnKey::Balance,
        "Balance",
        "The balance after each row: only when the bank account has a starting balance and every row in the period is printed",
    ),
];

impl ColumnKey {
    pub fn name(self) -> &'static str {
        match self {
            ColumnKey::Date => "date",
            ColumnKey::EffectiveDate => "effective_date",
            ColumnKey::Description => "description",
            ColumnKey::Labels => "type",
            ColumnKey::Amount => "amount",
            ColumnKey::Debit => "debit",
            ColumnKey::Credit => "credit",
            ColumnKey::Balance => "balance",
        }
    }

    /// Its usual heading.
    pub fn label(self) -> &'static str {
        COLUMN_KEYS
            .iter()
            .find(|(k, _, _)| *k == self)
            .map_or("", |(_, l, _)| l)
    }
}

/// The columns a new template starts with: money out and in apart, and the running balance.
pub fn starter_columns() -> Vec<Column> {
    use ColumnKey::*;
    [
        (Date, "Date"),
        (Description, "Description"),
        (Debit, "Money out"),
        (Credit, "Money in"),
        (Balance, "Balance"),
    ]
    .iter()
    .map(|&(key, label)| Column {
        key,
        label: label.into(),
    })
    .collect()
}

/// Which date decides what's in the period, the balances, and the running balance's order.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum DateBasis {
    /// The transaction date.
    #[default]
    Transaction,
    /// The effective date where a row has one, else the transaction date.
    Effective,
}

impl DateBasis {
    /// `date`, or `effective` where it's set and this is [`DateBasis::Effective`].
    pub fn pick<'a>(self, date: &'a str, effective: Option<&'a str>) -> &'a str {
        match (self, effective) {
            (DateBasis::Effective, Some(e)) => e,
            _ => date,
        }
    }
}

/// A PDF asset drawn behind the pages, full size: which of its pages goes behind the first page
/// of the statement, and which behind the rest (1-based; `None` leaves those pages plain).
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Letterhead {
    /// The asset's name, e.g. `letterhead.pdf`.
    pub file: String,
    pub first: Option<u32>,
    pub later: Option<u32>,
}

impl Letterhead {
    /// A letterhead of `pages` pages (at least one). Its first page goes behind the statement's
    /// first page. On `every_page`, its second page (or the first again if it has only one) goes
    /// behind the rest, the usual "first page and continuation" letterhead.
    pub fn new(file: String, pages: usize, every_page: bool) -> Self {
        Letterhead {
            file,
            first: Some(1),
            later: every_page.then_some(if pages >= 2 { 2 } else { 1 }),
        }
    }
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Totals {
    pub count: usize,
    pub money_in: String,
    pub money_out: String,
    pub net: String,
    /// Money out without its sign (the debit column's total).
    pub debits: String,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct TypeTotal {
    /// The label, or `No label` for rows without one.
    pub name: String,
    pub count: usize,
    pub money_in: String,
    pub money_out: String,
    pub net: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct Group {
    pub name: Option<String>,
    pub rows: Vec<RowData>,
    /// The group's totals, when grouped.
    pub subtotal: Option<Totals>,
}

#[derive(Serialize, Debug, Clone)]
pub struct RowData {
    pub date: String,
    pub effective_date: Option<String>,
    pub description: String,
    /// Its labels, comma-separated; `None` without any.
    pub labels: Option<String>,
    pub amount: String,
    /// Money out, without its sign; or money in.
    pub debit: Option<String>,
    pub credit: Option<String>,
    pub negative: bool,
    /// The balance after this row (with `options.running_balance`).
    pub balance: Option<String>,
    /// Added by hand (a split row, or a Google Sheet row without an id).
    pub hand_added: bool,
}

/// A row to print, as stored.
#[derive(Debug, Clone)]
pub struct Line {
    /// `YYYY-MM-DD`
    pub date: String,
    pub effective_date: Option<String>,
    pub description: String,
    /// Its labels, each once.
    pub labels: Vec<String>,
    pub cents: i64,
    pub hand_added: bool,
}

/// The account's balance at the start and end of the period, in cents. `rows_complete`: the
/// printed rows are exactly the account's rows dated in the period, in date order, so a running
/// balance is true.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerBalances {
    pub opening: i64,
    pub closing: i64,
    pub rows_complete: bool,
}

/// What [`build`] needs besides the rows. Title, subtitle, footer and field values may contain
/// `{name}` variables (see [`crate::vars`]).
#[derive(Debug, Clone)]
pub struct Header {
    /// `YYYY-MM-DD`
    pub generated: String,
    pub title: String,
    pub subtitle: String,
    pub footer: String,
    pub blocks: Vec<FieldBlock>,
    pub organisation: String,
    pub account: AccountInfo,
    pub currency: String,
    /// The statement period, `YYYY-MM-DD`. `None`: the rows' first and last dates.
    pub period: Option<(String, String)>,
    /// Which date the period goes by (the caller works out the balances on the same basis).
    pub date_basis: DateBasis,
    pub selection: Vec<String>,
    pub options: Options,
    pub logo: Option<String>,
    pub letterhead: Option<Letterhead>,
    pub balances: Option<LedgerBalances>,
    /// A Markdown template's text and styles (`None`: a Forms template, laid out from the fields
    /// above).
    pub markdown: Option<MarkdownSource>,
}

/// A Markdown template's text and its styles (see [`crate::markdown`], [`crate::stylesheet`]).
#[derive(Debug, Clone)]
pub struct MarkdownSource {
    pub body: String,
    /// CSS.
    pub stylesheet: String,
}

const NO_LABEL: &str = "No label";
const EVERYTHING: &str = "All transactions in the bank account";

/// The statement for `lines`, in the order given (grouped by label, groups in order of first
/// appearance with `No label` last, when asked; a row with several labels is in each of their
/// groups).
pub fn build(header: Header, lines: &[Line]) -> StatementData {
    let date_format = header.options.date_format.clone();
    let symbol = header.options.currency_symbol.clone();
    let label = |iso: &str| format_date(iso, &date_format);
    let money = |cents: i64| format_money(cents, &symbol);

    let period = header
        .period
        .clone()
        .or_else(|| {
            let basis = header.date_basis;
            let dates = || {
                lines
                    .iter()
                    .map(move |l| basis.pick(&l.date, l.effective_date.as_deref()).to_string())
            };
            dates().min().zip(dates().max())
        })
        .map(|(from, to)| Period {
            from: label(&from),
            to: label(&to),
        });

    let mut types: Vec<(String, Vec<&Line>)> = Vec::new();
    let mut unlabelled: Vec<&Line> = Vec::new();
    for l in lines {
        if l.labels.is_empty() {
            unlabelled.push(l);
        }
        for name in &l.labels {
            match types
                .iter_mut()
                .find(|(n, _)| n.to_lowercase() == name.to_lowercase())
            {
                Some((_, rows)) => rows.push(l),
                None => types.push((name.clone(), vec![l])),
            }
        }
    }
    if !unlabelled.is_empty() {
        types.push((NO_LABEL.to_string(), unlabelled));
    }
    let by_type = types
        .iter()
        .map(|(name, rows)| {
            let t = totals(rows.iter().copied());
            TypeTotal {
                name: name.clone(),
                count: t.count,
                money_in: t.money_in,
                money_out: t.money_out,
                net: t.net,
            }
        })
        .collect();

    let mut options = header.options;
    options.running_balance = options.columns.iter().any(|c| c.key == ColumnKey::Balance)
        && !options.group_by_type
        && header.balances.is_some_and(|b| b.rows_complete);
    let (running_on, grouped) = (options.running_balance, options.group_by_type);
    options.columns.retain(|c| match c.key {
        ColumnKey::Balance => running_on,
        ColumnKey::Labels => !grouped,
        _ => true,
    });
    let mut running = header.balances.map(|b| b.opening).unwrap_or(0);
    let mut row = |l: &Line| {
        running += l.cents;
        RowData {
            date: label(&l.date),
            effective_date: l
                .effective_date
                .as_ref()
                .filter(|e| **e != l.date)
                .map(|e| label(e)),
            description: l.description.trim().to_string(),
            labels: (!l.labels.is_empty()).then(|| l.labels.join(", ")),
            amount: format_cents(l.cents),
            debit: (l.cents < 0).then(|| format_cents(-l.cents)),
            credit: (l.cents >= 0).then(|| format_cents(l.cents)),
            negative: l.cents < 0,
            balance: options.running_balance.then(|| format_cents(running)),
            hand_added: l.hand_added,
        }
    };
    let groups = if options.group_by_type {
        types
            .iter()
            .map(|(name, rows)| Group {
                name: Some(name.clone()),
                rows: rows.iter().map(|l| row(l)).collect(),
                subtotal: Some(totals(rows.iter().copied())),
            })
            .collect()
    } else {
        vec![Group {
            name: None,
            rows: lines.iter().map(row).collect(),
            subtotal: None,
        }]
    };

    let balances = header.balances.map(|b| Balances {
        opening: money(b.opening),
        closing: money(b.closing),
        opening_amount: format_cents(b.opening),
        closing_amount: format_cents(b.closing),
        opening_negative: b.opening < 0,
        closing_negative: b.closing < 0,
    });
    let sums = Sums::of(lines.iter());
    let generated_label = label(&header.generated);

    let vars: HashMap<&str, String> = HashMap::from([
        ("org.name", header.organisation.clone()),
        ("account.name", header.account.name.clone()),
        (
            "account.number",
            header.account.number.clone().unwrap_or_default(),
        ),
        (
            "account.holder",
            header.account.holder.clone().unwrap_or_default(),
        ),
        (
            "account.product",
            header.account.product.clone().unwrap_or_default(),
        ),
        ("currency", header.currency.clone()),
        (
            "period.from",
            period.as_ref().map(|p| p.from.clone()).unwrap_or_default(),
        ),
        (
            "period.to",
            period.as_ref().map(|p| p.to.clone()).unwrap_or_default(),
        ),
        // Empty without a starting balance, so a field with only a balance drops out.
        (
            "balance.opening",
            balances
                .as_ref()
                .map(|b| b.opening.clone())
                .unwrap_or_default(),
        ),
        (
            "balance.closing",
            balances
                .as_ref()
                .map(|b| b.closing.clone())
                .unwrap_or_default(),
        ),
        ("total.in", money(sums.money_in)),
        // Without its minus sign: "Money out R 120.00".
        ("total.out", money(-sums.money_out)),
        ("total.net", money(sums.money_in + sums.money_out)),
        ("count", sums.count.to_string()),
        (
            "selection",
            if header.selection.is_empty() {
                EVERYTHING.to_string()
            } else {
                header.selection.join("; ")
            },
        ),
        ("generated", generated_label.clone()),
    ]);
    // Templates are checked when saved; anything that still doesn't fill in prints as typed.
    let fill = |text: &str| vars::fill(text, &vars).unwrap_or_else(|_| text.to_string());
    options.totals.table_row_label = fill(&options.totals.table_row_label);
    options.totals.subtotal_label = fill(&options.totals.subtotal_label);
    options.totals.opening_row_label = fill(&options.totals.opening_row_label);
    let blocks = header
        .blocks
        .iter()
        .map(|b| FieldBlock {
            caption: fill(&b.caption),
            fields: b
                .fields
                .iter()
                .map(|f| Field {
                    label: fill(&f.label),
                    value: fill(&f.value).trim().to_string(),
                    ..f.clone()
                })
                .filter(|f| !f.value.is_empty())
                .collect(),
            ..b.clone()
        })
        .filter(|b| !b.fields.is_empty())
        .collect();

    // Checked when saved; if it still doesn't print, the mistake prints in its place.
    let markdown = header.markdown.as_ref().map(|m| {
        let ledger = ledger(lines, &types, header.balances, &label);
        match stylesheet::parse(&m.stylesheet) {
            Ok(styles) => markdown::render(&m.body, &styles, &vars, &ledger).unwrap_or_else(|e| {
                markdown::error_body(
                    format!("This template's text has a mistake ({e})."),
                    styles,
                    &vars,
                    &ledger,
                )
            }),
            Err(e) => markdown::error_body(
                format!("This template's styles have a mistake ({e})."),
                stylesheet::builtin(),
                &vars,
                &ledger,
            ),
        }
    });
    let heading_text = options
        .table_heading_color
        .as_deref()
        .and_then(contrast_text)
        .map(str::to_string);
    StatementData {
        provenance: format!(
            "Prepared by {} from imported bank data · {generated_label}",
            header.organisation
        ),
        generated_label,
        generated: header.generated,
        title: fill(&header.title),
        subtitle: fill(&header.subtitle),
        footer: fill(&header.footer),
        blocks,
        organisation: header.organisation,
        account: header.account,
        currency: header.currency,
        period,
        selection: header.selection,
        options,
        logo: header.logo,
        letterhead: header.letterhead,
        totals: totals(lines.iter()),
        balances,
        by_type,
        groups,
        has_hand_added: lines.iter().any(|l| l.hand_added),
        heading_text,
        markdown,
    }
}

/// What a Markdown template's `::: transactions` and `::: summary` tables are filled in from:
/// `lines`, also by label (`types`), with amounts as figures.
fn ledger(
    lines: &[Line],
    types: &[(String, Vec<&Line>)],
    balances: Option<LedgerBalances>,
    label: &dyn Fn(&str) -> String,
) -> markdown::Ledger {
    let running_balance = balances.is_some_and(|b| b.rows_complete);
    let row = |l: &Line, balance: Option<i64>| -> markdown::VarList {
        let effective = l
            .effective_date
            .as_ref()
            .filter(|e| **e != l.date)
            .map(|e| label(e))
            .unwrap_or_default();
        let mut description = l.description.trim().to_string();
        if l.hand_added {
            description.push_str(" *");
        }
        vec![
            ("row.date", label(&l.date)),
            ("row.effective_date", effective),
            ("row.description", description),
            (
                "row.labels",
                if l.labels.is_empty() {
                    "—".into()
                } else {
                    l.labels.join(", ")
                },
            ),
            ("row.amount", format_cents(l.cents)),
            (
                "row.debit",
                if l.cents < 0 {
                    format_cents(-l.cents)
                } else {
                    String::new()
                },
            ),
            (
                "row.credit",
                if l.cents >= 0 {
                    format_cents(l.cents)
                } else {
                    String::new()
                },
            ),
            ("row.balance", balance.map(format_cents).unwrap_or_default()),
        ]
    };
    let sums =
        |prefix: &'static [&'static str; 5], name: &str, rows: &[&Line]| -> markdown::VarList {
            let s = Sums::of(rows.iter().copied());
            vec![
                (prefix[0], name.to_string()),
                (prefix[1], s.count.to_string()),
                (prefix[2], format_cents(s.money_in)),
                (prefix[3], format_cents(-s.money_out)),
                (prefix[4], format_cents(s.money_in + s.money_out)),
            ]
        };
    const GROUP: [&str; 5] = [
        "group.name",
        "group.count",
        "group.in",
        "group.out",
        "group.net",
    ];
    const LABEL: [&str; 5] = [
        "label.name",
        "label.count",
        "label.in",
        "label.out",
        "label.net",
    ];
    let mut running = balances.map_or(0, |b| b.opening);
    let rows = lines
        .iter()
        .map(|l| {
            running += l.cents;
            row(l, running_balance.then_some(running))
        })
        .collect();
    let all = Sums::of(lines.iter());
    let figure = |cents: Option<i64>| cents.map(format_cents).unwrap_or_default();
    markdown::Ledger {
        rows,
        groups: types
            .iter()
            .map(|(name, ls)| {
                (
                    sums(&GROUP, name, ls),
                    ls.iter().map(|l| row(l, None)).collect(),
                )
            })
            .collect(),
        labels: types
            .iter()
            .map(|(name, ls)| sums(&LABEL, name, ls))
            .collect(),
        running_balance,
        hand_added: lines.iter().any(|l| l.hand_added),
        figures: vec![
            ("balance.opening", figure(balances.map(|b| b.opening))),
            ("balance.closing", figure(balances.map(|b| b.closing))),
            ("total.in", format_cents(all.money_in)),
            ("total.out", format_cents(-all.money_out)),
            ("total.net", format_cents(all.money_in + all.money_out)),
        ],
    }
}

struct Sums {
    count: usize,
    money_in: i64,
    money_out: i64,
}

impl Sums {
    fn of<'a>(lines: impl Iterator<Item = &'a Line>) -> Sums {
        let mut s = Sums {
            count: 0,
            money_in: 0,
            money_out: 0,
        };
        for l in lines {
            s.count += 1;
            if l.cents >= 0 {
                s.money_in += l.cents;
            } else {
                s.money_out += l.cents;
            }
        }
        s
    }
}

fn totals<'a>(lines: impl Iterator<Item = &'a Line>) -> Totals {
    let s = Sums::of(lines);
    Totals {
        count: s.count,
        money_in: format_cents(s.money_in),
        money_out: format_cents(s.money_out),
        net: format_cents(s.money_in + s.money_out),
        debits: format_cents(-s.money_out),
    }
}

/// `-123456789` -> `−1,234,567.89` (a real minus sign).
pub fn format_cents(cents: i64) -> String {
    let abs = cents.unsigned_abs();
    let whole = (abs / 100).to_string();
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(c);
    }
    format!(
        "{}{grouped}.{:02}",
        if cents < 0 { "−" } else { "" },
        abs % 100
    )
}

/// `-4095720`, `R` -> `−R 40,957.20`; no symbol is [`format_cents`].
pub fn format_money(cents: i64, symbol: &str) -> String {
    let symbol = symbol.trim();
    if symbol.is_empty() {
        return format_cents(cents);
    }
    format!(
        "{}{symbol} {}",
        if cents < 0 { "−" } else { "" },
        format_cents(cents.abs())
    )
}

/// `2024-03-01` -> `1 Mar 2024` (anything else is returned as is).
pub fn date_label(iso: &str) -> String {
    format_date(iso, DEFAULT_DATE_FORMAT)
}
