//! The whole document as one text: tables stand in their place, not as a pointer.
use std::path::Path;

#[test]
fn a_pdf_reads_as_one_text_with_its_tables_in_place() {
    let bytes = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tablas.pdf")).unwrap();
    let doc = docpack::extract(&bytes, "pdf").unwrap();
    assert!(!doc.tables.is_empty(), "the fixture has tables");
    let text = doc.text();
    assert!(!text.contains("[Tabla T"), "{text}");
    let first = &doc.tables[0].rows[0];
    let row = format!("| {} |", first.iter().map(|c| c.replace('\n', " ")).collect::<Vec<_>>().join(" | "));
    assert!(text.contains(&row), "{row}\n---\n{text}");
}
