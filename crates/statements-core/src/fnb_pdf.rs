//! FNB (First National Bank) PDF statements: the "Transaction History" the bank's online banking prints for
//! one account (`Selected Account: …`), with the columns Date, Description, Service Fee, Amount and Balance.
//!
//! The PDF's text, as `pdf-extract` reads it, has one row per date: `28 Nov 2026 DL*UBER`, a description that
//! may wrap onto further lines, and on its last line the service fee, the amount and the balance after it,
//! set off by two spaces: `485442*6922  26 NOV  4.00  -37.46 DR  76,760.07 CR`. Amounts and balances end in
//! `DR` (money out, or an overdrawn balance) or `CR`. A description that wraps past the bottom of a page goes
//! on at the top of the next page, after the column headings and after its row's amounts; it's put back with
//! its row.
//!
//! Rows are newest first. Each row's amount must take the balance of the row below it (the one before) to its
//! own: a row read wrongly (or missed) fails that check, and the whole statement is refused. The **service
//! fee** isn't part of the amount and doesn't move the balance on its row (the statement checks out without
//! it): FNB charges fees as rows of their own (`#SERVICE FEES`, `#MONTHLY ACCOUNT FEE`), so the column is
//! read but not saved.
//!
//! Rows come out oldest first, as the other formats have them. Descriptions are the PDF's lines joined with
//! one space, runs of spaces made one (`DL*UBER 485442*6922 26 NOV`). Amounts are stored signed, without
//! thousands separators (`-1490.77`, `100000.00`). The account number is the "Selected Account" line.
//!
//! The layout states no version, so it's told apart by its title and FNB's footer; a different layout would
//! most likely fail the checks above rather than be read wrongly.

use anyhow::{Result, bail, ensure};

use crate::statement::{Parsed, Transaction, to_iso_date};

/// The column headings, at the top of the table on every page.
const HEADINGS: &str = "Date Description Service Fee Amount Balance";

/// Whether a PDF's text is this layout.
pub fn matches(text: &str) -> bool {
    text.lines().any(|l| l.trim() == "Transaction History")
        && text.contains("First National Bank")
        && text
            .lines()
            .any(|l| l.trim().starts_with("Selected Account:"))
        && text.lines().any(|l| l.trim() == HEADINGS)
}

/// Lines that aren't rows: the statement's header (before the first row) and the footer and headings
/// on every page.
fn is_page_furniture(line: &str) -> bool {
    const STARTS: &[&str] = &[
        HEADINGS,
        "Printed ",
        "info@fnb.co.za",
        "Address:",
        "Tel:",
        "© ",
        "An Authorised Financial Services",
    ];
    line == "." || STARTS.iter().any(|s| line.starts_with(s))
}

fn month(name: &str) -> Option<u32> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    MONTHS.iter().position(|m| *m == name).map(|i| i as u32 + 1)
}

/// `28 Nov 2026 rest…` -> (`2026-11-28`, `rest…`).
fn row_start(line: &str) -> Option<(String, &str)> {
    let mut parts = line.splitn(4, ' ');
    let (d, m, y, rest) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    if d.len() != 2 || !d.bytes().all(|b| b.is_ascii_digit()) || y.len() != 4 {
        return None;
    }
    let m = month(m)?;
    let date = to_iso_date(&format!("{y}{m:02}{d}")).ok()?;
    Some((date, rest))
}

/// `1,490.77` / `-37.46` in cents, without a sign of its own beyond the minus.
fn cents(s: &str) -> Option<i64> {
    let s = s.replace(',', "");
    let (negative, digits) = match s.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, s.as_str()),
    };
    let (whole, frac) = digits.split_once('.')?;
    if whole.is_empty()
        || frac.len() != 2
        || !(whole.bytes().chain(frac.bytes())).all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let c = whole.parse::<i64>().ok()? * 100 + frac.parse::<i64>().ok()?;
    Some(if negative { -c } else { c })
}

/// An amount or balance with its `DR`/`CR` (`-37.46 DR`, `100,000.00 CR`), in cents: `DR` is negative. A
/// minus sign must agree with `DR`; without either suffix the figure is taken as written.
fn signed(figure: &str, side: Option<&str>) -> Option<i64> {
    let c = cents(figure)?;
    match side {
        Some("DR") => Some(-c.abs()),
        Some("CR") if c >= 0 => Some(c),
        None => Some(c),
        _ => None,
    }
}

/// The words of `text` with where each starts.
fn words(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (c.is_whitespace(), start) {
            (true, Some(s)) => {
                out.push((s, &text[s..i]));
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    out
}

/// A row's last line ends with its service fee, amount and balance:
/// `<description>  4.00  -37.46 DR  76,760.07 CR` -> (description, fee, amount, balance), in cents.
fn split_figures(text: &str) -> Option<(&str, i64, i64, i64)> {
    let mut words = words(text);
    let mut take = |with_side: bool| -> Option<(usize, i64)> {
        let side = match words.last() {
            Some(&(_, s @ ("DR" | "CR"))) if with_side => {
                words.pop();
                Some(s)
            }
            _ => None,
        };
        let (at, figure) = words.pop()?;
        Some((at, signed(figure, side)?))
    };
    let (_, balance) = take(true)?;
    let (_, amount) = take(true)?;
    let (at, fee) = take(false)?;
    Some((text[..at].trim_end(), fee, amount, balance))
}

/// A row as the PDF has it.
struct Row {
    date: String,
    /// Its lines, joined.
    text: String,
    /// The description lines after its figures (a description wrapped onto the next page).
    after: Vec<String>,
}

/// The rows of a statement's text, oldest first.
pub fn parse_text(text: &str) -> Result<Parsed> {
    ensure!(matches(text), "not an FNB Transaction History statement");
    let account_number = text.lines().find_map(|l| {
        let n: String = l
            .trim()
            .strip_prefix("Selected Account:")?
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        (!n.is_empty()).then_some(n)
    });

    let mut rows: Vec<Row> = Vec::new();
    // The last row hasn't reached its figures yet.
    let mut open = false;
    // Column headings since the last row's figures: a new page, where its description may go on.
    let mut new_page = false;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some((date, rest)) = row_start(line) {
            ensure!(!open, "the row before {line:?} has no amount");
            open = split_figures(rest).is_none();
            new_page = false;
            rows.push(Row {
                date,
                text: rest.to_string(),
                after: Vec::new(),
            });
            continue;
        }
        if line == HEADINGS {
            new_page = true;
        }
        if rows.is_empty() || is_page_furniture(line) {
            continue;
        }
        let row = rows.last_mut().expect("checked");
        if open {
            row.text.push(' ');
            row.text.push_str(line);
            open = split_figures(&row.text).is_none();
        } else if new_page {
            row.after.push(line.to_string());
        } else {
            bail!(
                "a line the statement shouldn't have, after the row of {}: {line:?}",
                row.date
            );
        }
    }
    ensure!(!open, "the last row has no amount");
    ensure!(!rows.is_empty(), "no transactions found");

    // Newest first: each row's balance is the next row's plus its amount.
    let mut transactions = Vec::with_capacity(rows.len());
    let mut newer: Option<(i64, &str)> = None; // the row above: its amount and date
    let mut newer_balance: Option<i64> = None;
    for (n, row) in rows.iter().enumerate() {
        let (body, _fee, amount, balance) = split_figures(&row.text).expect("checked above");
        if let (Some((above_amount, above_date)), Some(above_balance)) = (newer, newer_balance) {
            ensure!(
                balance + above_amount == above_balance,
                "row {} ({above_date}, {}) doesn't take the balance from {} to {}: a row may have been read \
                 wrongly or missed",
                n,
                format_cents(above_amount),
                format_cents(balance),
                format_cents(above_balance)
            );
        }
        newer = Some((amount, &row.date));
        newer_balance = Some(balance);
        let description = std::iter::once(body)
            .chain(row.after.iter().map(String::as_str))
            .flat_map(str::split_whitespace)
            .collect::<Vec<_>>()
            .join(" ");
        ensure!(
            !description.is_empty(),
            "row {} ({}) has no description",
            n + 1,
            row.date
        );
        transactions.push(Transaction {
            id: 0,
            occurrence: 0,
            date: row.date.clone(),
            description,
            amount: format_cents(amount),
            currency: "ZAR".into(),
            labels: Vec::new(),
            effective_date: None,
            hand_added: false,
        });
    }
    transactions.reverse();
    Ok(Parsed {
        account_number,
        transactions,
        stated_ids: None,
    })
}

fn format_cents(c: i64) -> String {
    format!(
        "{}{}.{:02}",
        if c < 0 { "-" } else { "" },
        c.abs() / 100,
        c.abs() % 100
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::statement;

    /// A made-up statement in this layout, as `pdf-extract` reads it: newest first, two pages, wrapped
    /// descriptions, one carried over to the next page, money in and out, a service fee.
    const TEXT: &str = "

.

Transaction History
.
Nickname:      Test Business Account
Selected Account:      62000000001
Date:      30 Nov 2026
Available Balance:       1,000.00 CR
Current Balance:       1,040.00 CR
.
Date Description Service Fee Amount Balance
28 Nov 2026 CARD SHOP
123456*7890  26 NOV  4.00  -60.00 DR  1,040.00 CR

20 Nov 2026 RENT  0.00  -2,000.00 DR  1,100.00 CR
13 Nov 2026 CARD SHOP  0.00  -49.96 DR  3,100.00 CR

Printed 2026-11-30, 15:19
info@fnb.co.za
Address: P O Box 1153 Johannesburg 2000
Tel: 0860 11 22 44
 © 2009 First National Bank  a division of FirstRand Bank Limited.  Reg. No. 1929/001225/06.
An Authorised Financial Services and Registered Credit Provider (NCRCP20).

Date Description Service Fee Amount Balance
123456*7890  10 NOV
12 Nov 2026 #MONTHLY ACCOUNT
FEE  0.00  -102.00 DR  3,149.96 CR

10 Nov 2026 CLIENT PAYMENT  0.00  3,251.96 CR  3,251.96 CR

Printed 2026-11-30, 15:19
info@fnb.co.za
Address: P O Box 1153 Johannesburg 2000
Tel: 0860 11 22 44
 © 2009 First National Bank  a division of FirstRand Bank Limited.  Reg. No. 1929/001225/06.
An Authorised Financial Services and Registered Credit Provider (NCRCP20).";

    #[test]
    fn rows_come_out_oldest_first_with_their_whole_description() {
        let p = parse_text(TEXT).unwrap();
        assert_eq!(p.account_number.as_deref(), Some("62000000001"));
        let rows: Vec<(&str, &str, &str)> = p
            .transactions
            .iter()
            .map(|t| (t.date.as_str(), t.amount.as_str(), t.description.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                ("2026-11-10", "3251.96", "CLIENT PAYMENT"),
                ("2026-11-12", "-102.00", "#MONTHLY ACCOUNT FEE"),
                // Its second line is at the top of the next page.
                ("2026-11-13", "-49.96", "CARD SHOP 123456*7890 10 NOV"),
                ("2026-11-20", "-2000.00", "RENT"),
                // The service fee isn't part of the amount.
                ("2026-11-28", "-60.00", "CARD SHOP 123456*7890 26 NOV"),
            ]
        );
    }

    #[test]
    fn a_row_that_breaks_the_running_balance_is_refused() {
        let text = TEXT.replace("-2,000.00 DR", "-2,100.00 DR");
        let err = format!("{:#}", parse_text(&text).unwrap_err());
        assert!(
            err.contains("2026-11-20") && err.contains("balance"),
            "{err}"
        );
    }

    #[test]
    fn a_stray_line_is_refused_not_glued_on() {
        // Not after the column headings of a new page, so not a description carried over.
        let text = TEXT.replace("20 Nov 2026 RENT", "Something else\n20 Nov 2026 RENT");
        let err = format!("{:#}", parse_text(&text).unwrap_err());
        assert!(err.contains("Something else"), "{err}");
    }

    #[test]
    fn figures_must_agree_with_dr_and_cr() {
        assert_eq!(signed("-37.46", Some("DR")), Some(-3746));
        assert_eq!(signed("37.46", Some("DR")), Some(-3746));
        assert_eq!(signed("1,000.00", Some("CR")), Some(100_000));
        assert_eq!(signed("-1.00", Some("CR")), None);
        assert_eq!(
            split_figures("DL*UBER  0.00  -49.96 DR  116,672.68 CR"),
            Some(("DL*UBER", 0, -4996, 11_667_268))
        );
        assert_eq!(split_figures("DL*UBER"), None);
    }

    #[test]
    fn only_this_layout_matches() {
        assert!(matches(TEXT));
        assert!(!matches(
            "Transaction History Statement\nPPB00067436 2026-01"
        ));
        assert!(!matches(
            &TEXT.replace("First National Bank", "Another Bank")
        ));
    }

    /// The real statement, if it's on this machine (`statements/` isn't committed): every row reads, the
    /// balances check out, and it's detected as this format.
    #[test]
    fn the_real_pdf_reads() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../statements/fnb.pdf");
        let Ok(pdf) = std::fs::read(path) else {
            eprintln!("skipped: the real statement isn't here");
            return;
        };
        let s = statement::parse(&pdf[..]).unwrap();
        assert_eq!(s.format, statement::Format::FnbPdf);
        assert_eq!(s.account_number.as_deref(), Some("63231638743"));
        assert_eq!(s.transactions.len(), 27);
        let first = &s.transactions[0];
        assert_eq!(
            (
                first.date.as_str(),
                first.amount.as_str(),
                first.description.as_str()
            ),
            ("2026-10-29", "18547.00", "INVESTECPBTech work")
        );
        let last = s.transactions.last().unwrap();
        assert_eq!(
            (
                last.date.as_str(),
                last.amount.as_str(),
                last.description.as_str()
            ),
            ("2026-11-28", "-37.46", "DL*UBER 485442*6922 26 NOV")
        );
        // The row whose description went on over the page.
        assert!(s.transactions.iter().any(|t| t.date == "2026-11-13"
            && t.amount == "-49.96"
            && t.description == "DL*UBER 485442*6922 10 NOV"));
        // Opening at nothing, the rows add up to the current balance.
        let total: i64 = s
            .transactions
            .iter()
            .map(|t| crate::id::amount_cents(&t.amount).unwrap())
            .sum();
        assert_eq!(total, 7_676_007);
    }
}
