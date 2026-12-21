use super::*;

fn line(date: &str, description: &str, label: Option<&str>, cents: i64) -> Line {
    Line {
        date: date.into(),
        effective_date: None,
        description: description.into(),
        labels: label.map(|l| vec![l.into()]).unwrap_or_default(),
        cents,
        hand_added: false,
    }
}

/// The header fields the old standard layout started with.
fn plain_fields() -> Vec<Field> {
    [
        ("Organisation", "{org.name}"),
        ("Account", "{account.name}"),
        ("Account number", "{account.number}"),
        ("Period", "{period.from} to {period.to}"),
        ("Selection", "{selection}"),
        ("Currency", "{currency}"),
        ("Generated", "{generated}"),
    ]
    .iter()
    .map(|(label, value)| Field::new(label, value))
    .collect()
}

/// Columns with the signed amount and the labels.
fn plain_columns() -> Vec<Column> {
    use ColumnKey::*;
    [Date, EffectiveDate, Description, Labels, Amount]
        .into_iter()
        .map(|key| Column {
            key,
            label: key.label().into(),
        })
        .collect()
}

fn header(group_by_type: bool) -> Header {
    Header {
        generated: "2026-11-22".into(),
        title: "Statement".into(),
        subtitle: "Tax year 2024/25".into(),
        footer: "Prepared for SARS".into(),
        blocks: vec![FieldBlock {
            fields: plain_fields(),
            ..FieldBlock::default()
        }],
        organisation: "Acme Holdings".into(),
        account: AccountInfo {
            name: "House Account".into(),
            number: Some("123456789".into()),
            holder: Some("Mr J Smith".into()),
            product: None,
        },
        currency: "ZAR".into(),
        period: None,
        date_basis: DateBasis::Transaction,
        selection: vec!["Tax year: 2024/25".into()],
        options: Options {
            columns: plain_columns(),
            group_by_type,
            summary: true,
            running_balance: false,
            margin_top_mm: 18,
            margin_bottom_mm: 22,
            margin_left_mm: 18,
            margin_right_mm: 18,
            date_format: DEFAULT_DATE_FORMAT.into(),
            font: DEFAULT_FONT.into(),
            logo_position: DEFAULT_LOGO_POSITION.into(),
            logo_keep_aspect: true,
            table_heading_color: None,
            text_styles: TextStyles::default(),
            table_shading_color: None,
            currency_symbol: String::new(),
            totals: TotalsOptions::default(),
        },
        logo: None,
        letterhead: None,
        balances: None,
        markdown: None,
    }
}

/// A new template's header: padded dates, `R`, a stated period and balances.
fn bank_header(rows_complete: bool) -> Header {
    let mut h = header(false);
    h.blocks = starter_blocks();
    h.title = "{account.product}".into();
    h.account.product = Some("Current Account".into());
    h.period = Some(("2024-02-01".into(), "2024-07-31".into()));
    h.options.date_format = "DD MMM YYYY".into();
    h.options.currency_symbol = "R".into();
    h.options.columns = starter_columns();
    h.options.table_heading_color = Some("#1f3b57".into());
    h.options.text_styles = starter_text_styles();
    h.options.table_shading_color = Some("#f5f5f5".into());
    h.options.margin_left_mm = 16;
    h.options.margin_right_mm = 16;
    h.balances = Some(LedgerBalances {
        opening: 1_000_000,
        closing: 1_000_000 - 1_682_388,
        rows_complete,
    });
    h
}

/// The rows in date order (as the server prints them with a running balance).
fn lines_by_date() -> Vec<Line> {
    let mut rows = lines();
    rows.sort_by(|a, b| a.date.cmp(&b.date));
    rows
}

/// Real-looking rows, including the awkward bits: an effective date, a split pair (hand-added),
/// no type, a long description, markup-like text, and non-ASCII.
pub(crate) fn lines() -> Vec<Line> {
    let mut bond = line(
        "2024-03-01",
        "STD BANK BOND REPAYMENT SBSA HOMEL 536771472 240301",
        Some("BOND REPAYMENT"),
        -4_262_208,
    );
    bond.effective_date = Some("2024-02-29".into());
    let mut split_out = line("2024-06-02", "(Split) TENANT RENT", Some("RENT"), -472_616);
    split_out.hand_added = true;
    let mut split_in = line("2024-06-02", "TENANT RENT", Some("UTILITIES"), 472_616);
    split_in.hand_added = true;
    let mut rows = vec![
        bond,
        line(
            "2024-06-01",
            "REAL TIME TRANSFER FROM 29STMICHAELS 10011835146",
            Some("RENT"),
            3_800_000,
        ),
        split_out,
        split_in,
        line(
            "2024-06-03",
            "MONTHLY MANAGEMENT FEE ##",
            Some("FEES"),
            -695,
        ),
        line(
            "2024-06-04",
            "Café ☕ #notmarkup *not bold* $x$ <tag> @ref",
            None,
            -12_345,
        ),
    ];
    for i in 0..120 {
        rows.push(line(
            "2024-07-01",
            &format!("DEBIT CARD PURCHASE {i}"),
            Some("EXP"),
            -10_000 - i,
        ));
    }
    rows
}

#[test]
fn totals_and_groups() {
    let d = build(header(true), &lines());
    assert_eq!(
        d.totals,
        Totals {
            count: 126,
            money_in: "42,726.16".into(),
            money_out: "−59,550.04".into(),
            net: "−16,823.88".into(),
            debits: "59,550.04".into(),
        }
    );
    let names: Vec<&str> = d.by_type.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "BOND REPAYMENT",
            "RENT",
            "UTILITIES",
            "FEES",
            "EXP",
            "No label"
        ]
    );
    assert_eq!(d.groups.len(), 6);
    assert_eq!(d.groups[1].subtotal.as_ref().unwrap().net, "33,273.84");

    // A row with two labels counts, and prints, under each; the grand total counts it once.
    let mut two = lines();
    two[0].labels = vec!["BOND REPAYMENT".into(), "Home".into()];
    let d = build(header(true), &two);
    assert_eq!(d.totals.count, 126);
    let home = d.by_type.iter().find(|t| t.name == "Home").unwrap();
    let bond = d
        .by_type
        .iter()
        .find(|t| t.name == "BOND REPAYMENT")
        .unwrap();
    assert_eq!((home.count, home.net.as_str()), (1, bond.net.as_str()));
    assert_eq!(d.groups.iter().map(|g| g.rows.len()).sum::<usize>(), 127);
    assert_eq!(
        d.groups[0].rows[0].labels.as_deref(),
        Some("BOND REPAYMENT, Home")
    );
    let p = d.period.unwrap();
    // By transaction date, not the effective date (29 Feb).
    assert_eq!(
        (p.from.as_str(), p.to.as_str()),
        ("1 Mar 2024", "1 Jul 2024")
    );
    // The effective date is shown only when it differs.
    assert_eq!(
        d.groups[0].rows[0].effective_date.as_deref(),
        Some("29 Feb 2024")
    );
    assert!(d.has_hand_added);
}

#[test]
fn formats() {
    assert_eq!(format_cents(0), "0.00");
    assert_eq!(format_cents(-5), "−0.05");
    assert_eq!(format_cents(123_456_789), "1,234,567.89");
    assert_eq!(format_cents(100_000), "1,000.00");
    assert_eq!(date_label("2024-03-01"), "1 Mar 2024");
    assert_eq!(date_label("nope"), "nope");
}

#[test]
fn renders_grouped_and_not_with_balances_and_without() {
    for grouped in [false, true] {
        let pdf = render(DEFAULT_TEMPLATE, &build(header(grouped), &lines()), vec![]).unwrap();
        assert!(pdf.starts_with(b"%PDF-"), "not a PDF");
        assert!(pdf.len() > 10_000);
    }
    // With balances, with a running balance and without.
    for complete in [true, false] {
        let pdf = render(
            DEFAULT_TEMPLATE,
            &build(bank_header(complete), &lines_by_date()),
            vec![],
        )
        .unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
    }
}

#[test]
fn blocks_without_rows_are_left_out() {
    // The details block's values all come out empty: it goes, and the summary still prints.
    let mut h = bank_header(true);
    for f in &mut h.blocks[0].fields {
        f.value = "{account.product}".into();
    }
    h.account.product = None;
    let data = build(h, &lines_by_date());
    assert_eq!(data.blocks.len(), 1);
    assert_eq!(data.blocks[0].caption, "Summary");
    let pdf = render(DEFAULT_TEMPLATE, &data, vec![]).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
}

#[test]
fn renders_with_no_rows_and_no_options() {
    let mut h = header(false);
    h.options = Options {
        columns: vec![Column {
            key: ColumnKey::Amount,
            label: "Only the amount".into(),
        }],
        group_by_type: false,
        summary: false,
        running_balance: true,
        margin_top_mm: 10,
        margin_bottom_mm: 10,
        margin_left_mm: 10,
        margin_right_mm: 10,
        date_format: DEFAULT_DATE_FORMAT.into(),
        font: DEFAULT_FONT.into(),
        logo_position: DEFAULT_LOGO_POSITION.into(),
        logo_keep_aspect: true,
        table_heading_color: None,
        text_styles: TextStyles::default(),
        table_shading_color: None,
        currency_symbol: String::new(),
        totals: TotalsOptions {
            table_row: false,
            ..TotalsOptions::default()
        },
    };
    // No title or subtitle either (a letterhead can say what the document is).
    h.title = String::new();
    h.subtitle = String::new();
    h.blocks.clear();
    h.account.number = None;
    h.selection.clear();
    let data = build(h, &[]);
    // No balances, so no running balance; no rows, so no period.
    assert!(!data.options.running_balance);
    assert!(data.period.is_none());
    let pdf = render(DEFAULT_TEMPLATE, &data, vec![]).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
}

#[test]
fn fields_fill_in_and_empty_ones_are_left_out() {
    let d = build(header(false), &lines());
    let labels: Vec<&str> = d.blocks[0]
        .fields
        .iter()
        .map(|f| f.label.as_str())
        .collect();
    assert_eq!(
        labels,
        [
            "Organisation",
            "Account",
            "Account number",
            "Period",
            "Selection",
            "Currency",
            "Generated"
        ]
    );
    assert_eq!(d.blocks[0].fields[3].value, "1 Mar 2024 to 1 Jul 2024");

    let mut h = header(false);
    h.account.number = None;
    h.selection.clear();
    h.title = "{{Draft}} for {account.holder}".into();
    let d = build(h, &[]);
    assert!(
        !d.blocks[0]
            .fields
            .iter()
            .any(|f| f.label == "Account number")
    );
    assert_eq!(
        d.blocks[0]
            .fields
            .iter()
            .find(|f| f.label == "Selection")
            .unwrap()
            .value,
        "All transactions in the bank account"
    );
    assert_eq!(d.title, "{Draft} for Mr J Smith");
    assert!(
        d.provenance
            .starts_with("Prepared by Acme Holdings from imported bank data")
    );
}

#[test]
fn balances_formats_and_running_balance() {
    let d = build(bank_header(true), &lines_by_date());
    assert_eq!(d.title, "Current Account");
    let value = |label: &str| {
        d.blocks[0]
            .fields
            .iter()
            .find(|f| f.label == label)
            .unwrap()
            .value
            .clone()
    };
    assert_eq!(value("Transaction date range"), "01 Feb 2024 - 31 Jul 2024");
    assert_eq!(value("Opening balance"), "R 10,000.00");
    assert_eq!(value("Available balance"), "−R 6,823.88");
    assert!(d.options.running_balance);
    // The last running balance is the closing balance.
    let last = d.groups[0].rows.last().unwrap();
    assert_eq!(last.balance.as_deref(), Some("−6,823.88"));
    assert_eq!(d.balances.as_ref().unwrap().closing_amount, "−6,823.88");

    // Not every row in the period: no running balance, but the balances still print.
    let d = build(bank_header(false), &lines_by_date()[1..]);
    assert!(!d.options.running_balance);
    assert!(d.groups[0].rows.iter().all(|r| r.balance.is_none()));
    assert_eq!(d.balances.unwrap().opening, "R 10,000.00");

    // Grouped rows aren't in date order: no running balance either (and no balance column).
    let mut h = bank_header(true);
    h.options.group_by_type = true;
    let d = build(h, &lines_by_date());
    assert!(!d.options.running_balance);
    assert!(
        !d.options
            .columns
            .iter()
            .any(|c| c.key == ColumnKey::Balance)
    );

    // Debit and credit split the amount; debits print without their sign.
    let d = build(bank_header(true), &lines_by_date());
    let bond = &d.groups[0].rows[0];
    assert_eq!(
        (bond.debit.as_deref(), bond.credit.as_deref()),
        (Some("42,622.08"), None)
    );
    let rent = &d.groups[0].rows[1];
    assert_eq!(
        (rent.debit.as_deref(), rent.credit.as_deref()),
        (None, Some("38,000.00"))
    );
    assert_eq!(d.totals.debits, "59,550.04");

    assert_eq!(format_money(-4_095_720, "R"), "−R 40,957.20");
    assert_eq!(format_money(5, " "), "0.05");
    assert_eq!(format_date("2026-10-04", "DD MMM YYYY"), "04 Oct 2026");
}

#[test]
fn columns_are_dropped_when_they_cannot_print() {
    let mut h = header(true);
    h.options.columns.push(Column {
        key: ColumnKey::Balance,
        label: "Saldo".into(),
    });
    let d = build(h, &lines());
    let keys: Vec<ColumnKey> = d.options.columns.iter().map(|c| c.key).collect();
    // Grouped: no type column; no balances: no balance column.
    use ColumnKey::*;
    assert_eq!(keys, [Date, EffectiveDate, Description, Amount]);
    // Any set of columns renders, grouped or not.
    let mut h = bank_header(true);
    h.options.columns = COLUMN_KEYS
        .iter()
        .map(|&(key, label, _)| Column {
            key,
            label: label.into(),
        })
        .collect();
    for grouped in [false, true] {
        let mut h = h.clone();
        h.options.group_by_type = grouped;
        assert!(render(DEFAULT_TEMPLATE, &build(h, &lines_by_date()), vec![]).is_ok());
    }
}

#[test]
fn the_period_can_go_by_effective_date() {
    let mut h = header(false);
    h.date_basis = DateBasis::Effective;
    let p = build(h, &lines()).period.unwrap();
    assert_eq!(
        (p.from.as_str(), p.to.as_str()),
        ("29 Feb 2024", "1 Jul 2024")
    );
    assert_eq!(
        DateBasis::Effective.pick("2024-03-01", Some("2024-02-29")),
        "2024-02-29"
    );
    assert_eq!(
        DateBasis::Transaction.pick("2024-03-01", Some("2024-02-29")),
        "2024-03-01"
    );
    assert_eq!(DateBasis::Effective.pick("2024-03-01", None), "2024-03-01");
}

#[test]
fn variables_for_a_summary() {
    let value = |d: &StatementData, label: &str| {
        d.blocks
            .iter()
            .flat_map(|b| &b.fields)
            .find(|f| f.label == label)
            .map(|f| f.value.clone())
    };
    // The starter summary: money out without its minus sign; balances with the currency.
    let mut h = bank_header(true);
    h.blocks[1].caption = "As at {period.to}".into();
    h.options.totals.table_row_label = "Total for {account.name}".into();
    let d = build(h, &lines_by_date());
    assert_eq!(d.blocks[1].caption, "As at 31 Jul 2024");
    assert!(d.blocks[1].figures);
    assert_eq!(value(&d, "Money out").as_deref(), Some("R 59,550.04"));
    assert_eq!(value(&d, "Money in").as_deref(), Some("R 42,726.16"));
    assert_eq!(value(&d, "Closing balance").as_deref(), Some("−R 6,823.88"));
    assert_eq!(value(&d, "Transactions").as_deref(), Some("126"));
    assert_eq!(d.options.totals.table_row_label, "Total for House Account");

    // Without a starting balance, balance rows drop out (in every block); the rest stay.
    let mut h = bank_header(true);
    h.balances = None;
    let d = build(h, &lines_by_date());
    for label in ["Opening balance", "Closing balance", "Available balance"] {
        assert_eq!(value(&d, label), None, "{label}");
    }
    assert_eq!(value(&d, "Money in").as_deref(), Some("R 42,726.16"));

    // It renders with no blocks, no totals row and no subtotals.
    for grouped in [false, true] {
        let mut h = bank_header(true);
        h.options.group_by_type = grouped;
        h.blocks.clear();
        h.options.totals = TotalsOptions {
            table_row: false,
            subtotals: false,
            ..TotalsOptions::default()
        };
        assert!(render(DEFAULT_TEMPLATE, &build(h, &lines_by_date()), vec![]).is_ok());
    }
}

#[test]
fn date_formats() {
    let f = |p: &str| format_date("2026-10-04", p);
    assert_eq!(f("D MMM YYYY"), "4 Oct 2026");
    assert_eq!(f("DD/MM/YY"), "04/10/26");
    assert_eq!(f("YYYY-MM-DD"), "2026-10-04");
    assert_eq!(f("dddd, D MMMM YYYY"), "Sunday, 4 October 2026");
    assert_eq!(f("ddd DD MMM"), "Sun 04 Oct");
    assert_eq!(f("M/D"), "10/4");
    // Text in brackets prints as it is, token letters and all.
    assert_eq!(f("[Day] D [of] MMMM"), "Day 4 of October");
    // Weekdays across months, years and a leap day.
    assert_eq!(format_date("2024-02-29", "ddd"), "Thu");
    assert_eq!(format_date("2025-01-01", "dddd"), "Wednesday");
    assert_eq!(format_date("2000-03-01", "ddd"), "Wed");
    // Not a date, or a pattern that can't be used: the date as it is.
    assert_eq!(format_date("nope", "D MMM"), "nope");
    assert_eq!(format_date("2026-10-04", "[D"), "2026-10-04");
    assert!(check_date_format("DD MMM YYYY").is_ok());
    for bad in ["", "  ", "[unclosed", "no date here", &"D".repeat(41)] {
        assert!(check_date_format(bad).is_err(), "{bad:?}");
    }
}

/// The families of every piece of text in `frame` (and the frames in it).
fn text_fonts(frame: &typst::layout::Frame, out: &mut std::collections::HashSet<String>) {
    use typst::layout::FrameItem;
    for (_, item) in frame.items() {
        match item {
            FrameItem::Text(t) => {
                out.insert(t.font.info().family.clone());
            }
            FrameItem::Group(g) => text_fonts(&g.frame, out),
            _ => {}
        }
    }
}

#[test]
fn the_logo_goes_where_the_template_says() {
    let logo = br##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="40"><rect width="120" height="40" fill="#1e3a5f"/></svg>"##;
    // The logo's left and right edges, as shares of the page's width, and its width and height in pt.
    let placed = |position: &str, title: &str, keep_aspect: bool| {
        let mut h = header(false);
        h.logo = Some("logo.svg".into());
        h.title = title.into();
        h.options.logo_position = position.into();
        h.options.logo_keep_aspect = keep_aspect;
        let doc = pages(
            DEFAULT_TEMPLATE,
            &build(h, &lines()),
            vec![Asset {
                name: "logo.svg".into(),
                bytes: logo.to_vec(),
            }],
        )
        .unwrap();
        let page = &doc.pages()[0].frame;
        let (x, size) =
            image_x(page, typst::layout::Point::zero()).expect("the logo is on the page");
        let width = page.width().to_pt();
        (
            x.to_pt() / width,
            (x + size.x).to_pt() / width,
            size.x.to_pt(),
            size.y.to_pt(),
        )
    };
    let edges = |position: &str, title: &str| {
        let (l, r, _, _) = placed(position, title, true);
        (l, r)
    };
    for title in ["Statement", ""] {
        // Against the left margin, centred, against the right margin (the margins are about 8%).
        let (l, _) = edges("left", title);
        let (cl, cr) = edges("center", title);
        let (_, r) = edges("right", title);
        assert!(l < 0.1, "left: {l}");
        assert!(((cl + cr) / 2.0 - 0.5).abs() < 0.01, "centre: {cl}..{cr}");
        assert!(r > 0.9, "right: {r}");
        // Across the page: both margins. Keeping its proportions (3:1), its height follows the
        // width; stretched, it's the usual logo height, 15 mm (42.5 pt).
        let (sl, sr, w, h) = placed("stretch", title, true);
        assert!(sl < 0.1 && sr > 0.9, "stretch: {sl}..{sr}");
        assert!((w / h - 3.0).abs() < 0.01, "kept proportions: {w} x {h}");
        let (_, _, w, h) = placed("stretch", title, false);
        assert!(
            w / h > 5.0 && (42.0..43.0).contains(&h),
            "stretched: {w} x {h}"
        );
    }
}

/// Where the first image in `frame` starts (from the page's left) and how wide it is.
fn image_x(
    frame: &typst::layout::Frame,
    at: typst::layout::Point,
) -> Option<(typst::layout::Abs, typst::layout::Size)> {
    use typst::layout::FrameItem;
    for (pos, item) in frame.items() {
        match item {
            FrameItem::Image(_, size, _) => return Some((at.x + pos.x, *size)),
            FrameItem::Group(g) => {
                if let Some(x) = image_x(&g.frame, at + *pos) {
                    return Some(x);
                }
            }
            _ => {}
        }
    }
    None
}

#[test]
fn colours_are_checked_and_heading_text_reads_on_its_fill() {
    assert_eq!(normalize_color("#1F3B57").as_deref(), Some("#1f3b57"));
    assert_eq!(normalize_color("abc").as_deref(), Some("#aabbcc"));
    for bad in ["", "#12345", "#gggggg", "navy", "#1f3b57ff"] {
        assert_eq!(normalize_color(bad), None, "{bad:?}");
    }
    // Dark fills get white text, light ones black.
    for (fill, text) in [
        ("#1f3b57", "#ffffff"),
        ("#000000", "#ffffff"),
        ("#c0392b", "#ffffff"),
        ("#ffffff", "#000000"),
        ("#f5f5f5", "#000000"),
        ("#ffd700", "#000000"),
        ("#3498db", "#000000"),
    ] {
        assert_eq!(contrast_text(fill), Some(text), "{fill}");
    }
    let d = build(bank_header(true), &lines_by_date());
    assert_eq!(d.heading_text.as_deref(), Some("#ffffff"));
    // It renders with colours, and without.
    for (heading, shading) in [(Some("#ffd700"), Some("#eef6ff")), (None, None)] {
        let mut h = bank_header(true);
        h.options.table_heading_color = heading.map(Into::into);
        h.options.table_shading_color = shading.map(Into::into);
        assert!(render(DEFAULT_TEMPLATE, &build(h, &lines_by_date()), vec![]).is_ok());
    }
}

#[test]
fn each_piece_of_text_takes_its_style() {
    let mut h = bank_header(true);
    // The first field: its label bold in red, its value italic in a monospaced font.
    let f = &mut h.blocks[0].fields[0];
    f.label_style = TextStyle {
        bold: true,
        color: "#c0392b".into(),
        ..TextStyle::label()
    };
    f.value_style = TextStyle {
        italic: true,
        font: "DejaVu Sans Mono".into(),
        ..TextStyle::default()
    };
    h.blocks[0].caption = "About {account.name}".into();
    h.blocks[0].caption_style.color = "#1f3b57".into();
    h.options.text_styles.title.font = "Liberation Sans".into();
    h.options.text_styles.subtitle.italic = true;
    h.subtitle = "For the year".into();
    h.blocks[0]
        .fields
        .retain(|f| !f.value.contains("balance.closing"));
    let d = build(h, &lines_by_date());
    assert_eq!(d.blocks[0].caption, "About House Account");
    let doc = pages(DEFAULT_TEMPLATE, &d, vec![]).unwrap();
    let mut found = Vec::new();
    text_styles(&doc.pages()[0].frame, &mut found);
    let of = |needle: &str| {
        found
            .iter()
            .find(|t| t.text.contains(needle))
            .unwrap_or_else(|| panic!("{needle} isn't on the page"))
    };
    let label = of("Account holder");
    assert!(label.weight > 500 && !label.italic && label.fill == "#c0392b");
    let value = of("Mr J Smith");
    assert!(
        value.weight < 500 && value.italic && value.font == "DejaVu Sans Mono",
        "{} {} {} {}",
        value.text,
        value.weight,
        value.italic,
        value.font
    );
    // The other fields keep the usual look: muted labels, bold values.
    let other = of("Account number");
    assert!(other.weight < 500 && other.fill == MUTED);
    assert!(of("123456789").weight > 500);
    assert_eq!(of("About").fill, "#1f3b57");
    assert_eq!(of("Current").font, "Liberation Sans");
    assert!(of("For the year").italic);
    // The summary's figures (first on the page: the fields have no closing balance here): the
    // closing balance bold, the rest not.
    assert!(of("6,823.88").weight > 500);
    assert!(of("42,726.16").weight < 500);
}

#[test]
fn a_block_of_figures_lines_its_values_up_on_the_right() {
    // The summary: "126" (transactions) under "R 42,726.16" (money in).
    let starts = |figures: bool| {
        let mut h = bank_header(true);
        h.blocks[1].figures = figures;
        let doc = pages(DEFAULT_TEMPLATE, &build(h, &lines_by_date()), vec![]).unwrap();
        let x = |needle| {
            text_x(&doc.pages()[0].frame, Default::default(), needle)
                .unwrap()
                .to_pt()
        };
        (x("42,726.16"), x("126"))
    };
    let (money, count) = starts(true);
    assert!(count > money + 20.0, "on the right: {money} {count}");
    let (money, count) = starts(false);
    // On the left: both start at the column's left edge.
    assert!((count - money).abs() < 0.5, "on the left: {money} {count}");
}

#[test]
fn blocks_take_their_box() {
    // Any border, fill and padding renders, and padding moves the fields in.
    let x = |frame: BoxStyle| {
        let mut h = bank_header(true);
        h.blocks[0].frame = frame;
        let doc = pages(DEFAULT_TEMPLATE, &build(h, &lines_by_date()), vec![]).unwrap();
        text_x(&doc.pages()[0].frame, Default::default(), "Account holder")
            .unwrap()
            .to_pt()
    };
    let none = x(BoxStyle::default());
    let padded = x(BoxStyle {
        border_color: Some("#c0392b".into()),
        border_pt: 4.0,
        fill: Some("#eef6ff".into()),
        padding_pt: MAX_PADDING_PT,
    });
    assert!(
        (padded - none - MAX_PADDING_PT as f64).abs() < 0.5,
        "{none} -> {padded}"
    );
}

#[test]
fn styles_are_checked() {
    let mut ok = TextStyle {
        color: "ABC".into(),
        size: 48.0,
        ..TextStyle::default()
    };
    assert!(ok.check().is_ok());
    assert_eq!(ok.color, "#aabbcc");
    for bad in [
        TextStyle {
            font: "Comic Sans MS".into(),
            ..TextStyle::default()
        },
        TextStyle {
            size: 9.25,
            ..TextStyle::default()
        },
        TextStyle {
            size: 4.5,
            ..TextStyle::default()
        },
        TextStyle {
            size: f64::NAN,
            ..TextStyle::default()
        },
        TextStyle {
            color: "red".into(),
            ..TextStyle::default()
        },
    ] {
        assert!(bad.clone().check().is_err(), "{bad:?}");
    }
    let mut frame = BoxStyle {
        border_color: Some(" #AFAFAF ".into()),
        fill: Some("".into()),
        ..BoxStyle::default()
    };
    assert!(frame.check().is_ok());
    assert_eq!(
        (frame.border_color.as_deref(), frame.fill),
        (Some("#afafaf"), None)
    );
    for bad in [
        BoxStyle {
            border_pt: 0.3,
            ..BoxStyle::default()
        },
        BoxStyle {
            border_pt: 5.0,
            ..BoxStyle::default()
        },
        BoxStyle {
            padding_pt: MAX_PADDING_PT + 1,
            ..BoxStyle::default()
        },
        BoxStyle {
            fill: Some("grey".into()),
            ..BoxStyle::default()
        },
    ] {
        assert!(bad.clone().check().is_err(), "{bad:?}");
    }
    let mut block = FieldBlock {
        gap_pt: MAX_GAP_PT + 1,
        ..FieldBlock::default()
    };
    assert!(block.check().is_err());
    block.gap_pt = MAX_GAP_PT;
    assert!(block.check().is_ok());
    let mut sizes = TextStyles {
        table_rows_size: 4.0,
        ..TextStyles::default()
    };
    assert!(sizes.check().unwrap_err().contains("table rows"));
    sizes.table_rows_size = 7.5;
    assert!(sizes.check().is_ok());
}

#[test]
fn the_gap_moves_header_values_away_from_their_labels() {
    let value_x = |gap_pt| {
        let mut h = bank_header(true);
        h.blocks[0].gap_pt = gap_pt;
        let doc = pages(DEFAULT_TEMPLATE, &build(h, &lines_by_date()), vec![]).unwrap();
        text_x(&doc.pages()[0].frame, Default::default(), "Smith")
            .expect("the account holder prints")
            .to_pt()
    };
    let (near, far) = (value_x(0), value_x(60));
    assert!((far - near - 60.0).abs() < 0.5, "{near} -> {far}");
}

#[test]
fn the_side_margins_are_the_templates() {
    let x = |left, right| {
        let mut h = bank_header(true);
        h.options.margin_left_mm = left;
        h.options.margin_right_mm = right;
        let doc = pages(DEFAULT_TEMPLATE, &build(h, &lines_by_date()), vec![]).unwrap();
        let frame = &doc.pages()[0].frame;
        // The footer's page number sits against the right margin.
        let page_no = text_x(frame, Default::default(), "Page").expect("page number");
        let left = text_x(frame, Default::default(), "Account").expect("a field label");
        (left.to_mm(), (frame.width() - page_no).to_mm())
    };
    let (l1, r1) = x(10, 10);
    let (l2, r2) = x(40, 30);
    assert!((l2 - l1 - 30.0).abs() < 0.5, "left: {l1} -> {l2}");
    assert!((r2 - r1 - 20.0).abs() < 0.5, "right: {r1} -> {r2}");
}

#[test]
fn text_sizes_are_the_templates() {
    let mut h = bank_header(true);
    h.options.text_styles.title.size = 30.0;
    h.options.text_styles.footer.size = 6.5;
    h.options.text_styles.table_heading_size = 11.0;
    h.options.text_styles.table_rows_size = 7.0;
    h.blocks[0].fields[0].value_style.size = 12.5;
    let doc = pages(DEFAULT_TEMPLATE, &build(h, &lines_by_date()), vec![]).unwrap();
    let frame = &doc.pages()[0].frame;
    // A piece of each: the title, a header field value, a column heading, a row, the footer.
    for (needle, size) in [
        ("Current", 30.0),
        ("Smith", 12.5),
        ("123456789", 9.5),
        ("Balance", 11.0),
        ("HOMEL", 7.0),
        ("Page", 6.5),
    ] {
        let got = text_size(frame, needle).unwrap_or_else(|| panic!("no {needle:?}"));
        assert!((got - size).abs() < 0.01, "{needle}: {got} pt, not {size}");
    }
}

/// The size of the first piece of text in `frame` containing `needle`, in points.
fn text_size(frame: &typst::layout::Frame, needle: &str) -> Option<f64> {
    use typst::layout::FrameItem;
    for (_, item) in frame.items() {
        match item {
            FrameItem::Text(t) if t.text.contains(needle) => return Some(t.size.to_pt()),
            FrameItem::Group(g) => {
                if let Some(s) = text_size(&g.frame, needle) {
                    return Some(s);
                }
            }
            _ => {}
        }
    }
    None
}

/// Where the first piece of text in `frame` containing `needle` starts, across the page.
fn text_x(
    frame: &typst::layout::Frame,
    at: typst::layout::Point,
    needle: &str,
) -> Option<typst::layout::Abs> {
    use typst::layout::FrameItem;
    for (pos, item) in frame.items() {
        match item {
            FrameItem::Text(t) if t.text.contains(needle) => return Some(at.x + pos.x),
            FrameItem::Group(g) => {
                if let Some(x) = text_x(&g.frame, at + *pos, needle) {
                    return Some(x);
                }
            }
            _ => {}
        }
    }
    None
}

/// A piece of text on a page, and how it looks.
struct Seen {
    text: String,
    font: String,
    weight: u16,
    italic: bool,
    /// In points.
    size: f64,
    /// `#rrggbb`.
    fill: String,
}

/// Each piece of text in `frame`.
fn text_styles(frame: &typst::layout::Frame, out: &mut Vec<Seen>) {
    use typst::layout::FrameItem;
    for (_, item) in frame.items() {
        match item {
            FrameItem::Text(t) => {
                let info = t.font.info();
                let fill = match &t.fill {
                    typst::visualize::Paint::Solid(c) => c.to_hex().to_string(),
                    other => format!("{other:?}"),
                };
                out.push(Seen {
                    text: t.text.to_string(),
                    font: info.family.clone(),
                    weight: info.variant.weight.to_number(),
                    italic: info.variant.style != typst::text::FontStyle::Normal,
                    size: t.size.to_pt(),
                    fill,
                });
            }
            FrameItem::Group(g) => text_styles(&g.frame, out),
            _ => {}
        }
    }
}

#[test]
fn every_font_is_there_and_renders() {
    for (family, _) in FONTS {
        assert!(crate::has_font(family), "{family} isn't loaded");
        let mut h = bank_header(true);
        h.options.font = family.into();
        let doc = pages(DEFAULT_TEMPLATE, &build(h, &lines_by_date()), vec![]).unwrap();
        // The text really is set in it (Typst falls back silently for an unknown family).
        let mut used = std::collections::HashSet::new();
        text_fonts(&doc.pages()[0].frame, &mut used);
        assert!(used.contains(family), "{family} isn't used: {used:?}");
    }
}

#[test]
fn the_template_prints_the_provenance() {
    assert!(DEFAULT_TEMPLATE.contains("data.provenance"));
}

#[test]
fn template_errors_name_the_line() {
    let err = render("#let x = 1\n#nope", &build(header(false), &[]), vec![]).unwrap_err();
    assert!(
        err.to_string().contains("line 2: unknown variable: nope"),
        "{err}"
    );
    assert!(
        render(
            "x",
            &build(header(false), &[]),
            vec![Asset {
                name: "../x".into(),
                bytes: vec![]
            }]
        )
        .is_err()
    );
}

/// A two-page A4 "letterhead": page 1 has a dark band across the top, page 2 a light one.
fn letterhead_pdf() -> Vec<u8> {
    render(
        r##"#set page(paper: "a4", margin: 0pt)
#rect(width: 100%, height: 30mm, fill: rgb("#1e3a5f"))
#pagebreak()
#rect(width: 100%, height: 30mm, fill: rgb("#c8d6e5"))"##,
        &build(header(false), &[]),
        vec![],
    )
    .unwrap()
}

/// The colour of the statement's `page` (0-based) near its top-left corner.
fn corner(data: &StatementData, assets: Vec<Asset>, page: usize) -> [u8; 3] {
    let doc = pages(DEFAULT_TEMPLATE, data, assets).unwrap();
    let pixmap = typst_render::render(&doc.pages()[page], &typst_render::RenderOptions::default());
    let px = pixmap.pixel(5, 5).unwrap().demultiply();
    [px.red(), px.green(), px.blue()]
}

#[test]
fn letterhead_pages() {
    assert_eq!(pdf_page_count(&letterhead_pdf()), Ok(2));
    assert!(pdf_page_count(b"not a pdf").is_err());
    let lh = |pages, every| Letterhead::new("letterhead.pdf".into(), pages, every);
    assert_eq!((lh(2, true).first, lh(2, true).later), (Some(1), Some(2)));
    assert_eq!(lh(1, true).later, Some(1));
    assert_eq!(lh(3, false).later, None);
}

#[test]
fn letterhead_goes_behind_the_pages() {
    let asset = || {
        vec![Asset {
            name: "letterhead.pdf".into(),
            bytes: letterhead_pdf(),
        }]
    };
    let with = |every_page| {
        let mut h = header(false);
        h.options.margin_top_mm = 40;
        h.letterhead = Some(Letterhead::new("letterhead.pdf".into(), 2, every_page));
        build(h, &lines())
    };
    let white = [255, 255, 255];
    let plain = build(header(false), &lines());
    assert_eq!(corner(&plain, vec![], 0), white);

    let every = with(true);
    assert_eq!(corner(&every, asset(), 0), [0x1e, 0x3a, 0x5f]);
    assert_eq!(corner(&every, asset(), 1), [0xc8, 0xd6, 0xe5]);

    let first_only = with(false);
    assert_eq!(corner(&first_only, asset(), 0), [0x1e, 0x3a, 0x5f]);
    assert_eq!(corner(&first_only, asset(), 1), white);

    // And it makes a real PDF.
    let pdf = render(DEFAULT_TEMPLATE, &every, asset()).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
}

/// Writes every page of the template (grouped and on a letterhead, and not, a new template's
/// look, and some others) as PNGs to `PREVIEW_DIR`, to look
/// at: `PREVIEW_DIR=/tmp/x cargo test -p statements-pdf preview -- --ignored`.
#[test]
#[ignore]
fn preview() {
    let dir = std::env::var("PREVIEW_DIR").expect("PREVIEW_DIR");
    let logo = br##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="40"><rect width="120" height="40" rx="6" fill="#1e3a5f"/><text x="60" y="26" font-size="16" text-anchor="middle" fill="white" font-family="sans-serif">ACME</text></svg>"##;
    for grouped in [false, true] {
        let mut h = header(grouped);
        h.logo = Some("logo.svg".into());
        let mut assets = vec![Asset {
            name: "logo.svg".into(),
            bytes: logo.to_vec(),
        }];
        // The grouped one on a letterhead.
        if grouped {
            h.options.margin_top_mm = 40;
            h.letterhead = Some(Letterhead::new("letterhead.pdf".into(), 2, true));
            assets.push(Asset {
                name: "letterhead.pdf".into(),
                bytes: letterhead_pdf(),
            });
        }
        let doc = pages(DEFAULT_TEMPLATE, &build(h, &lines()), assets).unwrap();
        write_pages(&dir, if grouped { "grouped" } else { "flat" }, &doc);
    }
    let doc = pages(
        DEFAULT_TEMPLATE,
        &build(bank_header(true), &lines_by_date()),
        vec![],
    )
    .unwrap();
    write_pages(&dir, "starter", &doc);
    // With its logo centred.
    let mut h = header(false);
    h.logo = Some("logo.svg".into());
    h.options.logo_position = "center".into();
    let logo_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="40"><rect width="120" height="40" rx="6" fill="#1e3a5f"/><text x="60" y="26" font-size="16" text-anchor="middle" fill="white" font-family="sans-serif">ACME</text></svg>"##;
    let doc = pages(
        DEFAULT_TEMPLATE,
        &build(h, &lines()),
        vec![Asset {
            name: "logo.svg".into(),
            bytes: logo_svg.to_vec(),
        }],
    )
    .unwrap();
    write_pages(&dir, "centre-logo", &doc);
    // With table colours.
    let mut h = header(false);
    h.options.table_heading_color = Some("#7b2d26".into());
    h.options.table_shading_color = Some("#f7f1ea".into());
    let doc = pages(DEFAULT_TEMPLATE, &build(h, &lines()), vec![]).unwrap();
    write_pages(&dir, "standard-colours", &doc);
    // A styled header fields block: a caption, a red border, italic labels.
    let mut h = bank_header(true);
    h.blocks[0] = FieldBlock {
        caption: "Account details".into(),
        caption_style: TextStyle {
            color: "#7b2d26".into(),
            ..TextStyle::bold(11.0)
        },
        frame: BoxStyle {
            border_color: Some("#7b2d26".into()),
            border_pt: 1.0,
            fill: None,
            padding_pt: 12,
        },
        gap_pt: 40,
        ..h.blocks[0].clone()
    };
    for f in &mut h.blocks[0].fields {
        f.label_style.italic = true;
    }
    let doc = pages(DEFAULT_TEMPLATE, &build(h, &lines_by_date()), vec![]).unwrap();
    write_pages(&dir, "header-style", &doc);
    // In a sans serif font.
    let mut h = bank_header(true);
    h.options.font = "Liberation Sans".into();
    let doc = pages(DEFAULT_TEMPLATE, &build(h, &lines_by_date()), vec![]).unwrap();
    write_pages(&dir, "sans", &doc);
}

fn write_pages(dir: &str, name: &str, doc: &PagedDocument) {
    for (i, page) in doc.pages().iter().enumerate() {
        let png = typst_render::render(page, &typst_render::RenderOptions::default())
            .encode_png()
            .unwrap();
        std::fs::write(format!("{dir}/{name}-{}.png", i + 1), png).unwrap();
    }
}

// ---- Markdown templates ----

fn markdown_header(body: &str) -> Header {
    styled_markdown_header(body, stylesheet::STARTER_CSS)
}

fn styled_markdown_header(body: &str, css: &str) -> Header {
    let mut h = bank_header(true);
    h.markdown = Some(MarkdownSource {
        body: body.into(),
        stylesheet: css.into(),
    });
    h
}

const LOGO_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="40"><rect width="120" height="40" fill="#1e3a5f"/></svg>"##;

fn logo_asset() -> Vec<Asset> {
    vec![Asset {
        name: "logo.svg".into(),
        bytes: LOGO_SVG.to_vec(),
    }]
}

#[test]
fn the_markdown_starter_renders_with_a_logo_and_without() {
    for with_logo in [true, false] {
        let mut h = markdown_header(markdown::STARTER_BODY);
        let assets = if with_logo {
            h.logo = Some("logo.svg".into());
            logo_asset()
        } else {
            vec![]
        };
        let data = build(h, &lines_by_date());
        assert!(data.markdown.is_some());
        let pdf = render(MARKDOWN_TEMPLATE, &data, assets).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
    }
}

#[test]
fn every_markdown_block_renders() {
    let body = "# Title {.accent}\n\n## Sub\n\n### Small\n\n\
        Text with **bold**, *it*, ~~gone~~, `code`, [a link](https://example.com) and \
        [{total.in}]{.accent}.  \nNew line {.muted}\n\n\
        - one\n- two\n  - nested\n\n3. third\n4. fourth\n\n> quoted\n\n```\ncode ::: block\n```\n\n---\n\n\
        | Col | Amount |\n|---|--:|\n| a | 1.00 |\n\n\
        ::: columns 2 1\nLeft\n::: next\n::: logo stretch\n:::\n\n\
        ::: {.panel}\n::: summary\n:::\n::: space 20\n::: pagebreak\n::: transactions\n\
        ::: footer\nFoot {generated}\n:::\n";
    for grouped in [false, true] {
        let mut h = markdown_header(body);
        h.options.group_by_type = grouped;
        h.logo = Some("logo.svg".into());
        let data = build(h, &lines_by_date());
        let doc = pages(MARKDOWN_TEMPLATE, &data, logo_asset()).unwrap();
        assert!(doc.pages().len() >= 2, "the page break starts a new page");
    }
}

#[test]
fn markdown_text_takes_its_styles() {
    let body = "# Statement\n\n\
        | | |\n|---|--:|\n| Account holder | {account.holder} |\n| Money in | [{total.in}]{.accent} |\n\n\
        Quiet {.muted}\n\n::: transactions\n";
    let d = build(markdown_header(body), &lines_by_date());
    let doc = pages(MARKDOWN_TEMPLATE, &d, vec![]).unwrap();
    let mut found = Vec::new();
    text_styles(&doc.pages()[0].frame, &mut found);
    let of = |needle: &str| {
        found
            .iter()
            .find(|t| t.text.contains(needle))
            .unwrap_or_else(|| panic!("{needle} isn't on the page"))
    };
    assert!(of("Statement").weight > 500, "# is the title style: bold");
    assert_eq!(of("Account holder").fill, MUTED, "the label column");
    assert_eq!(of("Mr J Smith").fill, "#000000", "the value column");
    let accent = of("42,726.16");
    assert!(
        accent.fill == "#1f3b57" && accent.weight > 500,
        "the accent span"
    );
    assert!(
        !found.iter().any(|t| t.text.contains('[')),
        "a span's brackets don't print"
    );
    assert_eq!(of("Quiet").fill, MUTED);
}

#[test]
fn the_stylesheet_changes_built_in_styles_and_the_body_reaches_the_footer() {
    let css = ".body { font-family: \"Liberation Sans\"; }\n\
        .title { color: #1f3b57; }\n\
        .note { font-style: italic; }";
    let body = "# Statement\n\n## Details\n\nA [note]{.note} here.\n\n::: footer\nFoot text\n:::\n";
    let d = build(styled_markdown_header(body, css), &lines_by_date());
    let doc = pages(MARKDOWN_TEMPLATE, &d, vec![]).unwrap();
    let mut found = Vec::new();
    text_styles(&doc.pages()[0].frame, &mut found);
    let of = |needle: &str| {
        found
            .iter()
            .find(|t| t.text.contains(needle))
            .unwrap_or_else(|| panic!("{needle} isn't on the page"))
    };
    let title = of("Statement");
    assert!(
        title.fill == "#1f3b57" && title.weight > 500,
        "colour added, still bold"
    );
    assert!(title.size > 16.0, "and still the title's size");
    assert!(
        of("note").italic && of("note").size == 9.5,
        "a span keeps what's around it"
    );
    for t in ["Statement", "Details", "Foot text", "Prepared by"] {
        assert!(
            of(t).font.contains("Liberation Sans"),
            "{t}: {}",
            of(t).font
        );
    }
}

#[test]
fn a_markdown_mistake_prints_in_place_of_the_text() {
    for (body, css, says) in [
        (
            "Hello {nobody}",
            stylesheet::STARTER_CSS,
            "text has a mistake",
        ),
        (
            "Hello",
            ".a { colour: #000 }",
            "styles have a mistake (line 1",
        ),
    ] {
        let d = build(styled_markdown_header(body, css), &lines_by_date());
        let doc = pages(MARKDOWN_TEMPLATE, &d, vec![]).unwrap();
        let mut found = Vec::new();
        text_styles(&doc.pages()[0].frame, &mut found);
        let all: String = found
            .iter()
            .map(|t| t.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(all.contains(says), "{all}");
    }
}

/// A grouped table of the template's own: its group rows, banded rows, own row styles, the
/// note about hand-added rows, and fills where the styles say.
const OWN_GRID: &str = "# Statement\n\n::: transactions\n\
    | Date | Description | Amount | {.grid-heading}\n\
    |------|-------------|-------:|\n\
    | {group.name} | | |\n\
    | {row.date} | {row.description} | {row.amount} | {.grid-row .grid-row-alt}\n\
    | Subtotal | | {group.net} | {.grid-subtotal}\n\
    | **Total** | | **{total.net}** | {.grid-total}\n\
    :::\n";

#[test]
fn a_markdown_table_of_its_own_prints_grouped_and_banded() {
    let css = format!(
        "{}\n.grid-row-alt {{ background-color: #eeeeee; }}\n.grid-subtotal {{ font-style: italic; }}",
        stylesheet::STARTER_CSS
    );
    let d = build(styled_markdown_header(OWN_GRID, &css), &lines_by_date());
    let doc = pages(MARKDOWN_TEMPLATE, &d, vec![]).unwrap();
    let mut found = Vec::new();
    for p in doc.pages() {
        text_styles(&p.frame, &mut found);
    }
    let all: String = found
        .iter()
        .map(|t| t.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    for want in [
        "BOND REPAYMENT",
        "RENT",
        "UTILITIES",
        "Subtotal",
        "Total",
        "Added by hand",
        "(Split) TENANT RENT *",
    ] {
        assert!(all.contains(want), "{want} isn't printed: {all}");
    }
    assert!(
        found
            .iter()
            .any(|t| t.text.contains("Subtotal") && t.italic),
        "the subtotal rows' style"
    );
    assert!(
        found
            .iter()
            .any(|t| t.text == "Date" && t.fill == "#ffffff"),
        "the heading in grid-heading"
    );
    let mut fills = std::collections::HashSet::new();
    fn shapes(frame: &typst::layout::Frame, out: &mut std::collections::HashSet<String>) {
        use typst::layout::FrameItem;
        for (_, item) in frame.items() {
            match item {
                FrameItem::Shape(s, _) => {
                    if let Some(typst::visualize::Paint::Solid(c)) = &s.fill {
                        out.insert(c.to_hex().to_string());
                    }
                }
                FrameItem::Group(g) => shapes(&g.frame, out),
                _ => {}
            }
        }
    }
    shapes(&doc.pages()[0].frame, &mut fills);
    assert!(
        fills.contains("#eeeeee") && fills.contains("#1f3b57"),
        "{fills:?}"
    );
}

/// Writes PNGs of the Markdown starter to `PREVIEW_DIR`, to look at.
#[test]
#[ignore]
fn markdown_preview() {
    let dir = std::env::var("PREVIEW_DIR").expect("PREVIEW_DIR");
    let mut h = markdown_header(markdown::STARTER_BODY);
    h.logo = Some("logo.svg".into());
    let doc = pages(MARKDOWN_TEMPLATE, &build(h, &lines_by_date()), logo_asset()).unwrap();
    write_pages(&dir, "markdown-starter", &doc);
    let doc = pages(
        MARKDOWN_TEMPLATE,
        &build(markdown_header(OWN_GRID), &lines_by_date()),
        vec![],
    )
    .unwrap();
    write_pages(&dir, "markdown-own-grid", &doc);
}
