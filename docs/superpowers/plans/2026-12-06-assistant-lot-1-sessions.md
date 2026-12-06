# Assistant en harnais — lot 1 : sessions, texte en direct, cartes d'actions — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** L'Assistant garde ses conversations en base (sessions propres à chaque membre), écrit sa réponse au fil de l'eau, montre chaque action en carte repliable, peut être arrêté, et met en file ce qu'on lui écrit pendant qu'il travaille.

**Architecture:** Deux tables (`assistant_sessions`, `assistant_turns`) et un module de commandes `assistant` remplacent la conversation gardée dans le navigateur. Chaque tour reste une tâche de l'orchestrateur ; c'est maintenant le serveur qui enregistre la réponse à la fin de la tâche (la page peut être fermée). L'interface lit le texte en direct dans les `Delta` du bus (déjà reçus par le store `live`) et les cartes dans les étapes de la tâche.

**Tech Stack:** Rust (sqlx/SQLite, commandes `forge-runtime`), React/TypeScript (zustand).

**Spec:** `docs/superpowers/specs/2026-12-06-assistant-harness-design.md` (objectifs 1 à 4, lot 1 ; import de l'ancien historique).

## Global Constraints

- Une session appartient à un membre : en équipe, personne ne lit ni n'écrit la session d'un autre. L'identité du propriétaire vient du serveur (jamais d'un argument client).
- Les actions de l'Assistant s'exécutent avec les droits de l'appelant : `assistant_send` reste `Edit` ; lire ses propres sessions est `Read`.
- Aucun secret nouveau dans les sessions : un tour garde le texte échangé et l'identifiant de sa tâche ; les arguments d'outils restent dans les étapes, comme aujourd'hui.
- Mode local : mêmes écrans ; propriétaire vide (`""`).
- Aucune session ne perd l'historique existant : la conversation du navigateur (`agentforge.assistant`) est importée une fois.
- Textes en français ; `clippy -D warnings`, `cargo test --workspace`, `tsc -b` propres. Pas de `.unwrap()` ni `.expect()` hors `#[tokio::test]`.

## Review Focus

1. Un membre ne voit ni ne modifie jamais la session d'un autre, même en forgeant `owner` ou `sessionId` dans l'appel (tâche 2).
2. Fermer la page pendant qu'il travaille : la réponse est quand même enregistrée, et retrouvée à la réouverture (tâche 2, test) ; une session « en cours » dont la tâche est finie n'est plus bloquée (tâche 2).
3. Un second envoi pendant qu'un tour tourne est refusé par le serveur, pas seulement par le bouton (tâche 2).
4. Tâche annulée ou en échec : un tour de réponse existe quand même, marqué, et l'historique envoyé ensuite au modèle l'ignore (tâche 2).
5. Supprimer une session supprime ses tours ; l'ancien historique du navigateur n'est importé qu'une fois, même si l'import est interrompu et relancé (tâches 1 et 3).

---

### Task 1: Sessions et tours en base

**Files:**
- Create: `crates/forge-db/migrations/0019_assistant_sessions.sql`, `crates/forge-db/src/assistant.rs`
- Modify: `crates/forge-db/src/lib.rs` (`pub mod assistant;`)

**Interfaces:**
- Produces (Rust, `forge_db::assistant`) :
  - `AssistantSession { id: String, owner: String, title: String, provider: String, model: String, running_task: Option<String>, created_at: DateTime<Utc>, updated_at: DateTime<Utc> }` et `AssistantTurn { id: String, session_id: String, seq: i64, role: String, content: String, task_id: Option<String>, error: bool, created_at: DateTime<Utc> }`, tous deux `Serialize`.
  - `Db::assistant_session_create(owner: &str, provider: &str, model: &str) -> DbResult<AssistantSession>` (titre vide).
  - `Db::assistant_session_get(id: &str, owner: &str) -> DbResult<AssistantSession>` ; `NotFound` si la session n'existe pas **ou n'appartient pas à `owner`** (même erreur : on ne révèle pas son existence).
  - `Db::assistant_session_list(owner: &str) -> DbResult<Vec<AssistantSession>>` (plus récente d'abord, selon `updated_at`).
  - `Db::assistant_session_update(id, owner, title: Option<&str>, provider: Option<&str>, model: Option<&str>)`, `Db::assistant_session_delete(id, owner)`.
  - `Db::assistant_session_set_running(id: &str, task_id: Option<&str>)`.
  - `Db::assistant_turn_append(session_id: &str, role: &str, content: &str, task_id: Option<&str>, error: bool) -> DbResult<AssistantTurn>` (numérote `seq` à la suite, met `updated_at` de la session à jour) ; `Db::assistant_turns(session_id: &str) -> DbResult<Vec<AssistantTurn>>` dans l'ordre de `seq`.
- Schéma : `assistant_turns.session_id` référence `assistant_sessions(id) ON DELETE CASCADE` ; index sur `(owner, updated_at)` et `(session_id, seq)`.

- [ ] Tests (`assistant.rs`, base en mémoire) : `a_session_is_only_visible_to_its_owner` (get, list, update et delete d'un autre propriétaire → `NotFound` / liste vide, rien n'est modifié) ; `turns_are_numbered_in_order_and_follow_their_session` (trois tours dans l'ordre de `seq`, `updated_at` de la session avance, supprimer la session supprime les tours) ; `running_task_can_be_set_and_cleared`.
- [ ] Les voir échouer, écrire la migration et le module, les voir passer : `cargo test -p forge-db assistant`.
- [ ] Commit.

### Task 2: Commandes de l'Assistant (module `assistant`)

**Files:**
- Create: `crates/forge-runtime/src/commands/assistant.rs`
- Modify: `crates/forge-runtime/src/commands/mod.rs` (`pub mod assistant;`), `crates/forge-runtime/src/commands/lab.rs` (retirer `ChatTurn` et `assistant_send`), `crates/forge-runtime/src/commands/table.rs` (table des commandes), `crates/forge-runtime/src/commands/dispatch.rs` (`team_rules`, test existant), `crates/forge-orchestrator` si un accesseur manque (réponse d'une tâche).

**Interfaces:**
- Consumes : tâche 1 ; `Orchestrator::create_agent_task` / `execute_agent_task` (comme l'ancien `assistant_send`) ; `Db::get_task`.
- Produces (commandes ; le dernier argument `owner: Option<String>` est **imposé par le serveur** en équipe et absent en local) :
  - Read `assistant_session_list(owner)` → `Vec<AssistantSession>` ; Read `assistant_session_get(session_id, owner)` → `{ session, turns }`.
  - Edit `assistant_session_create(provider, model, owner)` → `AssistantSession` ; Edit `assistant_session_update(session_id, title: Option<String>, provider: Option<LlmProvider>, model: Option<String>, owner)` ; Edit `assistant_session_delete(session_id, owner)`.
  - Edit `assistant_session_import(provider, model, title: String, turns: Vec<ImportedTurn { role, content, error }>, owner)` → `AssistantSession`.
  - Edit `assistant_send(session_id: String, message: String, owner: Option<String>)` → `Task` (remplace l'ancienne signature).
- Fonctions pures : `history_prompt(turns: &[AssistantTurn], message: &str) -> String` (reprend la logique de l'ancien `assistant_send` : 24 derniers tours sans les tours en erreur, 12 000 caractères au plus chacun, « # Conversation jusqu'ici » puis « # Nouveau message de l'utilisateur ») ; `task_answer(task: &Task) -> (String, bool)` : texte de la première sortie de `output.outputs`, sinon « Terminé. » ; échec → son message d'erreur, `true` ; annulée → « Arrêté. », `false`.
- Comportement de `assistant_send` : refuse un message vide ou une session sans modèle ; refuse (`CommandError::Invalid("L’Assistant travaille encore sur le message précédent.")`) si `running_task` désigne une tâche encore `running`/`pending` (une tâche terminée ou introuvable ne bloque pas : on efface alors `running_task`) ; ajoute le tour utilisateur ; si le titre est vide, il devient les 60 premiers caractères du message ; crée et lance la tâche comme avant avec le fournisseur et le modèle **de la session** ; mémorise `running_task` ; à la fin de `execute_agent_task` (dans la tâche lancée), relit la tâche, ajoute le tour « assistant » (`task_id` renseigné, `error` selon `task_answer`) puis efface `running_task`. Cela arrive même si plus personne n'écoute.
- `team_rules` (`dispatch.rs`) : pour `assistant_session_*` et `assistant_send`, `args["owner"]` est **toujours** remplacé par l'identifiant du membre (`""` si aucun, ex. clé d'API) ; en local rien n'est injecté (`None` → `""`).

- [ ] Tests unitaires : `history_prompt_keeps_the_last_24_ok_turns_and_clips_long_ones` ; `task_answer_reads_the_first_output_and_reports_failures`.
- [ ] Tests (`dispatch.rs`, runtime de test, modèle `Ollama` inexistant : la tâche échoue vite) : `a_member_cannot_read_or_change_another_members_session` (Sara crée une session ; Amine, même en passant `"owner": "<id de Sara>"` ou le bon `sessionId`, ne la voit ni dans la liste, ni par `get`, ni ne peut `send`/`update`/`delete`) ; `the_answer_is_saved_even_when_nobody_waits` (envoi, attente de la fin de tâche par sondage borné à 10 s, `assistant_session_get` renvoie deux tours dont le second porte le `task_id` et `error: true`) ; `a_second_send_while_running_is_refused` (tâche maintenue `running` en fixant `running_task` sur une tâche créée à la main, second envoi → `Invalid`, puis tâche marquée terminée → l'envoi passe) ; `import_creates_one_session_with_its_turns` ; mise à jour du test de rôles : `assistant_send` reste refusé à un opérateur, `assistant_session_list` accepté à un lecteur.
- [ ] Les voir échouer, implémenter, les voir passer : `cargo test -p forge-runtime assistant` puis `cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] Commit.

### Task 3: Interface — sessions, texte en direct, cartes, arrêt, file d'attente

**Files:**
- Create: `ui/src/components/assistant/SessionList.tsx`, `ui/src/components/assistant/ActionCard.tsx`, `ui/src/components/assistant/legacy.ts`
- Modify: `ui/src/components/assistant/AssistantView.tsx`, `ui/src/lib/api.ts`, `ui/src/lib/mock.ts`

**Interfaces:**
- Consumes : commandes de la tâche 2 ; `useLiveStore` : `streams[`${taskId}|platform-assistant`]` (texte en cours), `steps` (étapes), `taskStatus`.
- Produces :
  - `api.assistantSessionList() / Get(id) / Create(provider, model) / Update(id, patch) / Delete(id) / Import(...)`, `api.assistantSend(sessionId, message)` ; types `AssistantSession`, `AssistantTurn` (écrits à la main dans `api.ts`, comme `TeamMember`).
  - `ActionCard({ name, label, args, result })` : une ligne `▸ libellé` repliable ; dépliée, arguments formatés et résultat de l'outil (étape `observation` qui suit l'appel). Remplace la liste d'actions et `ActionsRecap`. Les libellés viennent de `describeAction` / `BUILD_TOOLS` (conservés).
  - `legacy.ts` : `importLegacyConversation(): Promise<AssistantSession | null>` — lit `localStorage['agentforge.assistant']` ; s'il contient des tours, appelle `assistantSessionImport` puis **supprime la clé seulement après** la réussite (relançable sans doublon) ; sinon `null`.
- Comportement :
  - Colonne gauche (`data-testid="assistant-sessions"`) : liste des sessions (titre, date relative), « Nouvelle session », renommer, supprimer (confirmation), recherche par titre. La session ouverte est retenue entre deux visites.
  - Fournisseur/modèle et « Ouvrir le pipeline construit » restent en tête de conversation ; changer fournisseur/modèle met à jour la session.
  - Tour en cours : le texte arrive au fil de l'eau (rendu Markdown) sous « L'assistant travaille », avec les cartes d'actions ; bouton Arrêter inchangé (`taskCancel`). Rouvrir la page pendant un tour le retrouve (`running_task` de la session).
  - Écrire pendant un tour : le message part en file, affiché grisé « en file » avec « Retirer » ; à la fin du tour, le premier de la file est envoyé. La file n'est pas conservée au rechargement.
  - Fin de tour (`task_finished` d'une tâche de la session ouverte) : recharger la session, rafraîchir agents et pipelines si des outils de construction ont servi, ouvrir le pipeline construit si l'option est active.
  - Tours passés : cartes d'actions chargées à l'ouverture (`taskSteps(task_id)`), repliées.
  - Au premier affichage sans session : importer l'ancienne conversation si elle existe, sinon créer une session vide ; l'écran d'accueil (modèles de départ) reste celui d'une session vide.
  - Mode aperçu (`mock.ts`) : les mêmes commandes en mémoire, la réponse de démonstration est ajoutée comme tour à la fin.
- [ ] Implémenter par étapes (api + mock, liste de sessions, flux du tour, cartes, file d'attente, import) ; `npx tsc -b` ; `node --experimental-strip-types ui/checks/merge.check.ts`.
- [ ] Commit.

### Task 4: Vérification à deux et documentation

- [ ] Serveur local sur données vides, deux comptes éditeurs (`/` et `/?profil=b`), un modèle `Ollama` fictif ou un fournisseur réel si une clé existe : chacun ne voit que ses sessions ; créer, renommer, supprimer ; envoyer un message, recharger la page pendant le tour, retrouver le tour en cours puis la réponse ; arrêter un tour ; écrire pendant un tour (file) ; import de l'ancienne conversation (placer une clé `agentforge.assistant` dans le stockage de la page avant ouverture).
- [ ] Mode aperçu (`npx vite`, sans serveur) : sessions et réponse de démonstration fonctionnent.
- [ ] `docs/src/assistant.md` : sessions, file d'attente, arrêt, ce que voit un collègue (rien de vos sessions) ; encadré « Où en est-on ? » : lots 2 et 3 à venir.
- [ ] `clippy`, `cargo test --workspace`, `tsc -b`, contrôle de fusion ; revue finale d'un sous-agent ; une passe de corrections ; commit ; push.
