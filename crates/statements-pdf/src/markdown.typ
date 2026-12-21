// The layout for Markdown templates. Everything comes from /data.json (statements-pdf data.rs);
// `data.markdown` is the template's text, parsed (markdown.rs): blocks and inlines, each a
// dictionary whose `t` says what it is, with its variables filled in and its styles by name.
//
// The page (margins, letterhead, footer with the provenance line) is as statement.typ has it; the
// rest is the template's text, in order. The transactions and summary tables come ready made, as
// `grid` blocks: their rows repeated and filled in, each with its style.

#let data = json("/data.json")
#let opt = data.options
#let md = data.markdown
#let styles = md.styles
#let muted = rgb("#5f5f5f")
#let rule = 0.5pt + luma(175)

// Text in a style's look (stylesheet.rs): its font, size, colour, bold and italic, where the
// style gives them; the rest comes from around it.
#let look(st, body) = {
  let args = (:)
  if st.font != none { args.font = st.font }
  if st.size != none { args.size = st.size * 1pt }
  if st.color != none { args.fill = rgb(st.color) }
  if st.bold != none { args.weight = if st.bold { "bold" } else { "regular" } }
  if st.italic != none { args.style = if st.italic { "italic" } else { "normal" } }
  text(..args, body)
}
// A block in a style: its text's look, in its box if it has one.
#let in-style(name, body) = {
  let s = styles.at(name)
  let inner = look(s, body)
  if s.border_color == none and s.fill == none and s.padding_pt == 0 {
    block(width: 100%, inner)
  } else {
    block(
      width: 100%,
      inset: s.padding_pt * 1pt,
      fill: if s.fill != none { rgb(s.fill) },
      stroke: if s.border_color != none { s.border_pt * 1pt + rgb(s.border_color) },
      radius: s.radius_pt * 1pt,
      inner,
    )
  }
}
// Figures line up in columns.
#let amt(s) = text(number-width: "tabular", s)

#set document(title: "Statement – " + data.account.name, author: data.organisation)
#set text(font: opt.font, size: 9.5pt, lang: "en")

// A table row's cells in its style (or as they are, with `none`): its fill, its border as a line
// above and below, and its text's look. `body(c, x)` lays out cell `c` of column `x`; a row that
// `span`s is its first cell across all `ncol` columns.
#let styled-cells(style, cells, body, span: false, ncol: 1) = {
  let s = if style != none { styles.at(style) }
  let fill = if s != none and s.fill != none { rgb(s.fill) }
  let line = if s != none and s.border_color != none { s.border_pt * 1pt + rgb(s.border_color) }
  // As lines of the table (not the cells' strokes, which would also draw at page breaks).
  let rules = if line != none { (table.hline(stroke: line),) } else { () }
  let wrap(x) = if s != none { look(s, x) } else { x }
  let row = if span {
    (table.cell(colspan: ncol, fill: fill, wrap(body(cells.at(0), 0))),)
  } else {
    cells.enumerate().map(((x, c)) => table.cell(fill: fill, wrap(body(c, x))))
  }
  rules + row + rules
}
// Ends a table: an empty row of no height, so a rule under its last row isn't the table's bottom
// edge (which Typst draws again at the foot of every page the table runs over).
#let table-end(ncol) = table.cell(colspan: ncol, inset: 0pt, [])

// ---- the template's text ----

#let side(a) = if a == "right" { right } else if a == "center" { center } else { left }

// One node, block or inline (one function, so it can call itself for what's in it).
#let node(n) = {
  let all(xs) = [#for x in xs { node(x) }]
  let t = n.t
  // Inlines.
  if t == "text" { text(n.text) }
  else if t == "code" { raw(n.text) }
  else if t == "strong" { strong(all(n.content)) }
  else if t == "emph" { emph(all(n.content)) }
  else if t == "strike" { strike(all(n.content)) }
  else if t == "span" { look(styles.at(n.style), all(n.content)) }
  else if t == "link" { link(n.url, all(n.content)) }
  else if t == "break" { linebreak() }
  // Blocks.
  else if t == "heading" {
    let name = if n.style != none { n.style } else if n.level == 1 { "title" } else if n.level == 2 { "heading" } else { "subheading" }
    block(above: 1.1em, below: 0.6em, sticky: true, in-style(name, all(n.content)))
  }
  else if t == "para" {
    if n.style != none { in-style(n.style, all(n.content)) } else { block(all(n.content)) }
  }
  else if t == "list" {
    let items = n.items.map(all)
    if n.ordered { enum(start: n.start, ..items) } else { list(..items) }
  }
  else if t == "quote" {
    block(inset: (left: 8pt, y: 2pt), stroke: (left: 1.5pt + luma(190)), all(n.blocks))
  }
  else if t == "code_block" { raw(n.text, block: true) }
  else if t == "rule" { line(length: 100%, stroke: rule) }
  else if t == "table" {
    let ncol = n.align.len()
    let figures = n.align.contains("right")
    // Text columns fill the width (the last one takes what's left); figures sit beside their labels.
    let widths = range(ncol).map(i => if i == ncol - 1 and not figures { 1fr } else { auto })
    let content(c, default) = {
      let name = if c.style != none { c.style } else { default }
      let body = all(c.content)
      if name != none { look(styles.at(name), body) } else { body }
    }
    let body(c, x) = {
      let d = if n.header == none { if x == 0 { "label" } else { "value" } } else { none }
      let b = content(c, d)
      if n.align.at(x) == "right" { amt(b) } else { b }
    }
    table(
      columns: widths,
      stroke: none,
      inset: (x: 0pt, y: 3pt),
      column-gutter: 14pt,
      align: (x, y) => side(n.align.at(x)),
      ..if n.header != none {
        (
          table.header(..styled-cells(n.header_style, n.header, (c, x) => strong(content(c, none)))),
          table.hline(stroke: rule),
        )
      },
      ..n.rows.zip(n.row_styles).map(((row, st)) => styled-cells(st, row, body)).flatten(),
      table-end(ncol),
    )
  }
  else if t == "grid" {
    let ncol = n.columns.len()
    let body(c, x) = {
      let b = all(c.content)
      let b = if c.style != none { look(styles.at(c.style), b) } else { b }
      if n.columns.at(x).align == "right" { amt(b) } else { b }
    }
    let row(r) = styled-cells(r.style, r.cells, body, span: r.span, ncol: ncol)
    look(styles.grid, table(
      columns: n.columns.map(c => if c.fill { 1fr } else { auto }),
      stroke: none,
      inset: (x: 5pt, y: 4pt),
      align: (x, y) => side(n.columns.at(x).align),
      ..if n.header != none { (table.header(..row(n.header)),) },
      ..n.rows.map(row).flatten(),
      table-end(ncol),
    ))
    if n.note {
      v(4pt)
      text(size: 8pt, fill: muted)[\* Added by hand (e.g. part of a split), not from a bank statement.]
    }
  }
  else if t == "columns" {
    grid(
      columns: n.widths.map(w => w * 1fr),
      column-gutter: 14pt,
      ..n.columns.map(all),
    )
  }
  else if t == "styled" { in-style(n.style, all(n.blocks)) }
  else if t == "logo" {
    if data.logo != none {
      let file = "/" + data.logo
      if n.position == "stretch" { image(file, width: 100%) }
      else { align(side(n.position), image(file, height: n.height_mm * 1mm)) }
    }
  }
  else if t == "page_break" { pagebreak(weak: true) }
  else if t == "space" { v(n.pt * 1pt) }
}
#let all-blocks(xs) = [#for x in xs { node(x) }]

// The body style covers everything, the page footer included.
#show: body => look(styles.body, body)

// A letterhead PDF behind the pages, full size (scaled to fit if its page size differs): one of
// its pages behind the first page, and maybe one behind the rest. The margins keep the
// statement clear of it.
#let letterhead = data.letterhead
#let foot = styles.footer
#set page(
  paper: "a4",
  margin: (left: opt.margin_left_mm * 1mm, right: opt.margin_right_mm * 1mm, top: opt.margin_top_mm * 1mm, bottom: opt.margin_bottom_mm * 1mm),
  background: if letterhead != none {
    context {
      let p = if here().page() == 1 { letterhead.first } else { letterhead.later }
      if p != none { image("/" + letterhead.file, page: p, width: 100%, height: 100%, fit: "contain") }
    }
  },
  footer: context look(foot, {
    line(length: 100%, stroke: rule)
    v(-4pt)
    if md.footer.len() > 0 { all-blocks(md.footer) }
    grid(
      columns: (1fr, auto),
      column-gutter: 12pt,
      // Every statement prints the provenance line.
      text(weight: "regular", style: "normal", data.provenance),
      text(weight: "regular", style: "normal")[Page #counter(page).display("1 of 1", both: true)],
    )
  }),
)

#all-blocks(md.blocks)
