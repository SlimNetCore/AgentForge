//! Déclencheur e-mail : un message reçu dans une boîte IMAP lance une exécution.
//!
//! Le client IMAP est volontairement minimal (connexion chiffrée, LOGIN, EXAMINE, UID SEARCH, UID FETCH) : la boîte est
//! ouverte en lecture seule, aucun message n'est marqué comme lu ni déplacé.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use forge_core::models::Pipeline;
use forge_core::secrets::SecretStore;
use forge_db::Db;
use forge_orchestrator::Orchestrator;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

/// Octets lus par message, au plus.
const MAX_MESSAGE_BYTES: usize = 300 * 1024;
/// Caractères du corps passés en consigne, au plus.
const MAX_BODY_CHARS: usize = 20_000;
/// Messages traités par passage, au plus.
const MAX_PER_TICK: usize = 10;
const TIMEOUT: Duration = Duration::from_secs(30);

pub struct EmailTrigger<'a> {
    pub host: &'a str,
    pub port: u16,
    pub user: &'a str,
    pub folder: &'a str,
    /// Filtres facultatifs, insensibles à la casse.
    pub from_contains: &'a str,
    pub subject_contains: &'a str,
}

/// Clé du mot de passe de la boîte dans le trousseau, propre au pipeline.
pub fn secret_key(pipeline_id: &str) -> String {
    format!("trigger:email:{pipeline_id}")
}

// ---------------------------------------------------------------- lecture d'un message

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Mail {
    pub from: String,
    pub subject: String,
    pub date: String,
    pub body: String,
}

fn split(raw: &[u8]) -> (&[u8], &[u8]) {
    let at = |sep: &[u8]| raw.windows(sep.len()).position(|w| w == sep).map(|i| (i, sep.len()));
    match at(b"\r\n\r\n").or_else(|| at(b"\n\n")) {
        Some((i, n)) => (&raw[..i], &raw[i + n..]),
        None => (raw, &[]),
    }
}

/// En-têtes en minuscules, lignes repliées recollées ; le premier de chaque nom l'emporte.
fn headers(block: &[u8]) -> HashMap<String, String> {
    let text = String::from_utf8_lossy(block);
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if line.starts_with([' ', '\t']) {
            if let Some(last) = out.last_mut() {
                last.1.push(' ');
                last.1.push_str(line.trim());
            }
        } else if let Some((k, v)) = line.split_once(':') {
            out.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
        }
    }
    let mut map = HashMap::new();
    for (k, v) in out {
        map.entry(k).or_insert(v);
    }
    map
}

fn charset_text(bytes: &[u8], charset: &str) -> String {
    match charset.trim().trim_matches('"').to_ascii_lowercase().as_str() {
        "iso-8859-1" | "latin1" | "iso-8859-15" | "windows-1252" | "cp1252" => bytes.iter().map(|b| char::from(*b)).collect(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn quoted_printable(input: &[u8], header: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        match input[i] {
            b'_' if header => out.push(b' '),
            b'=' => {
                let hex = input.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                if let Some(b) = hex {
                    out.push(b);
                    i += 2;
                } else if input.get(i + 1) == Some(&b'\r') && input.get(i + 2) == Some(&b'\n') {
                    i += 2; // fin de ligne « douce »
                } else if input.get(i + 1) == Some(&b'\n') {
                    i += 1;
                } else {
                    out.push(b'=');
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    out
}

fn base64_bytes(input: &[u8]) -> Vec<u8> {
    let compact: Vec<u8> = input.iter().copied().filter(|b| !b.is_ascii_whitespace()).collect();
    base64::engine::general_purpose::STANDARD.decode(&compact).or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(compact.strip_suffix(b"=").unwrap_or(&compact))).unwrap_or_default()
}

/// Décode les mots encodés des en-têtes (`=?utf-8?B?…?=`, `=?iso-8859-1?Q?…?=`).
fn decode_words(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    let mut after_word = false;
    while let Some(start) = rest.find("=?") {
        let parts: Vec<&str> = rest[start + 2..].splitn(3, '?').collect();
        let end = parts.get(2).and_then(|t| t.find("?="));
        let (Some(end), 3) = (end, parts.len()) else { break };
        let before = &rest[..start];
        // Les blancs entre deux mots encodés ne font pas partie du texte.
        if !(after_word && before.trim().is_empty()) {
            out.push_str(before);
        }
        let payload = &parts[2].as_bytes()[..end];
        let bytes = if parts[1].eq_ignore_ascii_case("b") { base64_bytes(payload) } else { quoted_printable(payload, true) };
        out.push_str(&charset_text(&bytes, parts[0]));
        rest = &parts[2][end + 2..];
        after_word = true;
    }
    out.push_str(rest);
    out.trim().to_owned()
}

/// Paramètre d'un en-tête (`boundary`, `charset`), sans guillemets.
fn param(header: &str, name: &str) -> Option<String> {
    header.split(';').skip(1).filter_map(|p| p.split_once('=')).find(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().trim_matches('"').to_owned())
}

fn strip_html(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    let lower = html.to_lowercase();
    let mut skip_until: Option<&str> = None;
    let mut i = 0;
    while i < html.len() {
        if let Some(end) = skip_until {
            match lower[i..].find(end) {
                Some(j) => {
                    i += j + end.len();
                    skip_until = None;
                }
                None => break,
            }
            continue;
        }
        let Some(c) = html[i..].chars().next() else { break };
        if c == '<' {
            if lower[i..].starts_with("<style") {
                skip_until = Some("</style>");
            } else if lower[i..].starts_with("<script") {
                skip_until = Some("</script>");
            } else {
                in_tag = true;
                if lower[i..].starts_with("<br") || lower[i..].starts_with("</p") || lower[i..].starts_with("</div") {
                    out.push('\n');
                }
            }
        } else if c == '>' && in_tag {
            in_tag = false;
        } else if !in_tag {
            out.push(c);
        }
        i += c.len_utf8();
    }
    out.replace("&nbsp;", " ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'")
}

/// Texte d'une partie MIME : la première partie `text/plain`, sinon le HTML débarrassé de ses balises.
fn body_text(head: &HashMap<String, String>, body: &[u8], depth: usize) -> Option<(bool, String)> {
    let ctype = head.get("content-type").map_or("text/plain", String::as_str);
    let kind = ctype.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    if kind.starts_with("multipart/") {
        let boundary = format!("--{}", param(ctype, "boundary")?);
        if depth >= 5 {
            return None;
        }
        let text = String::from_utf8_lossy(body);
        let mut html = None;
        for part in text.split(boundary.as_str()).skip(1) {
            if part.starts_with("--") {
                break;
            }
            let (h, b) = split(part.trim_start_matches(['\r', '\n']).as_bytes());
            match body_text(&headers(h), b, depth + 1) {
                Some((true, plain)) => return Some((true, plain)),
                Some((false, other)) if html.is_none() => html = Some(other),
                _ => {}
            }
        }
        return html.map(|h| (false, h));
    }
    if !kind.starts_with("text/") {
        return None;
    }
    let bytes = match head.get("content-transfer-encoding").map(|e| e.trim().to_ascii_lowercase()).as_deref() {
        Some("base64") => base64_bytes(body),
        Some("quoted-printable") => quoted_printable(body, false),
        _ => body.to_vec(),
    };
    let text = charset_text(&bytes, &param(ctype, "charset").unwrap_or_default());
    Some(if kind == "text/html" { (false, strip_html(&text)) } else { (true, text) })
}

/// Lit un message brut (RFC 5322) : expéditeur, objet, date et texte.
pub fn parse(raw: &[u8]) -> Mail {
    let (h, b) = split(raw);
    let head = headers(h);
    let get = |k: &str| head.get(k).map(|v| decode_words(v)).unwrap_or_default();
    let body = body_text(&head, b, 0).map(|(_, t)| t).unwrap_or_default();
    let body: String = body.replace("\r\n", "\n").trim().chars().take(MAX_BODY_CHARS).collect();
    Mail { from: get("from"), subject: get("subject"), date: get("date"), body }
}

// ---------------------------------------------------------------- client IMAP

struct Imap<S> {
    io: BufReader<S>,
    tag: u32,
}

/// Une ligne de réponse non marquée, avec le bloc de données (« littéral ») qu'elle annonce éventuellement.
type Line = (String, Option<Vec<u8>>);

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

impl<S: AsyncRead + AsyncWrite + Unpin> Imap<S> {
    async fn line(&mut self) -> anyhow::Result<String> {
        let mut buf = Vec::new();
        let n = tokio::time::timeout(TIMEOUT, self.io.read_until(b'\n', &mut buf)).await.map_err(|_| anyhow::anyhow!("le serveur de messagerie ne répond plus"))??;
        anyhow::ensure!(n > 0, "le serveur de messagerie a fermé la connexion");
        Ok(String::from_utf8_lossy(&buf).trim_end().to_owned())
    }

    async fn greeting(&mut self) -> anyhow::Result<()> {
        let hello = self.line().await?;
        anyhow::ensure!(hello.starts_with("* OK") || hello.starts_with("* PREAUTH"), "accueil IMAP inattendu : {hello}");
        Ok(())
    }

    /// Envoie une commande et rend les lignes reçues jusqu'à sa conclusion ; `NO` ou `BAD` est une erreur.
    async fn command(&mut self, command: &str, shown: &str) -> anyhow::Result<Vec<Line>> {
        self.tag += 1;
        let tag = format!("a{}", self.tag);
        let stream = self.io.get_mut();
        stream.write_all(format!("{tag} {command}\r\n").as_bytes()).await?;
        stream.flush().await?;
        let mut out = Vec::new();
        loop {
            let line = self.line().await?;
            if let Some(status) = line.strip_prefix(&format!("{tag} ")) {
                anyhow::ensure!(status.starts_with("OK"), "{shown} refusé par le serveur : {status}");
                return Ok(out);
            }
            // « {n} » en fin de ligne : n octets de données suivent.
            let literal = line.strip_suffix('}').and_then(|l| l.rsplit_once('{')).and_then(|(_, n)| n.parse::<usize>().ok());
            match literal {
                Some(n) => {
                    anyhow::ensure!(n <= MAX_MESSAGE_BYTES + 1024, "message trop volumineux annoncé par le serveur");
                    let mut data = vec![0_u8; n];
                    tokio::time::timeout(TIMEOUT, self.io.read_exact(&mut data)).await.map_err(|_| anyhow::anyhow!("le serveur de messagerie ne répond plus"))??;
                    out.push((line, Some(data)));
                }
                None => out.push((line, None)),
            }
        }
    }
}

fn bracket_number(lines: &[Line], name: &str) -> Option<u64> {
    let key = format!("[{name} ");
    lines.iter().find_map(|(l, _)| l.split_once(&key).and_then(|(_, r)| r.split(']').next()).and_then(|n| n.trim().parse().ok()))
}

/// État de la boîte et nouveaux messages (identifiant, contenu brut) au-delà de `last_uid`.
/// `last_uid` absent : aucun message n'est lu, seul l'état est rendu.
async fn fetch_new<S: AsyncRead + AsyncWrite + Unpin>(stream: S, user: &str, password: &str, folder: &str, last: Option<(u64, u64)>) -> anyhow::Result<(u64, u64, Vec<(u64, Vec<u8>)>)> {
    let mut imap = Imap { io: BufReader::new(stream), tag: 0 };
    imap.greeting().await?;
    imap.command(&format!("LOGIN {} {}", quote(user), quote(password)), "identifiant ou mot de passe").await?;
    let opened = imap.command(&format!("EXAMINE {}", quote(folder)), "ouverture du dossier").await?;
    let validity = bracket_number(&opened, "UIDVALIDITY").unwrap_or(0);
    let next = bracket_number(&opened, "UIDNEXT").unwrap_or(1);
    let mut messages = Vec::new();
    // Un changement de UIDVALIDITY signifie que le serveur a renuméroté la boîte : on repart de son état actuel.
    if let Some((_, last_uid)) = last.filter(|(v, _)| *v == validity) {
        let found = imap.command(&format!("UID SEARCH UID {}:*", last_uid + 1), "recherche").await?;
        let mut uids: Vec<u64> = found
            .iter()
            .filter_map(|(l, _)| l.strip_prefix("* SEARCH"))
            .flat_map(|l| l.split_whitespace().filter_map(|n| n.parse::<u64>().ok()).collect::<Vec<_>>())
            .filter(|u| *u > last_uid)
            .collect();
        uids.sort_unstable();
        uids.dedup();
        for uid in uids.into_iter().take(MAX_PER_TICK) {
            let got = imap.command(&format!("UID FETCH {uid} (BODY.PEEK[]<0.{MAX_MESSAGE_BYTES}>)"), "lecture du message").await?;
            if let Some(data) = got.into_iter().find_map(|(_, d)| d) {
                messages.push((uid, data));
            }
        }
    }
    let _ = imap.command("LOGOUT", "déconnexion").await;
    Ok((validity, next.saturating_sub(1), messages))
}

async fn connect(host: &str, port: u16) -> anyhow::Result<tokio_rustls::client::TlsStream<tokio::net::TcpStream>> {
    use rustls_platform_verifier::ConfigVerifierExt;
    use tokio_rustls::rustls::{pki_types::ServerName, ClientConfig};
    let config = ClientConfig::with_platform_verifier().map_err(|e| anyhow::anyhow!("configuration TLS impossible : {e}"))?;
    let name = ServerName::try_from(host.to_owned()).map_err(|_| anyhow::anyhow!("nom de serveur invalide : {host}"))?;
    let tcp = tokio::time::timeout(TIMEOUT, tokio::net::TcpStream::connect((host, port)))
        .await
        .map_err(|_| anyhow::anyhow!("{host}:{port} ne répond pas"))?
        .map_err(|e| anyhow::anyhow!("connexion à {host}:{port} impossible : {e}"))?;
    let tls = tokio::time::timeout(TIMEOUT, tokio_rustls::TlsConnector::from(Arc::new(config)).connect(name, tcp))
        .await
        .map_err(|_| anyhow::anyhow!("{host}:{port} ne répond pas"))?
        .map_err(|e| anyhow::anyhow!("connexion chiffrée à {host}:{port} refusée : {e}"))?;
    Ok(tls)
}

fn keep(mail: &Mail, t: &EmailTrigger<'_>) -> bool {
    let has = |text: &str, wanted: &str| wanted.trim().is_empty() || text.to_lowercase().contains(&wanted.trim().to_lowercase());
    has(&mail.from, t.from_contains) && has(&mail.subject, t.subject_contains)
}

/// Vérifie l'accès à la boîte ; rend le nombre de messages qu'elle contient d'après le serveur.
pub async fn test(t: &EmailTrigger<'_>, password: &str) -> anyhow::Result<String> {
    let stream = connect(t.host.trim(), t.port).await?;
    let (_, last_uid, _) = fetch_new(stream, t.user.trim(), password, t.folder.trim(), None).await?;
    Ok(format!("Connexion réussie à {} (dossier {}, dernier message n° {last_uid}).", t.host.trim(), t.folder.trim()))
}

/// Lit les messages arrivés depuis le dernier passage et lance une exécution par message retenu.
/// Le premier passage ne fait que noter l'état de la boîte : les messages déjà présents ne déclenchent rien.
pub async fn tick(db: &Db, secrets: &SecretStore, orch: &Arc<Orchestrator>, p: &Pipeline, t: &EmailTrigger<'_>) -> anyhow::Result<usize> {
    let password = secrets.get(&secret_key(&p.id)).await.map_err(|_| anyhow::anyhow!("mot de passe de la boîte absent (fenêtre Déclencheur du pipeline)"))?;
    let stream = connect(t.host.trim(), t.port).await?;
    run(db, orch, p, t, stream, &password).await
}

async fn run<S: AsyncRead + AsyncWrite + Unpin>(db: &Db, orch: &Arc<Orchestrator>, p: &Pipeline, t: &EmailTrigger<'_>, stream: S, password: &str) -> anyhow::Result<usize> {
    let key = format!("trigger_email:{}", p.id);
    let mailbox = format!("{}|{}|{}", t.host.trim(), t.user.trim(), t.folder.trim());
    let state = db.get_setting(&key).await?.filter(|s| s.get("mailbox").and_then(Value::as_str) == Some(mailbox.as_str()));
    let number = |k: &str| state.as_ref().and_then(|s| s.get(k)).and_then(Value::as_u64);
    let last = number("uidvalidity").zip(number("last_uid"));
    let (validity, newest, messages) = fetch_new(stream, t.user.trim(), password, t.folder.trim(), last).await?;

    let mut last_uid = match last {
        Some((v, uid)) if v == validity => uid,
        _ => newest,
    };
    let mut started = 0;
    for (uid, raw) in messages {
        last_uid = last_uid.max(uid);
        let mail = parse(&raw);
        let reference = format!("email:{validity}:{uid}");
        if !keep(&mail, t) || db.task_exists_for_ref(&p.id, &reference).await? {
            continue;
        }
        let input = format!("Un e-mail est arrivé.\n\nDe : {}\nObjet : {}\nDate : {}\n\n{}", mail.from, mail.subject, mail.date, mail.body);
        let title = format!("{} — e-mail : {}", p.name, mail.subject.chars().take(60).collect::<String>());
        let task = orch.create_task(&p.id, &title, Some(reference), &input).await?;
        started += 1;
        let orch = orch.clone();
        tokio::spawn(async move {
            if let Err(e) = orch.execute_task(&task).await {
                tracing::error!(task = %task.id, error = %e, "triggered task error");
            }
        });
    }
    if last != Some((validity, last_uid)) {
        db.set_setting(&key, &json!({ "mailbox": mailbox, "uidvalidity": validity, "last_uid": last_uid })).await?;
    }
    Ok(started)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn plain_and_encoded_messages_are_read() {
        let mail = parse(b"From: =?UTF-8?B?w4lyaWMgRHVyYW5k?= <eric@exemple.fr>\r\nSubject: =?iso-8859-1?Q?Facture_n=B0_42?=\r\n =?utf-8?Q?_=C3=A0_payer?=\r\nDate: Mon, 7 Dec 2026 09:00:00 +0100\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nBonjour,=\r\n voici la facture =C3=A0 r=C3=A9gler.\r\n");
        assert_eq!(mail.from, "Éric Durand <eric@exemple.fr>");
        assert_eq!(mail.subject, "Facture n° 42 à payer");
        assert_eq!(mail.body, "Bonjour, voici la facture à régler.");
    }

    #[test]
    fn multipart_prefers_plain_text_and_falls_back_to_html() {
        let both = b"Subject: Test\r\nContent-Type: multipart/alternative; boundary=\"xx\"\r\n\r\n--xx\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Bonjour <b>HTML</b></p>\r\n--xx\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\nQm9uam91ciB0ZXh0ZQ==\r\n--xx--\r\n";
        assert_eq!(parse(both).body, "Bonjour texte");
        let html = b"Subject: Test\r\nContent-Type: multipart/mixed; boundary=yy\r\n\r\n--yy\r\nContent-Type: text/html\r\n\r\n<style>p{}</style><p>Prix &lt; 10&nbsp;&amp; livr\xc3\xa9</p>\r\n--yy\r\nContent-Type: application/pdf\r\n\r\n%PDF\r\n--yy--\r\n";
        assert_eq!(parse(html).body, "Prix < 10 & livré");
    }

    /// Faux serveur IMAP : répond aux commandes attendues et note ce qu'il reçoit.
    async fn server(mut io: tokio::io::DuplexStream, message: &'static [u8]) -> Vec<String> {
        let mut seen = Vec::new();
        io.write_all(b"* OK pret\r\n").await.unwrap();
        let mut reader = BufReader::new(&mut io);
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                break;
            }
            let (tag, cmd) = line.trim_end().split_once(' ').unwrap();
            seen.push(cmd.to_owned());
            let reply = if cmd.starts_with("LOGIN") {
                if cmd.contains("\"bon\"") { format!("{tag} OK connecte\r\n") } else { format!("{tag} NO [AUTHENTICATIONFAILED] mauvais mot de passe\r\n") }
            } else if cmd.starts_with("EXAMINE") {
                format!("* 3 EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n* OK [UIDNEXT 13] ok\r\n{tag} OK [READ-ONLY] fait\r\n")
            } else if cmd.starts_with("UID SEARCH") {
                format!("* SEARCH 11 12\r\n{tag} OK fait\r\n")
            } else if cmd.starts_with("UID FETCH 12") {
                let mut out = format!("* 3 FETCH (UID 12 BODY[]<0> {{{}}}\r\n", message.len()).into_bytes();
                out.extend_from_slice(message);
                out.extend_from_slice(format!(")\r\n{tag} OK fait\r\n").as_bytes());
                reader.get_mut().write_all(&out).await.unwrap();
                continue;
            } else {
                format!("{tag} OK fait\r\n")
            };
            reader.get_mut().write_all(reply.as_bytes()).await.unwrap();
        }
        seen
    }

    #[tokio::test]
    async fn only_messages_after_the_last_seen_one_are_fetched() {
        const MESSAGE: &[u8] = b"From: a@b.fr\r\nSubject: Nouveau\r\n\r\nCorps {3}\r\nsuite";
        let (client, remote) = tokio::io::duplex(4096);
        let srv = tokio::spawn(server(remote, MESSAGE));
        // Premier passage : rien n'est lu, l'état de la boîte est rendu.
        let (validity, newest, none) = fetch_new(client, "moi", "bon", "INBOX", None).await.unwrap();
        assert_eq!((validity, newest, none.len()), (7, 12, 0));
        assert_eq!(srv.await.unwrap(), ["LOGIN \"moi\" \"bon\"", "EXAMINE \"INBOX\"", "LOGOUT"]);

        // Le message 11 est déjà vu : seul le 12 est lu, sans être marqué comme lu (BODY.PEEK).
        let (client, remote) = tokio::io::duplex(4096);
        let srv = tokio::spawn(server(remote, MESSAGE));
        let (_, _, got) = fetch_new(client, "moi", "bon", "INBOX", Some((7, 11))).await.unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, 12);
        assert_eq!(parse(&got[0].1), Mail { from: "a@b.fr".into(), subject: "Nouveau".into(), date: String::new(), body: "Corps {3}\nsuite".into() });
        let seen = srv.await.unwrap();
        assert_eq!(seen[2], "UID SEARCH UID 12:*");
        assert!(seen[3].starts_with("UID FETCH 12 (BODY.PEEK[]<0."));

        let (client, remote) = tokio::io::duplex(4096);
        tokio::spawn(server(remote, MESSAGE));
        let refused = fetch_new(client, "moi", "faux", "INBOX", None).await.unwrap_err().to_string();
        assert!(refused.contains("identifiant ou mot de passe refusé"), "{refused}");
    }

    #[test]
    fn filters_are_case_insensitive() {
        let mail = Mail { from: "Support <support@Client.fr>".into(), subject: "[URGENT] Panne".into(), ..Mail::default() };
        let t = |from: &'static str, subject: &'static str| EmailTrigger { host: "", port: 993, user: "", folder: "", from_contains: from, subject_contains: subject };
        assert!(keep(&mail, &t("", "")) && keep(&mail, &t("client.fr", "urgent")));
        assert!(!keep(&mail, &t("autre.fr", "")) && !keep(&mail, &t("", "facture")));
    }
}
