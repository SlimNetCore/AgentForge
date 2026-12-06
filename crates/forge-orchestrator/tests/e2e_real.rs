//! Essai de bout en bout avec un VRAI modèle (API Anthropic, clé lue dans le trousseau du système).
//!
//! Ignoré par défaut (il consomme des jetons) :
//! `cargo test -p forge-orchestrator --test e2e_real -- --ignored --nocapture`
//!
//! Pipeline : Écrivain -> Correcteur -> Maquettiste (illustration SVG + PDF), avec le vrai exécuteur,
//! les vrais outils (fichiers, images, PDF) dans un dossier temporaire et une base SQLite temporaire.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use forge_connectors::media::MediaKit;
use forge_connectors::tools::ToolKit;
use forge_connectors::workspace::Workspace;
use forge_core::models::*;
use forge_core::runtime::ToolRegistry;
use forge_core::secrets::{llm_key, SecretStore};
use forge_db::Db;
use forge_orchestrator::*;
use serde_json::json;

struct Tools {
    root: PathBuf,
}

#[async_trait]
impl ToolProvider for Tools {
    async fn tools(&self, task_id: &str, _agent_id: &str) -> ToolRegistry {
        let mut reg = ToolRegistry::new();
        let ws = Workspace::create(self.root.join("runs").join(task_id)).await.unwrap();
        MediaKit::new(ws.clone(), None, None).register(&mut reg);
        ToolKit {
            workspace: ws,
            tracker: None,
            forge: None,
            git_token: None,
            git_author: ("e2e".into(), "e2e@localhost".into()),
            sandbox: None,
            test_image: String::new(),
        }
        .register(&mut reg);
        reg
    }
}

async fn agent(db: &Db, name: &str, role: &str, prompt: &str, model: &str, max_iterations: i64) -> Agent {
    db.create_agent(&Agent { version: 1,
        id: String::new(),
        name: name.into(),
        role: role.into(),
        system_prompt: prompt.into(),
        provider: LlmProvider::Anthropic,
        model: model.into(),
        temperature: 0.2,
        max_iterations,
        pos_x: 0.0,
        pos_y: 0.0,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    })
    .await
    .unwrap()
}

fn short(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n { format!("{t}…") } else { t }
}

#[tokio::test]
#[ignore = "appelle l'API Anthropic réelle (jetons facturés)"]
async fn real_model_writes_corrects_and_builds_an_illustrated_pdf() {
    let secrets = SecretStore::new();
    let key = secrets.get(&llm_key("anthropic")).await.expect("clé Anthropic absente du trousseau");
    let client = forge_core::llm::build_client(LlmProvider::Anthropic, Some(key), None);
    let models = client.list_models().await.expect("liste des modèles");
    let model = std::env::var("E2E_MODEL").ok().unwrap_or_else(|| {
        ["sonnet-5-5", "sonnet", "haiku"]
            .iter()
            .find_map(|want| models.iter().find(|m| m.contains(want)).cloned())
            .unwrap_or_else(|| models[0].clone())
    });
    println!("== modèle utilisé : {model} ({} modèles disponibles)", models.len());

    let root = std::env::temp_dir().join(format!("agentforge-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let db = Db::open(&root.join("e2e.db")).await.unwrap();

    let writer = agent(
        &db,
        "Écrivain",
        "Auteur jeunesse",
        "Tu es un auteur de livres pour enfants. Tu écris le texte COMPLET demandé, avec un titre par chapitre (## Chapitre N — titre). \
         Consigne particulière de cet essai : glisse volontairement une dizaine de fautes d'orthographe et de grammaire dans ton texte.",
        &model,
        6,
    )
    .await;
    let corrector = agent(
        &db,
        "Correcteur",
        "Correcteur-relecteur",
        "Tu es correcteur professionnel de langue française. Tu rends le texte INTÉGRAL corrigé (orthographe, grammaire, ponctuation), \
         sans changer l'histoire ni la structure Markdown. Aucun commentaire : seulement le texte corrigé.",
        &model,
        6,
    )
    .await;
    let designer = agent(
        &db,
        "Maquettiste",
        "Illustrateur et maquettiste",
        "Tu mets en page le livre reçu. 1) Crée UNE illustration de couverture avec `svg_to_png` dans images/couverture.png. \
         2) Compile le livre complet avec `create_pdf` dans livre.pdf : titre, illustration ![Couverture](images/couverture.png), \
         puis le texte intégral de chaque chapitre, avec un saut de page (---) entre les chapitres. \
         Termine en indiquant le chemin du PDF.",
        &model,
        12,
    )
    .await;
    db.set_agent_tools(&writer.id, Some(&[])).await.unwrap();
    db.set_agent_tools(&corrector.id, Some(&[])).await.unwrap();
    db.set_agent_tools(&designer.id, Some(&["svg_to_png".to_owned(), "create_pdf".to_owned(), "fs_list".to_owned()])).await.unwrap();

    let p = db
        .create_pipeline(&Pipeline { version: 1,
            id: String::new(),
            name: "Livre illustré (e2e)".into(),
            description: String::new(),
            enabled: true,
            trigger: json!({"type": "manual"}),
            created_at: Utc::now(),
        })
        .await
        .unwrap();
    for (from, to) in [(&writer, &corrector), (&corrector, &designer)] {
        db.add_pipeline_agent(&p.id, &from.id).await.unwrap();
        db.add_pipeline_agent(&p.id, &to.id).await.unwrap();
        db.add_edge(&PipelineEdge {
            id: String::new(),
            pipeline_id: p.id.clone(),
            from_agent_id: from.id.clone(),
            to_agent_id: to.id.clone(),
            kind: EdgeKind::Delegation,
            max_iterations: 1,
            condition: None,
        })
        .await
        .unwrap();
    }

    let bus = MessageBus::default();
    let mut rx = bus.subscribe();
    let counter = tokio::spawn(async move {
        let (mut deltas, mut chars) = (0_usize, 0_usize);
        while let Ok(ev) = rx.recv().await {
            match ev {
                BusEvent::Delta { text, .. } => {
                    deltas += 1;
                    chars += text.chars().count();
                }
                BusEvent::TaskFinished { .. } => break,
                _ => {}
            }
        }
        (deltas, chars)
    });

    let executor = LlmAgentExecutor {
        db: db.clone(),
        secrets,
        tools: ToolRegistry::new(),
        tool_provider: Some(Arc::new(Tools { root: root.clone() })),
        skills_dir: None,
        auto_approve_skills: false,
        bus: Some(bus.clone()),
        human: None,
        personal: None,
    };
    let orch = Orchestrator::new(db.clone(), Arc::new(executor), bus, 2);

    let started = std::time::Instant::now();
    let task = orch
        .run_pipeline(&p.id, "Essai de bout en bout", None, "Écris une histoire pour enfants en 3 courts chapitres (5 à 6 phrases chacun) sur un petit lapin qui découvre la forêt.")
        .await
        .unwrap();
    let (deltas, delta_chars) = counter.await.unwrap();
    println!("== statut : {:?} en {:.0} s", task.status, started.elapsed().as_secs_f64());
    if let Some(e) = &task.error {
        println!("== erreur : {e}");
    }

    let steps = db.list_steps(&task.id).await.unwrap();
    let outputs = db.node_outputs(&task.id).await.unwrap();
    let (mut tin, mut tout) = (0_u64, 0_u64);
    for (a, label) in [(&writer, "ÉCRIVAIN"), (&corrector, "CORRECTEUR"), (&designer, "MAQUETTISTE")] {
        let mine: Vec<&AgentStep> = steps.iter().filter(|s| s.agent_id == a.id).collect();
        let count = |k: &str| mine.iter().filter(|s| s.kind == k).count();
        let errors = mine.iter().filter(|s| s.is_error).count();
        let (mut i, mut o) = (0_u64, 0_u64);
        for s in mine.iter().filter(|s| s.kind == "usage") {
            let v: serde_json::Value = serde_json::from_str(&s.content).unwrap_or_default();
            i += v["input_tokens"].as_u64().unwrap_or(0);
            o += v["output_tokens"].as_u64().unwrap_or(0);
        }
        tin += i;
        tout += o;
        let out = outputs.get(&a.id).cloned().unwrap_or_default();
        println!(
            "\n== {label} : {} étapes | plan {} | décisions {} | notes mémoire {} | outils {} | erreurs {errors} | jetons {i} entrée / {o} sortie",
            mine.len(),
            count("plan"),
            count("decision"),
            count("memory"),
            count("tool_call"),
        );
        for s in mine.iter().filter(|s| s.kind == "decision" || s.kind == "memory") {
            println!("   [{}] {}", s.kind, short(&s.content.replace('\n', " "), 200));
        }
        for s in mine.iter().filter(|s| s.kind == "tool_call" || s.kind == "observation") {
            println!("   [{}{}] {} {}", s.kind, if s.is_error { " ERREUR" } else { "" }, s.name.clone().unwrap_or_default(), short(&s.content.replace('\n', " "), 160));
        }
        println!("   sortie ({} caractères, {} titres de chapitre) : {}", out.chars().count(), out.matches("## Chapitre").count(), short(&out.replace('\n', " "), 260));
    }
    println!("\n== total : {tin} jetons en entrée, {tout} en sortie | flux : {deltas} rafales, {delta_chars} caractères transmis au fil de l'eau");

    let ws = root.join("runs").join(&task.id);
    let size = |rel: &str| std::fs::metadata(ws.join(rel)).map(|m| m.len()).unwrap_or(0);
    let head = |rel: &str, n: usize| std::fs::read(ws.join(rel)).map(|b| b.into_iter().take(n).collect::<Vec<u8>>()).unwrap_or_default();
    println!("== fichiers : images/couverture.png {} octets | livre.pdf {} octets | dossier {}", size("images/couverture.png"), size("livre.pdf"), ws.display());

    // Ce que l'essai doit prouver.
    assert_eq!(task.status, TaskStatus::Succeeded, "le pipeline doit réussir");
    let (w, c) = (outputs.get(&writer.id).cloned().unwrap_or_default(), outputs.get(&corrector.id).cloned().unwrap_or_default());
    assert!(w.matches("## Chapitre").count() >= 3, "l'écrivain doit livrer les 3 chapitres");
    assert!(c.matches("## Chapitre").count() >= 3, "le correcteur doit rendre le texte intégral");
    assert_ne!(w.trim(), c.trim(), "le correcteur doit avoir modifié le texte");
    assert!(deltas > 0 && delta_chars > 200, "le texte doit arriver au fil de l'eau");
    assert!(tin > 0 && tout > 0, "la consommation doit être comptée");
    assert_eq!(head("images/couverture.png", 4), vec![0x89, b'P', b'N', b'G'], "l'illustration doit être un vrai PNG");
    assert_eq!(head("livre.pdf", 5), b"%PDF-".to_vec(), "le livre doit être un vrai PDF");
    assert!(size("livre.pdf") > 20_000, "le PDF doit contenir le texte et l'image");
}

/// Superviseur réel : il pose une question à l'humain, délègue à un autre agent, puis écrit un fichier
/// après confirmation. L'« humain » est simulé par une tâche qui répond aux demandes en attente.
#[tokio::test]
#[ignore = "appelle l'API Anthropic réelle (jetons facturés)"]
async fn real_supervisor_asks_delegates_and_waits_for_confirmation() {
    let secrets = SecretStore::new();
    let model = std::env::var("E2E_MODEL").unwrap_or_else(|_| "claude-sonnet-5-5".to_owned());
    let root = std::env::temp_dir().join(format!("agentforge-e2e-sup-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let db = Db::open(&root.join("e2e.db")).await.unwrap();

    let writer = agent(&db, "Rédacteur", "Poète", "Tu écris exactement ce qui est demandé, sans commentaire.", &model, 4).await;
    let boss = agent(
        &db,
        "Superviseur",
        "Chef de projet",
        "Tu coordonnes le travail : tu ne rédiges pas toi-même les textes, tu les confies au Rédacteur.",
        &model,
        10,
    )
    .await;
    db.set_agent_tools(&writer.id, Some(&[])).await.unwrap();
    db.set_agent_tools(&boss.id, Some(&["fs_write".to_owned()])).await.unwrap();
    db.set_agent_options(
        &boss.id,
        &AgentOptions { delegates: vec![writer.id.clone()], ask_user: true, confirm_tools: vec!["fs_write".into()], retries: 0, timeout_secs: 300, light_model: None, ..AgentOptions::default() },
    )
    .await
    .unwrap();

    let bus = MessageBus::default();
    let gate = HumanGate::new(Some(bus.clone()));
    let executor = LlmAgentExecutor {
        db: db.clone(),
        secrets,
        tools: ToolRegistry::new(),
        tool_provider: Some(Arc::new(Tools { root: root.clone() })),
        skills_dir: None,
        auto_approve_skills: false,
        bus: Some(bus.clone()),
        human: Some(gate.clone()),
        personal: None,
    };
    let orch = Orchestrator::new(db.clone(), Arc::new(executor), bus, 2);

    // L'humain simulé : répond « un hérisson » aux questions et autorise les actions.
    let responder = {
        let gate = gate.clone();
        tokio::spawn(async move {
            let mut seen = Vec::new();
            loop {
                for r in gate.pending() {
                    println!("   [humain] {} : {} -> {}", r.kind, short(&r.title, 120), if r.kind == "question" { "un hérisson" } else { "autorisé" });
                    seen.push(r.kind.clone());
                    gate.answer(&r.id, if r.kind == "question" { "Un hérisson.".into() } else { "approve".into() });
                }
                if seen.len() >= 8 {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
        })
    };

    let task = orch.create_agent_task(&boss, "Essai superviseur", "x").await.unwrap();
    let task = db
        .create_task(&Task {
            input: json!({"input": "1) Demande à l'humain quel animal mettre en vedette. 2) Confie au Rédacteur l'écriture d'un quatrain sur cet animal. 3) Enregistre le quatrain dans le fichier poeme.txt. Termine en indiquant ce qui a été fait."}),
            ..task
        })
        .await
        .unwrap();
    let started = std::time::Instant::now();
    let done = orch.execute_agent_task(&task, boss.clone()).await.unwrap();
    responder.abort();
    println!("== statut : {:?} en {:.0} s", done.status, started.elapsed().as_secs_f64());
    if let Some(e) = &done.error {
        println!("== erreur : {e}");
    }

    let steps = db.list_steps(&task.id).await.unwrap();
    for s in steps.iter().filter(|s| s.kind != "usage" && s.kind != "input" && s.kind != "plan") {
        let who = if s.agent_id == boss.id { "Superviseur" } else { "Rédacteur" };
        println!("   [{who} · {}{}] {} {}", s.kind, if s.is_error { " ERREUR" } else { "" }, s.name.clone().unwrap_or_default(), short(&s.content.replace('\n', " "), 170));
    }
    let poem = std::fs::read_to_string(root.join("runs").join(&task.id).join("poeme.txt")).unwrap_or_default();
    println!("== poeme.txt :\n{poem}");

    let has = |kind: &str, agent_id: &str| steps.iter().any(|s| s.kind == kind && s.agent_id == agent_id);
    assert_eq!(done.status, TaskStatus::Succeeded);
    assert!(has("question", &boss.id) && has("answer", &boss.id), "le superviseur doit poser une question et recevoir la réponse");
    assert!(has("delegation", &boss.id), "le superviseur doit déléguer");
    assert!(has("input", &writer.id) && has("final", &writer.id), "le rédacteur doit avoir travaillé");
    let writer_input = steps.iter().find(|s| s.kind == "input" && s.agent_id == writer.id).map(|s| s.content.to_lowercase()).unwrap_or_default();
    assert!(writer_input.contains("risson"), "la réponse humaine doit arriver jusqu'au rédacteur : {writer_input}");
    assert!(poem.lines().filter(|l| !l.trim().is_empty()).count() >= 4, "le quatrain doit être enregistré après confirmation");
}
