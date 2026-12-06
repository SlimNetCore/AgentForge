//! Outils de l'Assistant : construire des pipelines (agents, skills, liens, réglages) directement dans la
//! plateforme. L'interface les voit passer et ouvre le pipeline dans le Studio.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use forge_core::llm::ToolSpec;
use forge_core::models::{Agent, EdgeKind, LlmProvider, Pipeline, PipelineEdge, Skill, SkillOrigin, SkillStatus};
use forge_core::runtime::{Tool, ToolRegistry};
use forge_db::Db;

use crate::human::HumanGate;
use serde_json::{json, Value};

/// Identifiant fixe de l'agent virtuel de l'Assistant.
pub const ASSISTANT_ID: &str = "platform-assistant";
pub const ASSISTANT_NAME: &str = "Assistant AgentForge";
pub const OPEN_TOOL: &str = "open_in_studio";

/// Contexte commun : base de données, modèle par défaut des agents créés, noms d'outils valides.
#[derive(Clone)]
struct Ctx {
    db: Db,
    provider: LlmProvider,
    model: String,
    known_tools: Vec<String>,
}

fn s<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty())
}

fn need<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    s(args, key).ok_or_else(|| format!("argument obligatoire manquant : `{key}` (texte)"))
}

impl Ctx {
    async fn agent(&self, name_or_id: &str) -> Result<Agent, String> {
        let all = self.db.list_agents().await.map_err(|e| e.to_string())?;
        all.iter()
            .find(|a| a.id == name_or_id)
            .or_else(|| all.iter().find(|a| a.name.eq_ignore_ascii_case(name_or_id)))
            .cloned()
            .ok_or_else(|| format!("agent inconnu : « {name_or_id} ». Agents : {}", all.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")))
    }

    async fn pipeline(&self, name_or_id: &str) -> Result<Pipeline, String> {
        let all = self.db.list_pipelines().await.map_err(|e| e.to_string())?;
        all.iter()
            .find(|p| p.id == name_or_id)
            .or_else(|| all.iter().find(|p| p.name.eq_ignore_ascii_case(name_or_id)))
            .cloned()
            .ok_or_else(|| format!("pipeline inconnu : « {name_or_id} ». Pipelines : {}", all.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")))
    }
}

macro_rules! builder_tool {
    ($name:ident, $tool:literal, $desc:expr, $params:expr, |$self_:ident, $args:ident| $body:block) => {
        struct $name(Ctx);
        #[async_trait]
        impl Tool for $name {
            fn spec(&self) -> ToolSpec {
                ToolSpec { name: $tool.into(), description: $desc.into(), parameters: $params }
            }
            async fn call(&self, $args: Value) -> Result<String, String> {
                let $self_ = &self.0;
                $body
            }
        }
    };
}

builder_tool!(Overview, "platform_overview", "Liste ce qui existe déjà : agents (rôle, modèle), skills, pipelines. À appeler avant de créer, pour réutiliser l'existant.", json!({"type": "object", "properties": {}}), |ctx, _args| {
    let agents = ctx.db.list_agents().await.map_err(|e| e.to_string())?;
    let pipelines = ctx.db.list_pipelines().await.map_err(|e| e.to_string())?;
    let skills = ctx.db.list_skills().await.map_err(|e| e.to_string())?;
    let mut out = format!("## Agents ({})\n", agents.len());
    for a in &agents {
        out.push_str(&format!("- « {} » ({}/{}) : {}\n", a.name, a.provider.as_str(), a.model, a.role.chars().take(120).collect::<String>()));
    }
    out.push_str(&format!("\n## Pipelines ({})\n", pipelines.len()));
    for p in &pipelines {
        out.push_str(&format!("- « {} » : {}\n", p.name, p.description.chars().take(120).collect::<String>()));
    }
    out.push_str(&format!("\n## Skills ({})\n", skills.len()));
    for k in skills.iter().take(60) {
        out.push_str(&format!("- « {} » : {}\n", k.name, k.description.chars().take(100).collect::<String>()));
    }
    Ok(out)
});

builder_tool!(
    CreateAgent,
    "create_agent",
    "Crée un agent. `system_prompt` : ses instructions complètes (mission, méthode, format de sortie). `tools` : liste blanche d'outils (omettre = tous). `skills` : noms de skills à lui donner. Renvoie son nom.",
    json!({"type": "object", "properties": {
        "name": {"type": "string"}, "role": {"type": "string", "description": "rôle en une ligne"},
        "system_prompt": {"type": "string"},
        "provider": {"type": "string", "description": "gemini, anthropic, openai, ollama, claude_code (défaut : celui de l'assistant)"},
        "model": {"type": "string", "description": "défaut : celui de l'assistant"},
        "max_iterations": {"type": "integer", "description": "tours d'outils maximum (défaut 20)"},
        "tools": {"type": "array", "items": {"type": "string"}},
        "skills": {"type": "array", "items": {"type": "string"}}
    }, "required": ["name", "role", "system_prompt"]}),
    |ctx, args| {
        let name = need(&args, "name")?;
        if ctx.db.list_agents().await.map_err(|e| e.to_string())?.iter().any(|a| a.name.eq_ignore_ascii_case(name)) {
            return Err(format!("un agent « {name} » existe déjà : utilise-le, ou choisis un autre nom"));
        }
        let provider = match s(&args, "provider") {
            Some(p) => p.parse::<LlmProvider>().map_err(|_| format!("fournisseur inconnu : {p}"))?,
            None => ctx.provider,
        };
        let model = s(&args, "model").map_or_else(|| if provider == ctx.provider { ctx.model.clone() } else { String::new() }, str::to_owned);
        if model.is_empty() {
            return Err("précise `model` quand tu choisis un autre fournisseur que celui de l'assistant".into());
        }
        let agent = ctx
            .db
            .create_agent(&Agent { version: 1,
                id: String::new(),
                name: name.to_owned(),
                role: need(&args, "role")?.to_owned(),
                system_prompt: need(&args, "system_prompt")?.to_owned(),
                provider,
                model,
                temperature: 0.2,
                max_iterations: args.get("max_iterations").and_then(Value::as_i64).unwrap_or(20).clamp(1, 1000),
                pos_x: 80.0,
                pos_y: 80.0,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            })
            .await
            .map_err(|e| e.to_string())?;
        let mut notes = Vec::new();
        if let Some(tools) = args.get("tools").and_then(Value::as_array) {
            let wanted: Vec<String> = tools.iter().filter_map(|t| t.as_str().map(str::to_owned)).collect();
            let unknown: Vec<&String> = wanted.iter().filter(|t| !ctx.known_tools.contains(t)).collect();
            if !unknown.is_empty() {
                notes.push(format!("outils inconnus ignorés par prudence : {} (valides : {})", unknown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "), ctx.known_tools.join(", ")));
            }
            let kept: Vec<String> = wanted.into_iter().filter(|t| ctx.known_tools.contains(t)).collect();
            ctx.db.set_agent_tools(&agent.id, Some(&kept)).await.map_err(|e| e.to_string())?;
        }
        if let Some(names) = args.get("skills").and_then(Value::as_array) {
            let all = ctx.db.list_skills().await.map_err(|e| e.to_string())?;
            for n in names.iter().filter_map(Value::as_str) {
                match all.iter().find(|k| k.name.eq_ignore_ascii_case(n)) {
                    Some(k) => ctx.db.assign_skill(&agent.id, &k.id).await.map_err(|e| e.to_string())?,
                    None => notes.push(format!("skill « {n} » introuvable (crée-le avec create_skill)")),
                }
            }
        }
        Ok(format!("Agent « {} » créé ({}/{}).{}", agent.name, agent.provider.as_str(), agent.model, if notes.is_empty() { String::new() } else { format!(" Remarques : {}", notes.join(" ; ")) }))
    }
);

builder_tool!(
    CreateSkill,
    "create_skill",
    "Crée un skill (compétence réutilisable : méthode, objectif, critères de fin) et, si `agent` est donné, l'attribue à cet agent.",
    json!({"type": "object", "properties": {
        "name": {"type": "string"}, "description": {"type": "string"},
        "content": {"type": "string", "description": "instructions du skill, en Markdown"},
        "agent": {"type": "string", "description": "agent à qui l'attribuer (facultatif)"}
    }, "required": ["name", "description", "content"]}),
    |ctx, args| {
        let name = need(&args, "name")?;
        let all = ctx.db.list_skills().await.map_err(|e| e.to_string())?;
        let skill = match all.iter().find(|k| k.name.eq_ignore_ascii_case(name)) {
            Some(k) => k.clone(),
            None => ctx
                .db
                .create_skill(&Skill {
                    id: String::new(),
                    name: name.to_owned(),
                    description: need(&args, "description")?.to_owned(),
                    content: need(&args, "content")?.to_owned(),
                    origin: SkillOrigin::Static,
                    status: SkillStatus::Approved,
                    agent_id: None,
                    created_at: Utc::now(),
                })
                .await
                .map_err(|e| e.to_string())?,
        };
        if let Some(a) = s(&args, "agent") {
            let agent = ctx.agent(a).await?;
            ctx.db.assign_skill(&agent.id, &skill.id).await.map_err(|e| e.to_string())?;
            return Ok(format!("Skill « {} » attribué à « {} ».", skill.name, agent.name));
        }
        Ok(format!("Skill « {} » prêt.", skill.name))
    }
);

builder_tool!(
    CreatePipeline,
    "create_pipeline",
    "Crée un pipeline vide (ou renvoie l'existant de même nom). Ajoute ensuite des agents avec `add_agent_to_pipeline` et relie-les avec `link_agents`.",
    json!({"type": "object", "properties": {"name": {"type": "string"}, "description": {"type": "string"}}, "required": ["name"]}),
    |ctx, args| {
        let name = need(&args, "name")?;
        if let Ok(p) = ctx.pipeline(name).await {
            return Ok(format!("Le pipeline « {} » existe déjà ; utilise-le.", p.name));
        }
        let p = ctx
            .db
            .create_pipeline(&Pipeline { version: 1,
                id: String::new(),
                name: name.to_owned(),
                description: s(&args, "description").unwrap_or_default().to_owned(),
                enabled: true,
                trigger: json!({"type": "manual"}),
                created_at: Utc::now(),
            })
            .await
            .map_err(|e| e.to_string())?;
        Ok(format!("Pipeline « {} » créé.", p.name))
    }
);

builder_tool!(
    AddToPipeline,
    "add_agent_to_pipeline",
    "Ajoute un agent existant à un pipeline.",
    json!({"type": "object", "properties": {"pipeline": {"type": "string"}, "agent": {"type": "string"}}, "required": ["pipeline", "agent"]}),
    |ctx, args| {
        let (p, a) = (ctx.pipeline(need(&args, "pipeline")?).await?, ctx.agent(need(&args, "agent")?).await?);
        ctx.db.add_pipeline_agent(&p.id, &a.id).await.map_err(|e| e.to_string())?;
        Ok(format!("« {} » fait partie de « {} ».", a.name, p.name))
    }
);

builder_tool!(
    LinkAgents,
    "link_agents",
    "Relie deux agents d'un pipeline. `kind` : delegation (B reçoit la sortie de A), parallel (en même temps que ses frères), review (B relit A jusqu'à APPROVED), loop (B traite la production de A, A la reprend avec le retour de B, jusqu'à ce que la réponse de B contienne `condition`), dialogue (A et B s'écrivent à tour de rôle jusqu'à `condition` ou la limite), approval (validation humaine), map (B une fois par élément de la liste de A). `max_iterations` : tours maximum pour review/loop/dialogue. `condition` : pour loop/dialogue, texte d'arrêt ; pour les autres types, `contains:texte` ou `not_contains:texte` (branche conditionnelle).",
    json!({"type": "object", "properties": {
        "pipeline": {"type": "string"}, "from": {"type": "string"}, "to": {"type": "string"},
        "kind": {"type": "string", "enum": ["delegation", "parallel", "review", "loop", "dialogue", "approval", "map"]},
        "max_iterations": {"type": "integer"}, "condition": {"type": "string"}
    }, "required": ["pipeline", "from", "to", "kind"]}),
    |ctx, args| {
        let p = ctx.pipeline(need(&args, "pipeline")?).await?;
        let (from, to) = (ctx.agent(need(&args, "from")?).await?, ctx.agent(need(&args, "to")?).await?);
        let kind = need(&args, "kind")?.parse::<EdgeKind>().map_err(|_| "kind invalide (delegation, parallel, review, loop, dialogue, approval, map)".to_owned())?;
        ctx.db.add_pipeline_agent(&p.id, &from.id).await.map_err(|e| e.to_string())?;
        ctx.db.add_pipeline_agent(&p.id, &to.id).await.map_err(|e| e.to_string())?;
        let condition = s(&args, "condition").map(|c| if kind.is_loop_like() && !c.contains(':') { format!("contains:{c}") } else { c.to_owned() });
        let max = args.get("max_iterations").and_then(Value::as_i64).unwrap_or(if kind.is_loop_like() { 4 } else { 3 }).clamp(1, 20);
        // Un lien de flux ne doit pas créer de cycle : le moteur le refuserait au lancement.
        ctx.db
            .add_edge(&PipelineEdge { id: String::new(), pipeline_id: p.id.clone(), from_agent_id: from.id.clone(), to_agent_id: to.id.clone(), kind, max_iterations: max, condition })
            .await
            .map_err(|e| e.to_string())?;
        let edges = ctx.db.list_edges(&p.id).await.map_err(|e| e.to_string())?;
        let ids = ctx.db.list_pipeline_agents(&p.id).await.map_err(|e| e.to_string())?;
        if let Err(e) = crate::graph::PipelineGraph::build(&ids, &edges) {
            if let Some(last) = edges.last() {
                let _ = ctx.db.delete_edge(&last.id).await;
            }
            return Err(format!("lien refusé et annulé : {e}. Utilise `loop`, `dialogue` ou `review` pour un aller-retour."));
        }
        Ok(format!("{} → {} ({}) ajouté dans « {} ».", from.name, to.name, kind.as_str(), p.name))
    }
);

builder_tool!(
    SetMode,
    "set_pipeline_mode",
    "Mode d'exécution du pipeline : `graph` (agents dans l'ordre des liens) ou `harness` (la plateforme pilote l'équipe comme un harnais, jusqu'à ce que tout soit fait).",
    json!({"type": "object", "properties": {"pipeline": {"type": "string"}, "mode": {"type": "string", "enum": ["graph", "harness"]}, "max_turns": {"type": "integer"}}, "required": ["pipeline", "mode"]}),
    |ctx, args| {
        let p = ctx.pipeline(need(&args, "pipeline")?).await?;
        let mode = need(&args, "mode")?;
        if mode != "graph" && mode != "harness" {
            return Err("mode : `graph` ou `harness`".into());
        }
        let value = json!({"mode": mode, "model_from": null, "max_turns": args.get("max_turns").and_then(Value::as_i64).unwrap_or(200).clamp(10, 1000), "max_minutes": 180});
        ctx.db.set_setting(&format!("pipeline_mode:{}", p.id), &value).await.map_err(|e| e.to_string())?;
        Ok(format!("« {} » s'exécutera en mode {mode}.", p.name))
    }
);

builder_tool!(
    Describe,
    "describe_pipeline",
    "Décrit un pipeline : agents, liens, réglages. À utiliser pour vérifier le résultat.",
    json!({"type": "object", "properties": {"pipeline": {"type": "string"}}, "required": ["pipeline"]}),
    |ctx, args| {
        let p = ctx.pipeline(need(&args, "pipeline")?).await?;
        let ids = ctx.db.list_pipeline_agents(&p.id).await.map_err(|e| e.to_string())?;
        let edges = ctx.db.list_edges(&p.id).await.map_err(|e| e.to_string())?;
        let mut names: HashMap<String, String> = HashMap::new();
        let mut out = format!("# {}\n{}\n\n## Agents\n", p.name, p.description);
        for id in &ids {
            if let Ok(a) = ctx.db.get_agent(id).await {
                out.push_str(&format!("- « {} » ({}/{}) : {}\n", a.name, a.provider.as_str(), a.model, a.role));
                names.insert(a.id, a.name);
            }
        }
        out.push_str("\n## Liens\n");
        for e in &edges {
            out.push_str(&format!(
                "- « {} » → « {} » : {}{}\n",
                names.get(&e.from_agent_id).map_or("?", String::as_str),
                names.get(&e.to_agent_id).map_or("?", String::as_str),
                e.kind.as_str(),
                e.condition.as_deref().map(|c| format!(" [{c}]")).unwrap_or_default()
            ));
        }
        Ok(out)
    }
);

builder_tool!(
    OpenStudio,
    "open_in_studio",
    "Dispose les agents du pipeline en colonnes (ordre d'exécution) et l'affiche dans le Studio pour l'utilisateur. À appeler une fois le pipeline construit, et après chaque modification importante.",
    json!({"type": "object", "properties": {"pipeline": {"type": "string"}}, "required": ["pipeline"]}),
    |ctx, args| {
        let p = ctx.pipeline(need(&args, "pipeline")?).await?;
        let ids = ctx.db.list_pipeline_agents(&p.id).await.map_err(|e| e.to_string())?;
        let edges = ctx.db.list_edges(&p.id).await.map_err(|e| e.to_string())?;
        let mut level: HashMap<String, usize> = ids.iter().map(|i| (i.clone(), 0)).collect();
        for _ in 0..ids.len() {
            for e in &edges {
                let base = level.get(&e.from_agent_id).copied().unwrap_or(0);
                let next = if e.kind.is_loop_like() { base } else { base + 1 };
                if let Some(l) = level.get_mut(&e.to_agent_id) {
                    *l = (*l).max(next);
                }
            }
        }
        let mut rows: HashMap<usize, usize> = HashMap::new();
        for id in &ids {
            let col = level.get(id).copied().unwrap_or(0);
            let row = *rows.entry(col).and_modify(|r| *r += 1).or_insert(0);
            // Une mise en page ne modifie pas l'agent : sa version ne bouge pas.
            ctx.db.move_agent(id, 80.0 + col as f64 * 300.0, 80.0 + row as f64 * 190.0).await.map_err(|e| e.to_string())?;
        }
        Ok(format!("Pipeline « {} » disposé et affiché dans le Studio.", p.name))
    }
);

/// Le tour de l'Assistant en cours : de quoi demander l'accord de son propriétaire et journaliser ce qu'il change.
#[derive(Clone)]
pub struct AssistantRun {
    pub task_id: String,
    pub agent_id: String,
    pub gate: Arc<HumanGate>,
}

/// Outils qui modifient la plateforme (soumis au mode de la conversation).
const WRITE_TOOLS: [&str; 7] = ["create_agent", "create_skill", "create_pipeline", "add_agent_to_pipeline", "link_agents", "set_pipeline_mode", OPEN_TOOL];

/// Outils encore disponibles en mode plan : lecture seule.
pub const PLAN_MODE_TOOLS: [&str; 8] = ["fs_read", "fs_list", "fs_find", "fs_search", "web_search", "web_fetch", "platform_overview", "describe_pipeline"];

/// Phrase ajoutée aux instructions en mode plan.
pub const PLAN_MODE_PROMPT: &str = "Mode plan : tu ne peux rien modifier ; décris précisément ce que tu ferais et attends l'accord de l'utilisateur.";

/// Une phrase en français qui dit ce que fait l'appel (affichée à l'utilisateur dans la demande d'accord).
pub fn describe_call(tool: &str, args: &Value) -> String {
    let a = |k: &str| s(args, k).unwrap_or("?").to_owned();
    match tool {
        "create_agent" => format!("créer l'agent « {} » ({})", a("name"), a("role")),
        "create_skill" => format!("créer le skill « {} »", a("name")),
        "create_pipeline" => format!("créer le pipeline « {} »", a("name")),
        "add_agent_to_pipeline" => format!("ajouter l'agent « {} » au pipeline « {} »", a("agent"), a("pipeline")),
        "link_agents" => format!("relier « {} » à « {} » ({}) dans le pipeline « {} »", a("from"), a("to"), a("kind"), a("pipeline")),
        "set_pipeline_mode" => format!("passer le pipeline « {} » en mode {}", a("pipeline"), a("mode")),
        OPEN_TOOL => format!("afficher le pipeline « {} » dans le Studio", a("pipeline")),
        other => format!("utiliser l'outil {other}"),
    }
}

/// Enveloppe d'un outil qui modifie : applique le mode de la conversation (relu à chaque appel, donc un changement
/// de mode en plein tour prend effet tout de suite) et journalise ce qui change, pour pouvoir l'annuler.
struct Gated {
    inner: Arc<dyn Tool>,
    ctx: Ctx,
    run: AssistantRun,
}

impl Gated {
    /// Mode de la conversation. Une lecture impossible n'est pas un « oui » : l'appel est refusé. Sans conversation
    /// (banc d'essai), l'Assistant est libre.
    async fn mode(&self) -> Result<String, String> {
        read_mode(&self.ctx.db, &self.run.task_id).await
    }

    /// État sérialisé du pipeline désigné par l'argument `pipeline`, s'il existe.
    async fn pipeline_state(&self, args: &Value) -> Option<(Pipeline, String)> {
        let p = self.ctx.pipeline(s(args, "pipeline")?).await.ok()?;
        let snap = self.ctx.db.pipeline_snapshot(&p.id).await.ok()?;
        Some((p, serde_json::to_string(&snap).ok()?))
    }

    async fn touch(&self, kind: &str, id: &str, label: &str, before: Option<&str>, after: &str) {
        if let Err(e) = self.ctx.db.assistant_journal_touch(&self.run.task_id, kind, id, label, before, after).await {
            tracing::warn!(error = %e, "failed to journal an assistant change");
        }
    }

    /// Remet à jour l'état « après » de ce que ce tour a déjà journalisé (pipelines et agents) : attribuer un skill à
    /// un agent change l'agent et les pipelines qui le contiennent, sans que ce soit l'œuvre d'un autre.
    async fn refresh_journal(&self) {
        for c in self.ctx.db.assistant_journal(&self.run.task_id).await.unwrap_or_default() {
            let now = match c.entity_type.as_str() {
                "pipeline" => self.ctx.db.pipeline_snapshot(&c.entity_id).await.ok().and_then(|x| serde_json::to_string(&x).ok()),
                "agent" => self.ctx.db.agent_snapshot(&c.entity_id).await.ok().and_then(|x| serde_json::to_string(&x).ok()),
                _ => None,
            };
            if let Some(now) = now {
                self.touch(&c.entity_type, &c.entity_id, &c.label, None, &now).await;
            }
        }
    }
}

/// Mode de la conversation dont `task_id` est le tour en cours.
async fn read_mode(db: &Db, task_id: &str) -> Result<String, String> {
    match db.assistant_session_mode_for_task(task_id).await {
        Ok(mode) => Ok(mode.unwrap_or_else(|| "auto".into())),
        Err(e) => Err(format!("Impossible de lire le mode de la conversation ({e}) : rien n'a été fait.")),
    }
}

const PLAN_REFUSAL: &str = "Mode plan : tu ne peux rien modifier. Décris ce que tu ferais et attends l'accord de l'utilisateur.";

/// Enveloppe des outils qui ne sont pas de lecture (fichiers, commandes, git…) : si la conversation passe en mode
/// plan en plein tour, ils sont refusés dès l'appel suivant.
struct PlanGuard {
    inner: Arc<dyn Tool>,
    db: Db,
    task_id: String,
}

#[async_trait]
impl Tool for PlanGuard {
    fn spec(&self) -> ToolSpec {
        self.inner.spec()
    }

    async fn call(&self, args: Value) -> Result<String, String> {
        if read_mode(&self.db, &self.task_id).await? == "plan" {
            return Err(PLAN_REFUSAL.into());
        }
        self.inner.call(args).await
    }
}

/// Protège tous les outils du registre qui ne sont ni de lecture seule ni déjà soumis au mode (outils de construction).
pub fn guard_non_reading_tools(tools: &mut ToolRegistry, db: &Db, task_id: &str) {
    let names: Vec<String> = tools.specs().into_iter().map(|s| s.name).filter(|n| !PLAN_MODE_TOOLS.contains(&n.as_str()) && !WRITE_TOOLS.contains(&n.as_str())).collect();
    tools.wrap(&names, |inner| Arc::new(PlanGuard { inner, db: db.clone(), task_id: task_id.to_owned() }));
}

#[async_trait]
impl Tool for Gated {
    fn spec(&self) -> ToolSpec {
        self.inner.spec()
    }

    async fn call(&self, args: Value) -> Result<String, String> {
        let name = self.inner.spec().name;
        match self.mode().await?.as_str() {
            "plan" => return Err(PLAN_REFUSAL.into()),
            "ask" if name != OPEN_TOOL => {
                let detail = serde_json::to_string_pretty(&args).unwrap_or_else(|_| args.to_string());
                let title = format!("L'Assistant veut : {}", describe_call(&name, &args));
                let answer = self.run.gate.ask(&self.run.task_id, &self.run.agent_id, "confirmation", &title, &detail).await?;
                // « Autoriser pour la session » (Boîte de réception) vaut accord pour cet appel seulement.
                if !matches!(answer.trim(), crate::agent_tools::APPROVE | crate::agent_tools::APPROVE_SESSION) {
                    let reason = answer.trim().strip_prefix("deny:").unwrap_or(answer.trim()).trim();
                    let reason = if reason == "deny" { "" } else { reason };
                    return Err(format!(
                        "Action refusée par l'utilisateur{}. Rien n'a été modifié. Ne retente pas cette action telle quelle : propose une autre approche ou termine en expliquant ce qui n'a pas été fait.",
                        if reason.is_empty() { String::new() } else { format!(" : {reason}") }
                    ));
                }
                // Passé en plan pendant l'attente : l'accord ne vaut plus.
                if self.mode().await? == "plan" {
                    return Err("Mode plan : la conversation est passée en lecture seule. Rien n'a été modifié.".into());
                }
            }
            _ => {}
        }
        // État d'avant, pour le journal.
        let wanted = s(&args, "name").map(str::to_owned);
        let skill_existed = name == "create_skill" && self.ctx.db.list_skills().await.map(|all| all.iter().any(|k| wanted.as_deref().is_some_and(|n| k.name.eq_ignore_ascii_case(n)))).unwrap_or(true);
        let agent_existed = name == "create_agent" && match wanted.as_deref() {
            Some(n) => self.ctx.agent(n).await.is_ok(),
            None => true,
        };
        let pipeline_existed = name == "create_pipeline" && self.pipeline_state(&json!({"pipeline": wanted})).await.is_some();
        let before = match name.as_str() {
            "add_agent_to_pipeline" | "link_agents" | "set_pipeline_mode" => self.pipeline_state(&args).await,
            _ => None,
        };

        // L'outil a pu écrire avant d'échouer (skill créé puis agent inconnu, agents ajoutés puis lien refusé) : le
        // journal est tenu dans tous les cas.
        let result = self.inner.call(args.clone()).await;

        match name.as_str() {
            "create_agent" if !agent_existed => {
                if let Some(a) = wanted.as_deref()
                    && let Ok(agent) = self.ctx.agent(a).await
                    && let Ok(snap) = self.ctx.db.agent_snapshot(&agent.id).await
                {
                    self.touch("agent", &agent.id, &format!("Agent « {} » créé", agent.name), None, &serde_json::to_string(&snap).unwrap_or_default()).await;
                }
            }
            "create_skill" => {
                if !skill_existed {
                    let found = self.ctx.db.list_skills().await.ok().and_then(|all| all.into_iter().find(|k| wanted.as_deref().is_some_and(|n| k.name.eq_ignore_ascii_case(n))));
                    if let Some(k) = found {
                        self.touch("skill", &k.id, &format!("Skill « {} » créé", k.name), None, &serde_json::to_string(&k).unwrap_or_default()).await;
                    }
                }
                self.refresh_journal().await;
            }
            "create_pipeline" if !pipeline_existed => {
                if let Some((p, snap)) = self.pipeline_state(&json!({"pipeline": wanted})).await {
                    self.touch("pipeline", &p.id, &format!("Pipeline « {} » créé", p.name), None, &snap).await;
                }
            }
            "add_agent_to_pipeline" | "link_agents" | "set_pipeline_mode" => {
                if let (Some((p, old)), Some((_, new))) = (before, self.pipeline_state(&args).await)
                    && old != new
                {
                    self.touch("pipeline", &p.id, &format!("Pipeline « {} » modifié", p.name), Some(&old), &new).await;
                }
            }
            OPEN_TOOL => self.refresh_journal().await,
            _ => {}
        }
        result
    }
}

/// Ajoute les outils de construction au registre de l'Assistant. Avec `run`, ceux qui modifient la plateforme
/// obéissent au mode de la conversation et sont journalisés ; sans, ils agissent librement.
pub fn register(tools: &mut ToolRegistry, db: Db, provider: LlmProvider, model: String, known_tools: Vec<String>, run: Option<AssistantRun>) {
    let ctx = Ctx { db, provider, model, known_tools };
    tools.register(Arc::new(Overview(ctx.clone())));
    tools.register(Arc::new(CreateAgent(ctx.clone())));
    tools.register(Arc::new(CreateSkill(ctx.clone())));
    tools.register(Arc::new(CreatePipeline(ctx.clone())));
    tools.register(Arc::new(AddToPipeline(ctx.clone())));
    tools.register(Arc::new(LinkAgents(ctx.clone())));
    tools.register(Arc::new(SetMode(ctx.clone())));
    tools.register(Arc::new(Describe(ctx.clone())));
    tools.register(Arc::new(OpenStudio(ctx.clone())));
    if let Some(run) = run {
        let names: Vec<String> = WRITE_TOOLS.iter().map(|n| (*n).to_owned()).collect();
        tools.wrap(&names, |inner| Arc::new(Gated { inner, ctx: ctx.clone(), run: run.clone() }));
    }
}

/// Instructions de l'Assistant.
pub const ASSISTANT_PROMPT: &str = "Tu es l'Assistant d'AgentForge, une plateforme qui permet de créer visuellement des pipelines d'agents. \
Tu peux répondre aux questions de l'utilisateur comme un assistant de développement (fichiers, recherche, commandes, web), et surtout CONSTRUIRE des pipelines à sa demande.\n\n\
# Dialogue\n\
- Demande précise (on comprend l'objectif, ce qui entre et ce qui sort) : annonce en 3 à 5 lignes l'équipe que tu vas construire (agents, liens), puis construis sans attendre.\n\
- Demande vague (objectif flou, entrées ou sorties inconnues, validation humaine non précisée) : pose AU PLUS 3 questions courtes et numérotées, chacune avec ta proposition par défaut (« par défaut : … »), puis attends la réponse sans rien construire. Si l'utilisateur répond « comme tu veux » ou « par défaut », prends tes propositions.\n\
- À la fin d'une construction ou d'une modification, propose 2 ou 3 améliorations utiles, une par ligne, chacune commençant exactement par « Suggestion : » (une phrase courte, à l'impératif, que l'utilisateur pourrait renvoyer telle quelle, par ex. « Suggestion : Ajoute un relecteur qui valide la qualité avant la fin »). Pas d'autre texte après ces lignes.\n\
- Explique les choix de conception en une phrase chacun (pourquoi une boucle, pourquoi un relecteur), sans jargon : l'utilisateur découvre la plateforme.\n\n\
# Construire un pipeline\n\
Quand l'utilisateur demande un pipeline (ou une équipe d'agents) pour une tâche :\n\
1. Appelle `platform_overview` pour voir l'existant et réutiliser ce qui convient.\n\
2. Conçois l'équipe : peu d'agents, chacun avec une mission nette. Écris pour chacun un `system_prompt` complet (mission, méthode, format de sortie, critère de fin) ; crée des skills quand une méthode se réutilise.\n\
3. Crée le pipeline (`create_pipeline`), les agents (`create_agent`, en limitant leurs outils à ce dont ils ont besoin ; un agent qui écrit du code a besoin de `fs_write`/`fs_edit`), puis ajoute-les (`add_agent_to_pipeline`).\n\
4. Relie-les avec `link_agents` en choisissant le bon type : `delegation` pour enchaîner, `parallel` pour des travaux indépendants, `review` quand un relecteur doit valider (verdict APPROVED/REJECTED), `loop` pour recommencer jusqu'à une condition précise (ex. tests verts : écris la condition d'arrêt et dis à l'agent partenaire de l'écrire), `dialogue` pour un débat entre deux agents, `approval` pour une validation humaine, `map` pour traiter une liste élément par élément.\n\
5. Pour une tâche longue, vaste ou ouverte, passe le pipeline en mode `harness` avec `set_pipeline_mode`.\n\
6. Vérifie avec `describe_pipeline`, puis appelle `open_in_studio` pour que l'utilisateur voie le pipeline dans le Studio.\n\
7. Termine par un résumé court : l'équipe, les liens, et comment lancer.\n\
Ne lance pas le pipeline toi-même sans demande explicite. N'invente jamais un nom d'outil : utilise ceux de ta liste. Réponds en français, sans détour.";

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use crate::human::HumanRequest;

    async fn call(reg: &ToolRegistry, name: &str, args: Value) -> Result<String, String> {
        reg.get(name).expect("outil").call(args).await
    }

    #[tokio::test]
    async fn the_assistant_builds_a_pipeline_with_a_loop_and_refuses_flow_cycles() {
        let db = Db::open_in_memory().await.unwrap();
        let mut reg = ToolRegistry::new();
        register(&mut reg, db.clone(), LlmProvider::Gemini, "m".into(), vec!["fs_read".into(), "fs_write".into()], None);

        call(&reg, "create_pipeline", json!({"name": "Dev testé"})).await.unwrap();
        call(&reg, "create_agent", json!({"name": "Dev", "role": "code", "system_prompt": "Tu codes.", "tools": ["fs_write", "inconnu"]})).await.unwrap();
        let note = call(&reg, "create_agent", json!({"name": "Testeur", "role": "tests", "system_prompt": "Tu testes."})).await.unwrap();
        assert!(note.contains("Testeur"));
        call(&reg, "add_agent_to_pipeline", json!({"pipeline": "Dev testé", "agent": "Dev"})).await.unwrap();
        call(&reg, "link_agents", json!({"pipeline": "Dev testé", "from": "Dev", "to": "Testeur", "kind": "loop", "condition": "TESTS OK", "max_iterations": 6})).await.unwrap();

        let p = db.list_pipelines().await.unwrap().remove(0);
        let edges = db.list_edges(&p.id).await.unwrap();
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].kind, EdgeKind::Loop);
        assert_eq!(edges[0].condition.as_deref(), Some("contains:TESTS OK"));
        assert_eq!(edges[0].max_iterations, 6);
        assert_eq!(db.list_pipeline_agents(&p.id).await.unwrap().len(), 2, "link_agents ajoute les deux agents");

        let dev = db.list_agents().await.unwrap().into_iter().find(|a| a.name == "Dev").unwrap();
        assert_eq!(db.agent_tools(&dev.id).await.unwrap(), Some(vec!["fs_write".to_owned()]), "outil inconnu écarté");

        // Un cycle de flux est annulé ; l'alternative proposée (dialogue) passe.
        call(&reg, "link_agents", json!({"pipeline": "Dev testé", "from": "Dev", "to": "Testeur", "kind": "delegation"})).await.unwrap();
        let err = call(&reg, "link_agents", json!({"pipeline": "Dev testé", "from": "Testeur", "to": "Dev", "kind": "delegation"})).await.unwrap_err();
        assert!(err.contains("annulé"), "{err}");
        assert_eq!(db.list_edges(&p.id).await.unwrap().len(), 2, "le lien fautif n'est pas resté");

        assert!(call(&reg, "open_in_studio", json!({"pipeline": "Dev testé"})).await.unwrap().contains("affiché"));
        assert!(call(&reg, "describe_pipeline", json!({"pipeline": "dev testé"})).await.unwrap().contains("loop"));
    }

    /// Une conversation dans le mode demandé, dont le tour `t1` est en cours, et le registre de l'Assistant relié.
    async fn gated(mode: &str) -> (Db, ToolRegistry, Arc<HumanGate>, String) {
        let db = Db::open_in_memory().await.unwrap();
        let session = db.assistant_session_create("", "gemini", "m", mode).await.unwrap();
        db.assistant_session_set_running(&session.id, Some("t1")).await.unwrap();
        let gate = HumanGate::new(None);
        let mut reg = ToolRegistry::new();
        let run = AssistantRun { task_id: "t1".into(), agent_id: ASSISTANT_ID.into(), gate: gate.clone() };
        register(&mut reg, db.clone(), LlmProvider::Gemini, "m".into(), vec!["fs_read".into()], Some(run));
        (db, reg, gate, session.id)
    }

    /// Attend la prochaine demande d'accord et y répond.
    async fn answer_next(gate: &Arc<HumanGate>, text: &str) -> HumanRequest {
        let request = loop {
            if let Some(r) = gate.pending().first() {
                break r.clone();
            }
            tokio::task::yield_now().await;
        };
        assert!(gate.answer(&request.id, text.into()));
        request
    }

    #[tokio::test]
    async fn ask_mode_waits_and_a_refusal_changes_nothing() {
        let (db, reg, gate, _) = gated("ask").await;
        let reg = Arc::new(reg);
        let r = reg.clone();
        let call = tokio::spawn(async move { r.get("create_agent").expect("outil").call(json!({"name": "Dev", "role": "code", "system_prompt": "x"})).await });
        let request = answer_next(&gate, "deny:trop tôt").await;
        assert_eq!(request.kind, "confirmation");
        assert!(request.title.contains("créer l'agent « Dev »"), "{}", request.title);
        let err = call.await.unwrap().unwrap_err();
        assert!(err.contains("refusée") && err.contains("trop tôt") && err.contains("Rien n'a été modifié"), "{err}");
        assert!(db.list_agents().await.unwrap().is_empty(), "un refus ne crée rien");
        assert!(db.assistant_journal("t1").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn ask_mode_approval_runs_the_tool_and_journals_it() {
        let (db, reg, gate, _) = gated("ask").await;
        let reg = Arc::new(reg);
        let r = reg.clone();
        let call = tokio::spawn(async move { r.get("create_pipeline").expect("outil").call(json!({"name": "P"})).await });
        answer_next(&gate, "approve").await;
        assert!(call.await.unwrap().unwrap().contains("créé"));
        let j = db.assistant_journal("t1").await.unwrap();
        assert_eq!((j.len(), j[0].entity_type.as_str(), j[0].action.as_str()), (1, "pipeline", "created"));
        // La lecture, elle, ne demande rien.
        assert!(call_tool(&reg, "platform_overview", json!({})).await.unwrap().contains("Pipelines (1)"));
    }

    async fn call_tool(reg: &ToolRegistry, name: &str, args: Value) -> Result<String, String> {
        reg.get(name).expect("outil").call(args).await
    }

    #[tokio::test]
    async fn switching_to_auto_stops_the_questions() {
        let (db, reg, gate, session) = gated("ask").await;
        db.assistant_session_update(&session, "", None, None, None, Some("auto")).await.unwrap();
        // Aucune demande : l'outil s'exécute directement (sinon ce test attendrait pour toujours).
        call_tool(&reg, "create_pipeline", json!({"name": "P"})).await.unwrap();
        assert!(gate.pending().is_empty());
        assert_eq!(db.list_pipelines().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_gated_tool_called_in_plan_mode_after_the_switch_is_refused() {
        let (db, reg, _, _) = gated("plan").await;
        let err = call_tool(&reg, "create_agent", json!({"name": "Dev", "role": "code", "system_prompt": "x"})).await.unwrap_err();
        assert!(err.contains("Mode plan"), "{err}");
        assert!(db.list_agents().await.unwrap().is_empty());
    }

    #[test]
    fn plan_mode_registry_has_no_writing_tool() {
        let mut reg = ToolRegistry::new();
        let db = futures_block(Db::open_in_memory());
        register(&mut reg, db, LlmProvider::Gemini, "m".into(), vec![], None);
        let allowed: Vec<String> = PLAN_MODE_TOOLS.iter().map(|n| (*n).to_owned()).collect();
        let names: Vec<String> = reg.restricted_to(&allowed).specs().into_iter().map(|s| s.name).collect();
        for w in WRITE_TOOLS {
            assert!(!names.contains(&w.to_owned()), "{w} reste disponible en mode plan");
        }
        assert!(names.contains(&"platform_overview".to_owned()) && names.contains(&"describe_pipeline".to_owned()));
    }

    fn futures_block<T>(f: impl std::future::Future<Output = Result<T, forge_db::DbError>>) -> T {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f).unwrap()
    }

    #[tokio::test]
    async fn the_journal_records_a_created_agent_and_a_modified_pipeline() {
        let (db, reg, _, _) = gated("auto").await;
        // Un pipeline qui existait avant ce tour.
        let before = db.create_pipeline(&Pipeline { version: 1, id: String::new(), name: "Ancien".into(), description: String::new(), enabled: true, trigger: json!({"type": "manual"}), created_at: Utc::now() }).await.unwrap();
        call_tool(&reg, "create_agent", json!({"name": "Dev", "role": "code", "system_prompt": "x"})).await.unwrap();
        call_tool(&reg, "add_agent_to_pipeline", json!({"pipeline": "Ancien", "agent": "Dev"})).await.unwrap();
        call_tool(&reg, "open_in_studio", json!({"pipeline": "Ancien"})).await.unwrap();
        let j = db.assistant_journal("t1").await.unwrap();
        let agent = db.list_agents().await.unwrap().remove(0);
        assert_eq!(j.len(), 2, "{j:?}");
        assert_eq!((j[0].entity_type.as_str(), j[0].action.as_str(), j[0].before.as_deref()), ("agent", "created", None));
        assert_eq!(j[0].after, serde_json::to_string(&db.agent_snapshot(&agent.id).await.unwrap()).unwrap(), "l'état journalisé est celui de l'agent à la fin du tour");
        assert_eq!((j[1].entity_type.as_str(), j[1].action.as_str(), j[1].entity_id.as_str()), ("pipeline", "modified", before.id.as_str()));
        assert_ne!(j[1].before.as_deref(), Some(j[1].after.as_str()));
        assert!(j[1].before.as_deref().is_some_and(|b| !b.contains(&agent.id)) && j[1].after.contains(&agent.id));
    }

    #[test]
    fn describe_call_reads_the_arguments() {
        assert_eq!(describe_call("create_agent", &json!({"name": "Dev", "role": "code"})), "créer l'agent « Dev » (code)");
        assert_eq!(describe_call("link_agents", &json!({"pipeline": "P", "from": "A", "to": "B", "kind": "loop"})), "relier « A » à « B » (loop) dans le pipeline « P »");
        assert_eq!(describe_call("inconnu", &json!({})), "utiliser l'outil inconnu");
    }

    struct Dummy;
    #[async_trait]
    impl Tool for Dummy {
        fn spec(&self) -> ToolSpec {
            ToolSpec { name: "fs_write".into(), description: "écrit".into(), parameters: json!({"type": "object"}) }
        }
        async fn call(&self, _args: Value) -> Result<String, String> {
            Ok("écrit".into())
        }
    }

    #[tokio::test]
    async fn switching_to_plan_mid_turn_blocks_file_tools_too() {
        let (db, mut reg, _, session) = gated("auto").await;
        reg.register(Arc::new(Dummy));
        guard_non_reading_tools(&mut reg, &db, "t1");
        assert_eq!(call_tool(&reg, "fs_write", json!({})).await.unwrap(), "écrit");
        db.assistant_session_update(&session, "", None, None, None, Some("plan")).await.unwrap();
        let err = call_tool(&reg, "fs_write", json!({})).await.unwrap_err();
        assert!(err.contains("Mode plan"), "{err}");
        assert!(call_tool(&reg, "platform_overview", json!({})).await.is_ok(), "la lecture reste permise");
    }

    #[tokio::test]
    async fn an_unreadable_mode_refuses_instead_of_acting() {
        let (db, reg, _, _) = gated("ask").await;
        db.pool().close().await;
        let err = call_tool(&reg, "create_pipeline", json!({"name": "P"})).await.unwrap_err();
        assert!(err.contains("mode"), "{err}");
    }

    #[tokio::test]
    async fn a_tool_that_fails_after_writing_is_still_journaled() {
        let (db, reg, _, _) = gated("auto").await;
        // Le skill est créé, puis l'attribution à un agent inconnu échoue.
        let err = call_tool(&reg, "create_skill", json!({"name": "K", "description": "d", "content": "c", "agent": "Inconnu"})).await.unwrap_err();
        assert!(err.contains("inconnu"), "{err}");
        assert_eq!(db.assistant_journal("t1").await.unwrap().iter().filter(|c| c.entity_type == "skill").count(), 1);
        // Un agent qui existait déjà n'est pas journalisé comme créé quand la création est refusée.
        call_tool(&reg, "create_agent", json!({"name": "A", "role": "r", "system_prompt": "x"})).await.unwrap();
        let entries = db.assistant_journal("t1").await.unwrap().len();
        assert!(call_tool(&reg, "create_agent", json!({"name": "A", "role": "r", "system_prompt": "x"})).await.is_err());
        assert_eq!(db.assistant_journal("t1").await.unwrap().len(), entries, "un agent déjà là n'est pas « créé » une seconde fois");
    }

    #[tokio::test]
    async fn a_skill_given_to_an_agent_keeps_the_journaled_pipeline_current() {
        let (db, reg, _, _) = gated("auto").await;
        call_tool(&reg, "create_pipeline", json!({"name": "P"})).await.unwrap();
        call_tool(&reg, "create_agent", json!({"name": "Dev", "role": "r", "system_prompt": "x"})).await.unwrap();
        call_tool(&reg, "add_agent_to_pipeline", json!({"pipeline": "P", "agent": "Dev"})).await.unwrap();
        call_tool(&reg, "create_skill", json!({"name": "K", "description": "d", "content": "c", "agent": "Dev"})).await.unwrap();
        call_tool(&reg, "open_in_studio", json!({"pipeline": "P"})).await.unwrap();
        let p = db.list_pipelines().await.unwrap().remove(0);
        let journaled = db.assistant_journal("t1").await.unwrap().into_iter().find(|c| c.entity_id == p.id).unwrap();
        let after: forge_db::snapshots::PipelineSnapshot = serde_json::from_str(&journaled.after).unwrap();
        assert_eq!(after.fingerprint(), db.pipeline_snapshot(&p.id).await.unwrap().fingerprint());
        let dev = db.list_agents().await.unwrap().remove(0);
        let a = db.assistant_journal("t1").await.unwrap().into_iter().find(|c| c.entity_id == dev.id).unwrap();
        let snap: forge_db::snapshots::AgentSnapshot = serde_json::from_str(&a.after).unwrap();
        assert_eq!(snap.fingerprint(), db.agent_snapshot(&dev.id).await.unwrap().fingerprint());
    }

    #[tokio::test]
    async fn open_in_studio_leaves_agent_versions_alone() {
        let (db, reg, _, _) = gated("auto").await;
        call_tool(&reg, "create_pipeline", json!({"name": "P"})).await.unwrap();
        call_tool(&reg, "create_agent", json!({"name": "Dev", "role": "r", "system_prompt": "x"})).await.unwrap();
        call_tool(&reg, "add_agent_to_pipeline", json!({"pipeline": "P", "agent": "Dev"})).await.unwrap();
        let before = db.list_agents().await.unwrap().remove(0).version;
        call_tool(&reg, "open_in_studio", json!({"pipeline": "P"})).await.unwrap();
        assert_eq!(db.list_agents().await.unwrap().remove(0).version, before);
    }

    #[tokio::test]
    async fn approve_session_from_the_inbox_counts_as_an_approval() {
        let (db, reg, gate, _) = gated("ask").await;
        let reg = Arc::new(reg);
        let r = reg.clone();
        let call = tokio::spawn(async move { r.get("create_pipeline").expect("outil").call(json!({"name": "P"})).await });
        answer_next(&gate, "approve_session").await;
        assert!(call.await.unwrap().is_ok());
        assert_eq!(db.list_pipelines().await.unwrap().len(), 1);
        assert!(!gate.is_allowed("create_pipeline"), "l'accord ne vaut que pour cet appel, pas pour toute l'application");
    }
}
