// The statement layout. Everything comes from /data.json (statements-pdf data.rs): strings are
// ready to print, totals are already worked out, and the template's styles say how text and
// blocks look.
//
// From the top: the logo and title, the template's field blocks one under the other (e.g. the
// account's details, then a summary of the balances), the totals by category (when asked for),
// then the rows in the template's columns.

#let data = json("/data.json")
#let opt = data.options
#let ts = opt.text_styles
#let muted = rgb("#5f5f5f")
#let rule = 0.5pt + luma(175)
// The template's colours: the table's heading row, and every other row. Either can be none.
#let band = if opt.table_heading_color != none { rgb(opt.table_heading_color) }
#let shade = if opt.table_shading_color != none { rgb(opt.table_shading_color) }
#let heading-text = if data.heading_text != none { rgb(data.heading_text) } else { black }

// Text in one of the template's styles: its font (or the template's), size, colour, bold and
// italic. `plain` ignores bold and italic.
#let styled(st, body, plain: false) = text(
  font: if st.font != "" { st.font } else { opt.font },
  size: st.size * 1pt,
  fill: rgb(st.color),
  weight: if st.bold and not plain { "semibold" } else { "regular" },
  style: if st.italic and not plain { "italic" } else { "normal" },
  body,
)
// Figures line up in columns.
#let amt(s) = text(number-width: "tabular", s)
#let label(s) = text(fill: muted, s)

#set document(title: (if data.title != "" { data.title } else { "Statement" }) + " – " + data.account.name, author: data.organisation)
#set text(font: opt.font, size: 9.5pt, lang: "en")

// A letterhead PDF behind the pages, full size (scaled to fit if its page size differs): one of
// its pages behind the first page, and maybe one behind the rest. The margins keep the
// statement clear of it.
#let letterhead = data.letterhead
#set page(
  paper: "a4",
  margin: (left: opt.margin_left_mm * 1mm, right: opt.margin_right_mm * 1mm, top: opt.margin_top_mm * 1mm, bottom: opt.margin_bottom_mm * 1mm),
  background: if letterhead != none {
    context {
      let p = if here().page() == 1 { letterhead.first } else { letterhead.later }
      if p != none { image("/" + letterhead.file, page: p, width: 100%, height: 100%, fit: "contain") }
    }
  },
  footer: context {
    set text(size: ts.footer.size * 1pt, fill: muted)
    line(length: 100%, stroke: rule)
    v(-4pt)
    if data.footer != "" {
      styled(ts.footer, data.footer)
      linebreak()
    }
    grid(
      columns: (1fr, auto),
      column-gutter: 12pt,
      // Every statement prints the provenance line.
      styled(ts.footer, data.provenance, plain: true),
      styled(ts.footer, [Page #counter(page).display("1 of 1", both: true)], plain: true),
    )
  },
)

// ---- header ----

// The title is optional (e.g. a letterhead already says what this is).
#let title-block = {
  if data.title != "" { styled(ts.title, data.title) }
  if data.title != "" and data.subtitle != "" { linebreak() }
  if data.subtitle != "" { styled(ts.subtitle, data.subtitle) }
}
// The logo, anchored where the template says: on the right of the title (the default), on its
// left (the title then goes right), centred above it, or across the page above it (left to right).
// Anchored to one side it keeps its shape (one height, its own width); across the page it keeps its
// proportions (its height follows the width) unless the template says to stretch it.
#if data.logo == none {
  title-block
} else {
  let logo = image("/" + data.logo, height: 15mm)
  if opt.logo_position == "stretch" {
    if opt.logo_keep_aspect {
      image("/" + data.logo, width: 100%)
    } else {
      image("/" + data.logo, width: 100%, height: 15mm, fit: "stretch")
    }
    if data.title != "" or data.subtitle != "" {
      v(6pt)
      title-block
    }
  } else if opt.logo_position == "left" {
    grid(columns: (auto, 1fr), column-gutter: 12pt, align: (left + bottom, right + bottom), logo, title-block)
  } else if opt.logo_position == "center" {
    align(center, logo)
    if data.title != "" or data.subtitle != "" {
      v(6pt)
      align(center, title-block)
    }
  } else {
    grid(columns: (1fr, auto), column-gutter: 12pt, align: (left + bottom, right + bottom), title-block, logo)
  }
}
#v(8pt)

// A block of label / value rows in its style: a caption at the top, then the rows, all in the
// block's box. A block of figures lines its values up on the right of their column.
#let pairs(b) = {
  let f = b.box
  let figures = b.figures
  block(
    width: 100%,
    inset: f.padding_pt * 1pt,
    fill: if f.fill != none { rgb(f.fill) },
    stroke: if f.border_color != none { f.border_pt * 1pt + rgb(f.border_color) },
    radius: 2pt,
    {
      if b.caption != "" {
        styled(b.caption_style, b.caption)
        v(2pt)
      }
      grid(
        columns: if figures { (auto, auto) } else { (auto, 1fr) },
        column-gutter: b.gap_pt * 1pt,
        row-gutter: 6pt,
        align: (left, if figures { right } else { left }),
        ..b.fields.map(r => (
          styled(r.label_style, r.label),
          styled(r.value_style, if figures { amt(r.value) } else { r.value }),
        )).flatten(),
      )
    },
  )
}

// The field blocks, one under the other (balances come from all the account's rows, whatever was
// printed). data.rs leaves out blocks with no rows.
#for (i, b) in data.blocks.enumerate() {
  if i > 0 { v(8pt) }
  pairs(b)
}

// ---- totals by category ----

#if opt.summary and data.by_type.len() > 0 {
  v(10pt)
  text(size: 11pt, weight: "semibold")[Totals by category]
  v(2pt)
  table(
    columns: (1fr, auto, auto, auto, auto),
    stroke: none,
    inset: (x: 5pt, y: 3.5pt),
    align: (x, y) => if x == 0 { left } else { right },
    fill: (x, y) => if y > 0 and calc.even(y) { shade },
    table.header(..([Category], [Rows], [Money in], [Money out], [Net]).map(h => text(weight: "semibold", h))),
    table.hline(stroke: rule),
    ..data.by_type.map(t => (t.name, amt(str(t.count)), amt(t.money_in), amt(t.money_out), amt(t.net))).flatten(),
    table.hline(stroke: rule),
    text(weight: "semibold")[Total],
    amt(str(data.totals.count)),
    amt(data.totals.money_in),
    amt(data.totals.money_out),
    text(weight: "semibold", amt(data.totals.net)),
  )
}

// ---- transactions ----

#v(12pt)
// The template's columns, in order (data.rs leaves out balance unless a running balance can
// print, and type when grouped).
#let cols = opt.columns
#let tot = opt.totals
#let is-num(c) = ("amount", "debit", "credit", "balance").contains(c.key)
// Where a row's label (Opening balance, Subtotal, Totals) goes: the description column, else the
// first column that isn't a figure.
#let label-at = {
  let i = cols.position(c => c.key == "description")
  if i == none { cols.position(c => not is-num(c)) } else { i }
}
#let cell(r, key) = {
  let maybe(v) = if v != none { amt(v) } else { [] }
  if key == "date" { r.date }
  else if key == "effective_date" { if r.effective_date != none { r.effective_date } else { [] } }
  else if key == "description" { [#r.description#if r.hand_added [~\*]] }
  else if key == "type" { if r.type != none { r.type } else { label[—] } }
  else if key == "amount" { amt(r.amount) }
  else if key == "debit" { maybe(r.debit) }
  else if key == "credit" { maybe(r.credit) }
  else if key == "balance" { maybe(r.balance) }
}
// A row of figures under a label; `figures` maps column keys to amounts.
#let summary-line(name, figures, strong: false) = cols.enumerate().map(((i, c)) => {
  let body = if i == label-at { name } else if c.key in figures { amt(figures.at(c.key)) } else { [] }
  if strong { text(weight: "semibold", body) } else { body }
})
#let total-figures(t) = (amount: t.net, debit: t.debits, credit: t.money_in)
#let widths = cols.map(c => if c.key == "description" { 1fr } else { auto })
#let body-rows = data.groups.map(g => {
    let out = ()
    if g.name != none {
      out.push(table.cell(colspan: cols.len(), inset: (x: 5pt, top: 8pt, bottom: 3pt), text(weight: "semibold", g.name)))
    }
    for r in g.rows {
      out += cols.map(c => cell(r, c.key))
    }
    if g.subtotal != none and tot.subtotals {
      out += summary-line(label(tot.subtotal_label), total-figures(g.subtotal))
    }
    out
}).flatten()
#let opening-line = if opt.running_balance {
  summary-line(label(tot.opening_row_label), (balance: data.balances.opening_amount))
}
#let totals-line = if tot.table_row { summary-line(
  tot.table_row_label,
  total-figures(data.totals) + if opt.running_balance { (balance: data.balances.closing_amount) } else { (:) },
  strong: true,
) }

// The rows' size (the heading row has its own).
#set text(size: ts.table_rows_size * 1pt)
#table(
  columns: widths,
  stroke: none,
  inset: (x: 5pt, y: 4pt),
  align: (x, y) => if is-num(cols.at(x)) { right } else { left },
  fill: (x, y) => if y == 0 { band } else if calc.even(y) { shade },
  table.header(..cols.map(c => text(fill: heading-text, weight: "semibold", size: ts.table_heading_size * 1pt, c.label))),
  // Without a fill, a rule under the heading.
  ..if band == none { (table.hline(stroke: rule),) },
  ..opening-line,
  ..body-rows,
  ..if totals-line != none { (table.hline(stroke: rule), ..totals-line) },
)

#if data.has_hand_added {
  v(4pt)
  text(size: 8pt, fill: muted)[\* Added by hand (e.g. part of a split), not from a bank statement.]
}
