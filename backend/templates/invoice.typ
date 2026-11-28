// Šablona faktury.
//
// Data připravuje backend (backend/src/pdf.rs) v souboru data.json. Částky a data
// jsou už naformátované texty, šablona nic nepočítá. QR Platba je v qr.svg,
// pokud ji jde vytvořit (data.has_qr).

#let data = json("data.json")

#let accent = rgb("#1f5f4a")
#let muted = rgb("#6b6b66")
#let rule = rgb("#dddad2")
#let tint = rgb("#f3f6f4")

#set document(title: data.title, author: data.supplier.name)
#set page(
  paper: "a4",
  margin: (x: 18mm, top: 16mm, bottom: 18mm),
  // Číslo stránky jen u vícestránkové faktury.
  footer: context {
    let total = counter(page).final().first()
    if total > 1 {
      set text(size: 8pt, fill: muted)
      align(right)[Faktura #data.number · strana #counter(page).display() z #total]
    }
  },
)
#set text(font: "Fira Sans", size: 9.5pt, lang: "cs", number-width: "tabular")
#set par(leading: 0.55em, spacing: 0.9em)

// Malý popisek nad údajem.
#let caption(body) = text(size: 7.5pt, weight: "semibold", fill: muted, tracking: 0.04em, upper(body))

// Dvojice popisek – hodnota v řádcích.
#let pairs(rows) = grid(
  columns: (auto, 1fr),
  column-gutter: 10pt,
  row-gutter: 5pt,
  // Hodnoty (data, IBAN) se nezalamují.
  ..rows.map(((key, value)) => (text(fill: muted, key), box(value))).flatten(),
)

// Hlavička.
#grid(
  columns: (1fr, auto),
  align: (left + bottom, right + bottom),
  text(size: 19pt, weight: "bold", fill: accent, data.heading),
  text(size: 13pt, weight: "semibold")[č. #data.number],
)
#v(-4pt)
#line(length: 100%, stroke: 1.2pt + accent)
#v(6pt)

// Dodavatel a odběratel.
#let party(title, p, extra: none) = block(width: 100%)[
  #caption(title)
  #v(3pt)
  #text(size: 11pt, weight: "semibold", p.name) \
  #for row in p.address [#row \ ]
  #v(2pt)
  // Odběratel nemusí mít IČO (zahraniční, soukromá osoba).
  #(
    if p.ico != none { [IČO: #p.ico] },
    if p.dic != none { [DIČ: #p.dic] },
  ).filter(line => line != none).join([ \ ])
  #if extra != none {
    v(4pt)
    extra
  }
]

#grid(
  columns: (1fr, 1fr),
  column-gutter: 14mm,
  party(
    "Dodavatel",
    data.supplier,
    extra: {
      set text(size: 8pt, fill: muted)
      data.registry_note
      if not data.vat_payer [ \ Nejsem plátce DPH.]
    },
  ),
  party("Odběratel", data.customer),
)

#v(8pt)

// Data a platební údaje.
#block(width: 100%, fill: tint, radius: 3pt, inset: (x: 10pt, y: 9pt))[
  #grid(
    columns: (1fr, 1fr),
    column-gutter: 8mm,
    pairs(
      (
        ("Datum vystavení", data.issue_date),
        ..if data.taxable_date != none { (("Datum zdanitelného plnění", data.taxable_date),) },
        ("Datum splatnosti", text(weight: "semibold", data.due_date)),
        ("Forma úhrady", "Bankovní převod"),
      ),
    ),
    pairs(
      (
        ("Číslo účtu", text(weight: "semibold", data.bank_account)),
        ..if data.iban != none { (("IBAN", data.iban),) },
        ("Variabilní symbol", text(weight: "semibold", data.variable_symbol)),
      ),
    ),
  )
]

#v(10pt)

// Položky.
#let headers = (
  "Popis",
  "Počet",
  "MJ",
  "Cena za MJ",
  ..if data.vat_payer { ("DPH",) },
  if data.vat_payer { "Celkem bez DPH" } else { "Celkem" },
)
#let left-columns = (0, 2)

#table(
  columns: (1fr, auto, auto, auto, ..if data.vat_payer { (auto,) }, auto),
  stroke: (_, y) => if y == 0 { (bottom: 0.8pt + accent) } else { (bottom: 0.5pt + rule) },
  inset: (x: 5pt, y: 6pt),
  align: (x, _) => if x in left-columns { left } else { right },
  table.header(..headers.map(h => text(size: 8pt, weight: "semibold", fill: muted, h))),
  ..data
    .items
    .map(item => (
      item.description,
      item.quantity,
      item.unit,
      item.unit_price,
      ..if data.vat_payer { (item.vat_rate,) },
      item.base,
    ))
    .flatten(),
)

#v(6pt)

// Rekapitulace DPH a součty.
#let totals = {
  let rows = if data.vat_payer {
    (("Celkem bez DPH", data.total_without_vat), ("DPH celkem", data.total_vat))
  } else { () }
  grid(
    columns: (1fr, auto),
    column-gutter: 16pt,
    row-gutter: 6pt,
    align: (left, right),
    ..rows.map(((key, value)) => (text(fill: muted, key), value)).flatten(),
    grid.cell(colspan: 2, inset: (top: 2pt), line(length: 100%, stroke: 0.8pt + accent)),
    text(size: 12pt, weight: "bold")[Celkem k úhradě],
    text(size: 12pt, weight: "bold", fill: accent, data.total),
  )
}

#let recap = if data.vat_payer {
  table(
    columns: (auto, auto, auto, auto),
    stroke: (_, y) => if y == 0 { (bottom: 0.8pt + accent) } else { (bottom: 0.5pt + rule) },
    inset: (x: 6pt, y: 5pt),
    align: right,
    table.header(..("Sazba DPH", "Základ", "DPH", "Celkem").map(h => text(size: 8pt, weight: "semibold", fill: muted, h))),
    ..data.vat_lines.map(vat => (vat.rate, vat.base, vat.vat, vat.total)).flatten(),
  )
}

// Součty mají pevnou šířku, rekapitulace DPH zabere zbytek vlevo.
#grid(
  columns: (1fr, 72mm),
  column-gutter: 10mm,
  align: (left + top, left + top),
  recap,
  totals,
)

// QR Platba.
#if data.has_qr {
  v(14pt)
  block(breakable: false)[
    #grid(
      columns: (auto, 1fr),
      column-gutter: 10pt,
      align: (left + horizon, left + horizon),
      image("qr.svg", width: 30mm),
      [
        #caption("QR Platba") \
        #v(2pt)
        #text(fill: muted)[Naskenujte kód v bankovní aplikaci. \ Vyplní účet, částku a variabilní symbol.]
      ],
    )
  ]
}
