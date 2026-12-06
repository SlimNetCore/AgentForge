//! Authentification de l'espace d'équipe : mots de passe, jetons de session, limitation des tentatives.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::Argon2;
use sha2::{Digest, Sha256};

/// Durée de vie d'une session.
pub const SESSION_DAYS: i64 = 30;
/// Longueur minimale d'un mot de passe.
pub const MIN_PASSWORD: usize = 10;

const MAX_FAILURES: usize = 5;
const WINDOW: Duration = Duration::from_secs(15 * 60);

/// Refuse un mot de passe trop court, avec un message à afficher tel quel.
pub fn check_password(pw: &str) -> Result<(), String> {
    if pw.chars().count() < MIN_PASSWORD {
        return Err(format!("le mot de passe doit compter au moins {MIN_PASSWORD} caractères"));
    }
    Ok(())
}

/// Empreinte Argon2id du mot de passe, avec un sel aléatoire (format PHC).
pub fn hash_password(pw: &str) -> anyhow::Result<String> {
    Argon2::default().hash_password(pw.as_bytes()).map(|h| h.to_string()).map_err(|e| anyhow::anyhow!("hachage du mot de passe impossible : {e}"))
}

pub fn verify_password(pw: &str, hash: &str) -> bool {
    Argon2::default().verify_password(pw.as_bytes(), hash).is_ok()
}

/// Empreinte d'un jeton : c'est elle qui est stockée, jamais le jeton.
pub fn token_hash(clear: &str) -> String {
    Sha256::digest(clear.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Nouveau jeton de session : `(jeton en clair, empreinte)`. 244 bits d'aléa du système.
pub fn new_token() -> (String, String) {
    let clear = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    let hash = token_hash(&clear);
    (clear, hash)
}

/// Comparaison sans sortie anticipée, pour ne rien révéler par le temps de réponse.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Cinq échecs en un quart d'heure pour une même clé (adresse e-mail, adresse réseau) : la clé est bloquée
/// jusqu'à ce que les échecs sortent de la fenêtre.
#[derive(Default)]
pub struct LoginLimiter {
    failures: Mutex<HashMap<String, Vec<Instant>>>,
}

impl LoginLimiter {
    fn with<T>(&self, f: impl FnOnce(&mut HashMap<String, Vec<Instant>>) -> T) -> T {
        f(&mut self.failures.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// `true` si une tentative est permise pour cette clé.
    pub fn check(&self, key: &str) -> bool {
        self.with(|m| {
            let now = Instant::now();
            m.retain(|_, v| {
                v.retain(|t| now.duration_since(*t) < WINDOW);
                !v.is_empty()
            });
            m.get(key).is_none_or(|v| v.len() < MAX_FAILURES)
        })
    }

    /// Admet une tentative si aucune des clés n'a atteint son plafond, et la compte aussitôt pour chacune :
    /// des tentatives simultanées ne passent pas toutes avant le premier échec.
    pub fn admit(&self, keys: &[(&str, usize)]) -> bool {
        self.with(|m| {
            let now = Instant::now();
            m.retain(|_, v| {
                v.retain(|t| now.duration_since(*t) < WINDOW);
                !v.is_empty()
            });
            if keys.iter().any(|(k, max)| m.get(*k).is_some_and(|v| v.len() >= *max)) {
                return false;
            }
            keys.iter().for_each(|(k, _)| m.entry((*k).to_owned()).or_default().push(now));
            true
        })
    }

    pub fn failed(&self, key: &str) {
        self.with(|m| m.entry(key.to_owned()).or_default().push(Instant::now()));
    }

    pub fn succeeded(&self, key: &str) {
        self.with(|m| {
            m.remove(key);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attempts_are_counted_when_admitted_and_each_key_has_its_own_ceiling() {
        let l = LoginLimiter::default();
        // Cinq tentatives pour la paire, admises et comptées sans attendre leur résultat.
        for _ in 0..5 {
            assert!(l.admit(&[("paire", 5), ("adresse", 20)]));
        }
        assert!(!l.admit(&[("paire", 5), ("adresse", 20)]));
        // Une autre provenance garde l'accès au même compte, jusqu'au plafond du compte.
        assert!(l.admit(&[("autre paire", 5), ("adresse", 20)]));
        l.succeeded("paire");
        assert!(l.admit(&[("paire", 5), ("adresse", 20)]));
    }

    #[test]
    fn a_password_verifies_only_against_its_own_hash() -> anyhow::Result<()> {
        let h = hash_password("un mot de passe long")?;
        assert!(h.starts_with("$argon2id$"));
        assert!(verify_password("un mot de passe long", &h));
        assert!(!verify_password("un autre mot de passe", &h));
        assert!(!verify_password("x", "pas une empreinte"));
        assert_ne!(h, hash_password("un mot de passe long")?);
        Ok(())
    }

    #[test]
    fn short_passwords_are_refused() {
        assert!(check_password("neuf char").is_err());
        assert!(check_password("dix caract").is_ok());
    }

    #[test]
    fn tokens_are_unique_and_stored_hashed() {
        let (a, ha) = new_token();
        let (b, _) = new_token();
        assert_ne!(a, b);
        assert_eq!(a.len(), 64);
        assert_eq!(ha, token_hash(&a));
        assert_eq!(ha.len(), 64);
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
    }

    #[test]
    fn the_sixth_attempt_is_blocked_until_a_success() {
        let l = LoginLimiter::default();
        for _ in 0..5 {
            assert!(l.check("a@b.c"));
            l.failed("a@b.c");
        }
        assert!(!l.check("a@b.c"));
        assert!(l.check("autre@b.c"));
        l.succeeded("a@b.c");
        assert!(l.check("a@b.c"));
    }
}
