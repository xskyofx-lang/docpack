//! How a sheet lays out its table, read from its cells and merged ranges
//! (never from what its words say): where the column names are, the bands
//! of names above them, the title lines over all of that, the rows that
//! only open a group of the rows below, and the legend of its colors.
use std::collections::HashMap;

/// A merged range in the table's own coordinates: rows and columns from 0
/// as in the CSV, both ends included.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Merge { pub top: usize, pub left: usize, pub bottom: usize, pub right: usize }

#[derive(Debug, Default, PartialEq)]
pub struct Layout {
    /// The row holding the column names.
    pub header_row: usize,
    /// Each column's name with the bands above it ("EXPEDIENTE / Campo"),
    /// when the sheet has bands; else empty and the header row names them.
    pub header: Vec<String>,
    /// The lines above the table that are not bands: they name it.
    pub title: Vec<String>,
    /// Each group of data rows and the separator rows that open it.
    pub groups: Vec<crate::RowGroup>,
}

fn filled(row: &[String]) -> usize { row.iter().filter(|c| !c.trim().is_empty()).count() }
fn clean(text: &str) -> String { text.split_whitespace().collect::<Vec<_>>().join(" ") }

/// The cell's merged range, or the cell alone.
fn span(merges: &[Merge], r: usize, c: usize) -> Merge {
    merges.iter().copied().find(|m| m.top == r && m.left == c).unwrap_or(Merge { top: r, left: c, bottom: r, right: c })
}

/// A band: a row above the column names whose every text spans several
/// columns (a merged range) or reaches down over the names (merged down).
fn band(row: &[String], r: usize, merges: &[Merge]) -> bool {
    filled(row) > 0 && row.iter().enumerate().filter(|(_, v)| !v.trim().is_empty()).all(|(c, _)| { let m = span(merges, r, c); m.right > m.left || m.bottom > m.top })
}

pub fn layout(rows: &[Vec<String>], merges: &[Merge]) -> Layout {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    let header_row = header_row(rows, merges);
    // Bands: going up from the names, past blank rows, while rows are bands.
    let mut bands: Vec<usize> = Vec::new();
    for r in (0..header_row).rev() {
        if filled(&rows[r]) == 0 { continue }
        if !band(&rows[r], r, merges) { break }
        bands.push(r);
    }
    bands.reverse();
    let ranges = |r: usize| rows[r].iter().enumerate().filter(|(_, v)| !v.trim().is_empty()).map(|(c, v)| (span(merges, r, c), clean(v))).collect::<Vec<_>>();
    // A row with one band is a band only under a wider band that holds it
    // ("Todas las clínicas" under "EXPEDIENTE"); alone it is a title
    // merged across the sheet.
    let mut kept: Vec<usize> = Vec::new();
    for &r in &bands {
        let own = ranges(r);
        let nested = own.len() == 1 && kept.iter().any(|&k| ranges(k).iter().any(|(m, _)| m.left <= own[0].0.left && own[0].0.right <= m.right));
        if own.len() > 1 || nested { kept.push(r) }
    }
    let header: Vec<String> = if kept.is_empty() { Vec::new() } else {
        (0..width).map(|c| {
            let mut parts: Vec<String> = Vec::new();
            for &r in &kept {
                if let Some((_, text)) = ranges(r).into_iter().find(|(m, _)| m.left <= c && c <= m.right) {
                    if parts.last() != Some(&text) { parts.push(text) }
                }
            }
            let own = clean(rows[header_row].get(c).map_or("", String::as_str));
            if !own.is_empty() && parts.last() != Some(&own) { parts.push(own) }
            parts.join(" / ")
        }).collect()
    };
    let title = (0..header_row).filter(|r| !kept.contains(r)).flat_map(|r| rows[r].iter().filter(|c| !c.trim().is_empty()).map(|c| clean(c))).collect();
    Layout { header_row, header, title, groups: groups(rows, header_row) }
}

/// The column names: the first row about as full as the table's fuller
/// rows (six in ten of the cells of its upper quartile, two at least) that is not a band. A
/// table whose rows are all short keeps the first row with two cells; one
/// without any keeps row 0.
fn header_row(rows: &[Vec<String>], merges: &[Merge]) -> usize {
    let mut counts: Vec<usize> = rows.iter().map(|r| filled(r)).filter(|&n| n > 0).collect();
    counts.sort_unstable();
    // The upper quartile: separators and notes are many short rows, and a
    // table of a few rows has its names and data among its fullest.
    let usual = counts.get(counts.len() * 3 / 4).copied().unwrap_or(0);
    let need = (usual * 6).div_ceil(10).max(2);
    rows.iter().enumerate().position(|(r, row)| filled(row) >= need && !band(row, r, merges))
        .or_else(|| rows.iter().position(|row| filled(row) >= 2))
        .unwrap_or(0)
}

/// Rows with a single text in the first column open a group ("ESPECIE 1: PERRO",
/// then "DATOS"): separators with no data between them add up, and the next
/// one after data starts over. A row equal to the names repeats them. When
/// they open more groups than there are data rows, they are data (a list
/// with the other columns mostly empty), not separators.
fn groups(rows: &[Vec<String>], header_row: usize) -> Vec<crate::RowGroup> {
    let Some(names) = rows.get(header_row) else { return Vec::new() };
    if filled(names) < 2 { return Vec::new() }
    let names: Vec<String> = names.iter().map(|c| clean(c)).collect();
    let named = names.iter().filter(|n| !n.is_empty()).count();
    let separator = |row: &Vec<String>| filled(row) == 1 && !row[0].trim().is_empty();
    let body: Vec<usize> = (header_row + 1..rows.len()).filter(|&r| filled(&rows[r]) > 0).collect();
    if !body.iter().any(|&r| separator(&rows[r])) { return Vec::new() }
    let (mut chain, mut opened, mut after_data) = (Vec::<String>::new(), 0usize, false);
    // Groups opened (a run of separators) and data rows, to tell groups
    // from a list whose other columns are mostly empty.
    let (mut opened_runs, mut data) = (0usize, 0usize);
    let mut out: Vec<crate::RowGroup> = Vec::new();
    for r in body {
        let row = &rows[r];
        if separator(row) {
            if after_data { chain.clear(); after_data = false }
            if chain.is_empty() { opened = r; opened_runs += 1 }
            chain.push(clean(&row[0]));
            continue;
        }
        // A repeat of the names (eight in ten of them in their place, as a
        // sheet repeats them under each group), or data before any
        // separator: no group.
        let same = names.iter().enumerate().filter(|(c, n)| !n.is_empty() && row.get(*c).is_some_and(|v| clean(v).to_lowercase() == n.to_lowercase())).count();
        if same * 10 >= named * 8 { continue }
        data += 1;
        if chain.is_empty() { continue }
        after_data = true;
        let label = chain.join(" / ");
        match out.last_mut() {
            Some(g) if g.label == label && g.separator == opened => g.last = r,
            _ => out.push(crate::RowGroup { label, separator: opened, first: r, last: r }),
        }
    }
    if opened_runs > data { return Vec::new() }
    out
}

/// A legend of colors: cells filled with a color and nothing written, each
/// beside a description of two words or more on no color (with only empty
/// cells between), two or more of them one under another in the same column.
/// Returns (color, what it means, the swatch's row and column).
pub fn legend(rows: &[Vec<String>], fills: &HashMap<(usize, usize), String>) -> Vec<(String, String, usize, usize)> {
    let text = |r: usize, c: usize| rows.get(r).and_then(|row| row.get(c)).map_or("", |v| v.trim());
    let mut swatches: Vec<(String, String, usize, usize)> = Vec::new();
    let mut cells: Vec<(&(usize, usize), &String)> = fills.iter().collect();
    cells.sort();
    for (&(r, c), hex) in cells {
        if !text(r, c).is_empty() { continue }
        let width = rows.get(r).map_or(0, Vec::len);
        // The nearest written cell on each side, with only empty, unfilled
        // cells between.
        let reach = |steps: &mut dyn Iterator<Item = usize>| -> Option<(usize, String)> {
            for (d, k) in steps.enumerate() {
                // The words of a legend are on no color: a filled text is
                // a colored band or title, not what a swatch means.
                if !text(r, k).is_empty() { return (!fills.contains_key(&(r, k))).then(|| (d, text(r, k).to_string())) }
                if fills.contains_key(&(r, k)) { return None }
            }
            None
        };
        let left = reach(&mut (0..c).rev());
        let right = reach(&mut (c + 1..width));
        let near = match (left, right) { (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }), (a, b) => a.or(b) };
        if let Some((_, words)) = near.filter(|(_, w)| w.split_whitespace().count() >= 2) { swatches.push((hex.clone(), clean(&words), r, c)) }
    }
    // A legend is a run of swatches in one column (rows next to each other,
    // or one apart), each of a color of its own. A lone one is a cell left
    // colored; a run of one color is a colored column of the data.
    swatches.sort_by_key(|s| (s.3, s.2));
    let mut out = Vec::new();
    let mut run: Vec<(String, String, usize, usize)> = Vec::new();
    let mut close = |run: &mut Vec<(String, String, usize, usize)>| {
        let distinct: std::collections::HashSet<&String> = run.iter().map(|s| &s.0).collect();
        if run.len() >= 2 && distinct.len() == run.len() { out.append(run) } else { run.clear() }
    };
    for s in swatches {
        if run.last().is_some_and(|l| l.3 != s.3 || s.2 - l.2 > 2) { close(&mut run) }
        run.push(s);
    }
    close(&mut run);
    out.sort_by_key(|s| (s.2, s.3));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(rows: &[&[&str]]) -> Vec<Vec<String>> {
        let width = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        rows.iter().map(|r| (0..width).map(|c| r.get(c).unwrap_or(&"").to_string()).collect()).collect()
    }

    #[test]
    fn names_below_a_title_and_bands_of_merged_cells() {
        let rows = grid(&[
            &["Formato:", "FICHA", "", "", "", "SALIDA"],
            &[],
            &["INGRESO", "", "", "EXPEDIENTE", "", ""],
            &["", "", "", "Clínica", "", ""],
            &["", "TIPO", "LONG", "Base", "Tabla", "Campo"],
            &["FICHA-CLINICA", "9(1)", "1", "mascota", "consulta", "id_clinica"],
            &["FICHA-FOLIO", "9(7)", "7", "mascota", "consulta", "folio"],
        ]);
        let merges = [Merge { top: 2, left: 0, bottom: 2, right: 2 }, Merge { top: 2, left: 3, bottom: 2, right: 5 }, Merge { top: 3, left: 3, bottom: 3, right: 5 }];
        let l = layout(&rows, &merges);
        assert_eq!(l.header_row, 4);
        assert_eq!(l.header, ["INGRESO", "INGRESO / TIPO", "INGRESO / LONG", "EXPEDIENTE / Clínica / Base", "EXPEDIENTE / Clínica / Tabla", "EXPEDIENTE / Clínica / Campo"]);
        assert_eq!(l.title, ["Formato:", "FICHA", "SALIDA"]);
    }

    #[test]
    fn a_title_merged_alone_is_not_a_band() {
        let rows = grid(&[&["", "VACUNAS 03", "", ""], &["INGRESO", "", "Campo", ""], &["CAMPOS", "TIPO", "", "TAG"], &["a", "b", "c", "d"], &["e", "f", "g", "h"]]);
        // The title over B:D, the bands A:B and C (merged down over the names).
        let merges = [Merge { top: 0, left: 1, bottom: 0, right: 3 }, Merge { top: 1, left: 0, bottom: 1, right: 1 }, Merge { top: 1, left: 2, bottom: 2, right: 2 }, Merge { top: 1, left: 3, bottom: 1, right: 3 }];
        let l = layout(&rows, &merges);
        assert_eq!(l.header_row, 2);
        assert_eq!(l.header, ["INGRESO / CAMPOS", "INGRESO / TIPO", "Campo", "TAG"]);
        assert_eq!(l.title, ["VACUNAS 03"]);
    }

    #[test]
    fn a_plain_table_keeps_its_first_row_and_no_groups() {
        let rows = grid(&[&["Versión", "Fecha", "Autor"], &["1.1", "2026", "A"], &["1.2", "2026", "B"]]);
        assert_eq!(layout(&rows, &[]), Layout { header_row: 0, ..Default::default() });
    }

    #[test]
    fn separator_rows_open_groups_that_add_up() {
        let rows = grid(&[
            &["CAMPOS", "TIPO", "LONG"],
            &["GENERALES"], &["FECHA", "N", "6"], &["FOLIO", "N", "7"],
            &[], &["ESPECIE 1: PERRO"], &["CAMPOS", "TIPO", "LONG"], &["DATOS"], &["lote", "A", "12"], &["dosis", "A", "12"],
            &["ESPECIE 2: GATO"], &["DATOS"], &["lote", "A", "15"],
        ]);
        let g = layout(&rows, &[]).groups;
        let got: Vec<(&str, usize, usize, usize)> = g.iter().map(|g| (g.label.as_str(), g.separator, g.first, g.last)).collect();
        assert_eq!(got, [("GENERALES", 1, 2, 3), ("ESPECIE 1: PERRO / DATOS", 5, 8, 9), ("ESPECIE 2: GATO / DATOS", 10, 12, 12)]);
    }

    #[test]
    fn a_sparse_list_is_data_not_groups() {
        let rows = grid(&[&["Nombre", "Nota"], &["a"], &["b", "x"], &["c"], &["d"]]);
        assert!(layout(&rows, &[]).groups.is_empty());
    }

    #[test]
    fn a_legend_is_swatches_stacked_beside_their_words() {
        let rows = grid(&[&["Leyenda de colores", "", ""], &["Campos que no tienen uso", "", ""], &["Campos pendientes de revisar", "", ""], &["dato", "", ""]]);
        let fills: HashMap<(usize, usize), String> = [((0, 0), "FBBC04".into()), ((1, 2), "B7B7B7".into()), ((2, 2), "F9CB9C".into()), ((3, 2), "FF0000".into())].into();
        let got = legend(&rows, &fills);
        assert_eq!(got, [("B7B7B7".to_string(), "Campos que no tienen uso".to_string(), 1, 2), ("F9CB9C".to_string(), "Campos pendientes de revisar".to_string(), 2, 2)]);
        // Empty cells of one color down a column of data are no legend.
        let data = grid(&[&["Tag", "", "Bandera de longitud del token"], &["Tag", "", "Bandera de presencia del token"]]);
        let gray: HashMap<(usize, usize), String> = [((0, 1), "CCCCCC".into()), ((1, 1), "CCCCCC".into())].into();
        assert!(legend(&data, &gray).is_empty());
    }
}
