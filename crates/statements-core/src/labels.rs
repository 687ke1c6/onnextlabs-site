//! Label rules: add labels to rows from the description (and optionally the amount), like the n8n
//! "Add SB Catagories (type)" node did with one type. Every rule that matches a row adds its label;
//! rules never take a label away, so labels a row already has (from the file, an earlier save or a
//! person) stay. The rules belong to the caller (the portal keeps them per bank account); build each
//! with [`LabelRule::new`], which validates it.

use anyhow::{Result, ensure};

use crate::statement::{Format, Statement, Transaction};

/// Separates labels where they share one piece of text (a Google Sheet cell), so label names can't
/// contain it.
pub const SEPARATOR: char = ',';

/// A row's labels as one piece of text: `RENT, UTILITIES`.
pub fn join(labels: &[String]) -> String {
    labels.join(", ")
}

/// Labels written as one piece of text ([`join`]'s, or typed into a sheet): split on commas, trimmed,
/// with blanks and repeats (ignoring case) left out.
pub fn split(text: &str) -> Vec<String> {
    let mut labels = Vec::new();
    for label in text
        .split(SEPARATOR)
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        add(&mut labels, label);
    }
    labels
}

/// Whether two label names are the same label (names ignore case).
pub fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Adds `label` unless `labels` already has it (ignoring case); whether it was added.
pub fn add(labels: &mut Vec<String>, label: &str) -> bool {
    if labels.iter().any(|l| same(l, label)) {
        return false;
    }
    labels.push(label.to_string());
    true
}

#[derive(Debug, Clone, PartialEq)]
pub struct LabelRule {
    /// The label it adds.
    pub label: String,
    /// Matches when the description contains any of these (case-insensitive). Stored upper-cased.
    pub contains: Vec<String>,
    /// Amount must be >= this.
    pub min_amount: Option<f64>,
    /// Amount must be < this.
    pub max_amount: Option<f64>,
    /// Only for these statement formats (empty: any).
    pub formats: Vec<Format>,
}

impl LabelRule {
    /// A checked rule. Surrounding whitespace is trimmed from `label`; `contains` is kept as given apart from
    /// upper-casing (leading and trailing spaces in a needle are meaningful).
    pub fn new(
        label: &str,
        contains: &[String],
        min_amount: Option<f64>,
        max_amount: Option<f64>,
        formats: Vec<Format>,
    ) -> Result<Self> {
        let label = label.trim().to_string();
        ensure!(!label.is_empty(), "the label is empty");
        ensure!(!label.contains(SEPARATOR), "a label can't contain a comma");
        ensure!(!contains.is_empty(), "give at least one text to look for");
        // An empty needle would match every description.
        ensure!(
            contains.iter().all(|c| !c.is_empty()),
            "a text to look for is empty"
        );
        for amount in [min_amount, max_amount].into_iter().flatten() {
            ensure!(amount.is_finite(), "amounts must be numbers");
        }
        if let (Some(min), Some(max)) = (min_amount, max_amount) {
            ensure!(min < max, "the minimum amount must be below the maximum");
        }
        Ok(LabelRule {
            label,
            contains: contains.iter().map(|c| c.to_uppercase()).collect(),
            min_amount,
            max_amount,
            formats,
        })
    }

    /// Whether this rule labels `t`, a transaction from a statement in `format`.
    pub fn matches(&self, t: &Transaction, format: Format) -> bool {
        if !self.formats.is_empty() && !self.formats.contains(&format) {
            return false;
        }
        // n8n: `description.toUpperCase().includes(needle)`.
        let description = t.description.to_uppercase();
        if !self
            .contains
            .iter()
            .any(|needle| description.contains(needle.as_str()))
        {
            return false;
        }
        if self.min_amount.is_none() && self.max_amount.is_none() {
            return true;
        }
        // n8n: `parseFloat(amount.replace(/,/g, ""))`; an unreadable amount fails any amount condition.
        let Ok(amount) = t.amount.replace(',', "").trim().parse::<f64>() else {
            return false;
        };
        self.min_amount.is_none_or(|min| amount >= min)
            && self.max_amount.is_none_or(|max| amount < max)
    }
}

/// The labels the rules give `t` (a transaction from a statement in `format`), in rule order, each once.
pub fn rule_labels(rules: &[LabelRule], t: &Transaction, format: Format) -> Vec<String> {
    let mut labels = Vec::new();
    for rule in rules.iter().filter(|r| r.matches(t, format)) {
        add(&mut labels, &rule.label);
    }
    labels
}

/// Adds to each transaction the label of every rule that matches it, after any labels it already has (a
/// file's own, `googlesheet_csv`'s). Returns how many transactions have at least one label.
pub fn label(rules: &[LabelRule], statement: &mut Statement) -> usize {
    let format = statement.format;
    let mut labelled = 0;
    for t in &mut statement.transactions {
        for l in rule_labels(rules, t, format) {
            add(&mut t.labels, &l);
        }
        labelled += usize::from(!t.labels.is_empty());
    }
    labelled
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(label: &str, contains: &[&str]) -> LabelRule {
        LabelRule {
            label: label.into(),
            contains: contains.iter().map(|s| s.to_uppercase()).collect(),
            min_amount: None,
            max_amount: None,
            formats: vec![],
        }
    }

    fn statement(rows: &[(&str, &str)]) -> Statement {
        Statement {
            format: Format::SbCsv,
            account_number: None,
            id_check: None,
            transactions: rows
                .iter()
                .map(|(description, amount)| Transaction {
                    id: 0,
                    occurrence: 0,
                    date: "2027-01-01".into(),
                    description: (*description).into(),
                    amount: (*amount).into(),
                    currency: "ZAR".into(),
                    labels: vec![],
                    effective_date: None,
                    hand_added: false,
                })
                .collect(),
        }
    }

    fn labels(s: &Statement) -> Vec<Vec<&str>> {
        s.transactions
            .iter()
            .map(|t| t.labels.iter().map(String::as_str).collect())
            .collect()
    }

    #[test]
    fn every_matching_rule_adds_its_label_case_insensitively() {
        let rules = [
            rule("BOND", &["home loan"]),
            rule("FEES", &["FEE"]),
            rule("LOAN", &["LOAN"]),
            rule("bond", &["DEBIT"]), // the same label again: added once
        ];
        let mut s = statement(&[
            ("HOME LOAN DEBIT", "-1"),
            ("monthly fee ", "-1"),
            ("COFFEE SHOP", "-1"), // n8n's plain substring match: FEE is in COFFEE
            ("SALARY", "1"),
        ]);
        assert_eq!(label(&rules, &mut s), 3);
        assert_eq!(
            labels(&s),
            [vec!["BOND", "LOAN"], vec!["FEES"], vec!["FEES"], vec![]]
        );
    }

    #[test]
    fn amount_bounds_are_min_inclusive_max_exclusive() {
        let mut rent = rule("RENT", &["TENANT"]);
        rent.min_amount = Some(38_000.0);
        let mut utilities = rule("UTILITIES", &["TENANT"]);
        utilities.max_amount = Some(10_000.0);
        let mut s = statement(&[
            ("TENANT", "38000"),
            ("TENANT", "37999.99"),
            ("TENANT", "9999.99"),
            ("TENANT", "10000"),
            ("TENANT", "40,000.00"),
            ("TENANT", "n/a"),
        ]);
        label(&[rent, utilities], &mut s);
        assert_eq!(
            labels(&s),
            [
                vec!["RENT"],
                vec![],
                vec!["UTILITIES"],
                vec![],
                vec!["RENT"],
                vec![]
            ]
        );
    }

    #[test]
    fn labels_from_the_file_are_kept_and_rules_add_to_them() {
        let mut s = statement(&[("RENT", "1"), ("RENT", "2")]);
        s.transactions[0].labels = vec!["SPLIT".into(), "rent".into()];
        assert_eq!(label(&[rule("RENT", &["RENT"])], &mut s), 2);
        assert_eq!(labels(&s), [vec!["SPLIT", "rent"], vec!["RENT"]]);
    }

    #[test]
    fn rules_can_be_limited_to_formats() {
        let mut s = statement(&[("X", "1")]);
        let mut sb_only = rule("SB", &["X"]);
        sb_only.formats = vec![Format::SbCsv];
        let mut other = rule("OTHER", &["X"]);
        other.formats = vec![Format::FnbPdf];
        label(&[sb_only, other], &mut s);
        assert_eq!(labels(&s), [vec!["SB"]]);
    }

    #[test]
    fn labels_join_and_split_as_one_text() {
        let l = vec!["RENT".to_string(), "Utilities".to_string()];
        assert_eq!(join(&l), "RENT, Utilities");
        assert_eq!(split("RENT, Utilities"), l);
        assert_eq!(split(" RENT,,rent , Utilities ,"), l);
        assert!(split("  ").is_empty());
    }

    #[test]
    fn new_trims_the_label_and_upper_cases_needles() {
        let r = LabelRule::new(" RENT ", &["tenant ".into()], Some(1.0), None, vec![]).unwrap();
        assert_eq!(r.label, "RENT");
        assert_eq!(r.contains, ["TENANT "]);
    }

    #[test]
    fn rejects_bad_rules() {
        let bad = |label: &str, contains: &[&str], min: Option<f64>, max: Option<f64>| {
            let contains: Vec<String> = contains.iter().map(|c| c.to_string()).collect();
            LabelRule::new(label, &contains, min, max, vec![])
                .unwrap_err()
                .to_string()
        };
        assert!(bad("X", &[], None, None).contains("at least one"));
        assert!(bad("X", &[""], None, None).contains("is empty"));
        assert!(bad(" ", &["A"], None, None).contains("label is empty"));
        assert!(bad("A, B", &["A"], None, None).contains("comma"));
        assert!(bad("X", &["A"], Some(5.0), Some(5.0)).contains("below the maximum"));
        assert!(bad("X", &["A"], Some(f64::NAN), None).contains("numbers"));
    }
}
