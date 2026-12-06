# Abonnement personnel par membre (relais) — conception et plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:executing-plans (inline). Steps use checkbox syntax.

**Goal:** Sur un espace d'équipe, un membre dont l'application de bureau est connectée fait tourner ses exécutions avec **son propre abonnement Claude** (CLI `claude` de son poste). Les déclencheurs (webhook, planifié, e-mail) restent sur les fournisseurs à clé d'API commune.

**Architecture:** Le serveur orchestre toujours. Pour un agent « Claude Code (abonnement) » dans une exécution lancée par un membre, le serveur envoie chaque appel au modèle à l'application de ce membre par le WebSocket déjà ouvert (`llm_request`) ; l'application appelle son CLI local et répond (`llm_reply`). Une jonction `PersonalLlm` dans l'exécuteur choisit le client ; sans elle (mode local) rien ne change.

**Tech Stack:** Rust (forge-db, forge-orchestrator, forge-runtime, src-tauri), React/TS.

**Spec parent:** docs/superpowers/specs/2026-12-06-espace-equipe-design.md (le fournisseur y est « masqué en équipe » ; ce plan le remplace par le relais). Choix de l'utilisateur : relais par l'application du membre.

## Global Constraints

- Une exécution n'utilise **que l'abonnement de la personne qui l'a lancée** ; jamais celui d'un autre, jamais un repli silencieux sur un autre fournisseur.
- Exécution sans lanceur membre (déclencheur, clé d'API) avec un agent « abonnement » : échec **clair** (« lancez-la depuis votre application, ou choisissez un fournisseur avec clé d'API »).
- Application du membre déconnectée ou sans CLI : échec clair, tout de suite ; si la connexion tombe en cours d'appel, l'appel échoue tout de suite (pas d'attente de 15 min).
- Sécurité : un client ne répond qu'aux requêtes envoyées à **sa** connexion ; il ne propose le relais que pour son propre compte ; une réponse inconnue ou en double est ignorée ; taille d'une réponse bornée (4 Mo).
- Les requêtes (prompts) ne partent que vers l'application du membre qui a lancé l'exécution.
- Navigateur seul (sans application de bureau) : pas de relais proposé.
- Mode local inchangé. Textes en français ; clippy `-D warnings`, `cargo test --workspace`, `tsc -b` propres.

## Review Focus

1. Un membre reçoit des requêtes d'une exécution lancée par un autre, ou répond à la place d'un autre (tâches 2, 3).
2. Une exécution de déclencheur utilise l'abonnement de quelqu'un, ou attend sans fin (tâches 2, 3).
3. Une déconnexion en plein appel laisse l'exécution suspendue ou le registre des requêtes en attente fuit (tâche 3).
4. Un agent « abonnement » enregistré en équipe contourne le refus des appels directs du serveur (agent_test, llm_models) (tâche 3).

### Task 1: Lanceur de l'exécution (forge-db)

**Files:** Create `crates/forge-db/migrations/0024_task_started_user.sql` ; Modify `crates/forge-db/src/tasks.rs`.
**Produces:** colonne `tasks.started_user TEXT` ; `Db::set_task_started_user(task_id, user_id)` ; `Db::task_started_user(task_id) -> DbResult<Option<String>>`.
- [ ] Test `the_starter_of_a_task_is_kept_by_id` (vide par défaut, puis posé). RED, migration + méthodes, `cargo test -p forge-db tasks`, commit.

### Task 2: Jonction `PersonalLlm` (forge-orchestrator)

**Files:** Modify `crates/forge-orchestrator/src/executor.rs`, `lib.rs` (export).
**Produces:** `#[async_trait] pub trait PersonalLlm: Send + Sync { async fn client(&self, task_id: &str) -> Result<Box<dyn LlmClient>, String>; }` ; champ `pub personal: Option<Arc<dyn PersonalLlm>>` de `LlmAgentExecutor` ; dans `run_once`, si `agent.provider == ClaudeCode` et `personal` présent → `personal.client(task_id)` (échec = erreur de l'agent avec ce message), sinon comportement actuel.
- [ ] Test : un `PersonalLlm` factice qui renvoie un client factice est utilisé pour un agent ClaudeCode et pas pour un autre fournisseur ; une erreur de la jonction remonte telle quelle. RED, implémenter, commit.

### Task 3: Relais côté serveur (forge-runtime)

**Files:** Create `crates/forge-runtime/src/relay.rs` ; Modify `lib.rs` (champ `relay: Arc<RelayHub>` du Runtime, branché comme `personal` de l'exécuteur), `team.rs` (messages `relay_ready`, `llm_reply`, envoi `llm_request`, retrait à la fermeture), `commands/dispatch.rs` (`pipeline_run` enregistre `started_user` ; le refus du fournisseur personnel ne vise plus `agent_create` / `agent_update`).
**Produces:** `RelayHub::{register(user_id) -> (conn_id, Receiver<Value>), unregister(conn_id), reply(conn_id, id, result)}` ; `impl PersonalLlm for RelayHub` (lanceur via `task_started_user`, connexion de ce membre, client `RelayClient` : `chat` envoie `llm_request {id, req}` et attend `llm_reply` ≤ 900 s ; la connexion qui tombe fait échouer ses requêtes en attente).
- [ ] Tests (hub, sans réseau) : `a_request_goes_only_to_the_starters_connection` ; `a_reply_from_another_connection_is_ignored` ; `a_dropped_connection_fails_its_pending_requests_at_once` ; `a_run_without_a_member_starter_is_refused_with_a_clear_message` ; `no_connection_gives_a_clear_message` ; `a_personal_agent_can_be_saved_but_not_tested_on_the_server` (via dispatch).
- [ ] Test WebSocket de bout en bout (comme les tests de présence) : le client s'annonce, reçoit `llm_request`, répond, `RelayClient::chat` rend la réponse.
- [ ] Implémenter, clippy, commit.

### Task 4: Application de bureau et interface

**Files:** Modify `src-tauri/src/main.rs`, `rpc.rs` (ou `relay.rs`) ; `ui/src/lib/transport.ts`, `ui/src/stores/live.ts` (ou module dédié), l'écran Paramètres (indicateur), `ui/src/lib/mock.ts`.
**Produces:** commandes Tauri `llm_relay_available() -> bool` (CLI `claude` présent) et `llm_relay_run(request) -> ChatResponse` (client local) ; en équipe, dans l'application de bureau seulement : après `ready`, envoie `relay_ready` si disponible, répond aux `llm_request` par `llm_reply` ; indicateur « Votre abonnement Claude sert vos exécutions lancées ici » / « indisponible : installez et connectez le CLI claude ».
- [ ] `npx tsc -b`, checks, commit.

### Task 5: Documentation, validation, revue, push

- [ ] `docs/src` (page équipe/fournisseurs) : fonctionnement, limites (application ouverte, déclencheurs sur API) ; validation complète ; revue finale (fable) ; une passe de corrections ; push.
