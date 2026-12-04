//! Diagnostic : pourquoi un PDF n'est pas lisible par l'indexation.
//! `cargo run -p forge-rag --example pdfdiag -- chemin.pdf …`

fn lopdf_text(p: &std::path::Path) -> Result<String, String> {
    let doc = lopdf::Document::load(p).map_err(|e| e.to_string())?;
    let pages: Vec<u32> = doc.get_pages().keys().copied().collect();
    doc.extract_text(&pages).map_err(|e| e.to_string())
}

fn show(label: &str, r: std::thread::Result<Result<String, String>>) {
    match r {
        Ok(Ok(t)) => println!("  {label} OK : {} caractères : {:?}", t.chars().count(), t.trim().chars().take(160).collect::<String>()),
        Ok(Err(e)) => println!("  {label} ERREUR : {e}"),
        Err(_) => println!("  {label} PANIQUE"),
    }
}

fn main() {
    for path in std::env::args().skip(1) {
        let p = std::path::PathBuf::from(&path);
        println!("{path}");
        show("pdf-extract", std::panic::catch_unwind(|| pdf_extract::extract_text(&p).map_err(|e| e.to_string())));
        show("lopdf", std::panic::catch_unwind(|| lopdf_text(&p)));
        show("ocr", Ok(forge_rag::ocr::ocr_pdf(&p)));
    }
}
