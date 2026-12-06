# Espace d'équipe, étapes 3 à 5 — conception et plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:executing-plans (inline). Steps use checkbox syntax.

**Goal:** (3) exécutions nominatives et fil d'activité en direct ; (4) invitations par lien, groupes et restriction d'un pipeline à des personnes ou groupes ; (5) publication d'un pipeline du mode local vers un espace d'équipe, et documentation d'hébergement.

**Architecture:** Un seul point de passage, `dispatch`, enregistre l'activité (auteur, action, objet) et la diffuse (`BusEvent::Activity`). Les invitations, groupes et accès par pipeline sont des tables nouvelles administrées par des commandes réservées aux administrateurs ; une restriction se vérifie par une fonction unique `can_see_pipeline` appelée par `dispatch` (commandes, listes), le serveur REST et le flux WebSocket. La publication réutilise le format d'export existant, en mémoire (sans chemin de fichier), et l'envoie à l'espace par un appel authentifié.

**Tech Stack:** Rust (forge-db, forge-runtime), React/TS.

**Spec parent:** docs/superpowers/specs/2026-12-06-espace-equipe-design.md (sections 2, 5, 6, 8 ; étapes 3, 4, 5). Décisions du concepteur (l'utilisateur m'a laissé les choix).

## Global Constraints

- Un membre ne voit ni ne lance un pipeline restreint auquel il n'a pas accès : commandes, listes, tâches, étapes, événements en direct, mémoire et activité de ce pipeline. Réponse « introuvable », jamais « interdit » (rien n'est révélé). Les administrateurs voient tout.
- Sans aucune ligne `pipeline_access` pour un pipeline : visible de tout l'espace (comportement actuel).
- Invitation : jeton aléatoire (≥ 32 octets), stocké haché, à **usage unique**, durée limitée (1 h à 30 j, 7 j par défaut), rôle fixé par l'administrateur (jamais `admin` par invitation), révocable ; le jeton n'est montré qu'une fois. Création de compte par invitation : mêmes règles de mot de passe et d'identité que le premier compte, limitation des tentatives.
- Le journal d'activité ne contient jamais de contenu (prompts, secrets, valeurs de paramètres) : auteur, action, nature et nom de l'objet seulement. 2000 entrées gardées.
- Ce que voit un membre dans l'activité suit les mêmes droits que le reste (restrictions respectées).
- Publication : aucune clé ni secret n'est envoyé ; les identifiants sont refaits côté espace ; elle exige le droit d'édition sur l'espace.
- Mode local inchangé (aucune de ces fonctions n'apparaît hors équipe, sauf « Publier »).
- Textes en français ; clippy `-D warnings`, `cargo test --workspace`, `tsc -b` propres.

## Review Focus

1. Un membre lit ou agit sur un pipeline restreint (commande directe, tâche, étapes, REST, WebSocket, activité, mémoire) sans y avoir accès (tâches 6, 7).
2. Un jeton d'invitation réutilisé, expiré, révoqué, ou qui crée un administrateur ; le jeton lisible en base (tâche 5).
3. L'activité divulgue un contenu ou un objet restreint ; une entrée est fausse (mauvais auteur) (tâches 2, 7).
4. La publication transmet un secret, écrase un pipeline existant, ou crée un pipeline à moitié importé en cas d'échec (tâche 9).
5. Un administrateur qui se retire lui-même l'accès ou rétrograde le dernier administrateur (tâche 6).

## Étape 3

### Task 1: Journal d'activité (forge-db)
**Files:** Create `crates/forge-db/migrations/0025_activity.sql` ; `crates/forge-db/src/activity.rs` ; Modify `lib.rs`.
**Produces:** `ActivityEntry { id, at, actor_id: Option<String>, actor_name, kind, subject_type, subject_id: Option<String>, subject_name, pipeline_id: Option<String> }` (Serialize) ; `Db::activity_add(&NewActivity) -> DbResult<ActivityEntry>` (garde les 2000 plus récentes) ; `Db::activity_list(limit: i64, before: Option<&str>) -> DbResult<Vec<ActivityEntry>>` (récentes d'abord).
- [ ] Tests : `activity_keeps_the_2000_most_recent` ; `activity_lists_newest_first_and_pages_with_before`. RED, implémenter, commit.

### Task 2: Enregistrement et diffusion (forge-runtime)
**Files:** Modify `commands/dispatch.rs`, `table.rs`, orchestrator `events.rs` (`BusEvent::Activity { entry }`) ; Create `commands/activity.rs`.
**Produces:** commande `activity_list(limit: Option<i64>, before: Option<String>) -> Vec<ActivityEntry>` (Read) ; `task_started_by(task_id) -> Option<String>` (Read). `dispatch` (équipe seulement) enregistre et diffuse : toute écriture (hors `assistant_*`, `kb_conv_*`), `pipeline_run`, `task_cancel`, `task_resume`, `approval_decide`, `human_answer` ; la connexion d'un membre (kind `login`). `kind` = nom de la commande ; `subject_name` = nom du pipeline / agent / skill / base quand l'objet existe, sinon vide ; jamais d'arguments.
- [ ] Tests : `a_write_is_recorded_with_its_author_and_object_name` ; `a_run_an_approval_and_a_cancel_are_recorded` ; `nothing_is_recorded_in_local_mode` ; `assistant_and_chat_conversations_leave_no_trace` ; `the_entry_never_holds_arguments` ; `activity_list_requires_a_team_space_read_right`. RED, implémenter, commit.

### Task 3: Interface de l'activité
**Files:** Create `ui/src/components/team/ActivityView.tsx`, `ui/src/components/team/activity.ts` (+ `ui/checks/activity.check.ts`) ; Modify `api.ts`, `mock.ts`, la navigation, `TaskDetail.tsx`.
**Produces (pur):** `describe(entry) -> string` (phrase française : « Sara a lancé le pipeline « X » », « Amine a approuvé… », connexion, modification de l'agent « Y »…) ; `mergeLive(list, entry, max)`.
- [ ] Vérifications `activity.check.ts` (phrases pour chaque `kind`, objet sans nom, fusion sans doublon et plafonnée). Vue « Activité » (équipe seulement) : liste en direct, « Charger plus ». `TaskDetail` : « Lancée par X ». `tsc -b`, checks, commit.

## Étape 4

### Task 4: Tables d'invitations, groupes, accès (forge-db)
**Files:** Create `crates/forge-db/migrations/0026_invitations_groups.sql`, `crates/forge-db/src/access.rs` ; Modify `lib.rs`.
**Produces:** `invitation_create(role, created_by, hours) -> (id, token)` (token aléatoire en clair rendu une fois ; empreinte stockée) ; `invitation_get_valid(token) -> Option<Invitation>` ; `invitation_consume(token) -> DbResult<Invitation>` (atomique : NotFound si inconnue, expirée, révoquée ou déjà utilisée) ; `invitation_list()` ; `invitation_revoke(id)` ; `group_create(name)`, `group_list() -> Vec<(Group, Vec<user_id>)>`, `group_delete(id)`, `group_set_members(id, &[user_id])` ; `pipeline_access_set(pipeline_id, &[Subject])`, `pipeline_access_get(pipeline_id) -> Vec<Subject>` (`Subject::User(id)` | `Subject::Group(id)`) ; `pipeline_visible_to(pipeline_id, user_id) -> bool` (aucune ligne = vrai ; sinon utilisateur listé ou membre d'un groupe listé).
- [ ] Tests : invitation à usage unique et deux consommations simultanées (une seule gagne) ; expirée ; révoquée ; empreinte (le jeton n'est pas lisible en base) ; groupes (membres remplacés) ; visibilité (aucune ligne, utilisateur, groupe, ni l'un ni l'autre). RED, implémenter, commit.

### Task 5: Invitations et groupes (forge-runtime)
**Files:** Create `commands/members.rs` ; Modify `table.rs`, `team.rs` (routes publiques), `dispatch.rs`.
**Produces (Admin):** `invitation_create(role, hours: Option<i64>) -> { id, token, expires_at }` (rôle `admin` refusé), `invitation_list`, `invitation_revoke(id)`, `group_create/list/delete/set_members` ; routes publiques `GET /api/team/invitation/{token}` (rôle, valide ou non ; même réponse pour inconnu, expiré, utilisé) et `POST /api/team/join { token, name, email, password }` (consomme l'invitation, crée le compte au rôle fixé, ouvre une session ; limitation des tentatives comme la connexion ; l'invitation n'est consommée que si le compte est créé — e-mail déjà pris : l'invitation reste valable).
- [ ] Tests : `an_invitation_creates_one_account_once` ; `an_admin_invitation_is_refused` ; `an_expired_or_revoked_invitation_looks_like_an_unknown_one` ; `a_taken_email_keeps_the_invitation_valid` ; `only_admins_manage_invitations_and_groups` ; `the_token_is_shown_once` ; `join_is_rate_limited`. RED, implémenter, commit.

### Task 6: Restriction par pipeline (forge-runtime)
**Files:** Create `commands/access.rs` ; Modify `dispatch.rs`, `table.rs`, `server.rs`, `team.rs`.
**Produces (Admin):** `pipeline_access_get(pipeline_id)`, `pipeline_access_set(pipeline_id, subjects)` (refuse de laisser un pipeline que le dernier administrateur ne verrait… non : les administrateurs voient toujours tout) ; `pub async fn can_see_pipeline(rt, caller, pipeline_id) -> bool` (admin ou clé d'API : vrai ; local : vrai).
Application : `pipeline_list` filtré ; toute commande dont les arguments portent `pipelineId` / `pipeline.id` / `id` d'un pipeline, et toute commande de tâche (`taskId` → pipeline de la tâche) renvoient « introuvable » ; `task_list`, `activity_list` filtrés ; routes REST de tâches et de lancement ; flux WebSocket : un événement lié à une tâche (ou un pipeline) restreint n'est envoyé qu'à ceux qui y ont accès (recalculé à chaque événement, avec cache court) ; mémoire du pipeline.
- [ ] Tests : `a_restricted_pipeline_is_invisible_to_outsiders_in_lists_and_by_id` ; `its_tasks_steps_and_events_are_invisible_too` ; `a_group_member_gets_access` ; `admins_always_see_everything` ; `removing_the_restriction_opens_it_again` ; `the_ws_stream_skips_restricted_events` ; `rest_task_routes_follow_the_restriction` ; `activity_of_a_restricted_pipeline_is_filtered`. RED, implémenter, commit.

### Task 7: Interface des invitations, groupes et accès
**Files:** Modify `ui/src/components/team/TeamCard.tsx` (ou nouveau `MembersCard`), `JoinScreen.tsx`, `PipelineStudio.tsx` (réglage d'accès), `api.ts`, `mock.ts` ; Create `ui/src/components/team/AccessEditor.tsx`.
- [ ] Membres : « Inviter » (rôle, durée → lien à copier, affiché une seule fois), liste des invitations en attente (révoquer), groupes (créer, membres, supprimer). Studio : réglage « Accès » du pipeline (tout l'espace / personnes et groupes choisis). Écran `#/join?token=…` (équipe) : nom, e-mail, mot de passe. `tsc -b`, checks, commit.

## Étape 5

### Task 8: Export/import en mémoire (forge-runtime)
**Files:** Modify `commands/pipelines.rs` (ou le module d'export existant), `table.rs`, `dispatch.rs`.
**Produces:** `pipeline_export_data(pipeline_id) -> Value` (Read, le paquet d'export existant sans écrire de fichier ; sans secrets) ; `pipeline_import_data(package: Value) -> { pipeline, created_agents }` (Edit ; nouveaux identifiants ; nom en collision suffixé « (2) » ; tout ou rien : en cas d'échec, rien n'est créé).
- [ ] Tests : `export_data_holds_no_secret` ; `import_data_remakes_ids_and_keeps_edges` ; `import_data_is_all_or_nothing` ; `import_data_never_overwrites_a_pipeline_with_the_same_name` ; `import_data_is_allowed_on_a_team_space_for_editors_only`. RED, implémenter, commit.

### Task 9: « Publier vers un espace d'équipe » (UI + application)
**Files:** Create `ui/src/components/team/PublishDialog.tsx` ; Modify `TeamCard.tsx`, `api.ts`, `mock.ts`.
- [ ] Mode local : bouton « Publier un pipeline vers un espace » : choix du pipeline, adresse de l'espace, e-mail et mot de passe (non conservés) ; connexion (`teamRequest`), `pipeline_export_data` en local, `pipeline_import_data` sur l'espace avec le jeton, déconnexion ; résumé (« 3 agents créés ; les clés ne sont pas transférées : saisissez-les dans Paramètres »). `tsc -b`, commit.

### Task 10: Documentation, validation, revue, push
- [ ] `docs/src/equipe.md` (activité, invitations, groupes, accès par pipeline, publier, « Où en est-on ? ») et `docs/src/serveur.md` si besoin ; validation complète ; revue finale (fable, deux relecteurs : back-end sécurité ; interface et publication) ; une passe de corrections ; push.
