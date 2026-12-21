//! A Markdown template's styles, written as CSS: a small part of it, for what a statement needs.
//!
//! ```css
//! /* The built-in title style, bigger and in the accent colour. */
//! .title { font-size: 20pt; color: #1f3b57; }
//!
//! .details, .panel { padding: 9pt; border-radius: 2pt; }
//! .details { border: 0.5pt solid #afafaf; }
//! .panel { background-color: #f5f5f5; }
//! ```
//!
//! - A rule's selectors are style names, `.name`, as the text uses them (`{.name}`,
//!   `::: {.name}`); a comma between them gives several styles the same declarations.
//! - The built-in styles ([`BUILTIN_STYLES`]) start as [`BUILTIN_CSS`] has them; the template's
//!   rules change what they say, property by property. A name may have several rules: later ones
//!   win.
//! - Text properties a style doesn't give come from around it, as in CSS: an `{.accent}` span in a
//!   heading keeps the heading's size. Box properties belong to the block in the style alone, and
//!   are left out for a span. On a table row, `background-color` fills the row and `border` draws
//!   a line above and below it; padding and corners don't apply.
//! - Only [`PROPERTIES`], with the values they list; anything else is refused, with its line.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::{FONTS, normalize_color};

/// What's wrong with a stylesheet, and on which line (1-based).
pub use crate::markdown::MarkdownError as StylesheetError;

type Result<T> = std::result::Result<T, StylesheetError>;

fn err<T>(line: usize, message: impl Into<String>) -> Result<T> {
    Err(StylesheetError {
        line,
        message: message.into(),
    })
}

/// How text and blocks in a style look. `None`: what's around it (text), or nothing (box).
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Style {
    /// One of [`FONTS`]' families.
    pub font: Option<String>,
    /// In points, in half points.
    pub size: Option<f64>,
    /// `#rrggbb`.
    pub color: Option<String>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    /// `#rrggbb`; `None`: no border.
    pub border_color: Option<String>,
    /// The border's thickness, in points.
    pub border_pt: f64,
    /// `#rrggbb`; `None`: no fill.
    pub fill: Option<String>,
    /// Space inside the box, in points.
    pub padding_pt: f64,
    /// The box's corners, in points.
    pub radius_pt: f64,
}

impl Default for Style {
    /// Nothing given: text as around it, no box.
    fn default() -> Style {
        Style {
            font: None,
            size: None,
            color: None,
            bold: None,
            italic: None,
            border_color: None,
            border_pt: 0.5,
            fill: None,
            padding_pt: 0.0,
            radius_pt: 0.0,
        }
    }
}

/// Every style by name.
pub type Styles = BTreeMap<String, Style>;

/// The styles every Markdown template has, with what uses them. A template can change how they
/// look (and add its own), but not take them away.
pub const BUILTIN_STYLES: [(&str, &str); 16] = [
    ("body", "All text, unless something else says otherwise"),
    ("title", "# headings"),
    ("heading", "## headings"),
    ("subheading", "### headings and smaller"),
    ("label", "The first column of a table without a heading row"),
    (
        "value",
        "The other columns of a table without a heading row",
    ),
    ("muted", "Quieter text, e.g. a paragraph ending {.muted}"),
    (
        "footer",
        "The ::: footer text, the provenance line and page number",
    ),
    (
        "grid",
        "The ::: transactions and ::: summary tables, all of them",
    ),
    ("grid-heading", "Those tables' heading row"),
    (
        "grid-opening",
        "Their rows above the repeating row, printed once (e.g. the opening balance)",
    ),
    (
        "grid-group",
        "Their rows just above the repeating row, at the start of each category, when grouped",
    ),
    ("grid-row", "The repeating rows: the 1st, 3rd, 5th…"),
    ("grid-row-alt", "The repeating rows: the 2nd, 4th, 6th…"),
    (
        "grid-subtotal",
        "Their rows just below the repeating row, at the end of each category, when grouped",
    ),
    (
        "grid-total",
        "Their rows below the repeating row, printed once (e.g. totals)",
    ),
];

/// How the built-in styles look unless the template says otherwise.
pub const BUILTIN_CSS: &str = "\
.body { font-size: 9.5pt; color: #000000; }
.title { font-size: 17pt; font-weight: bold; }
.heading { font-size: 12pt; font-weight: bold; }
.subheading { font-size: 10pt; font-weight: bold; }
.label { color: #5f5f5f; }
.value { }
.muted { color: #5f5f5f; }
.footer { font-size: 7.5pt; color: #5f5f5f; }
.grid { }
.grid-heading { background-color: #1f3b57; color: #ffffff; font-weight: bold; }
.grid-opening { color: #5f5f5f; }
.grid-group { font-weight: bold; }
.grid-row { }
.grid-row-alt { background-color: #f5f5f5; }
.grid-subtotal { color: #5f5f5f; }
.grid-total { font-weight: bold; border: 0.5pt solid #afafaf; }
";

/// The styles a new Markdown template starts with: a grey box for details, a shaded panel, and
/// an accent colour.
pub const STARTER_CSS: &str = "\
/* The built-in styles (body, title, heading, label, footer, ...) can be changed here too,
   e.g. .title { font-size: 20pt; } */

.details {
  border: 0.5pt solid #afafaf;
  border-radius: 2pt;
  padding: 9pt;
}

.panel {
  background-color: #f5f5f5;
  border-radius: 2pt;
  padding: 9pt;
}

.accent {
  color: #1f3b57;
  font-weight: bold;
}
";

/// The properties a stylesheet can use, with their values (for the template editor).
pub const PROPERTIES: [(&str, &str); 11] = [
    ("font-family", "One of the fonts, e.g. \"Liberation Sans\""),
    ("font-size", "5pt to 48pt, in half points, e.g. 9.5pt"),
    ("font-weight", "normal or bold"),
    ("font-style", "normal or italic"),
    ("color", "The text's colour, e.g. #1f3b57"),
    ("background-color", "A block's fill, e.g. #f5f5f5, or none"),
    (
        "border",
        "Around a block: a thickness, solid, and a colour, e.g. 0.5pt solid #afafaf; or none",
    ),
    ("border-width", "0.25pt to 4pt, in quarter points"),
    ("border-color", "The border's colour, or none"),
    ("border-radius", "Rounded corners: 0pt to 20pt"),
    ("padding", "Space inside a block's box: 0pt to 40pt"),
];

/// Most styles a template can name (the built-in ones included).
pub const MAX_STYLES: usize = 40;
/// Longest style name.
pub const MAX_STYLE_NAME: usize = 30;
/// Longest stylesheet, in characters.
pub const MAX_STYLESHEET: usize = 20_000;

/// Whether `name` can name a style: lower case letters, digits and `-`, starting with a letter.
pub fn is_style_name(name: &str) -> bool {
    name.len() <= MAX_STYLE_NAME
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The built-in styles alone, as they look unless a template says otherwise.
pub fn builtin() -> Styles {
    let mut styles = Styles::new();
    apply(BUILTIN_CSS, &mut styles).expect("the built-in stylesheet is fine");
    styles
}

/// The styles `css` gives, over the built-in ones: checked, or what's wrong and where.
pub fn parse(css: &str) -> Result<Styles> {
    if css.chars().count() > MAX_STYLESHEET {
        return err(
            1,
            format!("styles can be at most {MAX_STYLESHEET} characters"),
        );
    }
    let mut styles = builtin();
    apply(css, &mut styles)?;
    if styles.len() > MAX_STYLES {
        return err(
            1,
            format!("a template can have at most {MAX_STYLES} styles"),
        );
    }
    Ok(styles)
}

/// `css`'s rules, applied to `styles` in order (a name not there yet starts empty).
fn apply(css: &str, styles: &mut Styles) -> Result<()> {
    for rule in rules(css)? {
        for name in &rule.names {
            let style = styles.entry(name.clone()).or_default();
            for d in &rule.declarations {
                declare(style, d)?;
            }
        }
    }
    Ok(())
}

// ---- reading the CSS ----

struct Rule {
    names: Vec<String>,
    declarations: Vec<Declaration>,
}

struct Declaration {
    property: String,
    value: String,
    line: usize,
}

/// `css`, without its comments (each in place of a space, so lines stay where they were).
fn uncommented(css: &str) -> Result<String> {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(at) = rest.find("/*") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        let Some(end) = after.find("*/") else {
            let line = css[..css.len() - rest.len() + at].matches('\n').count() + 1;
            return err(line, "this comment isn't closed: end it with */");
        };
        out.push(' ');
        out.extend(after[..end].chars().filter(|&c| c == '\n'));
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

fn rules(css: &str) -> Result<Vec<Rule>> {
    let css = uncommented(css)?;
    let mut out = Vec::new();
    let mut line = 1;
    let mut chars = css.chars().peekable();
    loop {
        // The selectors, up to {.
        let mut selectors = String::new();
        // Where the rule starts, for mistakes in its selectors.
        let mut start = line;
        loop {
            match chars.next() {
                None if selectors.trim().is_empty() => return Ok(out),
                None => return err(start, format!("{} needs a {{ after it", selectors.trim())),
                Some('{') => break,
                Some(c @ ('}' | ';' | ':')) => {
                    return err(
                        line,
                        format!("a {c} outside a rule: a rule is like .name {{ color: #1f3b57; }}"),
                    );
                }
                Some(c) => {
                    if selectors.trim().is_empty() {
                        start = line;
                    }
                    if c == '\n' {
                        line += 1;
                    }
                    selectors.push(c);
                }
            }
        }
        let names = selector_names(&selectors, start)?;
        // The declarations, up to }.
        let mut declarations = Vec::new();
        let mut current = String::new();
        let mut current_line = line;
        loop {
            match chars.next() {
                None => return err(line, "this rule isn't closed: end it with }"),
                Some('{') => return err(line, "a { inside a rule: rules don't nest"),
                Some(c @ (';' | '}')) => {
                    if !current.trim().is_empty() {
                        declarations.push(declaration(&current, current_line)?);
                    }
                    current.clear();
                    if c == '}' {
                        break;
                    }
                }
                Some(c) => {
                    if current.trim().is_empty() {
                        current_line = line;
                    }
                    if c == '\n' {
                        line += 1;
                    }
                    current.push(c);
                }
            }
        }
        out.push(Rule {
            names,
            declarations,
        });
    }
}

fn selector_names(selectors: &str, line: usize) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for s in selectors.split(',') {
        let s = s.trim();
        let Some(name) = s.strip_prefix('.') else {
            return err(
                line,
                if s.is_empty() {
                    "a rule needs a style's name before its {, e.g. .panel {".to_string()
                } else {
                    format!(
                        "{s} isn't a style: name one with a dot, e.g. .{}",
                        s.trim_start_matches(|c: char| !c.is_ascii_alphabetic())
                            .to_ascii_lowercase()
                    )
                },
            );
        };
        if !is_style_name(name) {
            return err(
                line,
                format!(
                    "{s} can't name a style: lower case letters, digits and -, starting with a letter, at most {MAX_STYLE_NAME}"
                ),
            );
        }
        names.push(name.to_string());
    }
    Ok(names)
}

fn declaration(text: &str, line: usize) -> Result<Declaration> {
    let Some((property, value)) = text.split_once(':') else {
        return err(
            line,
            format!("{} needs a value: property: value;", text.trim()),
        );
    };
    let property = property.trim().to_ascii_lowercase();
    let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if value.is_empty() {
        return err(line, format!("{property} needs a value"));
    }
    Ok(Declaration {
        property,
        value,
        line,
    })
}

// ---- what the declarations mean ----

fn declare(style: &mut Style, d: &Declaration) -> Result<()> {
    let v = d.value.as_str();
    match d.property.as_str() {
        "font-family" => {
            let family = v.trim_matches(|c| c == '"' || c == '\'');
            let fonts: Vec<_> = FONTS.iter().map(|(f, _)| format!("\"{f}\"")).collect();
            let found = FONTS.iter().find(|(f, _)| f.eq_ignore_ascii_case(family));
            style.font = Some(
                need(d, found, &format!("one of the fonts: {}", fonts.join(", ")))?
                    .0
                    .to_string(),
            );
        }
        "font-size" => {
            let size = points(v).filter(|s| (5.0..=48.0).contains(s) && (s * 2.0).fract() == 0.0);
            style.size = Some(need(d, size, "5pt to 48pt, in half points, e.g. 9.5pt")?);
        }
        "font-weight" => {
            let bold = match v {
                "bold" | "700" => Some(true),
                "normal" | "400" => Some(false),
                _ => None,
            };
            style.bold = Some(need(d, bold, "normal or bold")?);
        }
        "font-style" => {
            let italic = match v {
                "italic" => Some(true),
                "normal" => Some(false),
                _ => None,
            };
            style.italic = Some(need(d, italic, "normal or italic")?);
        }
        "color" => style.color = Some(need(d, color(v), "a colour like #1f3b57")?),
        "background-color" | "background" => {
            style.fill = need(d, color_or_none(v), "a colour like #f5f5f5, or none")?;
        }
        "border-color" => {
            style.border_color = need(d, color_or_none(v), "a colour like #afafaf, or none")?;
        }
        "border-width" => {
            style.border_pt = need(d, border_width(v), "0.25pt to 4pt, in quarter points")?;
        }
        "border" => {
            let border = border(v);
            let what = "a thickness, solid and a colour, e.g. 0.5pt solid #afafaf; or none";
            match need(d, border, what)? {
                None => style.border_color = None,
                Some((width, colour)) => {
                    style.border_color = Some(colour);
                    if let Some(w) = width {
                        style.border_pt = w;
                    }
                }
            }
        }
        "border-radius" => {
            let r = points(v).filter(|r| (0.0..=20.0).contains(r));
            style.radius_pt = need(d, r, "0pt to 20pt")?;
        }
        "padding" => {
            let p = points(v).filter(|p| (0.0..=40.0).contains(p));
            style.padding_pt = need(d, p, "0pt to 40pt, e.g. 9pt")?;
        }
        p => {
            let known: Vec<_> = PROPERTIES.iter().map(|(p, _)| *p).collect();
            return err(
                d.line,
                format!("there's no {p} here (styles can use {})", known.join(", ")),
            );
        }
    }
    Ok(())
}

/// The value, or what it should have been.
fn need<T>(d: &Declaration, value: Option<T>, what: &str) -> Result<T> {
    value.ok_or_else(|| StylesheetError {
        line: d.line,
        message: format!("{}: {} isn't {what}", d.property, d.value),
    })
}

/// `none`, or a border's thickness (maybe), `solid` (maybe) and colour, in any order.
fn border(v: &str) -> Option<Option<(Option<f64>, String)>> {
    if v == "none" {
        return Some(None);
    }
    let (mut width, mut colour) = (None, None);
    for part in v.split(' ') {
        if part == "solid" {
            continue;
        } else if let Some(w) = border_width(part) {
            width = Some(w);
        } else {
            colour = Some(color(part)?);
        }
    }
    Some(Some((width, colour?)))
}

/// `9.5pt` (or `0`) in points.
fn points(v: &str) -> Option<f64> {
    if v == "0" {
        return Some(0.0);
    }
    let n: f64 = v.strip_suffix("pt")?.parse().ok()?;
    n.is_finite().then_some(n)
}

fn border_width(v: &str) -> Option<f64> {
    points(v).filter(|w| (0.25..=4.0).contains(w) && (w * 4.0).fract() == 0.0)
}

/// A `#rgb` or `#rrggbb` colour, as `#rrggbb`.
fn color(v: &str) -> Option<String> {
    v.starts_with('#').then(|| normalize_color(v)).flatten()
}

/// A colour, or `none`: `None` when it's neither.
fn color_or_none(v: &str) -> Option<Option<String>> {
    if v == "none" || v == "transparent" {
        Some(None)
    } else {
        color(v).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_builtin_and_starter_sheets_read() {
        let b = builtin();
        assert_eq!(b.keys().map(String::as_str).collect::<Vec<_>>(), {
            let mut names: Vec<_> = BUILTIN_STYLES.iter().map(|(n, _)| *n).collect();
            names.sort();
            names
        });
        assert_eq!(b["title"].size, Some(17.0));
        assert_eq!(b["title"].bold, Some(true));
        assert_eq!(b["title"].color, None, "the title's colour is the body's");
        let s = parse(STARTER_CSS).unwrap();
        assert_eq!(s["details"].border_color.as_deref(), Some("#afafaf"));
        assert_eq!(s["details"].padding_pt, 9.0);
        assert_eq!(s["panel"].fill.as_deref(), Some("#f5f5f5"));
        assert_eq!(s["accent"].color.as_deref(), Some("#1f3b57"));
        assert_eq!(s["accent"].size, None);
    }

    #[test]
    fn rules_change_builtins_property_by_property_and_later_ones_win() {
        let s = parse(
            ".title { color: #ABC }\n.a, .b { font-style: italic; font-family: 'liberation sans' }\n\
             .b { font-style: normal; border: 1pt #000; }\n.b { border: none; padding: 0 }",
        )
        .unwrap();
        assert_eq!(s["title"].size, Some(17.0), "kept from the built-in");
        assert_eq!(s["title"].color.as_deref(), Some("#aabbcc"));
        assert_eq!(s["a"].italic, Some(true));
        assert_eq!(s["a"].font.as_deref(), Some("Liberation Sans"));
        assert_eq!(s["b"].italic, Some(false));
        assert_eq!(s["b"].border_pt, 1.0);
        assert_eq!(s["b"].border_color, None);
    }

    #[test]
    fn mistakes_are_refused_with_their_line() {
        let line = |css: &str| parse(css).unwrap_err().line;
        assert_eq!(line(".a {\n  colour: red;\n}"), 2);
        assert_eq!(line("/* a\ncomment */\n.a { color: red }"), 3);
        assert_eq!(line("\n\nh1 { color: #000 }"), 3);
        assert_eq!(line(".a { font-size: 9.3pt }"), 1);
        assert_eq!(line(".a {\n\n font-size: 60pt }"), 3);
        assert_eq!(line(".a { color: #000 "), 1);
        assert_eq!(line(".a { .b { } }"), 1);
        assert_eq!(line(".a { color }"), 1);
        assert_eq!(line(".A { color: #000 }"), 1);
        assert_eq!(line("\n/* open"), 2);
        assert_eq!(line("color: #000;"), 1);
        for bad in [
            ".a { padding: 41pt }",
            ".a { padding: 9px }",
            ".a { border-width: 0.3pt }",
            ".a { border: 1pt solid }",
            ".a { font-family: Comic Sans }",
            ".a { font-weight: 300 }",
            ".a { color: red }",
            ".a { color: #12345 }",
            ".a { background-color: }",
            ".a { font-size: NaNpt }",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert!(parse("").is_ok());
        assert!(parse(".a{}.b{color:#000;;}").is_ok());
        let many: String = (0..MAX_STYLES).map(|i| format!(".s{i} {{}}\n")).collect();
        assert!(parse(&many).is_err());
    }
}
