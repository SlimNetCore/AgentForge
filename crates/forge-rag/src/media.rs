//! Fichiers qui ne sont pas du texte : archives, images, audio, vidéo, binaires quelconques.
//!
//! - **Archives** (zip, tar, tar.gz, gz) : décompressées dans un dossier temporaire avec des garde-fous
//!   (nombre d'entrées, taille totale, chemins hors du dossier), puis lues comme un dossier ordinaire.
//! - **Audio et vidéo** : transcrits par un service compatible OpenAI (`/audio/transcriptions` : OpenAI, Groq,
//!   faster-whisper-server, LocalAI…). Si `ffmpeg` est installé, la piste audio est extraite et découpée en
//!   segments ; sinon le fichier est envoyé tel quel (limite de 24 Mo, formats acceptés par l'API).
//! - **Images** : reconnaissance de texte (Windows), sinon seule une fiche descriptive est indexée.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// Famille d'un fichier d'après son extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Audio,
    Video,
    Image,
    Archive,
    Other,
}

const AUDIO: &[&str] = &["mp3", "wav", "flac", "ogg", "oga", "m4a", "aac", "opus", "wma", "mpga"];
const VIDEO: &[&str] = &["mp4", "webm", "mkv", "avi", "mov", "m4v", "wmv", "flv", "mpeg", "mpg"];
const IMAGE: &[&str] = &["png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff", "ico", "svgz", "heic"];
const ZIP: &[&str] = &["zip", "jar", "war", "apk", "epub"];

pub fn kind(path: &Path) -> Kind {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") || name.ends_with(".tar") || name.ends_with(".gz") {
        return Kind::Archive;
    }
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_lowercase).unwrap_or_default();
    let is = |list: &[&str]| list.contains(&ext.as_str());
    if is(ZIP) {
        Kind::Archive
    } else if is(AUDIO) {
        Kind::Audio
    } else if is(VIDEO) {
        Kind::Video
    } else if is(IMAGE) {
        Kind::Image
    } else {
        Kind::Other
    }
}

/// Taille maximale acceptée par famille.
pub fn max_bytes(kind: Kind) -> u64 {
    match kind {
        Kind::Archive => 1 << 30,
        Kind::Audio | Kind::Video => 4 << 30,
        Kind::Image => 60 << 20,
        Kind::Other => 2 << 20,
    }
}

// ─── Fiches descriptives ─────────────────────────────────────────────────────

/// Fiche d'un fichier dont le contenu n'est pas lisible : son nom et son type restent cherchables.
pub fn stub(rel: &str, size: u64, what: &str) -> String {
    let ext = Path::new(rel).extension().and_then(|e| e.to_str()).unwrap_or("");
    let mut s = format!("{what} : {rel}\nNom du fichier : {}\n", Path::new(rel).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    if !ext.is_empty() {
        s.push_str(&format!("Type : .{}\n", ext.to_lowercase()));
    }
    s.push_str(&format!("Taille : {}\n", human_size(size)));
    s
}

pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["octets", "Ko", "Mo", "Go"];
    let (mut v, mut i) = (bytes as f64, 0);
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{bytes} octets")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

/// Vrai si le début du fichier ressemble à du binaire (octet nul ou UTF-8 invalide).
pub fn looks_binary(path: &Path) -> bool {
    let mut buf = [0_u8; 8192];
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let n = f.read(&mut buf).unwrap_or(0);
    let head = &buf[..n];
    if head.contains(&0) {
        return true;
    }
    // Une coupure au milieu d'un caractère multi-octets en fin de tampon n'est pas du binaire.
    match std::str::from_utf8(head) {
        Ok(_) => false,
        Err(e) => e.error_len().is_some(),
    }
}

// ─── Transcription audio / vidéo ─────────────────────────────────────────────

/// Service de transcription compatible OpenAI.
#[derive(Debug, Clone)]
pub struct MediaConfig {
    /// Adresse de base, par exemple `https://api.openai.com/v1` (on ajoute `/audio/transcriptions`).
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
}

static CONFIG: RwLock<Option<MediaConfig>> = RwLock::new(None);

/// Réglé au début de chaque indexation d'après les réglages de l'utilisateur.
pub fn set_config(config: Option<MediaConfig>) {
    *CONFIG.write().unwrap_or_else(std::sync::PoisonError::into_inner) = config;
}

fn config() -> Option<MediaConfig> {
    CONFIG.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

/// Limite d'envoi direct d'un fichier à l'API (OpenAI : 25 Mo).
const DIRECT_LIMIT: u64 = 24 * 1024 * 1024;
const SEGMENT_SECONDS: u32 = 600;
const MAX_SEGMENTS: usize = 30;
/// Formats que l'API accepte sans conversion.
const DIRECT_EXT: &[&str] = &["mp3", "mp4", "mpeg", "mpga", "m4a", "wav", "webm", "ogg", "oga", "flac"];

fn ffmpeg_available() -> bool {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Extrait la piste audio en segments mp3 mono 16 kHz de dix minutes.
fn split_audio(path: &Path, dir: &Path) -> Result<Vec<PathBuf>, String> {
    let pattern = dir.join("part%03d.mp3");
    let out = std::process::Command::new("ffmpeg")
        .args(["-y", "-v", "error", "-i"])
        .arg(path)
        .args(["-vn", "-ac", "1", "-ar", "16000", "-b:a", "32k", "-f", "segment", "-segment_time"])
        .arg(SEGMENT_SECONDS.to_string())
        .args(["-reset_timestamps", "1"])
        .arg(&pattern)
        .output()
        .map_err(|e| format!("ffmpeg n'a pas pu démarrer : {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        return Err(format!("ffmpeg a échoué : {}", msg.lines().last().unwrap_or("erreur inconnue")));
    }
    let mut parts: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "mp3"))
        .collect();
    parts.sort();
    if parts.is_empty() {
        return Err("aucune piste audio dans ce fichier".into());
    }
    Ok(parts)
}

async fn send_segment(client: &reqwest::Client, cfg: &MediaConfig, name: String, bytes: Vec<u8>) -> Result<String, String> {
    let part = reqwest::multipart::Part::bytes(bytes).file_name(name);
    let form = reqwest::multipart::Form::new().part("file", part).text("model", cfg.model.clone()).text("response_format", "json");
    let url = format!("{}/audio/transcriptions", cfg.base_url.trim_end_matches('/'));
    let mut req = client.post(url).multipart(form);
    if let Some(key) = cfg.api_key.as_deref().filter(|k| !k.is_empty()) {
        req = req.bearer_auth(key);
    }
    let resp = req.send().await.map_err(|e| format!("service de transcription injoignable : {e}"))?;
    let status = resp.status();
    let body = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        let detail: String = body.chars().take(200).collect();
        return Err(format!("transcription refusée (HTTP {}) : {detail}", status.as_u16()));
    }
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| format!("réponse de transcription illisible : {e}"))?;
    Ok(v.get("text").and_then(|t| t.as_str()).unwrap_or_default().trim().to_owned())
}

fn timestamp(seconds: u32) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

/// Transcrit un fichier audio ou vidéo. `Err` porte la raison affichée à l'utilisateur.
pub fn transcribe(path: &Path, size: u64) -> Result<String, String> {
    let cfg = config().ok_or("transcription non configurée (Paramètres → Transcription audio et vidéo)")?;
    let handle = tokio::runtime::Handle::try_current().map_err(|_| "pas de runtime pour la transcription".to_owned())?;
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_lowercase).unwrap_or_default();
    let direct_ok = DIRECT_EXT.contains(&ext.as_str()) && size <= DIRECT_LIMIT;
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(900)).build().map_err(|e| e.to_string())?;

    // Sans ffmpeg, un petit fichier dans un format accepté part tel quel.
    let ffmpeg = ffmpeg_available();
    if !ffmpeg {
        if !direct_ok {
            return Err("fichier trop gros ou format non accepté par l'API : installez ffmpeg pour extraire l'audio".into());
        }
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| format!("audio.{ext}"));
        let text = handle.block_on(send_segment(&client, &cfg, name, bytes))?;
        return if text.is_empty() { Err("aucune parole détectée".into()) } else { Ok(text) };
    }

    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let parts = split_audio(path, tmp.path())?;
    let mut out = String::new();
    for (i, part) in parts.iter().take(MAX_SEGMENTS).enumerate() {
        let bytes = std::fs::read(part).map_err(|e| e.to_string())?;
        let text = handle.block_on(send_segment(&client, &cfg, format!("part{i:03}.mp3"), bytes))?;
        if !text.is_empty() {
            out.push_str(&format!("[{}] {text}\n\n", timestamp(u32::try_from(i).unwrap_or(0) * SEGMENT_SECONDS)));
        }
    }
    if parts.len() > MAX_SEGMENTS {
        out.push_str(&format!("[… seules les {} premières minutes sont transcrites]\n", MAX_SEGMENTS as u32 * SEGMENT_SECONDS / 60));
    }
    if out.trim().is_empty() {
        Err("aucune parole détectée".into())
    } else {
        Ok(out)
    }
}

// ─── Archives ────────────────────────────────────────────────────────────────

const MAX_ENTRIES: usize = 3000;
const MAX_TOTAL: u64 = 1 << 30;
const MAX_ENTRY: u64 = 150 << 20;

/// Chemin de destination sûr pour une entrée d'archive : relatif, sans `..`.
fn safe_join(dest: &Path, name: &str) -> Option<PathBuf> {
    let rel = Path::new(name);
    if rel.is_absolute() || rel.components().any(|c| !matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir)) {
        return None;
    }
    Some(dest.join(rel))
}

fn write_limited(reader: &mut dyn std::io::Read, target: &Path, total: &mut u64) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut file = std::fs::File::create(target).map_err(|e| e.to_string())?;
    // `take` borne l'écriture : une archive piégée (zip bomb) ne peut pas remplir le disque.
    let copied = std::io::copy(&mut reader.take(MAX_ENTRY), &mut file).map_err(|e| e.to_string())?;
    *total += copied;
    if *total > MAX_TOTAL {
        return Err("archive trop volumineuse une fois décompressée (plus de 1 Go)".into());
    }
    Ok(())
}

fn extract_zip(path: &Path, dest: &Path) -> Result<usize, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("archive illisible : {e}"))?;
    let (mut total, mut count) = (0_u64, 0_usize);
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() || entry.encrypted() {
            continue;
        }
        let Some(target) = safe_join(dest, entry.name()) else { continue };
        count += 1;
        if count > MAX_ENTRIES {
            return Err(format!("archive de plus de {MAX_ENTRIES} fichiers"));
        }
        write_limited(&mut entry, &target, &mut total)?;
    }
    Ok(count)
}

fn extract_tar(reader: impl std::io::Read, dest: &Path) -> Result<usize, String> {
    let mut archive = tar::Archive::new(reader);
    let (mut total, mut count) = (0_u64, 0_usize);
    for entry in archive.entries().map_err(|e| format!("archive illisible : {e}"))? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let name = entry.path().map_err(|e| e.to_string())?.to_string_lossy().into_owned();
        let Some(target) = safe_join(dest, &name) else { continue };
        count += 1;
        if count > MAX_ENTRIES {
            return Err(format!("archive de plus de {MAX_ENTRIES} fichiers"));
        }
        write_limited(&mut entry, &target, &mut total)?;
    }
    Ok(count)
}

/// Décompresse une archive dans `dest` ; renvoie le nombre de fichiers extraits.
pub fn extract_archive(path: &Path, dest: &Path) -> Result<usize, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let open = || std::fs::File::open(path).map_err(|e| e.to_string());
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        extract_tar(flate2::read::GzDecoder::new(open()?), dest)
    } else if name.ends_with(".tar") {
        extract_tar(open()?, dest)
    } else if name.ends_with(".gz") {
        let inner = name.trim_end_matches(".gz");
        let target = safe_join(dest, inner).ok_or("nom de fichier invalide")?;
        let mut total = 0;
        write_limited(&mut flate2::read::GzDecoder::new(open()?), &target, &mut total)?;
        Ok(1)
    } else {
        extract_zip(path, dest)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn kinds_follow_extensions() {
        assert_eq!(kind(Path::new("a/b.MP4")), Kind::Video);
        assert_eq!(kind(Path::new("voix.wav")), Kind::Audio);
        assert_eq!(kind(Path::new("scan.JPG")), Kind::Image);
        assert_eq!(kind(Path::new("x.tar.gz")), Kind::Archive);
        assert_eq!(kind(Path::new("x.docx.zip")), Kind::Archive);
        assert_eq!(kind(Path::new("main.rs")), Kind::Other);
    }

    #[test]
    fn unsafe_paths_are_refused() {
        let d = Path::new("/tmp/x");
        assert!(safe_join(d, "../evil").is_none());
        assert!(safe_join(d, "/etc/passwd").is_none());
        assert!(safe_join(d, "a/../../b").is_none());
        assert!(safe_join(d, "ok/sub/f.txt").is_some());
    }

    #[test]
    fn zip_and_targz_are_extracted() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("a.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("docs/note.txt", opts).unwrap();
            z.write_all(b"bonjour").unwrap();
            z.start_file("../evil.txt", opts).unwrap();
            z.write_all(b"x").unwrap();
            z.finish().unwrap();
        }
        let out = dir.path().join("out");
        assert_eq!(extract_archive(&zip_path, &out).unwrap(), 1);
        assert_eq!(std::fs::read_to_string(out.join("docs/note.txt")).unwrap(), "bonjour");
        assert!(!dir.path().join("evil.txt").exists());

        let tgz = dir.path().join("b.tar.gz");
        {
            let enc = flate2::write::GzEncoder::new(std::fs::File::create(&tgz).unwrap(), flate2::Compression::fast());
            let mut t = tar::Builder::new(enc);
            let data = b"contenu tar";
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            t.append_data(&mut h, "dir/f.md", &data[..]).unwrap();
            t.into_inner().unwrap().finish().unwrap();
        }
        let out2 = dir.path().join("out2");
        assert_eq!(extract_archive(&tgz, &out2).unwrap(), 1);
        assert_eq!(std::fs::read_to_string(out2.join("dir/f.md")).unwrap(), "contenu tar");
    }

    #[test]
    fn binary_sniffing_and_stub() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("x.bin");
        std::fs::write(&bin, [0x89, 0x50, 0, 1, 2]).unwrap();
        let txt = dir.path().join("t.txt");
        std::fs::write(&txt, "héllo").unwrap();
        assert!(looks_binary(&bin) && !looks_binary(&txt));
        let s = stub("dossier/logo.PNG", 2048, "Image");
        assert!(s.contains("logo.PNG") && s.contains("Type : .png") && s.contains("2.0 Ko"));
    }
}
