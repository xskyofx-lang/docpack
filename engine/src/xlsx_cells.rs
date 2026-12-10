//! What a sheet's XML says that calamine does not read or does not accept.
//!
//! - A cell of type error (`t="e"`) whose stored value calamine does not know
//!   makes it refuse the whole sheet, and with it the whole book: an error
//!   newer than the calamine in use (calamine 0.37 refused `#SPILL!`, 0.40
//!   knows it but not `#EXTERNAL!`), or the text some tools write as the value of a formula they could not
//!   calculate (`HYPERLINK is not implemented…`). `repair` rewrites only
//!   those cells, in memory: the original file is never touched.
//! - Hyperlinks: the sheet's own (`<hyperlinks>`, their target in the
//!   sheet's relationships) and those of `HYPERLINK` formulas.
use crate::ooxml::{self, attr, entity, local, qattr, Zip};
use crate::xlsx_color::{position, sheet_parts};
use quick_xml::events::{BytesStart, Event};
use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::str::FromStr;

/// A cell whose stored value calamine refused, as the file had it.
#[derive(Debug, Clone)]
pub struct Refused {
    pub at: (u32, u32),
    /// The value stored in the file.
    pub value: String,
    /// It has the shape of an Excel error (`#SPILL!`): it is kept as the
    /// value the cell shows. Otherwise it is a tool's message, not a value.
    pub error: bool,
    /// The cell has a formula: a message is dropped and the formula read.
    pub formula: bool,
}

/// The workbook with its refused cells rewritten, and those cells by sheet.
pub struct Repaired { pub bytes: Vec<u8>, pub cells: HashMap<String, Vec<Refused>> }

/// An Excel error value: `#`, then letters, digits, `/` or `_`, ending in
/// `!` or `?` (`#DIV/0!`, `#NAME?`, `#SPILL!`), or `#N/A`.
fn error_shaped(v: &str) -> bool {
    let Some(body) = v.strip_prefix('#') else { return false };
    v == "#N/A" || (body.len() >= 2 && body.len() <= 20 && body.ends_with(['!', '?']) && body[..body.len() - 1].chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '/' || c == '_'))
}

/// The workbook rewritten so calamine can read every sheet; `None` when no
/// cell needs it (the bytes are read as they are).
pub fn repair(bytes: &[u8]) -> Result<Option<Repaired>, String> {
    let mut zip = ooxml::open(bytes)?;
    let mut parts = HashMap::new();
    let mut cells = HashMap::new();
    for (name, path) in sheet_parts(&mut zip) {
        let Ok(Some(xml)) = ooxml::part(&mut zip, &path) else { continue };
        if let Some((rewritten, refused)) = repair_sheet(&xml)? {
            parts.insert(path, rewritten);
            cells.insert(name, refused);
        }
    }
    if parts.is_empty() { return Ok(None) }
    Ok(Some(Repaired { bytes: rewrite(&mut zip, &parts)?, cells }))
}

/// One sheet's XML with its refused cells rewritten, or `None` when it has
/// none. A refused value of an error's shape stays as the cell's text; a
/// message is dropped when the cell has its formula (the formula is read in
/// its place), else kept as text.
fn repair_sheet(xml: &str) -> Result<Option<(String, Vec<Refused>)>, String> {
    // Most sheets have no error cell: they are not rewritten.
    if !xml.contains("t=\"e\"") && !xml.contains("t='e'") { return Ok(None) }
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut writer = quick_xml::Writer::new(Vec::with_capacity(xml.len()));
    let mut refused = Vec::new();
    let bad = |e: quick_xml::Error| format!("XML de hoja inválido: {e}");
    let put = |w: &mut quick_xml::Writer<Vec<u8>>, e: Event| w.write_event(e).map_err(|e| format!("No se pudo reescribir la hoja: {e}"));
    loop {
        let event = reader.read_event().map_err(bad)?;
        match event {
            Event::Eof => break,
            Event::Start(c) if local(c.name().as_ref()) == "c" && attr(&c, "t").as_deref() == Some("e") => {
                // The whole cell, to decide before writing it.
                let mut inner = Vec::new();
                let (mut in_v, mut value, mut formula) = (false, String::new(), false);
                loop {
                    let e = reader.read_event().map_err(bad)?.into_owned();
                    match &e {
                        Event::End(x) if local(x.name().as_ref()) == "c" => break,
                        Event::Eof => return Err("XML de hoja inválido: celda sin cerrar".into()),
                        Event::Start(x) | Event::Empty(x) if local(x.name().as_ref()) == "f" => formula = true,
                        Event::Start(x) if local(x.name().as_ref()) == "v" => in_v = true,
                        Event::End(x) if local(x.name().as_ref()) == "v" => in_v = false,
                        Event::Text(t) if in_v => value.push_str(t),
                        Event::GeneralRef(r) if in_v => { if let Some(ch) = entity(r) { value.push(ch) } }
                        _ => {}
                    }
                    inner.push(e);
                }
                if calamine::CellErrorType::from_str(&value).is_ok() {
                    put(&mut writer, Event::Start(c.clone()))?;
                    for e in inner { put(&mut writer, e)? }
                    put(&mut writer, Event::End(c.to_end().into_owned()))?;
                    continue;
                }
                let at = attr(&c, "r").and_then(|r| position(&r));
                let error = error_shaped(&value);
                let drop_value = formula && !error;
                // The same cell without `t="e"`: a string, or a formula
                // without a value.
                let qname = c.name();
                let name: &str = qname.as_ref();
                let name = name.to_string();
                let mut start = BytesStart::new(name);
                for a in c.attributes().flatten() {
                    let key: &str = a.key.as_ref();
                    if local(key) != "t" { start.push_attribute(a) }
                }
                if !drop_value { start.push_attribute(("t", "str")) }
                put(&mut writer, Event::Start(start.clone()))?;
                let mut skipping = false;
                for e in inner {
                    match &e {
                        Event::Start(x) if drop_value && local(x.name().as_ref()) == "v" => { skipping = true; continue }
                        Event::End(x) if skipping && local(x.name().as_ref()) == "v" => { skipping = false; continue }
                        _ if skipping => continue,
                        _ => put(&mut writer, e)?,
                    }
                }
                put(&mut writer, Event::End(start.to_end().into_owned()))?;
                if let Some(at) = at { refused.push(Refused { at, value, error, formula }) }
            }
            e => put(&mut writer, e)?,
        }
    }
    if refused.is_empty() { return Ok(None) }
    Ok(Some((String::from_utf8(writer.into_inner()).map_err(|e| e.to_string())?, refused)))
}

/// The package with some parts replaced; every other part copied as it was.
fn rewrite(zip: &mut Zip, parts: &HashMap<String, String>) -> Result<Vec<u8>, String> {
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let fail = |e: zip::result::ZipError| format!("No se pudo preparar el libro: {e}");
    for i in 0..zip.len() {
        let name = zip.by_index_raw(i).map_err(fail)?.name().map_err(fail)?.to_string();
        if let Some(xml) = parts.get(&name) {
            out.start_file(name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).map_err(fail)?;
            out.write_all(xml.as_bytes()).map_err(|e| e.to_string())?;
        } else {
            out.raw_copy_file(zip.by_index_raw(i).map_err(fail)?).map_err(fail)?;
        }
    }
    Ok(out.finish().map_err(fail)?.into_inner())
}

/// A cell's link: where it goes. `sheet` and `cell` when it goes to a place
/// in the same book.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Target { pub target: String, pub sheet: Option<String>, pub cell: Option<String> }

/// A target as the book writes it: `#'Sheet'!A4` (a formula) or
/// `'Sheet'!A4` (a sheet's `location`) inside the book; else a URL or a file.
pub fn target(raw: &str, inside: bool) -> Target {
    let place = if inside { Some(raw) } else { raw.strip_prefix('#') };
    let parsed = place.and_then(|p| {
        let (sheet, cell) = p.rsplit_once('!')?;
        let sheet = match sheet.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) { Some(q) => q.replace("''", "'"), None => sheet.to_string() };
        Some((sheet, cell.replace('$', "")))
    });
    match parsed {
        Some((sheet, cell)) => Target { target: raw.to_string(), sheet: Some(sheet), cell: Some(cell) },
        None => Target { target: raw.to_string(), ..Default::default() },
    }
}

/// The hyperlinks a sheet keeps itself (`<hyperlinks>`), by cell: their
/// target (a place in the book, or the relationship's URL or file).
pub fn sheet_links(bytes: &[u8]) -> HashMap<String, HashMap<(u32, u32), Target>> {
    let mut out = HashMap::new();
    let Ok(mut zip) = ooxml::open(bytes) else { return out };
    for (name, path) in sheet_parts(&mut zip) {
        let Ok(Some(xml)) = ooxml::part(&mut zip, &path) else { continue };
        if !xml.contains("hyperlink") { continue }
        let rels_path = match path.rsplit_once('/') { Some((dir, file)) => format!("{dir}/_rels/{file}.rels"), None => format!("_rels/{path}.rels") };
        let mut rels = HashMap::new();
        if let Ok(Some(r)) = ooxml::part(&mut zip, &rels_path) {
            let mut reader = quick_xml::Reader::from_str(&r);
            loop {
                match reader.read_event() {
                    Ok(Event::Empty(e)) | Ok(Event::Start(e)) if local(e.name().as_ref()) == "Relationship" => {
                        if let (Some(id), Some(t)) = (attr(&e, "Id"), attr(&e, "Target")) { rels.insert(id, t); }
                    }
                    Ok(Event::Eof) | Err(_) => break,
                    _ => {}
                }
            }
        }
        let mut links = HashMap::new();
        let mut reader = quick_xml::Reader::from_str(&xml);
        loop {
            match reader.read_event() {
                Ok(Event::Empty(e)) | Ok(Event::Start(e)) if local(e.name().as_ref()) == "hyperlink" => {
                    // A link over a range belongs to its first cell.
                    let Some(at) = attr(&e, "ref").and_then(|r| position(r.split(':').next().unwrap_or(""))) else { continue };
                    let url = qattr(&e, ":id").and_then(|id| rels.get(&id).cloned());
                    let found = match (url, attr(&e, "location")) {
                        (Some(u), Some(l)) => Some(target(&format!("{u}#{l}"), false)),
                        (Some(u), None) => Some(target(&u, false)),
                        (None, Some(l)) => Some(target(&l, true)),
                        (None, None) => None,
                    };
                    if let Some(t) = found { links.insert(at, t); }
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
        if !links.is_empty() { out.insert(name, links); }
    }
    out
}

/// `HYPERLINK(target, text)` with literal arguments: what the cell shows
/// (the text, else the target) and its target. `None` for any other
/// formula, or one whose arguments must be calculated.
pub fn hyperlink(formula: &str) -> Option<(String, Target)> {
    let f = formula.trim().trim_start_matches('=');
    let upper = f.to_ascii_uppercase();
    let rest = upper.strip_prefix("_XLFN.").unwrap_or(&upper);
    if !rest.starts_with("HYPERLINK(") || !f.ends_with(')') { return None }
    let args = &f[f.len() - rest.len() + "HYPERLINK(".len()..f.len() - 1];
    let mut literals = Vec::new();
    let mut chars = args.trim().chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace()) { chars.next(); }
        if chars.next()? != '"' { return None }
        let mut s = String::new();
        loop {
            match chars.next()? {
                '"' if chars.peek() == Some(&'"') => { chars.next(); s.push('"') }
                '"' => break,
                c => s.push(c),
            }
        }
        literals.push(s);
        while chars.peek().is_some_and(|c| c.is_whitespace()) { chars.next(); }
        match chars.next() {
            None => break,
            Some(',') => continue,
            Some(_) => return None,
        }
    }
    let raw = literals.first()?.clone();
    let shown = literals.get(1).cloned().unwrap_or_else(|| raw.clone());
    if literals.len() > 2 { return None }
    Some((shown, target(&raw, false)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_by_shape() {
        for e in ["#SPILL!", "#CALC!", "#N/A", "#DIV/0!", "#NAME?", "#BUSY!"] { assert!(error_shaped(e), "{e}") }
        assert!(!error_shaped("HYPERLINK is not implemented. linkLocation=#'A'!A4"));
        assert!(!error_shaped("#hola mundo!"));
    }

    #[test]
    fn hyperlink_formulas() {
        let (shown, t) = hyperlink("HYPERLINK(\"#'01_HOJA'!A4\",\"Ver enlace\")").unwrap();
        assert_eq!(shown, "Ver enlace");
        assert_eq!((t.sheet.as_deref(), t.cell.as_deref()), (Some("01_HOJA"), Some("A4")));
        let (shown, t) = hyperlink("=hyperlink(\"https://ejemplo.com/a\")").unwrap();
        assert_eq!((shown.as_str(), t.sheet), ("https://ejemplo.com/a", None));
        assert_eq!(hyperlink("HYPERLINK(\"#Datos!$B$2\", \"Dice \"\"hola\"\"\")").unwrap().0, "Dice \"hola\"");
        assert_eq!(hyperlink("HYPERLINK(\"#Datos!B2\", \"Ir a \"&A1)"), None);
        assert_eq!(hyperlink("HYPERLINK(A1)"), None);
        assert_eq!(hyperlink("SUM(A1:A3)"), None);
    }

    #[test]
    fn repairs_only_refused_cells() {
        let xml = r##"<x:worksheet xmlns:x="m"><x:sheetData><x:row r="1"><x:c r="A1" t="e"><x:f>1/0</x:f><x:v>#DIV/0!</x:v></x:c><x:c r="B1" s="3" t="e"><x:f>HYPERLINK("#'H'!A4","Ver")</x:f><x:v>HYPERLINK is not implemented &amp; more</x:v></x:c><x:c r="C1" t="e"><x:f>A1:A2</x:f><x:v>#EXTERNAL!</x:v></x:c></x:row></x:sheetData></x:worksheet>"##;
        let (out, refused) = repair_sheet(xml).unwrap().unwrap();
        assert!(out.contains(r##"<x:c r="A1" t="e"><x:f>1/0</x:f><x:v>#DIV/0!</x:v></x:c>"##), "{out}");
        assert!(out.contains(r##"<x:c r="B1" s="3"><x:f>HYPERLINK("#'H'!A4","Ver")</x:f></x:c>"##), "{out}");
        assert!(out.contains(r##"<x:c r="C1" t="str"><x:f>A1:A2</x:f><x:v>#EXTERNAL!</x:v></x:c>"##), "{out}");
        assert_eq!(refused.len(), 2);
        assert_eq!((refused[0].at, refused[0].value.as_str(), refused[0].error, refused[0].formula), ((0, 1), "HYPERLINK is not implemented & more", false, true));
        assert!(refused[1].error);
        assert!(repair_sheet("<worksheet><sheetData/></worksheet>").unwrap().is_none());
    }
}
