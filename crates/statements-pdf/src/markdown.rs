//! Markdown templates: the whole statement written as Markdown, with `{name}` variables
//! ([`crate::vars`]), named styles (written as CSS: [`crate::stylesheet`]), and `:::` blocks for
//! what the app works out (the transaction table, totals by category, the logo) and for layout
//! Markdown hasn't got (columns, boxes, the page footer).
//!
//! The text is parsed here into a tree of [`Block`]s and [`Inline`]s that `markdown.typ` lays out.
//! Variables are filled in after parsing, inside the text, so a value never turns into formatting
//! (an account called `*Smith* Trust` prints as typed).
//!
//! ```text
//! ::: columns 3 1
//! # Statement
//! {account.name} {.muted}
//! ::: next
//! ::: logo right
//! :::
//!
//! ::: {.details}
//! | | |
//! |---|---|
//! | Account holder | {account.holder} |
//! | Closing balance | [{balance.closing}]{.accent} |
//! :::
//!
//! ::: transactions
//! ```
//!
//! - A line starting `:::` is a block. `::: columns`, `::: {.name}` and `::: footer` hold
//!   what follows, up to a line of `:::` alone. In columns, `::: next` starts the next column.
//!   `::: logo`, `::: transactions`, `::: summary`, `::: pagebreak` and `::: space <pt>` stand
//!   alone.
//! - A style is always written `{.name}`; where it goes says what it's for: at the end of a
//!   heading, paragraph or table cell (after a space), the whole of it; right after `[text]`, that
//!   text; after `:::`, every block up to the closing `:::`. Anywhere else it's refused.
//! - A table whose heading row is empty (`| | |`) has no heading row: its first column is in the
//!   `label` style and the rest in `value`, like the Forms templates' field blocks.
//! - A paragraph, list item or table row whose variables all come out empty is left out (e.g. a
//!   balance for an account without a starting balance).

use std::collections::HashMap;
use std::iter::Peekable;

use pulldown_cmark::{Alignment, Event, OffsetIter, Options as ParseOptions, Parser, Tag};
use serde::Serialize;

use crate::stylesheet::{Styles, is_style_name};
use crate::vars;

/// The text a new Markdown template starts with: much like a new Forms template.
pub const STARTER_BODY: &str = r#"::: columns 3 1
# Statement
{account.name} {.muted}
::: next
::: logo right
:::

::: {.details}
| | |
|---|---|
| Account holder | **{account.holder}** |
| Account number | **{account.number}** |
| Product name | **{account.product}** |
| Transaction date range | **{period.from} - {period.to}** |
:::

::: {.panel}
**Summary**

| | |
|---|--:|
| Opening balance | {balance.opening} |
| Money in | {total.in} |
| Money out | {total.out} |
| Closing balance | [{balance.closing}]{.accent} |
| Transactions | {count} |
:::

::: transactions

::: footer
{selection}
:::
"#;

/// The `:::` blocks, with what each does (for the template editor).
pub const BLOCKS: [(&str, &str); 9] = [
    (
        "::: transactions",
        "The transaction table. Alone, the built-in one; followed by a table of your own and :::, that table, its {row.…} row repeated for each transaction",
    ),
    (
        "::: summary",
        "Totals by category. Alone, the built-in table; followed by a table of your own and :::, that table, its {category.…} row repeated for each category",
    ),
    (
        "::: logo right",
        "The template's logo: left, center, right or stretch (across the page); a height in mm may follow, e.g. ::: logo left 20",
    ),
    (
        "::: columns",
        "Side by side: ::: next starts the next column, ::: ends them. Widths may follow, e.g. ::: columns 2 1",
    ),
    ("::: next", "The next column, inside ::: columns"),
    (
        "::: {.panel}",
        "What follows, up to :::, in a style: its text's look, and its box if it has one",
    ),
    (
        "::: footer",
        "What follows, up to :::, at the foot of every page, above the provenance line",
    ),
    ("::: pagebreak", "Starts a new page"),
    ("::: space 12", "Space, in points"),
];

/// A block of the statement.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Block {
    Heading {
        level: u8,
        style: Option<String>,
        content: Vec<Inline>,
    },
    Para {
        style: Option<String>,
        content: Vec<Inline>,
    },
    List {
        ordered: bool,
        start: u64,
        items: Vec<Vec<Block>>,
    },
    Quote {
        blocks: Vec<Block>,
    },
    CodeBlock {
        text: String,
    },
    Rule,
    /// `header: None`: a table without a heading row, in the `label` and `value` styles. Every
    /// row has a cell for each of `align`'s columns.
    Table {
        header: Option<Vec<Cell>>,
        rows: Vec<Vec<Cell>>,
        /// `left`, `center`, `right` or `none`, for each column.
        align: Vec<&'static str>,
        /// The heading row's style (`| … | {.name}`).
        header_style: Option<String>,
        /// Each row's style, beside `rows`.
        row_styles: Vec<Option<String>>,
    },
    /// A `::: transactions` or `::: summary` table, its rows repeated and filled in.
    Grid {
        columns: Vec<GridColumn>,
        header: Option<GridRow>,
        rows: Vec<GridRow>,
        /// The note about rows added by hand goes under it.
        note: bool,
    },
    /// `widths`: relative, one for each column.
    Columns {
        widths: Vec<u32>,
        columns: Vec<Vec<Block>>,
    },
    Styled {
        style: String,
        blocks: Vec<Block>,
    },
    /// `position`: `left`, `center`, `right` or `stretch`.
    Logo {
        position: String,
        height_mm: u32,
    },
    PageBreak,
    Space {
        pt: u32,
    },
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct GridColumn {
    /// `left`, `center`, `right` or `none`.
    pub align: &'static str,
    /// It takes the width the others leave (the description's, or the category's).
    pub fill: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct GridRow {
    pub style: Option<String>,
    /// Its first cell spans the table (a row with only its first cell filled in).
    pub span: bool,
    pub cells: Vec<Cell>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Cell {
    pub style: Option<String>,
    pub content: Vec<Inline>,
}

/// Text within a block.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Inline {
    Text { text: String },
    Code { text: String },
    Strong { content: Vec<Inline> },
    Emph { content: Vec<Inline> },
    Strike { content: Vec<Inline> },
    Span { style: String, content: Vec<Inline> },
    Link { url: String, content: Vec<Inline> },
    Break,
}

/// The statement as `markdown.typ` lays it out: the blocks, the page footer's, and every style
/// by name (the built-in ones as the template has them, else as they come).
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Body {
    pub blocks: Vec<Block>,
    pub footer: Vec<Block>,
    pub styles: Styles,
}

/// What's wrong with a template's text, and on which line (1-based).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for MarkdownError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

type Result<T> = std::result::Result<T, MarkdownError>;

fn err<T>(line: usize, message: impl Into<String>) -> Result<T> {
    Err(MarkdownError {
        line,
        message: message.into(),
    })
}

/// Most columns side by side.
const MAX_COLUMNS: usize = 4;
/// Variables and their values.
pub type VarList = Vec<(&'static str, String)>;

/// What `::: transactions` and `::: summary` tables are filled in from.
#[derive(Debug, Clone, Default)]
pub struct Ledger {
    /// Each transaction's `row.*` variables, in order (`row.balance` set when
    /// `running_balance`).
    pub rows: Vec<VarList>,
    /// By category, in order of first appearance: its `group.*` variables, and its transactions'
    /// `row.*` (without `row.balance`).
    pub groups: Vec<(VarList, Vec<VarList>)>,
    /// Each category's `category.*` variables, in the same order.
    pub categories: Vec<VarList>,
    /// A running balance can print (when the table isn't grouped).
    pub running_balance: bool,
    /// Some transactions were added by hand.
    pub hand_added: bool,
    /// In these tables, amounts are figures: the money variables without the currency symbol.
    pub figures: VarList,
}

impl Ledger {
    /// One of everything, every value `x`: to check a template with.
    pub fn placeholder() -> Ledger {
        let x = |list: &[(&'static str, &str)]| {
            list.iter().map(|(n, _)| (*n, "x".to_string())).collect()
        };
        let row: VarList = x(&vars::ROW_VARIABLES);
        Ledger {
            rows: vec![row.clone()],
            groups: vec![(x(&vars::GROUP_VARIABLES), vec![row])],
            categories: vec![x(&vars::CATEGORY_VARIABLES)],
            running_balance: true,
            hand_added: false,
            figures: [
                "balance.opening",
                "balance.closing",
                "total.in",
                "total.out",
                "total.net",
            ]
            .iter()
            .map(|n| (*n, "x".to_string()))
            .collect(),
        }
    }
}

/// What `::: transactions` alone prints: money out and in apart, the running balance with the
/// balance brought forward, and totals.
pub const TRANSACTIONS_TABLE: &str = "\
| Date | Description | Money out | Money in | Balance |
|------|-------------|----------:|---------:|--------:|
| Balance brought forward | | | | {balance.opening} |
| {row.date} | {row.description} | {row.debit} | {row.credit} | {row.balance} |
| Totals | | {total.out} | {total.in} | {balance.closing} |
";

/// What `::: summary` alone prints: totals by category.
pub const SUMMARY_TABLE: &str = "\
| Category | Rows | Money in | Money out | Net |
|----------|-----:|---------:|----------:|----:|
| {category.name} | {category.count} | {category.in} | {category.out} | {category.net} |
| Total | {count} | {total.in} | {total.out} | {total.net} |
";

/// Whether `body` would print with `styles`: its blocks are known and closed, its styles exist,
/// and its variables too.
pub fn check(body: &str, styles: &Styles) -> Result<()> {
    let placeholders = vars::VARIABLES
        .iter()
        .map(|(n, _)| (*n, "x".to_string()))
        .collect();
    render(body, styles, &placeholders, &Ledger::placeholder()).map(|_| ())
}

/// `body` as blocks, with its variables filled in from `vars`, and its tables from `ledger`.
pub fn render(
    body: &str,
    styles: &Styles,
    vars: &HashMap<&str, String>,
    ledger: &Ledger,
) -> Result<Body> {
    let segments = segments(body)?;
    let ctx = Ctx {
        vars,
        styles,
        ledger,
    };
    let mut footer = Vec::new();
    let mut blocks = Vec::new();
    for seg in segments {
        match seg {
            Seg::Container {
                name: "footer",
                parts,
                ..
            } => {
                for part in parts {
                    footer.extend(ctx.blocks(part)?);
                }
            }
            seg => blocks.extend(ctx.blocks(vec![seg])?),
        }
    }
    Ok(Body {
        blocks,
        footer,
        styles: styles.clone(),
    })
}

/// What prints when a template's text or styles can't (they're checked when saved, so only if
/// something changed since): `mistake`, in place of the statement's text, then the built-in
/// transaction table.
pub fn error_body(
    mistake: String,
    styles: Styles,
    vars: &HashMap<&str, String>,
    ledger: &Ledger,
) -> Body {
    let ctx = Ctx {
        vars,
        styles: &styles,
        ledger,
    };
    let mut blocks = vec![Block::Para {
        style: None,
        content: vec![Inline::Text { text: mistake }],
    }];
    blocks.extend(ctx.leaf("transactions", &[], 1).ok());
    Body {
        blocks,
        footer: Vec::new(),
        styles,
    }
}

// ---- `:::` blocks ----

/// The text split at its `:::` lines.
#[derive(Debug)]
enum Seg<'a> {
    /// Markdown, starting on `line`, with its table rows' styles.
    Text {
        text: String,
        line: usize,
        row_styles: RowStyles,
    },
    Leaf {
        name: &'static str,
        args: Vec<&'a str>,
        line: usize,
    },
    /// Its parts: one, or a column each.
    Container {
        name: &'static str,
        args: Vec<&'a str>,
        line: usize,
        parts: Vec<Vec<Seg<'a>>>,
    },
}

const CONTAINERS: [&str; 3] = ["columns", "style", "footer"];
const LEAVES: [&str; 5] = ["logo", "transactions", "summary", "pagebreak", "space"];
/// Leaves that hold a table when one follows (up to `:::`).
const GRIDS: [&str; 2] = ["transactions", "summary"];

/// Table rows' styles (`| … | {.name}`, after the row's closing `|`), by line.
type RowStyles = HashMap<usize, Vec<String>>;

/// A table row with styles after its closing `|`: the row without them, and their names.
fn row_style(line: &str) -> Option<(&str, Vec<String>)> {
    let line = line.trim_end();
    let open = line.strip_suffix('}')?.rfind('{')?;
    let row = line[..open].trim_end();
    if !row.trim_start().starts_with('|') || !row.ends_with('|') {
        return None;
    }
    let names: Vec<String> = line[open + 1..line.len() - 1]
        .split_whitespace()
        .map(|w| {
            w.strip_prefix('.')
                .filter(|n| is_style_name(n))
                .map(str::to_string)
        })
        .collect::<Option<_>>()?;
    (!names.is_empty()).then_some((row, names))
}

/// Whether the next line with anything on it, from `at`, is a table's.
fn table_follows(lines: &[&str], at: usize) -> bool {
    lines[at.min(lines.len())..]
        .iter()
        .find(|l| !l.trim().is_empty())
        .is_some_and(|l| l.trim_start().starts_with('|'))
}

fn known(name: &str) -> Option<&'static str> {
    CONTAINERS
        .iter()
        .chain(LEAVES.iter())
        .chain(["next"].iter())
        .find(|n| **n == name)
        .copied()
}

struct Open<'a> {
    name: &'static str,
    args: Vec<&'a str>,
    line: usize,
    parts: Vec<Vec<Seg<'a>>>,
}

fn segments(body: &str) -> Result<Vec<Seg<'_>>> {
    let mut root: Vec<Seg> = Vec::new();
    let mut stack: Vec<Open> = Vec::new();
    let mut text = String::new();
    let mut text_line = 1;
    // Inside a fenced code block, `:::` is just text.
    let mut fence: Option<&str> = None;

    fn target<'s, 'a>(
        root: &'s mut Vec<Seg<'a>>,
        stack: &'s mut [Open<'a>],
    ) -> &'s mut Vec<Seg<'a>> {
        match stack.last_mut() {
            Some(open) => open.parts.last_mut().expect("a container has a part"),
            None => root,
        }
    }
    fn flush<'a>(
        root: &mut Vec<Seg<'a>>,
        stack: &mut [Open<'a>],
        text: &mut String,
        row_styles: &mut RowStyles,
        line: usize,
    ) {
        if !text.trim().is_empty() {
            target(root, stack).push(Seg::Text {
                text: std::mem::take(text),
                line,
                row_styles: std::mem::take(row_styles),
            });
        }
        text.clear();
        row_styles.clear();
    }

    let lines: Vec<&str> = body.lines().collect();
    let mut row_styles = RowStyles::new();
    for (i, &raw) in lines.iter().enumerate() {
        let n = i + 1;
        let line = raw.trim_start();
        if let Some(marker) = fence {
            if line.starts_with(marker) {
                fence = None;
            }
        } else if line.starts_with("```") {
            fence = Some("```");
        } else if line.starts_with("~~~") {
            fence = Some("~~~");
        } else if let Some(rest) = line.strip_prefix(":::") {
            flush(&mut root, &mut stack, &mut text, &mut row_styles, text_line);
            text_line = n + 1;
            let mut words = rest.split_whitespace();
            let Some(word) = words.next() else {
                let Some(open) = stack.pop() else {
                    return err(
                        n,
                        "this ::: closes nothing (a ::: line ends ::: columns, ::: {.name}, ::: footer, or a ::: transactions or ::: summary with its table)",
                    );
                };
                if open.name == "columns" {
                    let given = open.args.len();
                    if given > 0 && given != open.parts.len() {
                        return err(
                            open.line,
                            format!(
                                "::: columns gives {given} widths for {} columns",
                                open.parts.len()
                            ),
                        );
                    }
                }
                let seg = Seg::Container {
                    name: open.name,
                    args: open.args,
                    line: open.line,
                    parts: open.parts,
                };
                target(&mut root, &mut stack).push(seg);
                continue;
            };
            let mut args: Vec<&str> = words.collect();
            // `::: {.name}`: what follows, up to `:::`, in a style.
            let word = match word.strip_prefix("{.").and_then(|w| w.strip_suffix('}')) {
                Some(style) if args.is_empty() => {
                    args.push(style);
                    "style"
                }
                Some(_) => return err(n, "::: {.name} takes nothing after it"),
                None if word == "style" => {
                    return err(
                        n,
                        format!(
                            "a block in a style is written ::: {{.{}}}",
                            args.first().unwrap_or(&"name")
                        ),
                    );
                }
                None => word,
            };
            let Some(name) = known(word) else {
                return err(
                    n,
                    format!(
                        "there's no ::: {word} (blocks: {}, {{.name}}, and next inside columns)",
                        CONTAINERS
                            .iter()
                            .chain(LEAVES.iter())
                            .filter(|b| **b != "style")
                            .copied()
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                );
            };
            if name == "next" {
                match stack.last_mut() {
                    Some(open) if open.name == "columns" => {
                        if open.parts.len() == MAX_COLUMNS {
                            return err(n, format!("at most {MAX_COLUMNS} columns side by side"));
                        }
                        open.parts.push(Vec::new());
                    }
                    _ => return err(n, "::: next goes inside ::: columns"),
                }
            } else if CONTAINERS.contains(&name)
                || (GRIDS.contains(&name) && args.is_empty() && table_follows(&lines, n))
            {
                if name == "footer" && !stack.is_empty() {
                    return err(n, "::: footer can't go inside another block");
                }
                if name == "footer"
                    && root
                        .iter()
                        .any(|s| matches!(s, Seg::Container { name: "footer", .. }))
                {
                    return err(n, "there's already a ::: footer");
                }
                stack.push(Open {
                    name,
                    args,
                    line: n,
                    parts: vec![Vec::new()],
                });
            } else {
                target(&mut root, &mut stack).push(Seg::Leaf {
                    name,
                    args,
                    line: n,
                });
            }
            continue;
        }
        if text.is_empty() {
            text_line = n;
        }
        let raw = match row_style(raw) {
            Some((row, names)) if fence.is_none() => {
                row_styles.insert(n, names);
                row
            }
            _ => raw,
        };
        text.push_str(raw);
        text.push('\n');
    }
    flush(&mut root, &mut stack, &mut text, &mut row_styles, text_line);
    if let Some(open) = stack.last() {
        return err(
            open.line,
            if GRIDS.contains(&open.name) {
                format!(
                    "::: {} with a table of its own ends with a line of ::: after the table",
                    open.name
                )
            } else {
                format!("::: {} isn't closed: end it with a line of :::", open.name)
            },
        );
    }
    Ok(root)
}

// ---- Markdown ----

struct Ctx<'v> {
    vars: &'v HashMap<&'v str, String>,
    styles: &'v Styles,
    ledger: &'v Ledger,
}

/// How many variables some text has, and how many of them came out empty.
#[derive(Default, Clone, Copy)]
struct Counts {
    used: usize,
    empty: usize,
}

impl Counts {
    fn add(&mut self, other: Counts) {
        self.used += other.used;
        self.empty += other.empty;
    }

    /// It has variables and they all came out empty: leave it out.
    fn all_empty(self) -> bool {
        self.used > 0 && self.used == self.empty
    }
}

impl Ctx<'_> {
    fn style(&self, name: &str, line: usize) -> Result<String> {
        if self.styles.contains_key(name) {
            Ok(name.to_string())
        } else {
            err(
                line,
                format!(
                    "there's no style {name} (styles: {})",
                    self.styles.keys().cloned().collect::<Vec<_>>().join(", ")
                ),
            )
        }
    }

    fn blocks(&self, segs: Vec<Seg>) -> Result<Vec<Block>> {
        let mut out = Vec::new();
        for seg in segs {
            match seg {
                Seg::Text {
                    text,
                    line,
                    row_styles,
                } => out.extend(self.markdown(&text, line, &row_styles)?),
                Seg::Leaf { name, args, line } => out.push(self.leaf(name, &args, line)?),
                Seg::Container {
                    name, line, parts, ..
                } if GRIDS.contains(&name) => {
                    let mut segs = parts.into_iter().flatten();
                    let (
                        Some(Seg::Text {
                            text,
                            line: first,
                            row_styles,
                        }),
                        None,
                    ) = (segs.next(), segs.next())
                    else {
                        return err(
                            line,
                            format!(
                                "::: {name} with a table of its own holds just the table, up to :::"
                            ),
                        );
                    };
                    out.push(self.grid(name, &text, first, &row_styles, line)?);
                }
                Seg::Container {
                    name,
                    args,
                    line,
                    parts,
                } => {
                    let mut parts = parts
                        .into_iter()
                        .map(|p| self.blocks(p))
                        .collect::<Result<Vec<_>>>()?;
                    match name {
                        "columns" => {
                            let widths = if args.is_empty() {
                                vec![1; parts.len()]
                            } else {
                                args.iter()
                                    .map(|a| match a.parse::<u32>() {
                                        Ok(w @ 1..=12) => Ok(w),
                                        _ => err(
                                            line,
                                            format!("a column's width is 1 to 12, not {a}"),
                                        ),
                                    })
                                    .collect::<Result<_>>()?
                            };
                            out.push(Block::Columns {
                                widths,
                                columns: parts,
                            });
                        }
                        "style" => {
                            let [name] = args.as_slice() else {
                                unreachable!("::: {{.name}} has its name");
                            };
                            out.push(Block::Styled {
                                style: self.style(name, line)?,
                                blocks: parts.pop().unwrap_or_default(),
                            });
                        }
                        _ => {
                            return err(
                                line,
                                "::: footer goes at the top level, not inside a block",
                            );
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    fn leaf(&self, name: &str, args: &[&str], line: usize) -> Result<Block> {
        let none = |block: Block| {
            if args.is_empty() {
                Ok(block)
            } else {
                err(line, format!("::: {name} takes nothing after it"))
            }
        };
        match name {
            "transactions" => {
                none(Block::PageBreak)?;
                self.grid(
                    "transactions",
                    TRANSACTIONS_TABLE,
                    line,
                    &RowStyles::new(),
                    line,
                )
            }
            "summary" => {
                none(Block::PageBreak)?;
                self.grid("summary", SUMMARY_TABLE, line, &RowStyles::new(), line)
            }
            "pagebreak" => none(Block::PageBreak),
            "space" => match args {
                [pt] => match pt.parse::<u32>() {
                    Ok(pt @ 1..=200) => Ok(Block::Space { pt }),
                    _ => err(line, "::: space is 1 to 200 points, e.g. ::: space 12"),
                },
                _ => err(
                    line,
                    "::: space takes how much, in points, e.g. ::: space 12",
                ),
            },
            _ => {
                let mut position = "right".to_string();
                let mut height_mm = 15;
                for a in args {
                    if ["left", "center", "right", "stretch"].contains(a) {
                        position = a.to_string();
                    } else {
                        match a.parse::<u32>() {
                            Ok(h @ 5..=80) => height_mm = h,
                            _ => {
                                return err(
                                    line,
                                    format!(
                                        "::: logo takes left, center, right or stretch, and a height of 5 to 80 mm, not {a}"
                                    ),
                                );
                            }
                        }
                    }
                }
                Ok(Block::Logo {
                    position,
                    height_mm,
                })
            }
        }
    }

    /// Markdown starting on line `first`, as blocks.
    fn markdown(&self, text: &str, first: usize, row_styles: &RowStyles) -> Result<Vec<Block>> {
        let parser = Parser::new_ext(
            text,
            ParseOptions::ENABLE_TABLES | ParseOptions::ENABLE_STRIKETHROUGH,
        );
        let mut p = Md {
            it: parser.into_offset_iter().peekable(),
            text,
            first,
        };
        let raw = p.blocks();
        let mut out = Vec::new();
        for b in raw {
            if let Some(b) = self.finish_block(b, row_styles)? {
                out.push(b);
            }
        }
        Ok(out)
    }

    /// Styles, spans and variables, in a parsed block; `None` if it's left out.
    fn finish_block(&self, b: RawBlock, row_styles: &RowStyles) -> Result<Option<Block>> {
        Ok(Some(match b {
            RawBlock::Heading {
                level,
                content,
                line,
            } => {
                let (style, content, _) = self.finish_text(content, line)?;
                Block::Heading {
                    level,
                    style,
                    content,
                }
            }
            RawBlock::Para { content, line } => {
                let (style, content, counts) = self.finish_text(content, line)?;
                if counts.all_empty() {
                    return Ok(None);
                }
                if let (true, Some(name)) = (content.is_empty(), &style) {
                    return err(
                        line,
                        format!(
                            "{{.{name}}} on a line of its own styles nothing: put it at the end of the line it's for, or write ::: {{.{name}}} above what it's for and ::: below"
                        ),
                    );
                }
                if content.is_empty() {
                    return Ok(None);
                }
                Block::Para { style, content }
            }
            RawBlock::List {
                ordered,
                start,
                items,
            } => {
                let mut kept = Vec::new();
                for item in items {
                    let mut blocks = Vec::new();
                    for b in item {
                        if let Some(b) = self.finish_block(b, row_styles)? {
                            blocks.push(b);
                        }
                    }
                    if !blocks.is_empty() {
                        kept.push(blocks);
                    }
                }
                if kept.is_empty() {
                    return Ok(None);
                }
                Block::List {
                    ordered,
                    start,
                    items: kept,
                }
            }
            RawBlock::Quote(blocks) => {
                let mut kept = Vec::new();
                for b in blocks {
                    if let Some(b) = self.finish_block(b, row_styles)? {
                        kept.push(b);
                    }
                }
                Block::Quote { blocks: kept }
            }
            RawBlock::Code(text) => Block::CodeBlock { text },
            RawBlock::Rule => Block::Rule,
            RawBlock::Table {
                align,
                header,
                rows,
                line,
                row_lines,
            } => {
                let width = align.len();
                let cells = |row: Vec<Vec<RawInline>>| -> Result<(Vec<Cell>, Counts)> {
                    let mut counts = Counts::default();
                    let mut out = Vec::with_capacity(width);
                    for content in row.into_iter().take(width) {
                        let (style, content, c) = self.finish_text(content, line)?;
                        counts.add(c);
                        out.push(Cell { style, content });
                    }
                    while out.len() < width {
                        out.push(Cell {
                            style: None,
                            content: Vec::new(),
                        });
                    }
                    Ok((out, counts))
                };
                let (header, _) = cells(header)?;
                let header = header
                    .iter()
                    .any(|c| !c.content.is_empty())
                    .then_some(header);
                let header_style = self.row_style(row_styles, line, false)?;
                let mut kept = Vec::new();
                let mut kept_styles = Vec::new();
                for (row, at) in rows.into_iter().zip(row_lines) {
                    let style = self.row_style(row_styles, at, false)?;
                    let (row, counts) = cells(row)?;
                    if !counts.all_empty() {
                        kept.push(row);
                        kept_styles.push(style.and_then(|s| s.into_iter().next()));
                    }
                }
                if kept.is_empty() && header.is_none() {
                    return Ok(None);
                }
                Block::Table {
                    header,
                    rows: kept,
                    align: align.iter().map(align_name).collect(),
                    header_style: header_style.and_then(|s| s.into_iter().next()),
                    row_styles: kept_styles,
                }
            }
        }))
    }

    /// The styles given a table row on line `at` (`| … | {.name}`), checked: several only where
    /// they take turns (`cycle`).
    fn row_style(
        &self,
        row_styles: &RowStyles,
        at: usize,
        cycle: bool,
    ) -> Result<Option<Vec<String>>> {
        let Some(names) = row_styles.get(&at) else {
            return Ok(None);
        };
        if names.len() > 1 && !cycle {
            return err(
                at,
                "a row takes one style; several take turns only on the repeating row of a ::: transactions or ::: summary table",
            );
        }
        names
            .iter()
            .map(|n| self.style(n, at))
            .collect::<Result<_>>()
            .map(Some)
    }

    /// A `::: transactions` or `::: summary` table (`kind`): `text`, from line `first`, holding
    /// one table, its rows repeated and filled in from the ledger.
    ///
    /// The row with the repeating variables (`{row.…}`, or `{category.…}` in a summary) prints
    /// once for each transaction (or category). In a transactions table, rows with `{group.…}`
    /// just above and below it group the transactions by category: they print at the start and
    /// end of each. The other rows print once, above or below them all.
    fn grid(
        &self,
        kind: &'static str,
        text: &str,
        first: usize,
        row_styles: &RowStyles,
        line: usize,
    ) -> Result<Block> {
        let (repeat, group, each) = match kind {
            "transactions" => ("row.", Some("group."), "transaction"),
            _ => ("category.", None, "category"),
        };
        let parser = Parser::new_ext(
            text,
            ParseOptions::ENABLE_TABLES | ParseOptions::ENABLE_STRIKETHROUGH,
        );
        let mut p = Md {
            it: parser.into_offset_iter().peekable(),
            text,
            first,
        };
        let mut raw = p.blocks();
        let (
            Some(RawBlock::Table {
                align,
                header,
                rows,
                line: table_line,
                row_lines,
            }),
            true,
        ) = (raw.pop(), raw.is_empty())
        else {
            return err(
                line,
                format!("::: {kind} with a table of its own holds just the table, up to :::"),
            );
        };
        let width = align.len();
        let pad = |mut row: Vec<Vec<RawInline>>| {
            row.truncate(width);
            row.resize_with(width, Vec::new);
            row
        };
        let header = pad(header);
        let rows: Vec<_> = rows.into_iter().map(pad).collect();
        let names_of = |row: &[Vec<RawInline>]| -> Vec<Vec<String>> {
            row.iter()
                .map(|cell| {
                    let mut names = Vec::new();
                    var_names(cell, &mut names);
                    names
                })
                .collect()
        };
        let uses = |names: &[Vec<String>], prefix: &str| {
            names.iter().flatten().any(|n| n.starts_with(prefix))
        };
        let repeat_vars = format!("{{{repeat}…}}");

        // Which rows are which.
        let header_names = names_of(&header);
        if uses(&header_names, repeat) || group.is_some_and(|g| uses(&header_names, g)) {
            return err(
                table_line,
                format!(
                    "the heading row prints once: {repeat_vars} goes in the row that repeats for each {each}"
                ),
            );
        }
        let names: Vec<_> = rows.iter().map(|r| names_of(r)).collect();
        // The other table's variables.
        let foreign: &[&str] = if kind == "summary" {
            &["row.", "group."]
        } else {
            &["category."]
        };
        for (i, n) in names.iter().enumerate() {
            if let Some(name) = n
                .iter()
                .flatten()
                .find(|n| foreign.iter().any(|f| n.starts_with(f)))
            {
                return err(
                    row_lines[i],
                    if kind == "summary" {
                        format!(
                            "{{{name}}} goes in a ::: transactions table; a summary's row that repeats uses {{category.…}}"
                        )
                    } else {
                        format!(
                            "{{{name}}} goes in a ::: summary table; a transactions table's row that repeats uses {{row.…}}"
                        )
                    },
                );
            }
        }
        let repeats: Vec<usize> = (0..rows.len())
            .filter(|&i| uses(&names[i], repeat))
            .collect();
        let r = match repeats.as_slice() {
            [r] => *r,
            [] => {
                return err(
                    table_line,
                    format!(
                        "a ::: {kind} table needs a row that repeats for each {each}: one with {repeat_vars} variables, e.g. {{{}}}",
                        if kind == "transactions" {
                            "row.date"
                        } else {
                            "category.name"
                        }
                    ),
                );
            }
            [_, second, ..] => {
                return err(
                    row_lines[*second],
                    format!(
                        "only one row repeats: put every {repeat_vars} variable in the same row"
                    ),
                );
            }
        };
        let grouping = |i: usize| group.is_some_and(|g| uses(&names[i], g));
        if grouping(r) {
            return err(
                row_lines[r],
                "the row that repeats for each transaction can't use {group.…} variables: they go in the rows just above and below it",
            );
        }
        let mut roles = Vec::with_capacity(rows.len());
        for (i, &at) in row_lines.iter().enumerate() {
            let role = if i == r {
                Role::Repeat
            } else if grouping(i) {
                if i < r { Role::Group } else { Role::Subtotal }
            } else if i < r {
                Role::Opening
            } else {
                Role::Total
            };
            let misplaced = match (roles.last(), role) {
                (Some(Role::Group), Role::Opening) => {
                    Some("rows printed once go above the {group.…} rows")
                }
                (Some(Role::Total), Role::Subtotal) => Some(
                    "{group.…} rows go just below the row that repeats, above the rows printed once",
                ),
                _ => None,
            };
            if let Some(m) = misplaced {
                return err(at, m.to_string());
            }
            roles.push(role);
        }
        let grouped = roles.contains(&Role::Group) || roles.contains(&Role::Subtotal);

        // Columns: one whose repeating variables can't print (the balance, without a running
        // balance) is left out.
        let running = self.ledger.running_balance && !grouped;
        let unavailable = |n: &String| n == "row.balance" && !running;
        let keep: Vec<bool> = names[r]
            .iter()
            .map(|cell| cell.is_empty() || !cell.iter().all(unavailable))
            .collect();
        let fills = |cell: &[String]| {
            cell.iter()
                .any(|n| n == "row.description" || n == "category.name")
        };
        let columns: Vec<GridColumn> = (0..width)
            .filter(|&x| keep[x])
            .map(|x| GridColumn {
                align: align_name(&align[x]),
                fill: fills(&names[r][x]),
            })
            .collect();

        // Each row's styles: its own, else the built-in one for what it is.
        let mut styles = Vec::with_capacity(rows.len());
        for (i, role) in roles.iter().enumerate() {
            let own = self.row_style(row_styles, row_lines[i], *role == Role::Repeat)?;
            styles.push(own.unwrap_or_else(|| {
                match role {
                    Role::Opening => vec!["grid-opening"],
                    Role::Group => vec!["grid-group"],
                    Role::Repeat => vec!["grid-row", "grid-row-alt"],
                    Role::Subtotal => vec!["grid-subtotal"],
                    Role::Total => vec!["grid-total"],
                }
                .into_iter()
                .map(String::from)
                .collect()
            }));
        }
        let header_style = self
            .row_style(row_styles, table_line, false)?
            .and_then(|s| s.into_iter().next())
            .unwrap_or_else(|| "grid-heading".into());

        // The variables: amounts as figures, then what each row adds.
        let mut base: HashMap<&str, String> = self.vars.clone();
        base.extend(self.ledger.figures.iter().map(|(k, v)| (*k, v.clone())));
        // A row, filled in with `vars`; `None` when it's left out: its variables all came out
        // empty, or are all in columns left out.
        let fill = |i: usize,
                    template: &[Vec<RawInline>],
                    vars: &HashMap<&str, String>,
                    style: String|
         -> Result<Option<GridRow>> {
            let ctx = Ctx {
                vars,
                styles: self.styles,
                ledger: self.ledger,
            };
            let at = if i == usize::MAX {
                table_line
            } else {
                row_lines[i]
            };
            let mut counts = Counts::default();
            let mut cells = Vec::with_capacity(columns.len());
            for (x, content) in template.iter().enumerate() {
                if !keep[x] {
                    continue;
                }
                let (style, content, c) = ctx.finish_text(content.clone(), at)?;
                counts.add(c);
                cells.push(Cell { style, content });
            }
            let had = template.iter().any(|c| {
                let mut n = Vec::new();
                var_names(c, &mut n);
                !n.is_empty()
            });
            if counts.all_empty() || (had && counts.used == 0) {
                return Ok(None);
            }
            let span = width > 1 && keep[0] && template[1..].iter().all(Vec::is_empty);
            Ok(Some(GridRow {
                style: Some(style),
                span,
                cells,
            }))
        };

        let header = fill(usize::MAX, &header, &base, header_style)?
            .filter(|h| h.cells.iter().any(|c| !c.content.is_empty()));
        let mut out = Vec::new();
        let once = |role: Role, out: &mut Vec<GridRow>| -> Result<()> {
            for i in (0..rows.len()).filter(|&i| roles[i] == role) {
                out.extend(fill(i, &rows[i], &base, styles[i][0].clone())?);
            }
            Ok(())
        };
        let repeated = |each: &[VarList],
                        vars: &HashMap<&str, String>,
                        out: &mut Vec<GridRow>|
         -> Result<()> {
            for (k, row_vars) in each.iter().enumerate() {
                let style = styles[r][k % styles[r].len()].clone();
                out.extend(fill(r, &rows[r], &with(vars, row_vars), style)?);
            }
            Ok(())
        };
        once(Role::Opening, &mut out)?;
        if kind == "summary" {
            repeated(&self.ledger.categories, &base, &mut out)?;
        } else if grouped {
            for (group_vars, each) in &self.ledger.groups {
                let vars = with(&base, group_vars);
                for (i, role) in roles.iter().enumerate() {
                    if *role == Role::Group {
                        out.extend(fill(i, &rows[i], &vars, styles[i][0].clone())?);
                    }
                }
                repeated(each, &vars, &mut out)?;
                for (i, role) in roles.iter().enumerate() {
                    if *role == Role::Subtotal {
                        out.extend(fill(i, &rows[i], &vars, styles[i][0].clone())?);
                    }
                }
            }
        } else {
            repeated(&self.ledger.rows, &base, &mut out)?;
        }
        once(Role::Total, &mut out)?;
        Ok(Block::Grid {
            columns,
            header,
            rows: out,
            note: kind == "transactions" && self.ledger.hand_added,
        })
    }

    /// A run of text: its trailing `{.style}`, its `[spans]{.style}`, then its variables.
    fn finish_text(
        &self,
        content: Vec<RawInline>,
        line: usize,
    ) -> Result<(Option<String>, Vec<Inline>, Counts)> {
        let mut content = merge(content);
        let style = match trailing_style(&mut content) {
            Some(name) => Some(self.style(&name, line)?),
            None => None,
        };
        let content = self.spans(content, line)?;
        let mut counts = Counts::default();
        let content = self.fill(content, line, &mut counts)?;
        Ok((style, content, counts))
    }

    /// `[text]{.name}` as spans in `name`, at any depth.
    fn spans(&self, content: Vec<RawInline>, line: usize) -> Result<Vec<RawInline>> {
        let mut v: Vec<RawInline> = content
            .into_iter()
            .map(|i| {
                Ok(match i {
                    RawInline::Wrap(kind, kids) => {
                        RawInline::Wrap(kind, self.spans(merge(kids), line)?)
                    }
                    other => other,
                })
            })
            .collect::<Result<_>>()?;
        let mut out = Vec::new();
        let mut i = 0;
        while i < v.len() {
            let RawInline::Text(text) = &v[i] else {
                out.push(v[i].clone());
                i += 1;
                continue;
            };
            let Some(open) = text.find('[') else {
                out.push(v[i].clone());
                i += 1;
                continue;
            };
            let text = text.clone();
            match find_close(&v, i, open + 1) {
                None => {
                    // Not a span: keep the [ and look on after it.
                    out.push(RawInline::Text(text[..=open].to_string()));
                    v[i] = RawInline::Text(text[open + 1..].to_string());
                }
                Some(close) => {
                    if open > 0 {
                        out.push(RawInline::Text(text[..open].to_string()));
                    }
                    let end_text = match &v[close.at] {
                        RawInline::Text(t) => t.clone(),
                        _ => unreachable!("a close is in text"),
                    };
                    let mut inner = Vec::new();
                    if close.at == i {
                        inner.push(RawInline::Text(text[open + 1..close.bracket].to_string()));
                    } else {
                        inner.push(RawInline::Text(text[open + 1..].to_string()));
                        inner.extend(v[i + 1..close.at].iter().cloned());
                        inner.push(RawInline::Text(end_text[..close.bracket].to_string()));
                    }
                    let style = self.style(&close.style, line)?;
                    out.push(RawInline::Wrap(
                        Wrap::Span(style),
                        self.spans(merge(inner), line)?,
                    ));
                    v[close.at] = RawInline::Text(end_text[close.end..].to_string());
                    i = close.at;
                }
            }
        }
        Ok(merge(out))
    }

    fn fill(
        &self,
        content: Vec<RawInline>,
        line: usize,
        counts: &mut Counts,
    ) -> Result<Vec<Inline>> {
        let mut out = Vec::new();
        for i in content {
            match i {
                RawInline::Text(text) => {
                    let (text, c) =
                        vars::fill_counting(&text, self.vars).map_err(|e| MarkdownError {
                            line,
                            message: match e {
                                vars::FillError::Unknown(name) if name.starts_with('.') => {
                                    misplaced_style(&name)
                                }
                                vars::FillError::Unknown(name)
                                    if name.starts_with("row.") || name.starts_with("group.") =>
                                {
                                    format!(
                                        "{{{name}}} goes only in a table of your own after ::: transactions: {{row.…}} in the row that repeats for each transaction, {{group.…}} in the rows just above and below it"
                                    )
                                }
                                vars::FillError::Unknown(name) if name.starts_with("category.") => {
                                    format!(
                                        "{{{name}}} goes only in the row that repeats for each category, in a table of your own after ::: summary"
                                    )
                                }
                                e => e.to_string(),
                            },
                        })?;
                    counts.used += c.used;
                    counts.empty += c.empty;
                    if !text.is_empty() {
                        out.push(Inline::Text { text });
                    }
                }
                RawInline::Code(text) => out.push(Inline::Code { text }),
                RawInline::Break => out.push(Inline::Break),
                RawInline::Wrap(kind, kids) => {
                    let content = self.fill(kids, line, counts)?;
                    out.push(match kind {
                        Wrap::Strong => Inline::Strong { content },
                        Wrap::Emph => Inline::Emph { content },
                        Wrap::Strike => Inline::Strike { content },
                        Wrap::Span(style) => Inline::Span { style, content },
                        Wrap::Link(url) => Inline::Link { url, content },
                    });
                }
            }
        }
        Ok(out)
    }
}

/// Where a span's `]{.name}` is: in `v[at]`, the `]` at byte `bracket`, the text after it from
/// byte `end`.
struct Close {
    at: usize,
    bracket: usize,
    end: usize,
    style: String,
}

/// The `]{.name}` that closes a `[` opened in `v[from_at]` before byte `from`, at the same depth
/// of brackets.
fn find_close(v: &[RawInline], from_at: usize, from: usize) -> Option<Close> {
    let mut depth = 0usize;
    for (at, item) in v.iter().enumerate().skip(from_at) {
        let RawInline::Text(text) = item else {
            continue;
        };
        let start = if at == from_at { from } else { 0 };
        for (off, c) in text[start..].char_indices() {
            let pos = start + off;
            match c {
                '[' => depth += 1,
                ']' if depth > 0 => depth -= 1,
                ']' => {
                    let rest = &text[pos + 1..];
                    let after = rest.strip_prefix("{.")?;
                    let name_len = after.find('}')?;
                    let name = &after[..name_len];
                    if !is_style_name(name) {
                        return None;
                    }
                    return Some(Close {
                        at,
                        bracket: pos,
                        end: pos + 1 + 2 + name_len + 1,
                        style: name.to_string(),
                    });
                }
                _ => {}
            }
        }
    }
    None
}

/// `vars` and `more`.
fn with<'a>(vars: &HashMap<&'a str, String>, more: &VarList) -> HashMap<&'a str, String> {
    let mut v = vars.clone();
    v.extend(more.iter().map(|(k, v)| (*k, v.clone())));
    v
}

/// What a row of a `::: transactions` or `::: summary` table is.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Role {
    /// Above it all, once.
    Opening,
    /// At the start of each category.
    Group,
    /// For each transaction (or category).
    Repeat,
    /// At the end of each category.
    Subtotal,
    /// Below it all, once.
    Total,
}

fn align_name(a: &Alignment) -> &'static str {
    match a {
        Alignment::None => "none",
        Alignment::Left => "left",
        Alignment::Center => "center",
        Alignment::Right => "right",
    }
}

/// The `{name}` variables in some text, at any depth (not `{.style}`s, nor `{{` braces).
fn var_names(content: &[RawInline], out: &mut Vec<String>) {
    for i in content {
        match i {
            RawInline::Text(text) => {
                let mut rest = text.as_str();
                while let Some(at) = rest.find('{') {
                    let after = &rest[at + 1..];
                    if let Some(after_brace) = after.strip_prefix('{') {
                        rest = after_brace;
                        continue;
                    }
                    let Some(end) = after.find('}') else { break };
                    let name = after[..end].trim();
                    if !name.starts_with('.') {
                        out.push(name.to_string());
                    }
                    rest = &after[end + 1..];
                }
            }
            RawInline::Wrap(_, kids) => var_names(kids, out),
            RawInline::Code(_) | RawInline::Break => {}
        }
    }
}

/// Why a `{.name}` in the middle of text doesn't work, and where it goes.
fn misplaced_style(name: &str) -> String {
    format!(
        "{{{name}}} is a style, and a style goes in one of three places: at the end of a heading, paragraph or table cell, after a space (Total {{{name}}}); right after [some text] for part of a line ([some text]{{{name}}}); or after ::: for several blocks (::: {{{name}}} above them, ::: below)"
    )
}

/// A trailing `{.name}` after a space (or on its own), taken off the end of the text. Right after
/// a `]` it closes a span instead.
fn trailing_style(content: &mut Vec<RawInline>) -> Option<String> {
    let alone = content.len() == 1;
    let Some(RawInline::Text(text)) = content.last_mut() else {
        return None;
    };
    let trimmed = text.trim_end();
    let body = trimmed.strip_suffix('}')?;
    let at = body.rfind("{.")?;
    let name = &body[at + 2..];
    if !is_style_name(name) {
        return None;
    }
    let after_space = body[..at].ends_with(char::is_whitespace) || (at == 0 && alone);
    if !after_space {
        return None;
    }
    let name = name.to_string();
    let rest = body[..at].trim_end().to_string();
    if rest.is_empty() {
        content.pop();
        // A line break before it goes too.
        if matches!(content.last(), Some(RawInline::Break)) {
            content.pop();
        }
    } else {
        *text = rest;
    }
    Some(name)
}

/// Neighbouring text as one.
fn merge(content: Vec<RawInline>) -> Vec<RawInline> {
    let mut out: Vec<RawInline> = Vec::with_capacity(content.len());
    for i in content {
        match (out.last_mut(), i) {
            (Some(RawInline::Text(a)), RawInline::Text(b)) => a.push_str(&b),
            (_, RawInline::Text(b)) if b.is_empty() => {}
            (_, i) => out.push(i),
        }
    }
    out
}

/// A block as parsed, before styles and variables.
#[derive(Debug)]
enum RawBlock {
    Heading {
        level: u8,
        content: Vec<RawInline>,
        line: usize,
    },
    Para {
        content: Vec<RawInline>,
        line: usize,
    },
    List {
        ordered: bool,
        start: u64,
        items: Vec<Vec<RawBlock>>,
    },
    Quote(Vec<RawBlock>),
    Code(String),
    Rule,
    Table {
        align: Vec<Alignment>,
        header: Vec<Vec<RawInline>>,
        rows: Vec<Vec<Vec<RawInline>>>,
        line: usize,
        /// Each body row's line.
        row_lines: Vec<usize>,
    },
}

#[derive(Debug, Clone)]
enum RawInline {
    Text(String),
    Code(String),
    Break,
    Wrap(Wrap, Vec<RawInline>),
}

#[derive(Debug, Clone)]
enum Wrap {
    Strong,
    Emph,
    Strike,
    Span(String),
    Link(String),
}

/// The parser's events, as blocks.
struct Md<'a> {
    it: Peekable<OffsetIter<'a>>,
    text: &'a str,
    /// The line the text starts on.
    first: usize,
}

fn is_inline(e: &Event) -> bool {
    match e {
        Event::Text(_)
        | Event::Code(_)
        | Event::SoftBreak
        | Event::HardBreak
        | Event::InlineHtml(_)
        | Event::InlineMath(_)
        | Event::FootnoteReference(_)
        | Event::TaskListMarker(_) => true,
        Event::Start(t) => matches!(
            t,
            Tag::Emphasis
                | Tag::Strong
                | Tag::Strikethrough
                | Tag::Superscript
                | Tag::Subscript
                | Tag::Link { .. }
                | Tag::Image { .. }
        ),
        _ => false,
    }
}

impl Md<'_> {
    fn line(&self, offset: usize) -> usize {
        self.first
            + self.text[..offset.min(self.text.len())]
                .matches('\n')
                .count()
    }

    /// Blocks up to the end of what holds them (consumed) or of the text.
    fn blocks(&mut self) -> Vec<RawBlock> {
        let mut out = Vec::new();
        loop {
            let Some((e, _)) = self.it.peek() else {
                return out;
            };
            if is_inline(e) {
                // Text straight in a list item (a tight list).
                let start = self.it.peek().map_or(0, |(_, r)| r.start);
                let line = self.line(start);
                let content = self.loose_inlines();
                out.push(RawBlock::Para { content, line });
                continue;
            }
            let Some((e, range)) = self.it.next() else {
                return out;
            };
            let line = self.line(range.start);
            match e {
                Event::End(_) => return out,
                Event::Rule => out.push(RawBlock::Rule),
                Event::Html(h) | Event::DisplayMath(h) => out.push(RawBlock::Para {
                    content: vec![RawInline::Text(h.trim_end().to_string())],
                    line,
                }),
                Event::Start(tag) => match tag {
                    Tag::Paragraph => out.push(RawBlock::Para {
                        content: self.inlines(),
                        line,
                    }),
                    Tag::Heading { level, .. } => out.push(RawBlock::Heading {
                        level: level as u8,
                        content: self.inlines(),
                        line,
                    }),
                    Tag::BlockQuote(_) => out.push(RawBlock::Quote(self.blocks())),
                    Tag::CodeBlock(_) => {
                        let mut text = String::new();
                        for (e, _) in self.it.by_ref() {
                            match e {
                                Event::Text(t) => text.push_str(&t),
                                Event::End(_) => break,
                                _ => {}
                            }
                        }
                        out.push(RawBlock::Code(text.trim_end_matches('\n').to_string()));
                    }
                    Tag::List(start) => {
                        let mut items = Vec::new();
                        while let Some((e, _)) = self.it.next() {
                            match e {
                                Event::Start(Tag::Item) => items.push(self.blocks()),
                                Event::End(_) => break,
                                _ => {}
                            }
                        }
                        out.push(RawBlock::List {
                            ordered: start.is_some(),
                            start: start.unwrap_or(1),
                            items,
                        });
                    }
                    Tag::Table(align) => {
                        let mut header = Vec::new();
                        let mut rows = Vec::new();
                        let mut row_lines = Vec::new();
                        while let Some((e, range)) = self.it.next() {
                            match e {
                                Event::Start(Tag::TableHead) => header = self.row(),
                                Event::Start(Tag::TableRow) => {
                                    row_lines.push(self.line(range.start));
                                    rows.push(self.row());
                                }
                                Event::End(_) => break,
                                _ => {}
                            }
                        }
                        out.push(RawBlock::Table {
                            align,
                            header,
                            rows,
                            line,
                            row_lines,
                        });
                    }
                    Tag::HtmlBlock => {
                        let mut text = String::new();
                        for (e, _) in self.it.by_ref() {
                            match e {
                                Event::Html(t) | Event::Text(t) => text.push_str(&t),
                                Event::End(_) => break,
                                _ => {}
                            }
                        }
                        out.push(RawBlock::Para {
                            content: vec![RawInline::Text(text.trim_end().to_string())],
                            line,
                        });
                    }
                    // Anything else (footnotes, definitions…): what's in it, as blocks.
                    _ => out.extend(self.blocks()),
                },
                _ => {}
            }
        }
    }

    /// A table row's cells, up to its end (consumed).
    fn row(&mut self) -> Vec<Vec<RawInline>> {
        let mut cells = Vec::new();
        while let Some((e, _)) = self.it.next() {
            match e {
                Event::Start(Tag::TableCell) => cells.push(self.inlines()),
                Event::End(_) => break,
                _ => {}
            }
        }
        cells
    }

    /// Inlines up to the end of what holds them (consumed).
    fn inlines(&mut self) -> Vec<RawInline> {
        let mut out = Vec::new();
        while let Some((e, _)) = self.it.next() {
            match e {
                Event::End(_) => break,
                e => self.inline(e, &mut out),
            }
        }
        out
    }

    /// Inlines up to the next thing that isn't one (not consumed).
    fn loose_inlines(&mut self) -> Vec<RawInline> {
        let mut out = Vec::new();
        while self.it.peek().is_some_and(|(e, _)| is_inline(e)) {
            let (e, _) = self.it.next().expect("peeked");
            self.inline(e, &mut out);
        }
        out
    }

    fn inline(&mut self, e: Event, out: &mut Vec<RawInline>) {
        match e {
            Event::Text(t) | Event::InlineHtml(t) | Event::InlineMath(t) => {
                out.push(RawInline::Text(t.to_string()))
            }
            Event::Code(t) => out.push(RawInline::Code(t.to_string())),
            Event::SoftBreak => out.push(RawInline::Text(" ".into())),
            Event::HardBreak => out.push(RawInline::Break),
            Event::TaskListMarker(done) => {
                out.push(RawInline::Text(if done { "☑ " } else { "☐ " }.into()))
            }
            Event::FootnoteReference(name) => out.push(RawInline::Text(format!("[^{name}]"))),
            Event::Start(tag) => {
                let kids = self.inlines();
                match tag {
                    Tag::Strong => out.push(RawInline::Wrap(Wrap::Strong, kids)),
                    Tag::Emphasis => out.push(RawInline::Wrap(Wrap::Emph, kids)),
                    Tag::Strikethrough => out.push(RawInline::Wrap(Wrap::Strike, kids)),
                    Tag::Link { dest_url, .. } => {
                        out.push(RawInline::Wrap(Wrap::Link(dest_url.to_string()), kids))
                    }
                    // An image prints its description; anything else, what's in it.
                    _ => out.extend(kids),
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stylesheet::{self, STARTER_CSS};

    fn starter() -> Styles {
        stylesheet::parse(STARTER_CSS).unwrap()
    }

    fn vars() -> HashMap<&'static str, String> {
        HashMap::from([
            ("account.holder", "*Smith* Trust".to_string()),
            ("account.number", "123".to_string()),
            ("balance.opening", String::new()),
            ("balance.closing", String::new()),
            ("total.in", "R 10.00".to_string()),
        ])
    }

    fn body(text: &str) -> Body {
        render(text, &starter(), &vars(), &Ledger::placeholder()).unwrap()
    }

    fn text(t: &str) -> Inline {
        Inline::Text { text: t.into() }
    }

    #[test]
    fn variables_print_as_typed() {
        let b = body("Holder: {account.holder}");
        assert_eq!(
            b.blocks,
            [Block::Para {
                style: None,
                content: vec![text("Holder: *Smith* Trust")]
            }]
        );
    }

    #[test]
    fn styles_on_blocks_and_spans() {
        let b = body("# Statement {.accent}\n\nNote {.muted}\n\nPay [{total.in}]{.accent} now");
        assert_eq!(
            b.blocks,
            [
                Block::Heading {
                    level: 1,
                    style: Some("accent".into()),
                    content: vec![text("Statement")]
                },
                Block::Para {
                    style: Some("muted".into()),
                    content: vec![text("Note")]
                },
                Block::Para {
                    style: None,
                    content: vec![
                        text("Pay "),
                        Inline::Span {
                            style: "accent".into(),
                            content: vec![text("R 10.00")]
                        },
                        text(" now")
                    ]
                },
            ]
        );
        // Across formatting, and brackets that aren't spans stay as typed.
        let b = body("[**a** b]{.muted} [c] [d]");
        let Block::Para { content, .. } = &b.blocks[0] else {
            panic!()
        };
        assert_eq!(
            content,
            &[
                Inline::Span {
                    style: "muted".into(),
                    content: vec![
                        Inline::Strong {
                            content: vec![text("a")]
                        },
                        text(" b")
                    ]
                },
                text(" [c] [d]")
            ]
        );
    }

    #[test]
    fn unknown_styles_variables_and_blocks_are_refused_with_their_line() {
        let styles = starter();
        let e = check("ok\n\nNote {.nope}", &styles).unwrap_err();
        assert_eq!(e.line, 3);
        assert!(e.message.contains("no style nope"), "{e}");
        assert_eq!(check("a\n\n\n{nobody}", &styles).unwrap_err().line, 4);
        assert_eq!(check("::: tables", &styles).unwrap_err().line, 1);
        assert_eq!(check("x\n::: columns\na", &styles).unwrap_err().line, 2);
        assert!(check(":::", &styles).is_err());
        assert!(check("::: next", &styles).is_err());
        assert!(check("::: {.}\nx\n:::", &styles).is_err());
        assert!(check("::: {.panel} x\nx\n:::", &styles).is_err());
        // The old spelling says the new one.
        let e = check("::: style panel\nx\n:::", &styles).unwrap_err();
        assert!(e.message.contains("::: {.panel}"), "{e}");
        // A {.name} anywhere else says where it goes, not that it's no variable.
        for misplaced in ["Some {.muted} text", "Text{.muted}", "**{.muted}**"] {
            let e = check(misplaced, &styles).unwrap_err();
            assert!(e.message.contains("is a style"), "{misplaced}: {e}");
        }
        // On a line of its own it styles nothing.
        let e = check("{.panel}\n\nHello", &styles).unwrap_err();
        assert!(e.message.contains("::: {.panel}"), "{e}");
        assert!(check("Hello\n{.muted}", &styles).is_ok());
        // A styled line whose variables come out empty is still left out.
        let b = render(
            "{balance.opening} {.muted}\n\nx",
            &styles,
            &vars(),
            &Ledger::default(),
        )
        .unwrap();
        assert_eq!(b.blocks.len(), 1);
        assert!(check("::: columns 1 2\na\n:::", &styles).is_err());
        assert!(check("::: logo top", &styles).is_err());
        assert!(check("::: space 0", &styles).is_err());
        assert!(check("::: footer\n:::\n::: footer\n:::", &styles).is_err());
        assert!(check("::: {.panel}\n::: footer\n:::\n:::", &styles).is_err());
        // Right after ] it closes a span; without a space before it, it isn't a style.
        let b = render(
            "| [x]{.accent} |\n|---|\n| y |",
            &styles,
            &HashMap::new(),
            &Ledger::default(),
        )
        .unwrap();
        let Block::Table {
            header: Some(h), ..
        } = &b.blocks[0]
        else {
            panic!()
        };
        assert!(h[0].style.is_none());
        assert!(matches!(h[0].content[0], Inline::Span { .. }));
        // A {.name} that isn't a style name is just text, and a brace a variable.
        assert!(check("50% {.Off}", &styles).is_err());
        assert!(check(STARTER_BODY, &styles).is_ok());
        // ::: in a code block is text.
        assert!(check("```\n::: nope\n```", &styles).is_ok());
    }

    #[test]
    fn blocks_nest() {
        let b = body(
            "::: columns 2 1\nLeft\n::: next\n::: logo left 20\n:::\n\n::: transactions\n::: footer\nPage foot\n:::",
        );
        assert!(
            matches!(b.blocks[1], Block::Grid { .. }),
            "{:?}",
            b.blocks[1]
        );
        assert_eq!(
            b.blocks[..1],
            [Block::Columns {
                widths: vec![2, 1],
                columns: vec![
                    vec![Block::Para {
                        style: None,
                        content: vec![text("Left")]
                    }],
                    vec![Block::Logo {
                        position: "left".into(),
                        height_mm: 20
                    }],
                ]
            },]
        );
        assert_eq!(
            b.footer,
            [Block::Para {
                style: None,
                content: vec![text("Page foot")]
            }]
        );
    }

    #[test]
    fn empty_variables_drop_rows_paragraphs_and_items() {
        let b = body(
            "| | |\n|---|--:|\n| Number | {account.number} |\n| Opening | {balance.opening} |\n\nOpening: {balance.opening}\n\n- {balance.closing}\n- kept\n\n| | |\n|---|---|\n| Closing | {balance.closing} |",
        );
        let [
            Block::Table {
                header,
                rows,
                align,
                ..
            },
            Block::List { items, .. },
        ] = b.blocks.as_slice()
        else {
            panic!("{:?}", b.blocks)
        };
        assert!(header.is_none(), "an empty heading row is no heading row");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0][1].content, [text("123")]);
        assert_eq!(align, &["none", "right"]);
        assert_eq!(items.len(), 1);
    }

    #[test]
    fn tables_with_a_heading_row_keep_it_and_rows_fill_out() {
        let b = body("| A | B |\n|:-:|---|\n| 1 |\n");
        let [
            Block::Table {
                header,
                rows,
                align,
                ..
            },
        ] = b.blocks.as_slice()
        else {
            panic!()
        };
        assert_eq!(header.as_ref().unwrap().len(), 2);
        assert_eq!(rows[0].len(), 2);
        assert_eq!(align[0], "center");
    }

    // ---- ::: transactions and ::: summary tables ----

    fn row_vars(date: &str, desc: &str, cat: &str, cents: i64, balance: &str) -> VarList {
        vec![
            ("row.date", date.into()),
            ("row.effective_date", String::new()),
            ("row.description", desc.into()),
            ("row.category", cat.into()),
            ("row.amount", cents.to_string()),
            (
                "row.debit",
                if cents < 0 {
                    (-cents).to_string()
                } else {
                    String::new()
                },
            ),
            (
                "row.credit",
                if cents >= 0 {
                    cents.to_string()
                } else {
                    String::new()
                },
            ),
            ("row.balance", balance.into()),
        ]
    }

    fn sums(prefix: &str, name: &str, count: usize) -> VarList {
        let k = |s: &str| -> &'static str { Box::leak(format!("{prefix}.{s}").into_boxed_str()) };
        vec![
            (k("name"), name.into()),
            (k("count"), count.to_string()),
            (k("in"), "10".into()),
            (k("out"), "5".into()),
            (k("net"), "5".into()),
        ]
    }

    /// Three transactions: two in Rent, one in Food.
    fn ledger(running: bool) -> Ledger {
        let b = |s: &str| {
            if running {
                s.to_string()
            } else {
                String::new()
            }
        };
        let rent1 = row_vars("1 Mar", "Rent", "Rent", -500, &b("500"));
        let food = row_vars("2 Mar", "Shop", "Food", -100, &b("400"));
        let rent2 = row_vars("3 Mar", "Refund", "Rent", 50, &b("450"));
        let unbalanced = |mut r: VarList| {
            r.retain(|(k, _)| *k != "row.balance");
            r.push(("row.balance", String::new()));
            r
        };
        Ledger {
            rows: vec![rent1.clone(), food.clone(), rent2.clone()],
            groups: vec![
                (
                    sums("group", "Rent", 2),
                    vec![unbalanced(rent1), unbalanced(rent2)],
                ),
                (sums("group", "Food", 1), vec![unbalanced(food)]),
            ],
            categories: vec![sums("category", "Rent", 2), sums("category", "Food", 1)],
            running_balance: running,
            hand_added: false,
            figures: vec![
                ("balance.opening", b("1,000.00")),
                ("balance.closing", b("450.00")),
                ("total.in", "50.00".into()),
                ("total.out", "600.00".into()),
                ("total.net", "−550.00".into()),
            ],
        }
    }

    fn grid(text: &str, ledger: &Ledger) -> (Vec<GridColumn>, Option<GridRow>, Vec<GridRow>) {
        let mut v = vars();
        v.insert("count", "3".into());
        let b = render(text, &starter(), &v, ledger).unwrap();
        match b.blocks.into_iter().next() {
            Some(Block::Grid {
                columns,
                header,
                rows,
                ..
            }) => (columns, header, rows),
            other => panic!("{other:?}"),
        }
    }

    /// Each row's style and its cells' text.
    fn printed(rows: &[GridRow]) -> Vec<(String, Vec<String>)> {
        fn plain(content: &[Inline]) -> String {
            content
                .iter()
                .map(|i| match i {
                    Inline::Text { text } => text.clone(),
                    Inline::Strong { content } | Inline::Span { content, .. } => plain(content),
                    _ => String::new(),
                })
                .collect()
        }
        rows.iter()
            .map(|r| {
                (
                    r.style.clone().unwrap_or_default(),
                    r.cells.iter().map(|c| plain(&c.content)).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn the_built_in_transactions_table_follows_the_balances() {
        // With a running balance: brought forward, every row, totals, banded.
        let (columns, header, rows) = grid("::: transactions", &ledger(true));
        assert_eq!(columns.len(), 5);
        assert!(columns[1].fill, "the description takes the width");
        assert_eq!(header.unwrap().style.as_deref(), Some("grid-heading"));
        let p = printed(&rows);
        assert_eq!(
            p[0],
            (
                "grid-opening".into(),
                vec![
                    "Balance brought forward".into(),
                    "".into(),
                    "".into(),
                    "".into(),
                    "1,000.00".into()
                ]
            )
        );
        assert_eq!(p[1].0, "grid-row");
        assert_eq!(p[2].0, "grid-row-alt");
        assert_eq!(p[3].0, "grid-row");
        assert_eq!(p[2].1, ["2 Mar", "Shop", "100", "", "400"]);
        assert_eq!(
            p[4],
            (
                "grid-total".into(),
                vec![
                    "Totals".into(),
                    "".into(),
                    "600.00".into(),
                    "50.00".into(),
                    "450.00".into()
                ]
            )
        );
        // Without one: no balance column, and the brought-forward row (only in it) goes too.
        let (columns, _, rows) = grid("::: transactions", &ledger(false));
        assert_eq!(columns.len(), 4);
        let p = printed(&rows);
        assert_eq!(p.len(), 4);
        assert_eq!(p[0].1, ["1 Mar", "Rent", "500", ""]);
        assert_eq!(p[3].1, ["Totals", "", "600.00", "50.00"]);
    }

    #[test]
    fn group_rows_group_by_category_and_rows_take_turns_with_styles() {
        let text = "::: transactions\n\
            | Date | What | Amount | Balance | {.accent}\n\
            |---|---|--:|--:|\n\
            | Opening | | | {balance.opening} |\n\
            | {group.name} | | | |\n\
            | {row.date} | {row.description} | {row.amount} | {row.balance} | {.panel .details .muted}\n\
            | Subtotal ({group.count}) | | {group.net} | |\n\
            | Total | | {total.net} | |\n\
            :::\n";
        let (columns, header, rows) = grid(text, &ledger(true));
        assert_eq!(
            columns.len(),
            3,
            "grouped: no running balance, so no balance column"
        );
        assert_eq!(header.unwrap().style.as_deref(), Some("accent"));
        let p = printed(&rows);
        let styles: Vec<_> = p.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(
            styles,
            [
                // The opening row's only figure is in the balance column, so it's left out.
                "grid-group",
                "panel",
                "details",
                "grid-subtotal",
                "grid-group",
                "panel",
                "grid-subtotal",
                "grid-total",
            ]
        );
        assert!(
            rows[0].span && !rows[1].span,
            "a row with only its first cell spans"
        );
        assert_eq!(p[0].1[0], "Rent");
        assert_eq!(p[3].1, ["Subtotal (2)", "", "5"]);
        assert_eq!(p[5].1, ["2 Mar", "Shop", "-100"]);
    }

    #[test]
    fn the_summary_repeats_for_each_category() {
        let (_, _, rows) = grid("::: summary", &ledger(true));
        let p = printed(&rows);
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].1, ["Rent", "2", "10", "5", "5"]);
        assert_eq!(p[2].1, ["Total", "3", "50.00", "600.00", "−550.00"]);
        let own = "::: summary\n| Category | Net |\n|---|--:|\n| {category.name} | {category.net} | {.muted}\n:::";
        let (columns, _, rows) = grid(own, &ledger(true));
        assert!(columns[0].fill);
        assert_eq!(
            printed(&rows)
                .iter()
                .map(|r| r.0.as_str())
                .collect::<Vec<_>>(),
            ["muted", "muted"]
        );
    }

    #[test]
    fn rows_take_a_style_after_their_closing_pipe_in_any_table() {
        let b = body("| A | B | {.accent}\n|---|---|\n| 1 | 2 | {.muted}\n| 3 | 4 |\n");
        let [
            Block::Table {
                header_style,
                row_styles,
                rows,
                ..
            },
        ] = b.blocks.as_slice()
        else {
            panic!("{:?}", b.blocks)
        };
        assert_eq!(header_style.as_deref(), Some("accent"));
        assert_eq!(row_styles, &[Some("muted".into()), None]);
        assert_eq!(rows[0].len(), 2, "the style isn't a cell");
        // In a code block it's just text.
        let b = body("```\n| a | {.muted}\n```");
        assert_eq!(
            b.blocks,
            [Block::CodeBlock {
                text: "| a | {.muted}".into()
            }]
        );
    }

    #[test]
    fn table_mistakes_are_refused_with_their_line() {
        let styles = starter();
        let message = |text: &str| check(text, &styles).unwrap_err();
        let t = |rows: &str| format!("::: transactions\n| A | B |\n|---|---|\n{rows}:::\n");
        let e = message(&t("| x | y |\n"));
        assert!(
            e.line == 2 && e.message.contains("needs a row that repeats"),
            "{e}"
        );
        let e = message(&t("| {row.date} | |\n| {row.amount} | |\n"));
        assert!(
            e.line == 5 && e.message.contains("only one row repeats"),
            "{e}"
        );
        let e = message(&t("| {group.name} | |\n| Once | |\n| {row.date} | |\n"));
        assert!(
            e.line == 5 && e.message.contains("above the {group.…} rows"),
            "{e}"
        );
        let e = message(&t("| {row.date} | |\n| Total | |\n| {group.net} | |\n"));
        assert!(e.line == 6, "{e}");
        let e = message(&t("| {row.date} | {group.name} |\n"));
        assert!(e.message.contains("can't use {group.…}"), "{e}");
        let e = message("::: transactions\n| {row.date} |\n|---|\n| x |\n:::");
        assert!(e.message.contains("heading row prints once"), "{e}");
        let e = message(&t("| Once | | {.muted .accent}\n| {row.date} | |\n"));
        assert!(e.line == 4 && e.message.contains("take turns"), "{e}");
        let e = message(&t("| {row.date} | | {.nope}\n"));
        assert!(e.message.contains("no style nope"), "{e}");
        let e = message(&t("| {row.date} | {category.name} |\n"));
        assert!(e.message.contains("::: summary"), "{e}");
        let e = message("::: summary\n| A |\n|---|\n| {row.date} |\n:::");
        assert!(e.message.contains("::: transactions"), "{e}");
        let e = message("Paid on {row.date}");
        assert!(e.message.contains("::: transactions"), "{e}");
        let e = message("::: transactions\n| A |\n|---|\n| {row.date} |\n\nMore text\n:::");
        assert!(e.message.contains("holds just the table"), "{e}");
        let e = message("::: transactions\n| A |\n|---|\n| {row.date} |\n");
        assert!(e.message.contains("ends with a line of :::"), "{e}");
        assert!(
            message("| a | b | {.a .b}\n|---|---|\n")
                .message
                .contains("take turns")
        );
        // Alone, and with nothing after them, they still stand alone.
        assert!(check("::: transactions\n\nText\n\n::: summary", &styles).is_ok());
        assert!(
            check(TRANSACTIONS_TABLE, &styles).is_err(),
            "{{row.…}} outside the block"
        );
        assert!(
            check(
                &format!(
                    "::: transactions\n{TRANSACTIONS_TABLE}:::\n::: summary\n{SUMMARY_TABLE}:::"
                ),
                &styles
            )
            .is_ok()
        );
    }
}
