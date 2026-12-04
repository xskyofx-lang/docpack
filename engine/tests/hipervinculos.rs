//! A workbook written by a tool, not by Excel: elements with the `x:`
//! prefix, no `docProps/`, and HYPERLINK formulas it did not calculate,
//! whose stored value is a cell of type error with the tool's message.
//! One such cell made the reader refuse the whole book.
use docpack::{build, extract, Options};
use std::io::Write;

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn workbook() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut out);
        let o = zip::write::SimpleFileOptions::default();
        let mut put = |name: &str, body: String| { z.start_file(name, o).unwrap(); z.write_all(body.as_bytes()).unwrap(); };
        put("[Content_Types].xml", r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#.into());
        put("_rels/.rels", r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="R7a1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="/xl/workbook.xml"/></Relationships>"#.into());
        put("xl/workbook.xml", format!(r#"<?xml version="1.0" encoding="UTF-8"?><x:workbook xmlns:x="{MAIN}" xmlns:r="{REL}"><x:sheets><x:sheet name="Mascotas" sheetId="1" r:id="Rb42a"/><x:sheet name="Índice de vacunas" sheetId="2" r:id="Rc93f"/></x:sheets></x:workbook>"#));
        put("xl/_rels/workbook.xml.rels", r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="Rb42a" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="/xl/worksheets/sheet1.xml"/><Relationship Id="Rc93f" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="/xl/worksheets/sheet2.xml"/></Relationships>"#.into());
        // A plain sheet, with a cell Excel shows as #SPILL! (an error the
        // reader does not know either) and a link of the sheet's own.
        put("xl/worksheets/sheet1.xml", format!(r#"<?xml version="1.0" encoding="UTF-8"?><x:worksheet xmlns:x="{MAIN}" xmlns:r="{REL}"><x:sheetData><x:row r="1"><x:c r="A1" t="inlineStr"><x:is><x:t>Mascota</x:t></x:is></x:c><x:c r="B1" t="inlineStr"><x:is><x:t>Vacuna</x:t></x:is></x:c></x:row><x:row r="2"><x:c r="A2" t="inlineStr"><x:is><x:t>Firulais</x:t></x:is></x:c><x:c r="B2" t="e"><x:f>SORT(D1:D3)</x:f><x:v>#SPILL!</x:v></x:c></x:row><x:row r="3"><x:c r="A3" t="inlineStr"><x:is><x:t>Ver ficha</x:t></x:is></x:c></x:row></x:sheetData><x:hyperlinks><x:hyperlink ref="A3" r:id="Rh1"/></x:hyperlinks></x:worksheet>"#));
        put("xl/worksheets/_rels/sheet1.xml.rels", r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="Rh1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://ejemplo.com/fichas/firulais" TargetMode="External"/></Relationships>"#.into());
        // HYPERLINK formulas the tool did not calculate.
        put("xl/worksheets/sheet2.xml", format!(r##"<?xml version="1.0" encoding="UTF-8"?><x:worksheet xmlns:x="{MAIN}"><x:sheetData><x:row r="1"><x:c r="A1" t="inlineStr"><x:is><x:t>Vacuna</x:t></x:is></x:c><x:c r="B1" t="inlineStr"><x:is><x:t>Enlace</x:t></x:is></x:c></x:row><x:row r="2"><x:c r="A2" t="inlineStr"><x:is><x:t>Rabia</x:t></x:is></x:c><x:c r="B2" s="1" t="e"><x:f>HYPERLINK("#'Mascotas'!A2","Ver mascota")</x:f><x:v>HYPERLINK is not implemented. linkLocation=#'Mascotas'!A2, friendlyName=Ver mascota</x:v></x:c></x:row><x:row r="3"><x:c r="A3" t="inlineStr"><x:is><x:t>Moquillo</x:t></x:is></x:c><x:c r="B3" t="e"><x:f>CONCAT(A3,"!")</x:f><x:v>CONCAT is not implemented</x:v></x:c></x:row></x:sheetData></x:worksheet>"##));
        z.finish().unwrap();
    }
    out.into_inner()
}

#[test]
fn a_tools_message_in_an_error_cell_does_not_lose_the_book() {
    let doc = extract(&workbook(), "xlsx").expect("the book is read");
    assert_eq!(doc.tables.len(), 2, "both sheets");
    let index = &doc.tables[1];
    assert_eq!(index.rows[1], ["Rabia", "Ver mascota"], "a HYPERLINK shows its text, as in Excel");
    assert_eq!(index.rows[2][1], "=CONCAT(A3,\"!\")", "another formula is never given a value it was not calculated to");
    let link = index.links.iter().find(|l| (l.row, l.column) == (1, 1)).expect("its target");
    assert_eq!((link.sheet.as_deref(), link.cell.as_deref()), (Some("Mascotas"), Some("A2")));
    // The error Excel shows stays an error, and is reviewed as one.
    let pets = &doc.tables[0];
    assert_eq!(pets.rows[1][1], "#SPILL!");
    assert!(pets.findings.iter().any(|f| f.kind == "error" && (f.row, f.column) == (1, 1)));
    // The sheet's own link, with its URL from the relationships.
    assert_eq!(pets.links.iter().find(|l| (l.row, l.column) == (2, 0)).map(|l| l.target.as_str()), Some("https://ejemplo.com/fichas/firulais"));
    let note = doc.notes.iter().find(|n| n.contains("mensaje de la herramienta")).expect("the manifest says how they were read");
    assert!(note.contains("1 son HYPERLINK") && note.contains("1 muestran su fórmula"), "{note}");
}

#[test]
fn the_pack_keeps_each_link_beside_its_table() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("vacunas.xlsx");
    std::fs::write(&src, workbook()).unwrap();
    let pack = build(&src, t.path(), &Options { pages: false, force: false, in_project: false }).unwrap().pack;
    let index: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(pack.join("tablas/index.json")).unwrap()).unwrap();
    let tables = index["tables"].as_array().or(index.as_array()).expect("tables");
    let vaccines = tables.iter().find(|t| t["sheet"] == "Índice de vacunas").unwrap();
    assert_eq!(vaccines["enlaces"], 1);
    let links: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(pack.join(vaccines["enlaces_file"].as_str().unwrap())).unwrap()).unwrap();
    let link = &links[0];
    assert_eq!((link["celda"].as_str(), link["texto"].as_str(), link["hoja"].as_str(), link["celda_destino"].as_str(), link["tabla"].as_str()), (Some("B2"), Some("Ver mascota"), Some("Mascotas"), Some("A2"), Some("T01")));
}
