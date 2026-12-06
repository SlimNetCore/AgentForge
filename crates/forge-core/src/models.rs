use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::CoreError;

/// Génère un enum string <-> colonne TEXT SQLite, avec dérivations serde/ts.
macro_rules! string_enum {
    ($(#[$m:meta])* $name:ident { $($variant:ident => $s:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
        #[ts(export, export_to = "../../../ui/src/bindings/")]
        pub enum $name { $(#[serde(rename = $s)] $variant),+ }

        impl $name {
            pub fn as_str(&self) -> &'static str {
                match self { $(Self::$variant => $s),+ }
            }
        }
        impl std::str::FromStr for $name {
            type Err = CoreError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($s => Ok(Self::$variant),)+
                    other => Err(CoreError::InvalidEnum {
                        field: stringify!($name),
                        value: other.to_owned(),
                    }),
                }
            }
        }
    };
}

string_enum!(LlmProvider { OpenAi => "openai", Anthropic => "anthropic", Ollama => "ollama", Gemini => "gemini", ClaudeCode => "claude_code" });
string_enum!(EdgeKind { Delegation => "delegation", Review => "review", Parallel => "parallel", Approval => "approval", Map => "map", Loop => "loop", Dialogue => "dialogue" });

impl EdgeKind {
    /// Liens « en boucle » entre un auteur et un partenaire qui n'est pas dans le flux de données : revue, boucle, dialogue.
    pub fn is_loop_like(self) -> bool {
        matches!(self, Self::Review | Self::Loop | Self::Dialogue)
    }
}
string_enum!(SkillOrigin { Static => "static", Learned => "learned" });
string_enum!(SkillStatus { Pending => "pending", Approved => "approved", Rejected => "rejected" });
string_enum!(KnowledgeScope { Agent => "agent", Team => "team" });
string_enum!(TaskStatus {
    Pending => "pending", Running => "running", Succeeded => "succeeded",
    Failed => "failed", Cancelled => "cancelled",
});
string_enum!(MessageKind {
    Spec => "spec", Request => "request", Response => "response",
    Approval => "approval", Rejection => "rejection", System => "system",
});

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct Agent {
    pub id: String,
    pub name: String,
    /// Ex. : « Product Owner », « Développeur Rust », « Reviewer Sécurité », « QA ».
    pub role: String,
    pub system_prompt: String,
    pub provider: LlmProvider,
    pub model: String,
    pub temperature: f64,
    pub max_iterations: i64,
    /// Position sur le canevas React Flow.
    pub pos_x: f64,
    pub pos_y: f64,
    #[ts(type = "string")]
    pub created_at: DateTime<Utc>,
    #[ts(type = "string")]
    pub updated_at: DateTime<Utc>,
    /// Augmente à chaque modification : sur un espace d'équipe, une écriture partie d'une version dépassée est refusée.
    #[serde(default = "first_version", skip_serializing_if = "untracked")]
    #[ts(type = "number")]
    pub version: i64,
}

fn first_version() -> i64 {
    1
}

/// Version 0 : copie figée dans un historique, où le numéro de version n'a pas de sens (il n'est pas écrit).
#[allow(clippy::trivially_copy_pass_by_ref)]
fn untracked(version: &i64) -> bool {
    *version == 0
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct Pipeline {
    pub id: String,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    /// Déclencheur autonome (ex. {"type":"jira_poll","jql":"..."}), JSON libre.
    #[ts(type = "unknown")]
    pub trigger: serde_json::Value,
    #[ts(type = "string")]
    pub created_at: DateTime<Utc>,
    /// Voir `Agent::version`.
    #[serde(default = "first_version", skip_serializing_if = "untracked")]
    #[ts(type = "number")]
    pub version: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct PipelineEdge {
    pub id: String,
    pub pipeline_id: String,
    pub from_agent_id: String,
    pub to_agent_id: String,
    pub kind: EdgeKind,
    /// Garde-fou des boucles Dev <-> Reviewer.
    pub max_iterations: i64,
    /// Branche conditionnelle : `contains:texte` / `not_contains:texte` sur la sortie de l'agent amont ; absent = toujours.
    #[serde(default)]
    #[ts(optional)]
    pub condition: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub description: String,
    /// Contenu du manifeste SKILL.md (frontmatter YAML + instructions).
    pub content: String,
    pub origin: SkillOrigin,
    pub status: SkillStatus,
    /// Agent propriétaire pour les skills appris ; `None` = skill partagé.
    pub agent_id: Option<String>,
    #[ts(type = "string")]
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct KnowledgeBase {
    pub id: String,
    pub name: String,
    pub scope: KnowledgeScope,
    /// Agent ou équipe (pipeline) propriétaire selon `scope`.
    pub owner_id: Option<String>,
    /// Ex. {"type":"git","path":"..."}, {"type":"folder",...}, {"type":"confluence",...}
    #[ts(type = "unknown")]
    pub source: serde_json::Value,
    /// Spécification « fournisseur:modèle » (ex. `ollama:nomic-embed-text`, `openai:text-embedding-3-small`).
    pub embedding_model: String,
    /// Dimension des vecteurs (déterminée à la création, fixe pour la base).
    pub dimension: i64,
    #[ts(type = "string")]
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct Task {
    pub id: String,
    pub pipeline_id: Option<String>,
    pub agent_id: Option<String>,
    pub title: String,
    /// Référence externe (ex. « PROJ-123 »).
    pub external_ref: Option<String>,
    pub status: TaskStatus,
    #[ts(type = "unknown")]
    pub input: serde_json::Value,
    #[ts(type = "unknown")]
    pub output: Option<serde_json::Value>,
    pub error: Option<String>,
    #[ts(type = "string")]
    pub created_at: DateTime<Utc>,
    #[ts(type = "string | null")]
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct AgentMessage {
    pub id: String,
    pub task_id: String,
    pub from_agent_id: String,
    pub to_agent_id: String,
    pub kind: MessageKind,
    /// Résumé court affiché dans le badge de l'arête.
    pub summary: String,
    pub content: String,
    #[ts(type = "string")]
    pub created_at: DateTime<Utc>,
}

/// Indicateurs agrégés affichés par le dashboard.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct DashboardStats {
    pub agents_total: i64,
    pub pipelines_total: i64,
    pub pipelines_enabled: i64,
    pub tasks_total: i64,
    /// En attente ou en cours.
    pub tasks_active: i64,
    pub tasks_succeeded: i64,
    pub tasks_failed: i64,
    /// Entre 0 et 1 ; `null` tant qu'aucune tâche n'est terminée.
    pub success_rate: Option<f64>,
    pub skills_learned: i64,
    pub skills_pending: i64,
}

/// Étape de la trace d'exécution d'un agent : « plan », « reflection », « tool_call »,
/// « observation » ou « final ».
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct AgentStep {
    pub id: String,
    pub task_id: String,
    pub agent_id: String,
    pub seq: i64,
    pub kind: String,
    /// Nom de l'outil pour `tool_call` / `observation`.
    pub name: Option<String>,
    pub content: String,
    pub is_error: bool,
    #[ts(type = "string")]
    pub created_at: DateTime<Utc>,
}

/// Version enregistrée d'un agent, d'un skill ou d'un pipeline.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct Version {
    pub id: String,
    /// « agent », « skill » ou « pipeline ».
    pub entity_type: String,
    pub entity_id: String,
    pub label: String,
    /// Numéro dans l'historique de l'entité (v1, v2…).
    #[serde(default)]
    #[ts(type = "number")]
    pub number: i64,
    /// Contenu JSON (agent, pipeline) ou texte (SKILL.md).
    pub content: String,
    #[ts(type = "string")]
    pub created_at: DateTime<Utc>,
}

/// Note de la mémoire persistante d'un agent.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct AgentMemory {
    pub id: String,
    pub agent_id: String,
    pub content: String,
    #[ts(type = "string")]
    pub created_at: DateTime<Utc>,
}

/// Statistiques d'activité d'un agent, toutes exécutions confondues.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct AgentStat {
    pub agent_id: String,
    /// Nombre de passages (une entrée reçue = un passage).
    pub runs: i64,
    pub tool_calls: i64,
    pub decisions: i64,
    /// Étapes en erreur (outil en échec…).
    pub errors: i64,
    /// Rejets reçus en revue (par un relecteur ou un humain).
    pub rejections: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    /// Coût cumulé si des tarifs étaient configurés.
    pub cost_usd: Option<f64>,
    /// Durée moyenne d'un passage, en secondes.
    pub avg_seconds: f64,
}

/// Options de comportement d'un agent (réglées dans son éditeur).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct AgentOptions {
    /// Agents auxquels celui-ci peut confier une sous-tâche.
    #[serde(default)]
    pub delegates: Vec<String>,
    /// Autorise l'agent à poser une question à l'humain (l'exécution attend la réponse).
    #[serde(default)]
    pub ask_user: bool,
    /// Outils dont chaque appel doit être autorisé par un humain.
    #[serde(default)]
    pub confirm_tools: Vec<String>,
    /// Nouvelles tentatives automatiques après un échec (0 à 3).
    #[serde(default)]
    pub retries: u32,
    /// Durée maximale d'une tentative, en secondes (0 = sans limite).
    #[serde(default)]
    #[ts(type = "number")]
    pub timeout_secs: u64,
    /// Modèle plus léger (même fournisseur) pour le plan et les résumés d'historique : des appels courts
    /// qui n'ont pas besoin du grand modèle. Vide = le modèle de l'agent.
    #[serde(default)]
    pub light_model: Option<String>,
    /// Modèle de secours : si le fournisseur de l'agent est en panne (erreur, délai dépassé, refus), l'agent
    /// est relancé une fois sur ce fournisseur et ce modèle. Les deux doivent être renseignés.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_provider: Option<LlmProvider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_model: Option<String>,
    /// Schéma JSON de la réponse finale : l'agent doit rendre un JSON conforme ; sinon une correction lui est
    /// demandée. Vide = réponse libre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<String>,
    /// Nœud non-IA : s'il est renseigné, l'« agent » s'exécute sans modèle (condition, transformation, HTTP…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeConfig>,
}

/// Configuration d'un nœud non-IA. Les gabarits acceptent `{{tache}}`, `{{sortie}}`, `{{sortie.champ}}`,
/// `{{sortie:Nom de l'agent}}` et `{{entree}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NodeConfig {
    /// Rend `[[VRAI]]` ou `[[FAUX]]` suivi de la donnée reçue : les liens sortants s'activent sur ce marqueur.
    Condition { rule: String },
    /// Compose un texte à partir d'un gabarit.
    Transform { template: String },
    /// Appelle une adresse HTTP ; la sortie est le corps de la réponse.
    Http {
        method: String,
        url: String,
        #[serde(default)]
        headers: String,
        #[serde(default)]
        body: String,
    },
    /// Lance une commande ; la donnée reçue arrive sur son entrée standard, la sortie est ce qu'elle écrit.
    Script { command: String },
    /// Attend, puis transmet la donnée reçue telle quelle.
    Wait {
        #[ts(type = "number")]
        seconds: u64,
    },
    /// Sous-pipeline : lance un autre pipeline comme une seule étape ; la sortie est son résultat.
    Pipeline {
        pipeline_id: String,
        /// Gabarit de la consigne passée au sous-pipeline ; vide = la donnée reçue.
        #[serde(default)]
        input: String,
    },
}

/// Activité d'une journée (date UTC) : exécutions par état et consommation.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct DailyStat {
    /// `AAAA-MM-JJ`.
    pub day: String,
    pub succeeded: i64,
    pub failed: i64,
    pub cancelled: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_usd: Option<f64>,
}

/// Réglages d'un agent résumés pour les pastilles de son nœud sur le canevas.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct AgentBadges {
    pub agent_id: String,
    pub connections: i64,
    /// Nombre d'outils autorisés ; `None` = tous.
    pub tools: Option<i64>,
    pub skills: i64,
    pub memories: i64,
    pub delegates: i64,
    pub confirm_tools: i64,
    pub ask_user: bool,
    /// Type de nœud non-IA (« condition », « http »…) ; `None` = agent piloté par un modèle.
    #[serde(default)]
    pub node: Option<String>,
}
