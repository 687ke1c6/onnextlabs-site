//! Standard Bank PDF statements for a home loan: the same "Transaction History Statement" layout as `sb_pdf`
//! (footer `PPB00067436 2026-01`), told apart by its product name (`ORDINARY HOME LOAN`). Its rows differ from
//! a current account's:
//!
//! - descriptions carry the bank's transaction code: `DEBIT ORDER - DO - debit order - do`, i.e.
//!   `<detail> [##] - <description, lower-cased>` as in `sb_pdf`, where the description itself is
//!   `debit order - do`. With no detail, the PDF repeats the description in capitals, as here;
//! - balances are what's owed, so negative, and written without thousands separators (`-2866002.20`);
//! - after the last row comes an undated memo, `INTEREST ACCRUED NOT DEBITED - interest accrued not debited`,
//!   with an amount that doesn't change the balance: interest so far this month, which a later
//!   `SYSTEM INTEREST DEBIT` row charges. It isn't a transaction, so it's left out.
//!
//! Descriptions are rebuilt as `sb_pdf` rebuilds them, to read as the CSV export does (home loans export the
//! same CSV as current accounts, `sb_csv`): every row of a real home loan statement got the same id from the
//! PDF as from the CSV.
//!
//! As in `sb_pdf`, every row's amount must take the running balance from the row before to its own, and the
//! memo must leave it where it is: a row read wrongly or missed refuses the whole statement.

use anyhow::{Result, bail, ensure};

use crate::sb_pdf::{
    self, cents, format_cents, is_page_furniture, rebuild, row_start, split_amounts,
};
use crate::statement::{Parsed, Transaction};

/// The undated line after the last row: interest accrued this month, not yet charged.
const ACCRUED_MEMO: &str = "INTEREST ACCRUED NOT DEBITED";

/// A Standard Bank PDF in the `sb_pdf` layout version, for a home loan.
pub fn matches(text: &str) -> bool {
    sb_pdf::kind(text) == sb_pdf::Kind::Current
        && text.lines().any(|l| {
            l.trim()
                .strip_prefix("Product name:")
                .is_some_and(|p| p.to_ascii_uppercase().contains("HOME LOAN"))
        })
}

/// What a line of the statement is part of.
enum Open {
    /// Nothing unfinished.
    None,
    /// A dated row that hasn't reached its amounts yet.
    Row,
    /// The accrued interest memo, likewise.
    Memo,
}

/// The rows of a home loan statement's text.
pub fn parse_text(text: &str) -> Result<Parsed> {
    ensure!(
        matches(text),
        "not a {} {} home loan statement",
        sb_pdf::FORM,
        sb_pdf::VERSION
    );
    let account_number = text.lines().find_map(|l| {
        let n: String = l
            .trim()
            .strip_prefix("Account number:")?
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        (!n.is_empty()).then_some(n)
    });

    // Each row starts with its date; a long description wraps onto the next line(s).
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut memos: Vec<(usize, String)> = Vec::new(); // with the number of rows before it
    let mut open = Open::None;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some((date, rest)) = row_start(line) {
            ensure!(
                matches!(open, Open::None),
                "the line before {line:?} has no amount"
            );
            open = if split_amounts(rest).is_some() {
                Open::None
            } else {
                Open::Row
            };
            rows.push((date, rest.to_string()));
        } else if is_page_furniture(line) {
            continue;
        } else {
            let text = match open {
                Open::Row => &mut rows.last_mut().expect("open only after a row").1,
                Open::Memo => &mut memos.last_mut().expect("open only after a memo").1,
                Open::None if line.starts_with(ACCRUED_MEMO) => {
                    memos.push((rows.len(), String::new()));
                    open = Open::Memo;
                    &mut memos.last_mut().expect("just pushed").1
                }
                Open::None => {
                    bail!("{line:?} isn't part of a transaction: the statement may be read wrongly")
                }
            };
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(line);
            if split_amounts(text).is_some() {
                open = Open::None;
            }
        }
    }
    ensure!(matches!(open, Open::None), "the last line has no amount");
    ensure!(!rows.is_empty(), "no transactions found");

    let mut transactions = Vec::with_capacity(rows.len());
    let mut balances = Vec::with_capacity(rows.len());
    let mut balance: Option<i64> = None;
    for (n, (date, text)) in rows.iter().enumerate() {
        let row = n + 1;
        let (body, amount, after) = split_amounts(text).expect("checked above");
        let (amount_cents, after_cents) = (
            cents(amount).expect("checked"),
            cents(after).expect("checked"),
        );
        if let Some(before) = balance {
            ensure!(
                before + amount_cents == after_cents,
                "row {row} ({date}, {amount}) doesn't take the balance from {} to {after}: a row may have been \
                 read wrongly or missed",
                format_cents(before)
            );
        }
        balance = Some(after_cents);
        balances.push(after_cents);
        let description = rebuild(body, amount_cents < 0);
        transactions.push(Transaction {
            id: 0,
            occurrence: 0,
            date: date.clone(),
            description,
            amount: amount.trim_start_matches('+').replace(',', ""),
            currency: "ZAR".into(),
            labels: Vec::new(),
            effective_date: None,
            hand_added: false,
        });
    }
    // A memo doesn't move the balance; if it did, it's a transaction this parser doesn't understand.
    for (before, text) in &memos {
        let (_, _, after) = split_amounts(text).expect("checked above");
        let after = cents(after).expect("checked");
        if let Some(&balance) = before.checked_sub(1).and_then(|i| balances.get(i)) {
            ensure!(
                after == balance,
                "{text:?} changes the balance from {} to {}, so it isn't the memo it looks like",
                format_cents(balance),
                format_cents(after)
            );
        }
    }
    Ok(Parsed {
        account_number,
        transactions,
        stated_ids: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::statement::{self, Format};

    /// A made-up home loan statement: two pages, a wrapped row, the memo wrapped at the end.
    const TEXT: &str = "
Customer Care: 0860 123 000
Website: www.standardbank.co.za
02 December 2026

Transaction History Statement

Account holder: MR. A TEST

Account number: 12 345 678 9

Product name: ORDINARY HOME LOAN

Transaction date range: 05 Jun 2026 - 02 Dec 2026

Available balance: R 100,000.00

Date Description In (R) Out (R) Bank fees (R) Balance (R)

# These fees are zero rated
## These fees include VAT at the applicable prevailing rate in accordance with the VAT Act
Please verify all transactions reflected on this statement and notify discrepancies to the Bank as soon as possible

PPB00067436 2026-01 The Standard Bank of South Africa Limited (Reg. No. 1962/000738/06) An authorised financial services and registered credit provider (NCRCP15)..  Page 1 of 2

27 Jun 2026 DEBIT ORDER - DO - debit order - do +10,000.00 -1000000.00

30 Jun 2026 SYSTEM INTEREST DEBIT - ID - system interest debit - id -8,000.50 -1008000.50

01 Jul 2026 ADMINISTRATION FEE HL - SC - administration fee hl - sc
-69.00 -1008069.50

Customer Care: 0860 123 000
Website: www.standardbank.co.za
02 December 2026

Transaction History Statement

PPB00067436 2026-01 The Standard Bank of South Africa Limited (Reg. No. 1962/000738/06) An authorised financial services and registered credit provider (NCRCP15)..  Page 2 of 2

02 Jul 2026 AUTOBANK TRANSFER - AC - autobank transfer - ac +200,000.00 -808069.50

28 Aug 2026 TRANSFER CREDIT - transfer credit -150,000.00 -958069.50

INTEREST ACCRUED NOT DEBITED - interest accrued not
debited -527.00 -958069.50
";

    #[test]
    fn rows_are_read_and_the_memo_left_out() {
        let p = parse_text(TEXT).unwrap();
        assert_eq!(p.account_number.as_deref(), Some("123456789"));
        let rows: Vec<(&str, &str, &str)> = p
            .transactions
            .iter()
            .map(|t| (t.date.as_str(), t.amount.as_str(), t.description.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                ("2026-06-27", "10000.00", "DEBIT ORDER - DO "),
                ("2026-06-30", "-8000.50", "SYSTEM INTEREST DEBIT - ID "),
                ("2026-07-01", "-69.00", "ADMINISTRATION FEE HL - SC "),
                ("2026-07-02", "200000.00", "AUTOBANK TRANSFER - AC "),
                ("2026-08-28", "-150000.00", "TRANSFER CREDIT "),
            ]
        );
    }

    #[test]
    fn a_detail_is_kept_after_the_description() {
        let text = TEXT.replace(
            "AUTOBANK TRANSFER - AC - autobank",
            "SAVINGS 1234 - autobank",
        );
        let p = parse_text(&text).unwrap();
        assert_eq!(
            p.transactions[3].description,
            "AUTOBANK TRANSFER - AC SAVINGS 1234"
        );
    }

    #[test]
    fn a_row_that_breaks_the_running_balance_is_refused() {
        let text = TEXT.replace("-69.00 -1008069.50", "-68.00 -1008069.50");
        let err = format!("{:#}", parse_text(&text).unwrap_err());
        assert!(err.contains("row 3") && err.contains("balance"), "{err}");
    }

    #[test]
    fn a_memo_that_moves_the_balance_is_refused() {
        let text = TEXT.replace("debited -527.00 -958069.50", "debited -527.00 -958596.50");
        let err = format!("{:#}", parse_text(&text).unwrap_err());
        assert!(err.contains("isn't the memo"), "{err}");
    }

    #[test]
    fn any_description_reads() {
        let text = TEXT.replace(
            "TRANSFER CREDIT - transfer credit",
            "READVANCE - RA - readvance - ra",
        );
        assert_eq!(
            parse_text(&text).unwrap().transactions[4].description,
            "READVANCE - RA "
        );
    }

    #[test]
    fn stray_lines_are_refused() {
        let text = TEXT.replace("INTEREST ACCRUED NOT DEBITED", "SOMETHING ELSE");
        let err = format!("{:#}", parse_text(&text).unwrap_err());
        assert!(err.contains("isn't part of a transaction"), "{err}");
    }

    #[test]
    fn only_home_loans_match() {
        assert!(matches(TEXT));
        assert!(!matches(
            &TEXT.replace("ORDINARY HOME LOAN", "MYMO CURRENT ACCOUNT")
        ));
        assert!(!matches(&TEXT.replace("2026-01", "2027-03")));
    }

    /// The real statement, if it's on this machine (`statements/` isn't committed).
    #[test]
    fn the_real_pdf_reads() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../statements/statement-53-677-147-2 (1).pdf"
        );
        let Ok(pdf) = std::fs::read(path) else {
            eprintln!("skipped: the real statement isn't here");
            return;
        };
        let s = statement::parse(&pdf[..]).unwrap();
        assert_eq!(s.format, Format::SbHomeLoanPdf2026_01);
        assert_eq!(s.account_number.as_deref(), Some("536771472"));
        assert_eq!(s.transactions.len(), 26);
    }
}
