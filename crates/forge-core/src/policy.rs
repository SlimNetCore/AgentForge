//! Règles d'exécution du processus : ce que les agents ont le droit de faire sur la machine qui les héberge.

use std::sync::atomic::{AtomicBool, Ordering};

static HOST_COMMANDS: AtomicBool = AtomicBool::new(true);
static PERSONAL_PROVIDERS: AtomicBool = AtomicBool::new(true);

/// Message quand un agent d'un espace d'équipe est réglé sur un fournisseur qui passe par un abonnement personnel.
pub const PERSONAL_PROVIDERS_REFUSED: &str = "« Claude Code (abonnement) » n'est pas disponible sur un espace d'équipe : choisissez pour cet agent un fournisseur avec une clé d'API.";

/// Autorise ou interdit les fournisseurs qui utilisent l'abonnement personnel de la machine (CLI Claude Code).
/// Interdit sur un espace d'équipe : l'abonnement d'une personne servirait à tous les membres.
pub fn set_personal_providers(allowed: bool) {
    PERSONAL_PROVIDERS.store(allowed, Ordering::Relaxed);
}

/// `Err` avec le message à afficher si les fournisseurs personnels sont interdits.
pub fn check_personal_providers() -> Result<(), String> {
    if PERSONAL_PROVIDERS.load(Ordering::Relaxed) { Ok(()) } else { Err(PERSONAL_PROVIDERS_REFUSED.to_owned()) }
}

/// Message renvoyé à l'agent quand une commande sur la machine hôte est refusée.
pub const HOST_COMMANDS_REFUSED: &str = "exécution refusée : sur un espace d'équipe, les commandes ne tournent pas directement sur le serveur. \
Utilisez le bac à sable Docker (Paramètres → Bac à sable), ou demandez à un administrateur du serveur de définir AGENTFORGE_ALLOW_HOST_COMMANDS=1.";

/// Autorise ou interdit aux agents de lancer des commandes directement sur la machine (outil `shell_run`,
/// nœuds « script »). Interdit sur un espace d'équipe : un membre ne doit pas prendre la main sur le serveur.
pub fn set_host_commands(allowed: bool) {
    HOST_COMMANDS.store(allowed, Ordering::Relaxed);
}

pub fn host_commands_allowed() -> bool {
    HOST_COMMANDS.load(Ordering::Relaxed)
}

/// `Err` avec le message à renvoyer à l'agent si les commandes sur l'hôte sont interdites.
pub fn check_host_commands() -> Result<(), String> {
    if host_commands_allowed() { Ok(()) } else { Err(HOST_COMMANDS_REFUSED.to_owned()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_commands_can_be_closed_and_reopened() {
        assert!(check_host_commands().is_ok());
        set_host_commands(false);
        assert_eq!(check_host_commands(), Err(HOST_COMMANDS_REFUSED.to_owned()));
        set_host_commands(true);
        assert!(host_commands_allowed());
    }

    #[test]
    fn personal_providers_can_be_closed_and_reopened() {
        assert!(check_personal_providers().is_ok());
        set_personal_providers(false);
        assert_eq!(check_personal_providers(), Err(PERSONAL_PROVIDERS_REFUSED.to_owned()));
        set_personal_providers(true);
        assert!(check_personal_providers().is_ok());
    }
}
