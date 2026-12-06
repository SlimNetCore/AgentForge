//! Garde-fous d'un pipeline (réglage `guardrails:<pipeline>`) : outils interdits, outils soumis à l'accord
//! d'un humain, masquage des secrets et des données personnelles, et journal d'audit des actions.

use std::sync::{Arc, LazyLock};
use std::time::Instant;

use async_trait::async_trait;
use forge_core::llm::ToolSpec;
use forge_core::runtime::Tool;
use forge_db::audit::AuditEntry;
use forge_db::Db;
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

/// Réglage des garde-fous d'un pipeline.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Guardrails {
    /// Outils qu'aucun agent du pipeline ne peut utiliser.
    #[serde(default)]
    pub blocked_tools: Vec<String>,
    /// Outils dont chaque appel attend l'accord d'un humain, quel que soit l'agent.
    #[serde(default)]
    pub confirm_tools: Vec<String>,
    /// Masque les clés, jetons et mots de passe dans ce que les outils renvoient au modèle et dans les réponses.
    #[serde(default)]
    pub redact_secrets: bool,
    /// Masque aussi les adresses e-mail, numéros de téléphone, IBAN et numéros de carte.
    #[serde(default)]
    pub redact_pii: bool,
}

impl Guardrails {
    /// Garde-fous du pipeline de cette exécution (aucun pour un agent lancé seul).
    pub async fn load(db: &Db, task_id: &str) -> (Self, Option<String>) {
        let pipeline_id = db.get_task(task_id).await.ok().and_then(|t| t.pipeline_id);
        let Some(pid) = &pipeline_id else { return (Self::default(), None) };
        let guard = db.get_setting(&format!("guardrails:{pid}")).await.ok().flatten().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        (guard, pipeline_id)
    }

    /// Texte masqué selon les réglages, et nombre d'éléments masqués.
    pub fn redact(&self, text: &str) -> (String, usize) {
        let mut out = text.to_owned();
        let mut count = 0;
        if self.redact_secrets {
            count += apply(&mut out, &SECRETS);
        }
        if self.redact_pii {
            count += apply(&mut out, &PII);
            count += redact_cards(&mut out);
        }
        (out, count)
    }
}

struct Pattern {
    re: Regex,
    /// Groupe à masquer (0 = toute la correspondance).
    group: usize,
    label: &'static str,
}

fn pattern(re: &str, group: usize, label: &'static str) -> Option<Pattern> {
    Regex::new(re).ok().map(|re| Pattern { re, group, label })
}

static SECRETS: LazyLock<Vec<Pattern>> = LazyLock::new(|| {
    [
        pattern(r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----", 0, "clé privée"),
        pattern(r"\bsk-ant-[A-Za-z0-9_\-]{20,}", 0, "clé API"),
        pattern(r"\bsk-[A-Za-z0-9_\-]{20,}", 0, "clé API"),
        pattern(r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{30,}", 0, "jeton GitHub"),
        pattern(r"\bgithub_pat_[A-Za-z0-9_]{30,}", 0, "jeton GitHub"),
        pattern(r"\bglpat-[A-Za-z0-9_\-]{20,}", 0, "jeton GitLab"),
        pattern(r"\bxox[baprs]-[A-Za-z0-9\-]{10,}", 0, "jeton Slack"),
        pattern(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b", 0, "clé AWS"),
        pattern(r"\bAIza[0-9A-Za-z_\-]{35}", 0, "clé Google"),
        pattern(r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}", 0, "jeton JWT"),
        pattern(r"(?i)\bbearer\s+([A-Za-z0-9._~+/\-]{20,}=*)", 1, "jeton"),
        pattern(r"(?i)://[^/\s:@]+:([^@\s/]{3,})@", 1, "mot de passe"),
        pattern(
            r#"(?i)\b(?:pass(?:word|wd)?|mot_?de_?passe|secret|api[_\-]?key|access[_\-]?key|auth[_\-]?token|token|client[_\-]?secret)["']?\s*[:=]\s*["']?([^\s"',;&]{6,})"#,
            1,
            "secret",
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
});

static PII: LazyLock<Vec<Pattern>> = LazyLock::new(|| {
    [
        pattern(r"\b[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}\b", 0, "e-mail"),
        pattern(r"\b[A-Z]{2}\d{2}(?: ?[A-Z0-9]{4}){3,7}(?: ?[A-Z0-9]{1,3})?\b", 0, "IBAN"),
        pattern(r"(?:\+\d{1,3}[ .\-]?|\b0)\d(?:[ .\-]?\d{2}){4}\b", 0, "téléphone"),
    ]
    .into_iter()
    .flatten()
    .collect()
});

static CARD: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\b\d(?:[ \-]?\d){12,18}\b").ok());

fn apply(text: &mut String, patterns: &[Pattern]) -> usize {
    let mut count = 0;
    for p in patterns {
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for caps in p.re.captures_iter(text) {
            let Some(m) = caps.get(p.group) else { continue };
            // Déjà masqué par un motif plus précis.
            if m.as_str().starts_with("[masqué") {
                continue;
            }
            out.push_str(&text[last..m.start()]);
            out.push_str(&format!("[masqué : {}]", p.label));
            last = m.end();
            count += 1;
        }
        out.push_str(&text[last..]);
        *text = out;
    }
    count
}

fn luhn(digits: &[u32]) -> bool {
    let sum: u32 = digits.iter().rev().enumerate().map(|(i, d)| if i % 2 == 1 { let x = d * 2; if x > 9 { x - 9 } else { x } } else { *d }).sum();
    sum.is_multiple_of(10)
}

/// Numéros de carte : 13 à 19 chiffres qui passent le contrôle de Luhn (évite de masquer un identifiant quelconque).
fn redact_cards(text: &mut String) -> usize {
    let Some(re) = CARD.as_ref() else { return 0 };
    let mut count = 0;
    let out = re.replace_all(text, |caps: &regex::Captures<'_>| {
        let digits: Vec<u32> = caps[0].chars().filter_map(|c| c.to_digit(10)).collect();
        if luhn(&digits) {
            count += 1;
            "[masqué : carte]".to_owned()
        } else {
            caps[0].to_owned()
        }
    });
    *text = out.into_owned();
    count
}

/// Enveloppe un outil : masque ce qu'il renvoie au modèle et consigne l'appel dans le journal d'audit.
pub struct GuardTool {
    pub inner: Arc<dyn Tool>,
    pub guard: Arc<Guardrails>,
    pub db: Db,
    pub task_id: String,
    pub pipeline_id: Option<String>,
    pub agent_id: String,
    pub agent_name: String,
}

const DETAIL_MAX: usize = 2000;

#[async_trait]
impl Tool for GuardTool {
    fn spec(&self) -> ToolSpec {
        self.inner.spec()
    }

    async fn call(&self, args: Value) -> Result<String, String> {
        let name = self.inner.spec().name;
        let (mut detail, _) = self.guard.redact(&args.to_string());
        if detail.len() > DETAIL_MAX {
            let cut = (0..=DETAIL_MAX).rev().find(|i| detail.is_char_boundary(*i)).unwrap_or(0);
            detail.truncate(cut);
            detail.push('…');
        }
        let started = Instant::now();
        let result = self.inner.call(args).await;
        let mut redacted = 0;
        let result = match result {
            Ok(out) => {
                let (out, n) = self.guard.redact(&out);
                redacted = n;
                Ok(out)
            }
            Err(e) => Err(self.guard.redact(&e).0),
        };
        let outcome = match &result {
            Ok(_) => "ok",
            Err(e) if e.starts_with("Action refusée par l'humain") => "denied",
            Err(_) => "error",
        };
        let entry = AuditEntry {
            id: String::new(),
            created_at: chrono::Utc::now(),
            task_id: self.task_id.clone(),
            pipeline_id: self.pipeline_id.clone(),
            agent_id: self.agent_id.clone(),
            agent_name: self.agent_name.clone(),
            tool: name,
            detail,
            outcome: outcome.to_owned(),
            redacted: i64::try_from(redacted).unwrap_or(i64::MAX),
            duration_ms: i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX),
        };
        if let Err(e) = self.db.add_audit(&entry).await {
            tracing::warn!(error = %e, "journal d'audit : écriture impossible");
        }
        result
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    fn guard(secrets: bool, pii: bool) -> Guardrails {
        Guardrails { redact_secrets: secrets, redact_pii: pii, ..Guardrails::default() }
    }

    struct Leaky;
    #[async_trait]
    impl Tool for Leaky {
        fn spec(&self) -> ToolSpec {
            ToolSpec { name: "fs_read".into(), description: String::new(), parameters: serde_json::json!({}) }
        }
        async fn call(&self, args: Value) -> Result<String, String> {
            if args["path"] == "refus" { Err("Action refusée par l'humain.".into()) } else { Ok("API_KEY=abcdef123456 fin".into()) }
        }
    }

    #[tokio::test]
    async fn calls_are_masked_and_written_to_the_audit_log() {
        let db = Db::open_in_memory().await.expect("db");
        let tool = GuardTool {
            inner: Arc::new(Leaky),
            guard: Arc::new(guard(true, false)),
            db: db.clone(),
            task_id: "t1".into(),
            pipeline_id: Some("p1".into()),
            agent_id: "a1".into(),
            agent_name: "Dev".into(),
        };
        assert_eq!(tool.call(serde_json::json!({"path": ".env", "token": "abcdefghij"})).await.as_deref(), Ok("API_KEY=[masqué : secret] fin"));
        assert!(tool.call(serde_json::json!({"path": "refus"})).await.is_err());
        let log = db.list_audit(Some("p1"), 10).await.expect("audit");
        assert_eq!(log.len(), 2);
        assert_eq!((log[0].outcome.as_str(), log[1].outcome.as_str()), ("denied", "ok"));
        assert_eq!((log[1].tool.as_str(), log[1].agent_name.as_str(), log[1].redacted), ("fs_read", "Dev", 1));
        assert!(!log[1].detail.contains("abcdefghij"), "{}", log[1].detail);
        assert!(db.list_audit(Some("autre"), 10).await.expect("audit").is_empty());
    }

    #[test]
    fn secrets_are_masked_and_the_rest_is_kept() {
        let text = "clé sk-ant-api03-abcdefghijklmnopqrstuvwx et ghp_abcdefghijklmnopqrstuvwxyz0123456789\nDATABASE_URL=postgres://app:s3cretPwd@db:5432/x\npassword = \"hunter2hunter2\"\nAuthorization: Bearer abcdefghijklmnopqrstuvwxyz123456\nversion = 1.2.3";
        let (out, n) = guard(true, false).redact(text);
        assert_eq!(n, 5, "{out}");
        for leaked in ["abcdefghijklmnopqrstuvwx", "s3cretPwd", "hunter2hunter2"] {
            assert!(!out.contains(leaked), "{leaked} a fui :\n{out}");
        }
        assert!(out.contains("postgres://app:[masqué : mot de passe]@db:5432/x"));
        assert!(out.contains("version = 1.2.3"));
    }

    #[test]
    fn personal_data_is_masked_only_when_asked() {
        let text = "Contact : jean.dupont@example.com, 06 12 34 56 78, carte 4111 1111 1111 1111, commande 1234567890123456, IBAN FR76 3000 6000 0112 3456 7890 189";
        assert_eq!(guard(true, false).redact(text).1, 0);
        let (out, n) = guard(false, true).redact(text);
        assert_eq!(n, 4, "{out}");
        assert!(!out.contains("jean.dupont") && !out.contains("4111") && !out.contains("3000 6000"));
        // Un nombre long qui n'est pas une carte valide est laissé tel quel.
        assert!(out.contains("1234567890123456"));
        assert_eq!(guard(false, false).redact(text), (text.to_owned(), 0));
    }
}
