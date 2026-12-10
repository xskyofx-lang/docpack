//! Spreadsheets: one section and one CSV table per sheet. A cell keeps its
//! value; a formula that was never calculated (no stored value) is written as
//! `=FORMULA` so it is not lost.
use crate::{CellColor, Document, Finding, Link, Mark, Section, Sheet, Table};
use calamine::{DataType, Reader};
use std::io::Cursor;

pub fn extract(bytes: &[u8], ext: &str) -> Result<Document, String> {
    if ext != "xls" {
        let zip = crate::ooxml::open(bytes)?;
        // A workbook Excel saved always has these parts; a file with only a
        // sheet (written by a script) is not one, and the reader's own message
        // ("File not found '_rels/.rels'") did not say so.
        if matches!(ext, "xlsx" | "xlsm") {
            let names = crate::ooxml::names(&zip);
            let missing: Vec<&str> = ["[Content_Types].xml", "_rels/.rels", "xl/workbook.xml"].into_iter().filter(|p| !names.iter().any(|n| n == p)).collect();
            if !missing.is_empty() {
                return Err(format!("No es un libro de Excel completo: le falta {} (Excel lo crea al guardar). Ábrelo y guárdalo de nuevo con Excel.", missing.join(", ")));
            }
        }
    }
    // Cells whose stored value the reader refuses (an error it does not
    // know, a tool's message) are rewritten in memory first: one such cell
    // made it refuse the whole book. A book that cannot be rewritten is read
    // as it is.
    let ooxml = matches!(ext, "xlsx" | "xlsm");
    let repaired = if ooxml { crate::xlsx_cells::repair(bytes).ok().flatten() } else { None };
    let readable: &[u8] = repaired.as_ref().map_or(bytes, |r| &r.bytes);
    let refused = repaired.as_ref().map(|r| r.cells.clone()).unwrap_or_default();
    let mut sheet_links = if ooxml { crate::xlsx_cells::sheet_links(bytes) } else { Default::default() };
    // Each format by its own reader: the automatic detection fails on a
    // workbook whose parts are stored without compression.
    let cursor = || Cursor::new(readable.to_vec());
    let bad = |e: String| format!("Hoja de cálculo ilegible: {e}");
    let mut book: calamine::Sheets<Cursor<Vec<u8>>> = match ext {
        "xls" => calamine::Sheets::Xls(calamine::Xls::new(cursor()).map_err(|e| bad(e.to_string()))?),
        "xlsb" => calamine::Sheets::Xlsb(calamine::Xlsb::new(cursor()).map_err(|e| bad(e.to_string()))?),
        "ods" => calamine::Sheets::Ods(calamine::Ods::new(cursor()).map_err(|e| bad(e.to_string()))?),
        _ => calamine::Sheets::Xlsx(calamine::Xlsx::new(cursor()).map_err(|e| bad(e.to_string()))?),
    };
    let names = book.sheet_names().to_vec();
    if names.is_empty() { return Err("Libro sin hojas".into()) }
    let mut doc = Document { kind: "xlsx", pages: Some(names.len() as u32), ..Default::default() };
    // Spaces after a cell's text are padding (fixed-width exports fill every
    // cell to its column's width): they carry nothing and, in a real book,
    // were most of its CSV. Spaces before the text stay: they indent.
    let mut padding = 0usize;
    // Colors only Office Open XML keeps where they can be read (.xlsx, .xlsm).
    let colors = if matches!(ext, "xlsx" | "xlsm") { crate::xlsx_color::read(bytes) } else { None };
    // Sheets hidden from whoever opens the book, and the protection it keeps:
    // a review must know what the book does not show or does not let edit.
    let hidden: std::collections::HashSet<String> = book.sheets_metadata().iter().filter(|s| s.visible != calamine::SheetVisible::Visible).map(|s| s.name.clone()).collect();
    let (book_locked, locked) = if matches!(ext, "xlsx" | "xlsm") { crate::xlsx_color::protection(bytes) } else { Default::default() };
    let (mut errors, mut typed) = (0usize, 0usize);
    // Sheets the reader could not read: the book is packed without them.
    let mut unreadable = Vec::new();
    // Cells whose stored value was a tool's message, not a value: shown by
    // their HYPERLINK's text, else by their formula; and those without one.
    let (mut messages, mut by_link, mut first_message) = (0usize, 0usize, None::<String>);
    let mut messages_as_text = 0usize;
    let mut links_total = 0usize;
    for (n, name) in names.iter().enumerate() {
        let values = match book.worksheet_range(name) {
            Ok(v) => v,
            Err(e) => {
                unreadable.push(format!("«{name}» ({e})"));
                doc.sections.push(Section { title: format!("Hoja: {name}"), level: 1, page_start: Some(n as u32 + 1), page_end: Some(n as u32 + 1), text: format!("No se pudo leer esta hoja: {e}"), ..Default::default() });
                continue;
            }
        };
        let formulas = book.worksheet_formula(name).ok();
        // Merged ranges say which names are bands over others; only the
        // Excel formats keep them where the reader gives them.
        let merged = match &mut book {
            calamine::Sheets::Xlsx(x) => x.merge_cells_by_sheet_name(name).unwrap_or_default(),
            calamine::Sheets::Xls(x) => x.merge_cells_by_sheet_name(name).unwrap_or_default(),
            _ => Vec::new(),
        };
        let refused_here: std::collections::HashMap<(u32, u32), &crate::xlsx_cells::Refused> = refused.get(name).map(|v| v.iter().map(|c| (c.at, c)).collect()).unwrap_or_default();
        let mut grid = std::collections::BTreeMap::<(u32, u32), String>::new();
        let mut error_cells = Vec::new();
        let (vr, vc) = values.start().unwrap_or((0, 0));
        for (r, c, cell) in values.used_cells() {
            let full = cell.to_string();
            let v = full.trim_end();
            padding += full.len() - v.len();
            let at = (vr + r as u32, vc + c as u32);
            // An error the reader does not know (`#SPILL!`) comes back as text.
            if cell.is_error() || refused_here.get(&at).is_some_and(|c| c.error) { error_cells.push((at, v.to_string())) }
            if !v.is_empty() { grid.insert(at, v.to_string()); }
        }
        let mut messages_here: Vec<_> = refused_here.values().filter(|c| !c.error).collect();
        messages_here.sort_by_key(|c| c.at);
        for c in messages_here {
            if c.formula { messages += 1 } else { messages_as_text += 1 }
            if first_message.is_none() { first_message = Some(format!("«{name}»!{}{}: «{}»", column(c.at.1), c.at.0 + 1, c.value.chars().take(80).collect::<String>())) }
        }
        // The sheet's own hyperlinks, then those of its HYPERLINK formulas.
        let mut links: std::collections::BTreeMap<(u32, u32), crate::xlsx_cells::Target> = sheet_links.remove(name).unwrap_or_default().into_iter().collect();
        // Every formula of the sheet: a cell without a stored value shows it in
        // the CSV; all of them go beside the table in Tnn.formulas.json.
        let mut sheet_formulas = std::collections::BTreeMap::<(u32, u32), String>::new();
        if let Some(f) = &formulas {
            let (fr, fc) = f.start().unwrap_or((0, 0));
            for (r, c, x) in f.used_cells() {
                if x.is_empty() { continue }
                let at = (fr + r as u32, fc + c as u32);
                // A HYPERLINK without a stored value shows its text, as
                // Excel would; its target goes beside the table.
                let link = crate::xlsx_cells::hyperlink(x);
                if let Some((shown, target)) = link {
                    if let std::collections::btree_map::Entry::Vacant(cell) = grid.entry(at) {
                        if refused_here.contains_key(&at) { by_link += 1 }
                        cell.insert(shown);
                    }
                    links.insert(at, target);
                }
                grid.entry(at).or_insert_with(|| format!("={x}"));
                sheet_formulas.insert(at, format!("={x}"));
            }
        }
        let mut section = Section { title: format!("Hoja: {name}"), level: 1, page_start: Some(n as u32 + 1), page_end: Some(n as u32 + 1), ..Default::default() };
        if grid.is_empty() {
            section.text = "Hoja vacía.".into();
        } else {
            let (r0, r1) = (grid.keys().map(|k| k.0).min().unwrap(), grid.keys().map(|k| k.0).max().unwrap());
            let (c0, c1) = (grid.keys().map(|k| k.1).min().unwrap(), grid.keys().map(|k| k.1).max().unwrap());
            let rows: Vec<Vec<String>> = (r0..=r1).map(|r| (c0..=c1).map(|c| grid.get(&(r, c)).cloned().unwrap_or_default()).collect()).collect();
            let id = doc.tables.len();
            section.text = format!("{} filas × {} columnas desde {}{}.\n\n[Tabla T{:02} → tablas/T{:02}.csv]\n", rows.len(), c1 - c0 + 1, column(c0), r0 + 1, id + 1, id + 1);
            section.tables.push(id);
            // The cells the sheet marks with color, at their place in the CSV.
            let mut marked = Vec::new();
            if let Some(book) = &colors {
                let mut cells: Vec<_> = book.sheet(bytes, name).into_iter().filter(|((r, c), _)| (r0..=r1).contains(r) && (c0..=c1).contains(c)).collect();
                cells.sort_by_key(|(at, _)| *at);
                for ((r, c), cell) in cells {
                    let (row, column) = ((r - r0) as usize, (c - c0) as usize);
                    let value = &rows[row][column];
                    let mut text = Vec::new();
                    if !cell.pieces.is_empty() {
                        for (piece, color) in cell.pieces {
                            if let (Some(k), false) = (color, piece.trim().is_empty()) { text.push(Mark { text: piece.trim_end().to_string(), color: Some(k), fill: None }) }
                        }
                    } else if let (Some(k), false) = (cell.color, value.is_empty()) {
                        text.push(Mark { text: value.clone(), color: Some(k), fill: None });
                    }
                    if let Some(f) = &cell.fill { doc.colors.add("fondo", f, value) }
                    for m in &text { if let Some(k) = &m.color { doc.colors.add("texto", k, &m.text) } }
                    if cell.fill.is_some() || !text.is_empty() { marked.push(CellColor { row, column, fill: cell.fill, text }) }
                }
            }
            let formulas_in_table: Vec<(usize, usize, String)> = sheet_formulas.into_iter()
                .filter(|((r, c), _)| (r0..=r1).contains(r) && (c0..=c1).contains(c))
                .map(|((r, c), f)| ((r - r0) as usize, (c - c0) as usize, f)).collect();
            let merges: Vec<crate::sheet_layout::Merge> = merged.iter().filter(|m| m.end.0 >= r0 && m.end.1 >= c0 && m.start.0 <= r1 && m.start.1 <= c1).map(|m| crate::sheet_layout::Merge {
                top: m.start.0.saturating_sub(r0) as usize, left: m.start.1.saturating_sub(c0) as usize, bottom: (m.end.0.min(r1) - r0) as usize, right: (m.end.1.min(c1) - c0) as usize,
            }).collect();
            let layout = crate::sheet_layout::layout(&rows, &merges);
            let header_row = layout.header_row;
            // Its title lines, without the sheet's name said again.
            let heading: Vec<&String> = layout.title.iter().filter(|t| t.trim() != name.trim()).collect();
            let title = if heading.is_empty() { name.clone() } else { format!("{name} · {}", heading.iter().map(|t| t.as_str()).collect::<Vec<_>>().join(" · ")) };
            // The sheet's own legend of colors, if it has one.
            let fills: std::collections::HashMap<(usize, usize), String> = marked.iter().filter_map(|c| c.fill.clone().map(|f| ((c.row, c.column), f))).collect();
            for (hex, meaning, r, c) in crate::sheet_layout::legend(&rows, &fills) {
                doc.color_meanings.entry(hex).or_insert((meaning, format!("«{name}»!{}{}", column(c0 + c as u32), r0 + r as u32 + 1)));
            }
            let mut findings: Vec<Finding> = error_cells.into_iter().map(|((r, c), v)| Finding {
                kind: "error", row: (r - r0) as usize, column: (c - c0) as usize,
                detail: format!("La celda muestra el error {v}: su fórmula no se puede calcular (referencia rota, tipo de dato o división entre cero)."), value: v,
            }).collect();
            findings.extend(typed_among_formulas(&rows, &formulas_in_table, header_row));
            errors += findings.iter().filter(|f| f.kind == "error").count();
            typed += findings.iter().filter(|f| f.kind == "constante").count();
            findings.sort_by_key(|f| (f.row, f.column));
            let links: Vec<Link> = links.into_iter()
                .filter(|((r, c), _)| (r0..=r1).contains(r) && (c0..=c1).contains(c))
                .map(|((r, c), t)| Link { row: (r - r0) as usize, column: (c - c0) as usize, target: t.target, sheet: t.sheet, cell: t.cell }).collect();
            links_total += links.len();
            let sheet = Sheet { name: name.clone(), origin: (r0, c0), hidden: hidden.contains(name), protected: locked.contains(name) };
            doc.tables.push(Table { title, page: Some(n as u32 + 1), pages: Vec::new(), rows, colors: marked, formulas: formulas_in_table, header_row, header: layout.header, groups: layout.groups, sheet: Some(sheet), findings, links, ..Default::default() });
        }
        doc.sections.push(section);
    }
    if unreadable.len() == names.len() {
        return Err(format!("No se pudo leer ninguna hoja: {}", unreadable.join("; ")));
    }
    if !unreadable.is_empty() {
        doc.notes.push(format!("Hojas que no se pudieron leer (el pack trae las demás): {}.", unreadable.join("; ")));
    }
    if messages + messages_as_text > 0 {
        let uncalculated = messages - by_link;
        let mut how = Vec::new();
        if by_link > 0 { how.push(format!("{by_link} son HYPERLINK y muestran su texto, como en Excel")) }
        if uncalculated > 0 { how.push(format!("{uncalculated} muestran su fórmula (=…), porque su valor no se puede saber sin calcularla")) }
        if messages_as_text > 0 { how.push(format!("{messages_as_text} sin fórmula conservan ese texto")) }
        doc.notes.push(format!("{} celdas guardaban como valor un mensaje de la herramienta que escribió el libro, no un valor de Excel (por ejemplo {}): {}.", messages + messages_as_text, first_message.unwrap_or_default(), how.join("; ")));
    }
    if links_total > 0 {
        doc.notes.push(format!("{links_total} celdas con hipervínculo: su destino (otra hoja y celda del libro, o una dirección) va en tablas/Tnn.enlaces.json."));
    }
    let mut hidden_names: Vec<&String> = names.iter().filter(|n| hidden.contains(*n)).collect();
    hidden_names.dedup();
    if !hidden_names.is_empty() {
        doc.notes.push(format!("Hojas ocultas para quien abre el libro (se extrajeron igual, con hidden en tablas/index.json): {}.", hidden_names.iter().map(|n| format!("«{n}»")).collect::<Vec<_>>().join(", ")));
    }
    let mut protected: Vec<&String> = names.iter().filter(|n| locked.contains(*n)).collect();
    protected.dedup();
    if book_locked || !protected.is_empty() {
        let sheets = if protected.is_empty() { String::new() } else { format!(" Hojas protegidas contra edición: {}.", protected.iter().map(|n| format!("«{n}»")).collect::<Vec<_>>().join(", ")) };
        doc.notes.push(format!("{}{sheets}", if book_locked { "El libro tiene protegida su estructura (no deja agregar, quitar ni mostrar hojas)." } else { "" }).trim().to_string());
    }
    if errors + typed > 0 {
        doc.notes.push(format!("Celdas para revisar (tablas/Tnn.revision.json, con su celda como D14): {errors} con error y {typed} con un número escrito a mano en una columna calculada por fórmula."));
    }
    if padding > 0 {
        doc.notes.push(format!("Se quitaron {padding} espacios de relleno al final de las celdas (exportaciones de ancho fijo). Los espacios al inicio, que marcan sangría, se conservan."));
    }
    Ok(doc)
}

/// The numbers typed by hand where a column is calculated: a column with
/// formulas in two or more of its rows, and between them a number with no
/// formula (a total overwritten, a value pasted over the formula).
fn typed_among_formulas(rows: &[Vec<String>], formulas: &[(usize, usize, String)], header_row: usize) -> Vec<Finding> {
    let mut by_column: std::collections::BTreeMap<usize, Vec<(usize, &String)>> = Default::default();
    for (r, c, f) in formulas { by_column.entry(*c).or_default().push((*r, f)) }
    let mut out = Vec::new();
    for (c, calculated) in by_column {
        if calculated.len() < 2 { continue }
        let (first, last) = (calculated.iter().map(|x| x.0).min().unwrap(), calculated.iter().map(|x| x.0).max().unwrap());
        let with_formula: std::collections::HashSet<usize> = calculated.iter().map(|x| x.0).collect();
        for r in first.max(header_row + 1)..=last {
            if with_formula.contains(&r) { continue }
            let Some(value) = rows.get(r).and_then(|row| row.get(c)) else { continue };
            if value.trim().parse::<f64>().is_err() { continue }
            // The formula of the nearest calculated row, to compare.
            let near = calculated.iter().min_by_key(|x| x.0.abs_diff(r)).map(|x| x.1.as_str()).unwrap_or("");
            out.push(Finding { kind: "constante", row: r, column: c, value: value.clone(), detail: format!("Número escrito a mano en una columna calculada por fórmula (la fila más cercana calcula {near})."), });
        }
    }
    out
}

fn column(mut index: u32) -> String {
    let mut s = String::new();
    index += 1;
    while index > 0 { let r = (index - 1) % 26; s.insert(0, (b'A' + r as u8) as char); index = (index - 1) / 26; }
    s
}
