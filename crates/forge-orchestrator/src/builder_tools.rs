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
            if let Ok(mut a) = ctx.db.get_agent(id).await {
                a.pos_x = 80.0 + col as f64 * 300.0;
                a.pos_y = 80.0 + row as f64 * 190.0;
                ctx.db.update_agent(&a).await.map_err(|e| e.to_string())?;
            }
        }
        Ok(format!("Pipeline « {} » disposé et affiché dans le Studio.", p.name))
    }
);

/// Ajoute les outils de construction au registre de l'Assistant.
pub fn register(tools: &mut ToolRegistry, db: Db, provider: LlmProvider, model: String, known_tools: Vec<String>) {
    let ctx = Ctx { db, provider, model, known_tools };
    tools.register(Arc::new(Overview(ctx.clone())));
    tools.register(Arc::new(CreateAgent(ctx.clone())));
    tools.register(Arc::new(CreateSkill(ctx.clone())));
    tools.register(Arc::new(CreatePipeline(ctx.clone())));
    tools.register(Arc::new(AddToPipeline(ctx.clone())));
    tools.register(Arc::new(LinkAgents(ctx.clone())));
    tools.register(Arc::new(SetMode(ctx.clone())));
    tools.register(Arc::new(Describe(ctx.clone())));
    tools.register(Arc::new(OpenStudio(ctx)));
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

    async fn call(reg: &ToolRegistry, name: &str, args: Value) -> Result<String, String> {
        reg.get(name).expect("outil").call(args).await
    }

    #[tokio::test]
    async fn the_assistant_builds_a_pipeline_with_a_loop_and_refuses_flow_cycles() {
        let db = Db::open_in_memory().await.unwrap();
        let mut reg = ToolRegistry::new();
        register(&mut reg, db.clone(), LlmProvider::Gemini, "m".into(), vec!["fs_read".into(), "fs_write".into()]);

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
}
