//! Reconnaissance de texte (OCR) pour les PDF sans couche de texte : pages scannées, diapositives
//! exportées en images, ou texte encodé de façon illisible.
//!
//! Sous Windows, l'OCR intégré au système est utilisé (aucun service externe, rien à installer) :
//! chaque page est rendue en image puis lue. Ailleurs, la fonction indique que l'OCR n'est pas disponible.

use std::path::Path;

/// Nombre maximal de pages lues par OCR dans un document.
pub const MAX_OCR_PAGES: u32 = 400;

#[cfg(windows)]
pub fn ocr_pdf(path: &Path) -> Result<String, String> {
    use windows::core::HSTRING;
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Graphics::Imaging::BitmapDecoder;
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::InMemoryRandomAccessStream;

    let run = || -> windows::core::Result<String> {
        // L'API attend un chemin Windows absolu classique (pas de préfixe `\\?\`, pas de `/`).
        let absolute = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let text_path = absolute.to_string_lossy().trim_start_matches(r"\\?\").replace('/', "\\");
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(text_path))?.join()?;
        let doc = PdfDocument::LoadFromFileAsync(&file)?.join()?;
        let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
        let max_side = OcrEngine::MaxImageDimension().unwrap_or(4000).min(4000);

        let mut out = String::new();
        for index in 0..doc.PageCount()?.min(MAX_OCR_PAGES) {
            let page = doc.GetPage(index)?;
            let size = page.Size()?;
            // Rendu agrandi (environ 2x) pour une lecture fiable des petits caractères, borné par la limite du moteur.
            let (w, h) = (f64::from(size.Width), f64::from(size.Height));
            let scale = (2.0_f64).min(f64::from(max_side) / w.max(h).max(1.0));
            let options = PdfPageRenderOptions::new()?;
            options.SetDestinationWidth((w * scale).round().max(1.0) as u32)?;
            options.SetDestinationHeight((h * scale).round().max(1.0) as u32)?;
            let stream = InMemoryRandomAccessStream::new()?;
            page.RenderWithOptionsToStreamAsync(&stream, &options)?.join()?;
            let bitmap = BitmapDecoder::CreateAsync(&stream)?.join()?.GetSoftwareBitmapAsync()?.join()?;
            let result = engine.RecognizeAsync(&bitmap)?.join()?;
            let mut page_text = String::new();
            for line in result.Lines()? {
                page_text.push_str(&line.Text()?.to_string());
                page_text.push('\n');
            }
            if !page_text.trim().is_empty() {
                out.push_str(&format!("[Page {}]\n{page_text}\n", index + 1));
            }
        }
        Ok(out)
    };
    // Les API système sont appelées depuis un fil de travail : une panique éventuelle ne doit pas tuer l'indexation.
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(Ok(text)) => Ok(text),
        Ok(Err(e)) => Err(format!("OCR Windows indisponible ({}). Vérifiez qu'une langue avec reconnaissance de texte est installée dans les paramètres de Windows.", e.message())),
        Err(_) => Err("l'OCR a échoué de façon inattendue".into()),
    }
}

/// Lit le texte d'une image (capture d'écran, scan, photo d'un document).
#[cfg(windows)]
pub fn ocr_image(path: &Path) -> Result<String, String> {
    use windows::core::HSTRING;
    use windows::Graphics::Imaging::BitmapDecoder;
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::{FileAccessMode, StorageFile};

    let run = || -> windows::core::Result<String> {
        let absolute = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let text_path = absolute.to_string_lossy().trim_start_matches(r"\\?\").replace('/', "\\");
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(text_path))?.join()?;
        let stream = file.OpenAsync(FileAccessMode::Read)?.join()?;
        let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
        let max = OcrEngine::MaxImageDimension().unwrap_or(4000);
        if decoder.PixelWidth()? > max || decoder.PixelHeight()? > max {
            return Ok(String::new()); // trop grande pour le moteur : seule la fiche est indexée
        }
        let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
        let bitmap = decoder.GetSoftwareBitmapAsync()?.join()?;
        let result = engine.RecognizeAsync(&bitmap)?.join()?;
        let mut out = String::new();
        for line in result.Lines()? {
            out.push_str(&line.Text()?.to_string());
            out.push('\n');
        }
        Ok(out)
    };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(Ok(text)) => Ok(text),
        Ok(Err(e)) => Err(format!("OCR Windows indisponible ({})", e.message())),
        Err(_) => Err("l'OCR a échoué de façon inattendue".into()),
    }
}

#[cfg(not(windows))]
pub fn ocr_image(_path: &Path) -> Result<String, String> {
    Err("la reconnaissance de texte (OCR) n'est disponible que sous Windows".into())
}

#[cfg(not(windows))]
pub fn ocr_pdf(_path: &Path) -> Result<String, String> {
    Err("la reconnaissance de texte (OCR) n'est disponible que sous Windows".into())
}

/// Vrai si le texte extrait ressemble à du charabia : certains PDF ont une couche de texte dont
/// l'encodage ne correspond à aucun alphabet (identifiants de glyphes au lieu de lettres).
/// Un vrai texte contient surtout des minuscules et des espaces ; le charabia est fait de majuscules et de symboles.
pub fn looks_garbled(text: &str) -> bool {
    let sample: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).take(4000).collect();
    if sample.len() < 80 {
        return false;
    }
    let natural = sample.iter().filter(|c| c.is_lowercase() || c.is_ascii_digit()).count();
    (natural as f64) / (sample.len() as f64) < 0.45
}

#[cfg(test)]
mod tests {
    use super::looks_garbled;

    #[test]
    fn glyph_soup_is_detected_but_real_text_is_not() {
        let real = "Ce matin-là, Noisette le petit lapin se réveilla avant tout le monde. Il sortit son nez du terrier et renifla un drôle de parfum de mousse et de pluie.";
        let soup = "1RLVHWWH GpFRXYUH OD IRUrW &RXYHUWXUH &KDSLWUH /H JUDQG VDXW KRUV GX WHUULHU &H PDWLQOj 1RLVHWWH OH SHWLW ODSLQ VH UpYHLOOD DYDQW WRXW OH PRQGH";
        assert!(!looks_garbled(real));
        assert!(looks_garbled(soup));
        assert!(!looks_garbled("COURT"));
        // Un titre tout en capitales suivi d'un vrai texte reste lisible.
        assert!(!looks_garbled(&format!("GUIDE DE SURVIE ANGULAR. {real} {real}")));
    }
}
