//! A record layout as teams keep them in Excel: a title, bands of merged
//! cells over the column names, separator rows that open each use of the
//! record, the same field again under another use with another length, and
//! a legend of colors on the side. Two versions of it, to compare by field.
use docpack::{build, library, Options};
use std::io::Write;

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn cell(r: &str, v: &str, style: Option<u32>) -> String {
    let s = style.map(|s| format!(r#" s="{s}""#)).unwrap_or_default();
    if v.is_empty() { format!(r#"<c r="{r}"{s}/>"#) } else { format!(r#"<c r="{r}"{s} t="inlineStr"><is><t>{v}</t></is></c>"#) }
}

/// The layout; `bank_len` is the length its second species gives the field
/// that appears in both uses.
fn layout(bank_len: &str) -> Vec<u8> {
    let cols = ["A", "B", "C", "D", "E"];
    let mut rows: Vec<Vec<(&str, Option<u32>)>> = vec![
        vec![("FICHA :", None), ("VACUNAS 06", None)],
        vec![],
        vec![("FICHA DE INGRESO", None), ("", None), ("", None), ("EXPEDIENTE", None)],
        vec![("CAMPOS", None), ("TIPO", None), ("LONG", None), ("Tabla", None), ("Campo", None)],
        vec![("ESPECIE 1: PERRO", None)],
        vec![("DATOS", None)],
        vec![("microchip", None), ("X", None), ("15", None), ("mascota", None), ("chip", None)],
        vec![("lote de vacuna", None), ("X", None), ("12", None), ("mascota", None), ("lote", None)],
        vec![],
        vec![("ESPECIE 2: GATO", None)],
        vec![("CAMPOS", None), ("TIPO", None), ("LONG", None), ("Tabla", None), ("Campo", None)],
        vec![("DATOS", None)],
        vec![("lote de vacuna", None), ("X", None), (bank_len, None), ("mascota", None), ("lote", None)],
        vec![("veterinario", Some(1)), ("X", Some(1)), ("2", Some(1)), ("mascota", Some(1)), ("vet", Some(1))],
    ];
    // The legend, beside the table: words on no color, then the swatch.
    rows.push(vec![]);
    rows.push(vec![("Campos sin uso en este país", None), ("", None), ("", Some(1))]);
    rows.push(vec![("Campos pendientes de revisar", None), ("", None), ("", Some(2))]);
    let mut data = String::new();
    for (n, row) in rows.iter().enumerate() {
        let r = n + 1;
        let cells: String = row.iter().enumerate().map(|(c, (v, s))| cell(&format!("{}{r}", cols[c]), v, *s)).collect();
        data.push_str(&format!(r#"<row r="{r}">{cells}</row>"#));
    }
    let sheet = format!(r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="{MAIN}" xmlns:r="{REL}"><sheetData>{data}</sheetData><mergeCells count="3"><mergeCell ref="B1:E1"/><mergeCell ref="A3:C3"/><mergeCell ref="D3:E3"/></mergeCells></worksheet>"#);
    // Fill 1: gray B7B7B7; fill 2: orange F9CB9C (styles 1 and 2).
    let styles = format!(r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="{MAIN}"><fonts count="1"><font/></fonts><fills count="4"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFB7B7B7"/></patternFill></fill><fill><patternFill patternType="solid"><fgColor rgb="FFF9CB9C"/></patternFill></fill></fills><borders count="1"><border/></borders><cellXfs count="3"><xf fontId="0" fillId="0" borderId="0"/><xf fontId="0" fillId="2" borderId="0" applyFill="1"/><xf fontId="0" fillId="3" borderId="0" applyFill="1"/></cellXfs></styleSheet>"#);
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut out);
        let o = zip::write::SimpleFileOptions::default();
        let mut put = |name: &str, body: String| { z.start_file(name, o).unwrap(); z.write_all(body.as_bytes()).unwrap(); };
        put("[Content_Types].xml", r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#.into());
        put("_rels/.rels", r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.into());
        put("xl/workbook.xml", format!(r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets><sheet name="VACUNAS 06" sheetId="1" r:id="rId1"/></sheets></workbook>"#));
        put("xl/_rels/workbook.xml.rels", r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#.into());
        put("xl/worksheets/sheet1.xml", sheet);
        put("xl/styles.xml", styles);
        z.finish().unwrap();
    }
    out.into_inner()
}

fn json(path: std::path::PathBuf) -> serde_json::Value { serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap() }

#[test]
fn the_pack_knows_the_names_their_bands_the_groups_and_the_legend() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("layout.xlsx");
    std::fs::write(&src, layout("15")).unwrap();
    let pack = build(&src, t.path(), &Options { pages: false, force: false, in_project: false }).unwrap().pack;
    let tables = json(pack.join("tablas/index.json"));
    let table = &tables[0];
    assert_eq!(table["header_row"], 3, "the names, not the title");
    assert_eq!(table["header"], serde_json::json!(["FICHA DE INGRESO / CAMPOS", "FICHA DE INGRESO / TIPO", "FICHA DE INGRESO / LONG", "EXPEDIENTE / Tabla", "EXPEDIENTE / Campo"]));
    assert_eq!(table["title"], "VACUNAS 06 · FICHA :", "the title lines, without the sheet's name again");
    let groups = json(pack.join(table["grupos_file"].as_str().unwrap()));
    let got: Vec<(&str, u64, u64)> = groups.as_array().unwrap().iter().map(|g| (g["grupo"].as_str().unwrap(), g["filas"][0].as_u64().unwrap(), g["filas"][1].as_u64().unwrap())).collect();
    assert_eq!(got, [("ESPECIE 1: PERRO / DATOS", 6, 7), ("ESPECIE 2: GATO / DATOS", 12, 13)]);
    // A sheet's section is a line; what it weighs is its table.
    let index = json(pack.join("index.json"));
    let section = index["sections"].as_array().unwrap().iter().find(|s| s["tables"][0] == "T01").expect("its section");
    assert_eq!(section["tokens_tablas"], table["tokens_estimate"]);
    // The document's own legend says what its fills mean.
    let manifest = json(pack.join("manifest.json"));
    let meaning = |hex: &str| manifest["colores"].as_array().unwrap().iter().find(|c| c["color"] == hex).and_then(|c| c["significado"].as_str()).map(str::to_string);
    assert_eq!(meaning("B7B7B7").as_deref(), Some("Campos sin uso en este país"));
    assert_eq!(meaning("F9CB9C").as_deref(), Some("Campos pendientes de revisar"));
}

#[test]
fn two_versions_compared_by_field_within_each_group() {
    let t = tempfile::tempdir().unwrap();
    let (old, new) = (t.path().join("v1.xlsx"), t.path().join("v2.xlsx"));
    std::fs::write(&old, layout("15")).unwrap();
    std::fs::write(&new, layout("16")).unwrap();
    let opts = Options { pages: false, force: false, in_project: false };
    let (a, b) = (build(&old, t.path(), &opts).unwrap().pack, build(&new, t.path(), &opts).unwrap().pack);
    let how = library::Keyed { key: "CAMPOS".into(), columns: vec!["TIPO".into(), "LONG".into()], ..Default::default() };
    let d = library::diff_keyed(&a, &b, &how).unwrap();
    let table = &d["tablas"][0];
    // The same field under the other use is another row, not a change.
    assert_eq!(table["distintos"], serde_json::json!([{"grupo": "ESPECIE 2: GATO / DATOS", "clave": "lote de vacuna", "columna": "LONG", "a": "15", "b": "16", "fila_a": 12, "fila_b": 12}]));
    assert_eq!(table["solo_en_a"], serde_json::json!([]));
    assert_eq!(table["iguales"], 3);
    // A key no table has is said, not guessed.
    let none = library::diff_keyed(&a, &b, &library::Keyed { key: "NOMBRE".into(), ..Default::default() }).unwrap();
    assert_eq!(none["tablas"], serde_json::json!([]));
    assert!(none["omitidas"][0]["motivo"].as_str().unwrap().contains("NOMBRE"));
}
