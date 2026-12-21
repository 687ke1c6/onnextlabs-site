//! Shapes parsed transactions into sheet rows, matching the n8n "Enrich csv" output
//! (`id, date, effective_date, month, amount, description, currency, labels`; older tabs, n8n's, call the
//! last one `type`).

use anyhow::{Result, ensure};

use crate::statement::Transaction;

/// A sheet column this app knows how to fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Id,
    Month,
    Date,
    Amount,
    Description,
    Currency,
    /// The row's labels, comma-separated (`labels::join`). Headed `labels`; `type`, n8n's name for it, is read as
    /// this too.
    Labels,
    /// Blank unless the row has one (n8n writes `null`; it's set by hand in the sheet).
    EffectiveDate,
}

impl Column {
    /// Header order used when writing to an empty tab.
    pub const DEFAULT_ORDER: [Column; 8] = [
        Column::Id,
        Column::Date,
        Column::EffectiveDate,
        Column::Month,
        Column::Amount,
        Column::Description,
        Column::Currency,
        Column::Labels,
    ];

    pub fn header(self) -> &'static str {
        match self {
            Column::Id => "id",
            Column::Month => "month",
            Column::Date => "date",
            Column::Amount => "amount",
            Column::Description => "description",
            Column::Currency => "currency",
            Column::Labels => "labels",
            Column::EffectiveDate => "effective_date",
        }
    }

    /// Matches a header cell by exact name, ignoring surrounding whitespace (`type` is [`Column::Labels`]).
    pub(crate) fn from_header(header: &str) -> Option<Column> {
        let header = header.trim();
        if header == "type" {
            return Some(Column::Labels);
        }
        Self::DEFAULT_ORDER
            .into_iter()
            .find(|c| c.header() == header)
    }

    /// The cell value for this column. Amount and description are written exactly as parsed (both are
    /// part of the id).
    pub fn value(self, t: &Transaction) -> String {
        match self {
            Column::Id => t.id.to_string(),
            Column::Month => applied_month(&t.date, t.effective_date.as_deref()),
            Column::Date => t.date.clone(),
            Column::Amount => t.amount.clone(),
            Column::Description => t.description.clone(),
            Column::Currency => t.currency.clone(),
            Column::Labels => crate::labels::join(&t.labels),
            Column::EffectiveDate => t.effective_date.clone().unwrap_or_default(),
        }
    }

    /// The typed cell written to the sheet: `id` and `amount` as numbers, `date` as a date, the rest as text.
    /// Thousands separators (`-5,009.49` in `sb_pdf_csv` statements) are dropped for the number only; the
    /// raw amount, which is part of the id, is unchanged.
    pub fn cell(self, t: &Transaction) -> Cell {
        match self {
            Column::Id => Cell::Integer(t.id),
            Column::Amount => t
                .amount
                .replace(',', "")
                .parse::<f64>()
                .map_or_else(|_| Cell::Text(t.amount.clone()), Cell::Decimal),
            Column::Date => Cell::Date(t.date.clone()),
            Column::EffectiveDate => t
                .effective_date
                .clone()
                .map_or_else(|| Cell::Text(String::new()), Cell::Date),
            other => Cell::Text(other.value(t)),
        }
    }
}

/// A value as written with `valueInputOption=USER_ENTERED` (as if typed into the sheet).
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    /// Sent as a JSON number, so the sheet's locale (e.g. a comma decimal separator) can't misread it.
    Integer(i64),
    Decimal(f64),
    /// `YYYY-MM-DD`, which Sheets turns into a real date in every locale.
    Date(String),
    /// Kept exactly as written: never parsed as a number, date or formula, and spaces are kept.
    Text(String),
}

impl Cell {
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Cell::Integer(n) => serde_json::json!(n),
            Cell::Decimal(n) => serde_json::json!(n),
            Cell::Date(d) => serde_json::json!(d),
            Cell::Text(s) if s.is_empty() => serde_json::json!(""),
            // A leading apostrophe marks text when typed; Sheets doesn't store it.
            Cell::Text(s) => serde_json::json!(format!("'{s}")),
        }
    }
}

/// Where each value goes in a tab: one entry per header cell, `None` for headers this app doesn't fill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    columns: Vec<Option<Column>>,
}

impl Layout {
    /// The layout for an empty tab, where the default header row is written first.
    pub fn default_headers() -> Self {
        Self {
            columns: Column::DEFAULT_ORDER.into_iter().map(Some).collect(),
        }
    }

    /// The layout for a tab's existing header row. An empty header row (or one with only blank cells)
    /// means the tab is empty and gets the default layout. A non-empty header row must contain `id`.
    pub fn from_headers<S: AsRef<str>>(headers: &[S]) -> Result<Self> {
        if headers.iter().all(|h| h.as_ref().trim().is_empty()) {
            return Ok(Self::default_headers());
        }
        let columns: Vec<Option<Column>> = headers
            .iter()
            .map(|h| Column::from_header(h.as_ref()))
            .collect();
        ensure!(
            columns.contains(&Some(Column::Id)),
            "the tab has a header row but no `id` column"
        );
        Ok(Self { columns })
    }

    /// Header cells, in sheet order. Unknown headers come back as empty strings.
    pub fn headers(&self) -> Vec<&'static str> {
        self.columns
            .iter()
            .map(|c| c.map_or("", Column::header))
            .collect()
    }

    /// Index of `column` in the tab, if it has one.
    pub fn index_of(&self, column: Column) -> Option<usize> {
        self.columns.iter().position(|c| *c == Some(column))
    }

    /// Index of the `id` column (always present).
    pub fn id_index(&self) -> usize {
        self.columns
            .iter()
            .position(|c| *c == Some(Column::Id))
            .expect("layout always has an id column")
    }

    /// The header row, as written to an empty tab.
    pub fn header_cells(&self) -> Vec<Cell> {
        self.headers()
            .into_iter()
            .map(|h| Cell::Text(h.to_string()))
            .collect()
    }

    /// One typed sheet row for a transaction, with blanks under headers this app doesn't fill.
    pub fn cells(&self, t: &Transaction) -> Vec<Cell> {
        self.columns
            .iter()
            .map(|c| c.map_or_else(|| Cell::Text(String::new()), |c| c.cell(t)))
            .collect()
    }

    /// One sheet row for a transaction, with blanks under headers this app doesn't fill.
    pub fn row(&self, t: &Transaction) -> Vec<String> {
        self.columns
            .iter()
            .map(|c| c.map_or_else(String::new, |c| c.value(t)))
            .collect()
    }
}

/// The month a row counts towards: its effective date's when it has one, else its date's.
pub fn applied_month(date: &str, effective_date: Option<&str>) -> String {
    month_label(effective_date.unwrap_or(date))
}

/// `YYYY-MM-DD` -> en-US short month and year, e.g. `May 2026` (n8n: `toLocaleDateString('en-US',
/// { month: 'short', year: 'numeric' })`). The date comes from the parser, so it is always well formed.
pub fn month_label(date: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let year = &date[0..4];
    let month: usize = date[5..7].parse().expect("parser produces YYYY-MM-DD");
    format!("{} {year}", MONTHS[month - 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tx() -> Transaction {
        Transaction {
            id: -1575916464,
            occurrence: 0,
            date: "2026-05-30".into(),
            description: "OVERDRAFT SERVICE FEE ".into(),
            amount: "-57.5".into(),
            currency: "ZAR".into(),
            labels: Vec::new(),
            effective_date: None,
            hand_added: false,
        }
    }

    #[test]
    fn typed_cells_for_user_entered() {
        let cells = Layout::default_headers().cells(&tx());
        let json: Vec<serde_json::Value> = cells.iter().map(Cell::to_json).collect();
        assert_eq!(
            serde_json::Value::Array(json),
            serde_json::json!([
                -1575916464,
                "2026-05-30",
                "",
                "'May 2026",
                -57.5,
                "'OVERDRAFT SERVICE FEE ",
                "'ZAR",
                ""
            ])
        );
    }

    #[test]
    fn text_that_looks_like_a_formula_or_number_stays_text() {
        assert_eq!(Cell::Text("=SUM(A1)".into()).to_json(), "'=SUM(A1)");
        assert_eq!(Cell::Text("-12".into()).to_json(), "'-12");
    }

    #[test]
    fn unparseable_amount_falls_back_to_text() {
        let mut t = tx();
        t.amount = "R 12".into();
        assert_eq!(Column::Amount.cell(&t), Cell::Text("R 12".into()));
    }

    #[test]
    fn thousands_separators_still_give_a_number() {
        let mut t = tx();
        t.amount = "-1,234,567.89".into();
        assert_eq!(Column::Amount.cell(&t), Cell::Decimal(-1_234_567.89));
        assert_eq!(Column::Amount.value(&t), "-1,234,567.89");
    }

    #[test]
    fn month_labels() {
        assert_eq!(month_label("2026-05-30"), "May 2026");
        assert_eq!(month_label("2026-01-01"), "Jan 2026");
        assert_eq!(month_label("2025-12-31"), "Dec 2025");
    }

    #[test]
    fn month_follows_the_effective_date_when_there_is_one() {
        let mut t = tx();
        assert_eq!(Column::Month.value(&t), "May 2026");
        t.effective_date = Some("2026-04-30".into());
        assert_eq!(Column::Month.value(&t), "Apr 2026");
    }

    #[test]
    fn default_layout_matches_prod_sheet_order() {
        let layout = Layout::default_headers();
        // The prod sheet's order; its last column is headed `type`, which is read as `labels`.
        assert_eq!(
            layout.headers(),
            [
                "id",
                "date",
                "effective_date",
                "month",
                "amount",
                "description",
                "currency",
                "labels"
            ]
        );
        assert_eq!(Column::from_header(" type "), Some(Column::Labels));
        assert_eq!(Column::from_header("labels"), Some(Column::Labels));
        let mut t = tx();
        t.labels = vec!["RENT".into(), "Utilities".into()];
        assert_eq!(Column::Labels.value(&t), "RENT, Utilities");
        assert_eq!(
            layout.row(&tx()),
            [
                "-1575916464",
                "2026-05-30",
                "",
                "May 2026",
                "-57.5",
                "OVERDRAFT SERVICE FEE ",
                "ZAR",
                ""
            ]
        );
    }

    #[test]
    fn existing_headers_map_by_name_and_blank_unknown_columns() {
        let layout =
            Layout::from_headers(&["date", " id ", "notes", "amount", "description"]).unwrap();
        assert_eq!(layout.id_index(), 1);
        assert_eq!(
            layout.row(&tx()),
            [
                "2026-05-30",
                "-1575916464",
                "",
                "-57.5",
                "OVERDRAFT SERVICE FEE "
            ]
        );
    }

    #[test]
    fn empty_header_row_uses_default_layout() {
        assert_eq!(
            Layout::from_headers::<&str>(&[]).unwrap(),
            Layout::default_headers()
        );
        assert_eq!(
            Layout::from_headers(&["", "  "]).unwrap(),
            Layout::default_headers()
        );
    }

    #[test]
    fn headers_without_id_are_rejected() {
        let err = Layout::from_headers(&["date", "amount"]).unwrap_err();
        assert!(err.to_string().contains("no `id` column"));
    }
}
