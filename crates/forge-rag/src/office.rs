//! Texte des documents Office (Word, PowerPoint, Excel, OpenDocument) : ce sont des archives zip de XML.

use std::io::Read;
use std::path::Path;

/// Extensions prises en charge.
pub fn is_office(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["docx", "docm", "pptx", "xlsx", "odt", "odp", "ods"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Parties de l'archive qui portent le texte, selon le format.
fn wanted(name: &str) -> bool {
    name == "word/document.xml"
        || (name.starts_with("word/") && (name.contains("header") || name.contains("footer") || name.contains("footnotes") || name.contains("endnotes")) && name.ends_with(".xml"))
        || (name.starts_with("ppt/slides/slide") && name.ends_with(".xml"))
        || (name.starts_with("ppt/notesSlides/") && name.ends_with(".xml"))
        || name == "xl/sharedStrings.xml"
        || name == "content.xml"
}

fn collect(node: roxmltree::Node, out: &mut String) {
    for child in node.children() {
        if child.is_text() {
            out.push_str(child.text().unwrap_or_default());
        } else if child.is_element() {
            match child.tag_name().name() {
                "instrText" | "delText" => {}
                "tab" => out.push('\t'),
                "br" | "line-break" => out.push('\n'),
                "p" | "h" | "si" => {
                    collect(child, out);
                    out.push('\n');
                }
                _ => collect(child, out),
            }
        }
    }
}

/// Texte brut d'un document Office, paragraphes séparés par des retours à la ligne. `Err` porte la raison.
pub fn extract_office(path: &Path) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("archive illisible ({e})"))?;
    let mut names: Vec<String> = zip.file_names().filter(|n| wanted(n)).map(str::to_owned).collect();
    // Diapositives dans l'ordre numérique (slide2 avant slide10).
    names.sort_by_key(|n| (n.len(), n.clone()));
    let mut text = String::new();
    for name in names {
        let mut xml = String::new();
        let Ok(mut entry) = zip.by_name(&name) else { continue };
        if entry.read_to_string(&mut xml).is_err() {
            continue;
        }
        let opt = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
        if let Ok(doc) = roxmltree::Document::parse_with_options(&xml, opt) {
            collect(doc.root(), &mut text);
            text.push('\n');
        }
    }
    if text.trim().is_empty() { Err("aucun texte trouvé dans le document".into()) } else { Ok(text) }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn docx_text_is_extracted_paragraph_by_paragraph() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("p.docx");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).expect("file"));
        z.start_file("word/document.xml", zip::write::SimpleFileOptions::default()).expect("start");
        z.write_all(br#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:t>PROCEDURE D'ELABORATION</w:t></w:r></w:p><w:p><w:r><w:t>Etape 1</w:t></w:r></w:p></w:body></w:document>"#).expect("write");
        z.finish().expect("finish");
        assert!(is_office(&path));
        assert_eq!(extract_office(&path).expect("text").trim(), "PROCEDURE D'ELABORATION
Etape 1");
    }
}
