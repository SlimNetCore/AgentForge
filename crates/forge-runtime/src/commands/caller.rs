//! Qui appelle une commande, et ce que son rôle lui permet.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Admin,
    Editor,
    Operator,
    Viewer,
}

impl Role {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "admin" => Some(Self::Admin),
            "editor" => Some(Self::Editor),
            "operator" => Some(Self::Operator),
            "viewer" => Some(Self::Viewer),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Editor => "editor",
            Self::Operator => "operator",
            Self::Viewer => "viewer",
        }
    }
}

/// Ce qu'une commande exige de l'appelant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// Consulter.
    Read,
    /// Lancer des exécutions et répondre aux validations.
    Run,
    /// Modifier agents, pipelines, skills, connaissances.
    Edit,
    /// Membres, clés, paramètres de l'espace.
    Admin,
}

#[derive(Debug, Clone)]
pub struct Caller {
    /// `None` : application locale, ou clé d'API du serveur.
    pub user_id: Option<String>,
    pub name: String,
    pub role: Role,
    /// Espace d'équipe : les secrets ne sortent pas, les fonctions propres à un poste sont fermées.
    pub team: bool,
    /// Page (onglet, fenêtre) d'où vient l'appel, quand elle s'identifie.
    pub client: Option<String>,
}

impl Caller {
    /// L'utilisateur de l'application de bureau : seul sur ses données, tous les droits.
    pub fn local() -> Self {
        Self { user_id: None, name: "local".into(), role: Role::Admin, team: false, client: None }
    }

    pub fn allows(&self, p: Permission) -> bool {
        match self.role {
            Role::Admin => true,
            Role::Editor => p != Permission::Admin,
            Role::Operator => matches!(p, Permission::Read | Permission::Run),
            Role::Viewer => p == Permission::Read,
        }
    }
}
