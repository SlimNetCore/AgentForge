# Assistant en harnais — lot 2 : modes de permission, accord avant modification, points de retour — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Chaque conversation a un mode (« Demander », « Accepter les modifications », « Plan seulement ») ; en « Demander » l'Assistant attend l'accord de son propriétaire avant chaque modification de la plateforme, en « Plan » il ne peut rien modifier, et tout tour qui a modifié quelque chose peut être annulé d'un clic.

**Architecture:** Le mode est une colonne de la session, relue **à chaque appel d'outil** (changer de mode en plein tour agit tout de suite). Les outils de construction (`builder_tools.rs`) sont enveloppés d'une porte (`Gated`) qui, en mode « Demander », pose une demande d'accord humaine (`HumanGate`, déjà branchée sur le bus et l'interface) ; en mode « Plan », ils ne sont pas du tout enregistrés. Chaque outil d'écriture note dans un **journal par tâche** (`assistant_changes`) l'état d'avant et d'après ; l'annulation rejoue ce journal à l'envers et saute tout ce qu'un autre a modifié depuis.

**Tech Stack:** Rust (sqlx/SQLite, `forge-orchestrator`, `forge-runtime`), React/TypeScript (zustand).

**Spec:** `docs/superpowers/specs/2026-12-06-assistant-harness-design.md` (objectifs 5 et 6, lot 2). Lot 1 : `docs/superpowers/plans/2026-12-06-assistant-lot-1-sessions.md` (publié).

## Global Constraints

- Mode par défaut : « Demander » sur un espace d'équipe, « Accepter les modifications » en local ; les conversations existantes passent en « Accepter » (migration).
- Seul le propriétaire d'une conversation répond aux demandes d'accord de ses tours (un collègue, même opérateur, est refusé).
- « Plan seulement » retire aussi les outils d'écriture de fichiers, de commandes et de git de l'Assistant : liste blanche en lecture seule `fs_read`, `fs_list`, `fs_find`, `fs_search`, `web_search`, `web_fetch`, `platform_overview`, `describe_pipeline`.
- L'annulation ne supprime ni n'écrase jamais ce qu'un autre a changé depuis : l'élément est sauté et signalé.
- Aucun secret dans le journal : seuls les agents, skills et pipelines créés ou modifiés par les outils de construction y figurent (les clés et réglages n'en font pas partie).
- Textes en français ; `clippy -D warnings`, `cargo test --workspace`, `tsc -b` propres. Pas de `.unwrap()` ni `.expect()` hors tests.

## Review Focus

1. En mode « Demander », un refus ne crée ni ne modifie rien, et l'Assistant en est informé pour adapter sa réponse (tâche 2).
2. Passer en « Accepter » pendant qu'une demande attend ou en plein tour : les appels suivants ne redemandent plus, et la demande en attente reste réglable (tâches 2 et 4).
3. Annuler un tour ne détruit jamais le travail d'un collègue : agent, skill ou pipeline modifié depuis → sauté et listé ; annuler deux fois ne fait rien de plus (tâche 3).
4. Un membre ne répond pas à la demande d'accord d'un autre, et ne change pas le mode ni n'annule le tour d'un autre (tâche 3).
5. Mode « Plan » : aucun outil d'écriture (plateforme, fichiers, commandes, git) n'est utilisable, même s'il l'a été au tour précédent (tâche 2).

---

### Task 1: Mode, journal et état « annulé » en base

**Files:**
- Create: `crates/forge-db/migrations/0020_assistant_modes.sql`
- Modify: `crates/forge-db/src/assistant.rs`

**Interfaces:**
- Migration : `ALTER TABLE assistant_sessions ADD COLUMN mode TEXT NOT NULL DEFAULT 'auto'` ; `ALTER TABLE assistant_turns ADD COLUMN undone INTEGER NOT NULL DEFAULT 0` ; table `assistant_changes(task_id TEXT NOT NULL, entity_type TEXT NOT NULL, entity_id TEXT NOT NULL, seq INTEGER NOT NULL, action TEXT NOT NULL, label TEXT NOT NULL, before TEXT, after TEXT NOT NULL, PRIMARY KEY (task_id, entity_type, entity_id))` (`action` : `created` ou `modified` ; `before` : `NULL` pour une création, sinon l'état d'avant en JSON ; `after` : l'état d'après).
- Produces (Rust, `forge_db::assistant`) :
  - `AssistantSession.mode: String` (`ask` | `auto` | `plan`) ; `AssistantTurn.undone: bool`.
  - `Db::assistant_session_create(owner, provider, model, mode: &str)` (ajout du paramètre `mode`) ; `Db::assistant_session_update(id, owner, title, provider, model, mode: Option<&str>)` (ajout du paramètre) ; `Db::assistant_session_mode_for_task(task_id: &str) -> DbResult<Option<String>>` (mode de la session dont `running_task` est cette tâche).
  - `AssistantChange { task_id, entity_type: String, entity_id: String, seq: i64, action: String, label: String, before: Option<String>, after: String }` (`Serialize`) ; `Db::assistant_journal_touch(task_id: &str, entity_type: &str, entity_id: &str, label: &str, before: Option<&str>, after: &str)` — première fois : insère (`action` = `created` si `before` est `None`, sinon `modified`, `seq` à la suite) ; fois suivantes : ne garde que le premier `before`, met à jour `after` et `label` ; `Db::assistant_journal(task_id: &str) -> DbResult<Vec<AssistantChange>>` (dans l'ordre de `seq`) ; `Db::assistant_turn_mark_undone(session_id: &str, task_id: &str)` ; `Db::assistant_journal_counts(task_ids: &[String]) -> DbResult<HashMap<String, i64>>`.

- [ ] Tests (`assistant.rs`) : `a_new_session_has_the_requested_mode_and_it_can_change` ; `the_mode_is_found_from_the_running_task` ; `the_journal_keeps_the_first_before_and_the_last_after` (deux touches du même élément : `before` du premier appel, `after` du dernier, une seule ligne, `action` de la première) ; `the_journal_lists_changes_in_order_and_counts_them` ; `a_turn_can_be_marked_undone`. Adapter les tests du lot 1 aux nouvelles signatures.
- [ ] Les voir échouer, écrire migration et code, les voir passer : `cargo test -p forge-db assistant`.
- [ ] Commit.

### Task 2: Porte d'accord et journal dans les outils de l'Assistant

**Files:**
- Modify: `crates/forge-orchestrator/src/builder_tools.rs`, `crates/forge-orchestrator/src/executor.rs` (appel de `register`, mode « Plan »), `crates/forge-orchestrator/src/human.rs` si un accesseur manque.

**Interfaces:**
- Consumes : tâche 1 ; `HumanGate::ask(task_id, agent_id, kind, title, detail)` ; `Db::pipeline_snapshot(pipeline_id)` / `restore_pipeline_snapshot` (états de pipeline).
- Produces :
  - `builder_tools::register(tools, db, provider, model, known_tools, run: Option<AssistantRun>)` où `AssistantRun { task_id: String, agent_id: String, gate: Arc<HumanGate> }` (`None` : pas de porte ni de journal, comportement du lot 1 — banc d'essai).
  - `describe_call(tool: &str, args: &Value) -> String` : phrase française de ce que l'appel va faire (« Créer l'agent « X » (rôle) », « Ajouter « A » au pipeline « P » », « Relier A → B (delegation) »…), utilisée comme détail de la demande d'accord.
  - Outils d'écriture (`create_agent`, `create_skill`, `create_pipeline`, `add_agent_to_pipeline`, `link_agents`, `set_pipeline_mode`, `open_in_studio`) : enveloppés de `Gated`. À chaque appel `Gated` relit le mode (`assistant_session_mode_for_task`) : `auto` → exécute ; `ask` → pose une demande `kind: "confirmation"`, titre « L'Assistant veut : <describe_call> », détail = arguments formatés ; réponse `approve` → exécute ; sinon (`deny:` + raison éventuelle) → `Err("Action refusée par l'utilisateur…")` sans rien écrire ; `plan` (changé en cours de tour) → `Err` expliquant que le mode « Plan » interdit les modifications. `open_in_studio` ne demande jamais d'accord (c'est de l'affichage) mais note ses déplacements d'agents au journal.
  - Journal : chaque outil d'écriture appelle `assistant_journal_touch` avec le libellé (`describe_call`), l'état d'avant (`None` pour une création) et l'état d'après : agent → son JSON ; skill → son JSON ; pipeline (création, mode, membres, liens) → `pipeline_snapshot` sérialisé avant et après (positions neutralisées comme dans `pipeline_snapshot`).
  - Mode « Plan » (`executor.rs`) : si la tâche est celle de l'Assistant et que son mode est `plan` au démarrage, le registre est restreint à la liste blanche en lecture seule des Global Constraints (les outils de construction d'écriture ne sont pas enregistrés), et une phrase est ajoutée au prompt : « Mode plan : tu ne peux rien modifier ; décris précisément ce que tu ferais et attends l'accord de l'utilisateur. »
- [ ] Tests (`builder_tools.rs`, base en mémoire, `HumanGate` réelle) : `ask_mode_waits_and_a_refusal_changes_nothing` (tâche lancée, demande en attente vue par `gate.pending()`, réponse `deny:non` → l'outil renvoie une erreur contenant « refusée », aucun agent créé) ; `ask_mode_approval_runs_the_tool_and_journals_it` ; `switching_to_auto_stops_the_questions` (passer la session en `auto` pendant l'attente n'est pas requis ; au second appel après changement, aucune demande) ; `plan_mode_registry_has_no_writing_tool` (appel de la fonction de restriction : seuls les noms de la liste blanche subsistent) ; `a_gated_tool_called_in_plan_mode_after_the_switch_is_refused` ; `the_journal_records_a_created_agent_and_a_modified_pipeline` ; `describe_call_reads_the_arguments`.
- [ ] Les voir échouer, implémenter, les voir passer : `cargo test -p forge-orchestrator builder`.
- [ ] Commit.

### Task 3: Commandes : mode, annulation, droits

**Files:**
- Modify: `crates/forge-runtime/src/commands/assistant.rs`, `crates/forge-runtime/src/commands/table.rs`, `crates/forge-runtime/src/commands/dispatch.rs` (`team_rules`)

**Interfaces:**
- Consumes : tâches 1 et 2 ; `Db::delete_agent`, `delete_skill`, `delete_pipeline`, `restore_pipeline_snapshot`, `get_agent`, `pipeline_snapshot`.
- Produces :
  - `assistant_session_create(provider, model, mode: Option<String>, owner)` et `assistant_session_update(session_id, title, provider, model, mode: Option<String>, owner)` : `mode` doit valoir `ask`, `auto` ou `plan` (sinon `Invalid`). Absent à la création : `ask` si l'appelant est en équipe (`team_rules` ajoute `"mode": "ask"` quand il manque), `auto` en local.
  - Réponse de `assistant_session_get` : chaque tour porte `changes: i64` (nombre d'entrées de son journal) et `undone: bool`.
  - Edit `assistant_turn_changes(session_id, turn_id, owner) -> Vec<ChangeView { label, action, entity_type }>` (ce que l'annulation ferait) et Edit `assistant_turn_undo(session_id, turn_id, owner) -> UndoReport { undone: Vec<String>, skipped: Vec<String> }` (libellés).
  - Règle d'annulation, en parcourant le journal du tour à l'envers : `created` agent → supprimé si sa `version` actuelle est celle de l'état `after` ; `created` skill → supprimé si son JSON actuel est celui de `after` ; `created` pipeline → supprimé si `pipeline_snapshot` actuel est `after` ; `modified` pipeline → restauré (`restore_pipeline_snapshot` avec `before`) si le snapshot actuel est `after` ; `modified` agent → réécrit avec `before` si la version actuelle est celle de `after`. Sinon l'élément va dans `skipped` (« modifié depuis par quelqu'un d'autre » ou « déjà supprimé »). Une fois le tour traité, il est marqué `undone` ; une seconde annulation ne fait rien (`undone` et `skipped` vides, `Invalid` « déjà annulé »).
  - `team_rules` : `human_answer` pour une demande dont la tâche appartient à une conversation d'un autre membre → `Forbidden` ; `assistant_turn_*` et `assistant_session_update` ne portent que sur les conversations de l'appelant (déjà garanti par `owner`).
- [ ] Tests (`assistant.rs`) : `the_mode_is_validated_and_defaults_by_where_you_are` ; `undo_removes_what_the_turn_created` (tour avec agent et pipeline créés via les outils réels et le journal) ; `undo_restores_a_modified_pipeline` ; `undo_skips_what_someone_changed_since` (agent modifié par une autre écriture après le tour → listé dans `skipped`, intact) ; `undoing_twice_is_refused` ; `a_member_cannot_answer_or_undo_another_members_turn` (réponse à la demande d'accord de Sara par Amine → `Forbidden` ; `assistant_turn_undo` d'Amine sur le tour de Sara → introuvable).
- [ ] Les voir échouer, implémenter, les voir passer : `cargo test -p forge-runtime assistant` puis `cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] Commit.

### Task 4: Interface — mode, accord dans la conversation, annulation

**Files:**
- Create: `ui/src/components/assistant/ModePicker.tsx`, `ui/src/components/assistant/ApprovalCard.tsx`, `ui/src/components/assistant/UndoButton.tsx`
- Modify: `ui/src/components/assistant/AssistantView.tsx`, `ui/src/lib/api.ts`, `ui/src/lib/mock.ts`, `ui/src/components/dashboard/HumanPanel.tsx` si les demandes de l'Assistant doivent y rester lisibles (sans doublon d'actions)

**Interfaces:**
- Consumes : commandes de la tâche 3 ; `api.humanPending()` / `api.humanAnswer(id, text)` (demandes d'accord, `task_id` = tâche du tour) ; `useLiveStore.approvalTick`.
- Produces :
  - Types : `AssistantSession.mode: 'ask' | 'auto' | 'plan'`, `AssistantTurn.changes: number`, `AssistantTurn.undone: boolean` ; `api.assistantSessionUpdate(id, { mode })`, `api.assistantTurnChanges(sessionId, turnId)`, `api.assistantTurnUndo(sessionId, turnId)`.
  - `ModePicker({ mode, onChange })` : trois choix avec explication courte ; affiché dans l'en-tête, à côté du modèle ; visible dans la liste des sessions (pastille discrète pour « Plan » et « Demander »).
  - `ApprovalCard({ request, onAnswer })` : dans la zone « L'assistant travaille… », une carte par demande en attente du tour en cours : titre (« L'Assistant veut : … »), arguments repliables, boutons **Autoriser**, **Refuser** (champ de raison facultatif) et **Autoriser tout dans cette conversation** (passe la session en `auto` puis répond `approve`).
  - `UndoButton({ session, turn, onDone })` : sous un tour de l'Assistant avec `changes > 0` et non `undone` : « Annuler ces changements (N) » → boîte listant `assistant_turn_changes`, puis `assistant_turn_undo` ; rapport affiché (annulé / sauté et pourquoi) ; rafraîchit agents et pipelines ; un tour annulé affiche « Changements annulés ».
  - Mode aperçu (`mock.ts`) : mode, une demande d'accord simulée en mode « Demander », annulation simulée.
- [ ] Implémenter par étapes (types et api, mode, carte d'accord, annulation) ; `npx tsc -b` ; contrôles `node --experimental-strip-types` existants ; si de la logique pure est extraite (ex. libellé du rapport d'annulation), l'ajouter à `ui/checks/`.
- [ ] Commit.

### Task 5: Vérification à deux, documentation, publication

- [ ] Serveur local, deux comptes éditeurs : nouvelle conversation en « Demander » par défaut ; mode changé en « Plan » puis « Accepter » ; demande d'accord affichée pour le propriétaire (un fournisseur réel si une clé existe, sinon vérification par l'API : appel d'un outil de construction avec une tâche d'essai) ; le second compte ne peut ni répondre ni annuler ; annulation d'un tour qui a créé un agent et un pipeline, puis seconde annulation refusée.
- [ ] Mode aperçu (`npx vite`) : mode, carte d'accord, annulation.
- [ ] `docs/src/assistant.md` : modes, accord, annulation, ce qui n'est pas annulable (fichiers écrits, commandes lancées, réglages) ; encadré « Où en est-on ? » : lot 3 à venir.
- [ ] `clippy`, `cargo test --workspace`, `tsc -b`, contrôles ; revue finale d'un sous-agent ; une passe de corrections ; commit ; push.
