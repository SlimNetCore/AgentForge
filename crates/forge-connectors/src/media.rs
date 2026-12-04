//! Outils de création de médias pour les agents : images réelles (API d'images OpenAI), illustrations
//! vectorielles rasterisées (SVG → PNG, hors ligne) et compilation de documents PDF binaires
//! (Markdown + images) dans le workspace.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use forge_core::runtime::ToolRegistry;
use serde_json::{json, Value};

use crate::tools::{arg, err, s, tool};
use crate::workspace::Workspace;

const OPENAI_BASE: &str = "https://api.openai.com/v1";

/// Page A4, marges de 20 mm : largeur utile 170 mm.
const PAGE_WIDTH_MM: f64 = 170.0;
const MAX_IMAGE_HEIGHT_MM: f64 = 190.0;

#[derive(Clone)]
pub struct MediaKit {
    pub workspace: Workspace,
    /// Clé OpenAI pour `generate_image` ; absente => l'outil explique comment la configurer.
    pub openai_key: Option<String>,
    /// Modèle d'image à utiliser ; absent => le plus récent `gpt-image-*` disponible.
    pub image_model: Option<String>,
    /// Surchargeable pour les tests.
    pub openai_base: String,
}

impl MediaKit {
    pub fn new(workspace: Workspace, openai_key: Option<String>, image_model: Option<String>) -> Self {
        Self { workspace, openai_key, image_model, openai_base: OPENAI_BASE.to_owned() }
    }

    pub fn register(&self, reg: &mut ToolRegistry) {
        let kit = Arc::new(self.clone());

        let k = kit.clone();
        reg.register(tool(
            "generate_image",
            "Génère une VRAIE image (illustration, couverture, photo, dessin) à partir d'une description et l'enregistre en PNG \
             dans le workspace. Décris précisément le sujet, le style, les couleurs et la composition. Renvoie le chemin du fichier \
             à réutiliser dans `create_pdf` avec ![légende](chemin).",
            json!({
                "prompt": s("description détaillée de l'image (sujet, style, ambiance, couleurs)"),
                "path": s("chemin relatif du PNG à créer, ex. images/chapitre1.png"),
                "size": s("1024x1024 (défaut), 1536x1024 (paysage) ou 1024x1536 (portrait)")
            }),
            &["prompt", "path"],
            move |a| {
                let k = k.clone();
                async move { k.generate_image(&a).await }
            },
        ));

        let k = kit.clone();
        reg.register(tool(
            "svg_to_png",
            "Dessine une illustration vectorielle : tu écris le code SVG complet (avec un attribut viewBox, ex. viewBox=\"0 0 800 600\"), \
             il est rasterisé en image PNG dans le workspace. Fonctionne sans service externe. Utilise des formes, dégradés et \
             couleurs pour des illustrations simples (personnages, décors, pictogrammes).",
            json!({
                "svg": s("code SVG complet commençant par <svg"),
                "path": s("chemin relatif du PNG à créer, ex. images/lapin.png"),
                "width": json!({"type": "integer", "description": "largeur en pixels (défaut 1024, max 4096)"})
            }),
            &["svg", "path"],
            move |a| {
                let k = k.clone();
                async move { k.svg_to_png(&a).await }
            },
        ));

        let k = kit;
        reg.register(tool(
            "create_pdf",
            "Compile un vrai fichier PDF binaire (A4) à partir de Markdown : titres (#, ##, ###), paragraphes, listes (- ), \
             **gras**, *italique*, citations (> ), images ![légende](chemin/image.png) (PNG ou JPEG du workspace), \
             saut de page (une ligne --- ou <!-- pagebreak -->). Idéal pour un livre illustré.",
            json!({
                "path": s("chemin relatif du PDF à créer, ex. livre/histoire.pdf"),
                "markdown": s("contenu complet du document en Markdown"),
                "title": s("titre du document (affiché en haut de la première page et dans les métadonnées)"),
                "author": s("auteur (optionnel)")
            }),
            &["path", "markdown"],
            move |a| {
                let k = k.clone();
                async move { k.create_pdf(&a).await }
            },
        ));
    }

    // ------------------------------------------------------------------ images

    async fn pick_image_model(&self, http: &reqwest::Client, key: &str) -> String {
        if let Some(m) = &self.image_model {
            return m.clone();
        }
        let ids: Vec<String> = match http.get(format!("{}/models", self.openai_base)).bearer_auth(key).send().await {
            Ok(r) if r.status().is_success() => r
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| v["data"].as_array().map(|a| a.iter().filter_map(|m| m["id"].as_str().map(str::to_owned)).collect()))
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        // Alias sans suffixe de date, version la plus élevée.
        let dated = |id: &str| id.rsplit('-').take(3).all(|p| p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty());
        let version = |id: &str| -> Vec<u32> { id.split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse().ok()).collect() };
        ids.iter()
            .filter(|id| id.starts_with("gpt-image") && !dated(id))
            .max_by_key(|id| version(id))
            .cloned()
            .or_else(|| ids.iter().find(|id| id.as_str() == "dall-e-3").cloned())
            .unwrap_or_else(|| "gpt-image-1".to_owned())
    }

    async fn generate_image(&self, a: &Value) -> Result<String, String> {
        let prompt = arg(a, "prompt")?;
        let path = ensure_ext(&arg(a, "path")?, "png");
        let Some(key) = &self.openai_key else {
            return Err("Aucune clé OpenAI configurée : ajoute-la dans Paramètres (Clé API OpenAI) pour générer des images. \
                        En attendant, utilise l'outil `svg_to_png` pour dessiner l'illustration en SVG."
                .into());
        };
        let size = a.get("size").and_then(Value::as_str).unwrap_or("1024x1024");
        let http = reqwest::Client::new();
        let model = self.pick_image_model(&http, key).await;
        let mut body = json!({"model": model, "prompt": prompt, "n": 1, "size": size});
        if model.starts_with("dall-e") {
            body["response_format"] = json!("b64_json");
        }
        let resp = http
            .post(format!("{}/images/generations", self.openai_base))
            .bearer_auth(key)
            .json(&body)
            .send()
            .await
            .map_err(err)?;
        let status = resp.status();
        let text = resp.text().await.map_err(err)?;
        if !status.is_success() {
            return Err(format!("génération d'image refusée (HTTP {status}, modèle {model}) : {text}"));
        }
        let v: Value = serde_json::from_str(&text).map_err(err)?;
        let first = &v["data"][0];
        let bytes = if let Some(b64) = first["b64_json"].as_str() {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.decode(b64).map_err(err)?
        } else if let Some(url) = first["url"].as_str() {
            http.get(url).send().await.map_err(err)?.bytes().await.map_err(err)?.to_vec()
        } else {
            return Err(format!("réponse sans image : {text}"));
        };
        self.workspace.write_bytes(&path, &bytes).await.map_err(err)?;
        Ok(format!("image générée : {path} ({} Ko, modèle {model}, {size})", bytes.len() / 1024))
    }

    async fn svg_to_png(&self, a: &Value) -> Result<String, String> {
        let svg = arg(a, "svg")?;
        let path = ensure_ext(&arg(a, "path")?, "png");
        let width = a.get("width").and_then(Value::as_u64).map_or(1024.0, |w| w.clamp(64, 4096) as f32);
        let png = tokio::task::spawn_blocking(move || -> Result<(Vec<u8>, u32, u32), String> {
            use resvg::{tiny_skia, usvg};
            let mut opt = usvg::Options::default();
            opt.fontdb_mut().load_system_fonts();
            let tree = usvg::Tree::from_data(svg.as_bytes(), &opt).map_err(|e| format!("SVG invalide : {e}"))?;
            let size = tree.size();
            let scale = width / size.width();
            let (w, h) = (width.ceil() as u32, (size.height() * scale).ceil() as u32);
            let mut pixmap = tiny_skia::Pixmap::new(w.max(1), h.max(1)).ok_or("dimensions d'image invalides")?;
            resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
            Ok((pixmap.encode_png().map_err(|e| e.to_string())?, w, h))
        })
        .await
        .map_err(err)??;
        self.workspace.write_bytes(&path, &png.0).await.map_err(err)?;
        Ok(format!("illustration créée : {path} ({}×{} px, {} Ko)", png.1, png.2, png.0.len() / 1024))
    }

    // ------------------------------------------------------------------ PDF

    async fn create_pdf(&self, a: &Value) -> Result<String, String> {
        let path = ensure_ext(&arg(a, "path")?, "pdf");
        let markdown = arg(a, "markdown")?;
        let title = a.get("title").and_then(Value::as_str).map(str::to_owned);
        let author = a.get("author").and_then(Value::as_str).map(str::to_owned);

        // Chemins des images résolus (et confinés au workspace) avant de passer en tâche bloquante.
        let mut images: HashMap<String, PathBuf> = HashMap::new();
        let mut missing: Vec<String> = Vec::new();
        for line in markdown.lines() {
            if let Some((_, img)) = parse_image(line.trim()) {
                if images.contains_key(&img) {
                    continue;
                }
                match self.workspace.resolve_path(&img).await {
                    Ok(p) if p.is_file() => {
                        images.insert(img, p);
                    }
                    _ => missing.push(img),
                }
            }
        }
        let n_images = images.len();
        // Polices standard d'abord : texte réellement lisible (sélection, recherche, indexation) et fichier léger.
        // Si le texte contient des caractères hors d'Europe de l'Ouest, la police système est intégrée à la place.
        let all_text = format!("{markdown}{}{}", title.clone().unwrap_or_default(), author.clone().unwrap_or_default());
        let standard = fits_standard_charset(&all_text);
        let (bytes, warnings, selectable) = tokio::task::spawn_blocking(move || {
            if standard
                && let Ok((b, w)) = build_pdf(&markdown, title.clone(), author.clone(), &images, true) {
                    return Ok::<_, String>((b, w, true));
                }
            build_pdf(&markdown, title, author, &images, false).map(|(b, w)| (b, w, false))
        })
        .await
        .map_err(err)??;
        self.workspace.write_bytes(&path, &bytes).await.map_err(err)?;
        let mut out = format!("PDF créé : {path} ({} Ko, {n_images} image(s))", bytes.len() / 1024);
        if !selectable {
            out.push_str("\nNote : le texte contient des caractères spéciaux ; la police a été intégrée et le texte de ce PDF ne sera pas extractible par un autre outil.");
        }
        missing.extend(warnings);
        if !missing.is_empty() {
            out.push_str(&format!(
                "\nAttention — éléments non intégrés : {}. Crée d'abord ces images (generate_image / svg_to_png) puis relance create_pdf.",
                missing.join(" ; ")
            ));
        }
        Ok(out)
    }
}

fn ensure_ext(path: &str, ext: &str) -> String {
    if std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
        path.to_owned()
    } else {
        format!("{path}.{ext}")
    }
}

/// `![légende](chemin)` sur une ligne entière.
fn parse_image(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix("![")?;
    let (alt, rest) = rest.split_once("](")?;
    let path = rest.strip_suffix(')')?;
    Some((alt.to_owned(), path.trim().to_owned()))
}

// ---------------------------------------------------------------------- mise en page

use genpdfi::elements::{Break, Image, PageBreak, Paragraph};
use genpdfi::style::Style;
use genpdfi::{Alignment, Document, Element, Margins, SimplePageDecorator};

/// Polices système (Arial, DejaVu, Liberation…) : (normal, gras, italique, gras italique).
fn font_candidates() -> Vec<[PathBuf; 4]> {
    let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let w = |a: &str, b: &str, c: &str, d: &str| {
        let base = PathBuf::from(&win).join("Fonts");
        [base.join(a), base.join(b), base.join(c), base.join(d)]
    };
    let p = |dir: &str, a: &str, b: &str, c: &str, d: &str| {
        let base = PathBuf::from(dir);
        [base.join(a), base.join(b), base.join(c), base.join(d)]
    };
    vec![
        w("arial.ttf", "arialbd.ttf", "ariali.ttf", "arialbi.ttf"),
        w("segoeui.ttf", "segoeuib.ttf", "segoeuii.ttf", "segoeuiz.ttf"),
        w("times.ttf", "timesbd.ttf", "timesi.ttf", "timesbi.ttf"),
        p("/System/Library/Fonts/Supplemental", "Arial.ttf", "Arial Bold.ttf", "Arial Italic.ttf", "Arial Bold Italic.ttf"),
        p("/usr/share/fonts/truetype/liberation", "LiberationSans-Regular.ttf", "LiberationSans-Bold.ttf", "LiberationSans-Italic.ttf", "LiberationSans-BoldItalic.ttf"),
        p("/usr/share/fonts/truetype/dejavu", "DejaVuSans.ttf", "DejaVuSans-Bold.ttf", "DejaVuSans-Oblique.ttf", "DejaVuSans-BoldOblique.ttf"),
        p("/usr/share/fonts/dejavu", "DejaVuSans.ttf", "DejaVuSans-Bold.ttf", "DejaVuSans-Oblique.ttf", "DejaVuSans-BoldOblique.ttf"),
    ]
}

/// `builtin` : polices standard du PDF (Helvetica), non intégrées. Le texte reste alors sélectionnable,
/// cherchable et indexable, et le fichier est léger ; seuls les caractères d'Europe de l'Ouest sont pris en
/// charge. Sinon la police système est intégrée (tous les caractères, mais fichier lourd et texte non extractible).
pub(crate) fn load_font_family(builtin: bool) -> Result<genpdfi::fonts::FontFamily<genpdfi::fonts::FontData>, String> {
    use printpdf::BuiltinFont as B;
    let standard = [B::Helvetica, B::HelveticaBold, B::HelveticaOblique, B::HelveticaBoldOblique];
    use genpdfi::fonts::{FontData, FontFamily};
    for set in font_candidates() {
        if !set.iter().all(|f| f.is_file()) {
            continue;
        }
        // Le fichier de police sert toujours à mesurer le texte (mise en page), même s'il n'est pas intégré.
        let load = |i: usize| std::fs::read(&set[i]).map_err(|e| e.to_string()).and_then(|b| FontData::new(b, builtin.then_some(standard[i])).map_err(|e| e.to_string()));
        if let (Ok(regular), Ok(bold), Ok(italic), Ok(bold_italic)) = (load(0), load(1), load(2), load(3)) {
            return Ok(FontFamily { regular, bold, italic, bold_italic });
        }
    }
    Err("aucune police système utilisable (Arial, Liberation ou DejaVu requise) pour compiler le PDF".into())
}

/// Segments inline : (texte, gras, italique).
fn inline_segments(text: &str) -> Vec<(String, bool, bool)> {
    let mut out: Vec<(String, bool, bool)> = Vec::new();
    let (mut bold, mut italic) = (false, false);
    let mut cur = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let flush = |cur: &mut String, out: &mut Vec<(String, bool, bool)>, b: bool, it: bool| {
        if !cur.is_empty() {
            out.push((std::mem::take(cur), b, it));
        }
    };
    while i < chars.len() {
        let c = chars[i];
        if c == '*' && chars.get(i + 1) == Some(&'*') {
            flush(&mut cur, &mut out, bold, italic);
            bold = !bold;
            i += 2;
        } else if c == '*' || (c == '_' && (i == 0 || !chars[i - 1].is_alphanumeric()) && chars.get(i + 1).is_some_and(|n| !n.is_whitespace())) || (c == '_' && italic && chars.get(i + 1).is_none_or(|n| !n.is_alphanumeric())) {
            flush(&mut cur, &mut out, bold, italic);
            italic = !italic;
            i += 1;
        } else if c == '`' {
            i += 1;
        } else {
            cur.push(c);
            i += 1;
        }
    }
    flush(&mut cur, &mut out, bold, italic);
    out
}

fn styled_paragraph(text: &str, base: Style) -> Paragraph {
    let mut p = Paragraph::default();
    for (t, b, i) in inline_segments(text) {
        let mut st = base;
        if b {
            st.set_bold();
        }
        if i {
            st.set_italic();
        }
        p.push_styled(t, st);
    }
    p
}

/// Image aplatie sur fond blanc (le PDF ne gère pas la transparence), écrite en PNG temporaire.
fn prepare_image(src: &PathBuf, n: usize) -> Result<(PathBuf, u32, u32), String> {
    let img = image::open(src).map_err(|e| format!("{} : {e}", src.display()))?.to_rgba8();
    let (w, h) = img.dimensions();
    let mut flat = image::RgbImage::new(w, h);
    for (x, y, px) in img.enumerate_pixels() {
        let a = u32::from(px[3]);
        let mix = |c: u8| ((u32::from(c) * a + 255 * (255 - a)) / 255) as u8;
        flat.put_pixel(x, y, image::Rgb([mix(px[0]), mix(px[1]), mix(px[2])]));
    }
    let tmp = std::env::temp_dir().join(format!("forge-pdf-{}-{n}.png", std::process::id()));
    flat.save(&tmp).map_err(|e| e.to_string())?;
    Ok((tmp, w, h))
}

/// Compresse les flux du PDF (les images y sont écrites brutes : plusieurs Mo pour une illustration).
/// En cas d'échec, le PDF d'origine est rendu tel quel.
fn compress_pdf(bytes: Vec<u8>) -> Vec<u8> {
    let compressed = std::panic::catch_unwind(|| {
        let mut doc = lopdf::Document::load_mem(&bytes).ok()?;
        doc.compress();
        let mut out = Vec::new();
        doc.save_to(&mut out).ok()?;
        Some(out)
    });
    match compressed {
        Ok(Some(out)) if !out.is_empty() && out.len() < bytes.len() => out,
        _ => bytes,
    }
}

/// Remplace les caractères typographiques courants absents des polices standard par un équivalent simple.
fn to_standard_charset(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{2032}' => out.push('\''),
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{2033}' => out.push('"'),
            '\u{2013}' | '\u{2014}' | '\u{2212}' | '\u{2011}' => out.push('-'),
            '\u{2026}' => out.push_str("..."),
            '\u{0153}' => out.push_str("oe"),
            '\u{0152}' => out.push_str("OE"),
            '\u{2022}' | '\u{25CF}' | '\u{25E6}' => out.push('-'),
            '\u{202F}' | '\u{2009}' | '\u{200A}' | '\u{2007}' => out.push('\u{00A0}'),
            '\u{200B}' | '\u{FEFF}' => {}
            '\u{20AC}' => out.push_str("EUR"),
            other => out.push(other),
        }
    }
    out
}

/// Vrai si tout le texte tient dans le jeu de caractères des polices standard (Latin-1) après remplacement.
fn fits_standard_charset(text: &str) -> bool {
    to_standard_charset(text).chars().all(|c| (c as u32) < 0x100)
}

fn build_pdf(markdown: &str, title: Option<String>, author: Option<String>, images: &HashMap<String, PathBuf>, builtin: bool) -> Result<(Vec<u8>, Vec<String>), String> {
    let (owned_md, title, author) = if builtin {
        (to_standard_charset(markdown), title.map(|t| to_standard_charset(&t)), author.map(|a| to_standard_charset(&a)))
    } else {
        (markdown.to_owned(), title, author)
    };
    let markdown = owned_md.as_str();
    let bullet = if builtin { "-" } else { "•" };
    let family = load_font_family(builtin)?;
    let mut doc = Document::new(family);
    doc.set_paper_size(genpdfi::PaperSize::A4);
    if let Some(t) = &title {
        doc.set_title(t.clone());
    }
    let mut deco = SimplePageDecorator::new();
    deco.set_margins(20);
    deco.set_header(|page| {
        let mut p = Paragraph::new(if page > 1 { page.to_string() } else { String::new() });
        p.set_alignment(Alignment::Right);
        p.styled(Style::new().with_font_size(9))
    });
    doc.set_page_decorator(deco);

    let mut warnings = Vec::new();
    let mut temps: Vec<PathBuf> = Vec::new();

    if let Some(t) = &title {
        doc.push(Paragraph::new(t.clone()).aligned(Alignment::Center).styled(Style::new().bold().with_font_size(26)));
        if let Some(a) = &author {
            doc.push(Break::new(0.5_f32));
            doc.push(Paragraph::new(a.clone()).aligned(Alignment::Center).styled(Style::new().italic().with_font_size(13)));
        }
        doc.push(Break::new(2.0_f32));
    }

    let mut para: Vec<String> = Vec::new();
    let flush = |doc: &mut Document, para: &mut Vec<String>| {
        if !para.is_empty() {
            let text = para.join(" ");
            doc.push(styled_paragraph(&text, Style::new().with_font_size(11)).padded(Margins::trbl(0, 0, 3, 0)));
            para.clear();
        }
    };

    for (n, raw) in markdown.lines().enumerate() {
        let line = raw.trim_end();
        let t = line.trim();
        if t.is_empty() {
            flush(&mut doc, &mut para);
        } else if t == "---" || t == "***" || t.eq_ignore_ascii_case("<!-- pagebreak -->") || t == "\\pagebreak" {
            flush(&mut doc, &mut para);
            doc.push(PageBreak::new());
        } else if let Some(h) = t.strip_prefix("### ") {
            flush(&mut doc, &mut para);
            doc.push(styled_paragraph(h, Style::new().bold().with_font_size(13)).padded(Margins::trbl(4, 0, 2, 0)));
        } else if let Some(h) = t.strip_prefix("## ") {
            flush(&mut doc, &mut para);
            doc.push(styled_paragraph(h, Style::new().bold().with_font_size(16)).padded(Margins::trbl(6, 0, 3, 0)));
        } else if let Some(h) = t.strip_prefix("# ") {
            flush(&mut doc, &mut para);
            doc.push(styled_paragraph(h, Style::new().bold().with_font_size(21)).padded(Margins::trbl(8, 0, 4, 0)));
        } else if let Some((alt, img)) = parse_image(t) {
            flush(&mut doc, &mut para);
            match images.get(&img).map(|p| prepare_image(p, n)) {
                Some(Ok((tmp, w, h))) => {
                    let mut target = (f64::from(w) / 6.0).clamp(40.0, PAGE_WIDTH_MM);
                    if target * f64::from(h) / f64::from(w) > MAX_IMAGE_HEIGHT_MM {
                        target = MAX_IMAGE_HEIGHT_MM * f64::from(w) / f64::from(h);
                    }
                    let dpi = f64::from(w) / (target / 25.4);
                    match Image::from_path(&tmp) {
                        Ok(im) => {
                            doc.push(im.with_alignment(Alignment::Center).with_dpi(dpi as f32));
                            if !alt.trim().is_empty() {
                                doc.push(Paragraph::new(alt).aligned(Alignment::Center).styled(Style::new().italic().with_font_size(9)));
                            }
                            doc.push(Break::new(1.0_f32));
                        }
                        Err(e) => warnings.push(format!("{img} : {e}")),
                    }
                    temps.push(tmp);
                }
                Some(Err(e)) => warnings.push(e),
                None => {} // déjà signalée comme manquante
            }
        } else if let Some(q) = t.strip_prefix("> ") {
            flush(&mut doc, &mut para);
            doc.push(styled_paragraph(q, Style::new().italic().with_font_size(11)).padded(Margins::trbl(0, 0, 3, 8)));
        } else if let Some(item) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            flush(&mut doc, &mut para);
            doc.push(styled_paragraph(&format!("{bullet}  {item}"), Style::new().with_font_size(11)).padded(Margins::trbl(0, 0, 1, 6)));
        } else {
            para.push(t.to_owned());
        }
    }
    flush(&mut doc, &mut para);

    let mut buf: Vec<u8> = Vec::new();
    let rendered = doc.render(&mut buf).map_err(|e| format!("compilation PDF impossible : {e}"));
    for tmp in temps {
        let _ = std::fs::remove_file(tmp);
    }
    rendered?;
    Ok((compress_pdf(buf), warnings))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn kit(dir: &std::path::Path, base: Option<String>) -> MediaKit {
        let ws = Workspace::create(dir).await.map_err(|e| e.to_string()).unwrap_or_else(|e| panic!("{e}"));
        let mut k = MediaKit::new(ws, Some("k".into()), None);
        if let Some(b) = base {
            k.openai_base = b;
        }
        k
    }

    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("forge-media-{name}-{}", std::process::id()))
    }

    #[tokio::test]
    async fn svg_becomes_a_real_png() {
        let dir = tmp("svg");
        let k = kit(&dir, None).await;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect width="100" height="50" fill="#fc0"/><circle cx="50" cy="25" r="15" fill="#c00"/></svg>"##;
        let out = k.svg_to_png(&json!({"svg": svg, "path": "img/a", "width": 200})).await;
        assert!(out.is_ok(), "{out:?}");
        let bytes = std::fs::read(dir.join("img/a.png")).unwrap_or_default();
        assert_eq!(&bytes[..4], &[0x89, b'P', b'N', b'G']);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn pdf_is_compiled_with_an_embedded_image() {
        if load_font_family(true).is_err() {
            return; // pas de police système (CI minimale)
        }
        let dir = tmp("pdf");
        let k = kit(&dir, None).await;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><rect width="100" height="100" fill="#39c"/></svg>"##;
        let _ = k.svg_to_png(&json!({"svg": svg, "path": "i.png"})).await;
        let md = "# Le petit lapin\n\nIl était une fois un **lapin** très *curieux*.\n\n![Le lapin](i.png)\n\n---\n\n## Chapitre 2\n\n- une carotte\n- une salade\n";
        let out = k.create_pdf(&json!({"path": "livre", "markdown": md, "title": "Histoire", "author": "Claude"})).await;
        assert!(out.is_ok(), "{out:?}");
        let bytes = std::fs::read(dir.join("livre.pdf")).unwrap_or_default();
        assert_eq!(&bytes[..5], b"%PDF-");
        assert!(bytes.len() > 5_000, "pdf trop petit : {}", bytes.len());
        // Le texte doit être réellement présent dans le PDF (sélection, recherche, indexation), et le fichier léger.
        let text = pdf_extract::extract_text(dir.join("livre.pdf")).unwrap_or_default();
        assert!(text.contains("lapin") && text.contains("Chapitre 2") && text.contains("curieux"), "texte extrait : {text:?}");
        assert!(text.contains("était"), "les accents doivent survivre : {text:?}");
        assert!(bytes.len() < 400_000, "polices standard attendues (fichier léger) : {} octets", bytes.len());
        if let Ok(keep) = std::env::var("FORGE_PDF_OUT") {
            let _ = std::fs::copy(dir.join("livre.pdf"), keep);
        }
        assert!(!out.unwrap_or_default().contains("Attention"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn image_generation_decodes_and_saves_base64() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/models")).respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"data": [{"id": "gpt-image-1"}, {"id": "gpt-image-2"}, {"id": "gpt-image-2-2026-04-21"}, {"id": "gpt-4o"}]}),
        )).mount(&server).await;
        Mock::given(method("POST")).and(path("/images/generations")).and(wiremock::matchers::body_partial_json(json!({"model": "gpt-image-2"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [{"b64_json": "iVBORw0="}]})))
            .mount(&server)
            .await;
        let dir = tmp("gen");
        let k = kit(&dir, Some(server.uri())).await;
        let out = k.generate_image(&json!({"prompt": "un lapin", "path": "couv.png"})).await;
        assert!(out.is_ok(), "{out:?}");
        assert_eq!(std::fs::read(dir.join("couv.png")).unwrap_or_default(), vec![0x89, b'P', b'N', b'G', 0x0d]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn missing_key_gives_actionable_error() {
        let dir = tmp("nokey");
        let mut k = kit(&dir, None).await;
        k.openai_key = None;
        let e = k.generate_image(&json!({"prompt": "x", "path": "a.png"})).await.err().unwrap_or_default();
        assert!(e.contains("svg_to_png"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
