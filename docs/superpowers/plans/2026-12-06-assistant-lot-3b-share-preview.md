# Assistant en harnais, lot 3b (partage en lecture, aperçu en direct) — plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:executing-plans (inline). Steps use checkbox syntax.

**Goal:** Un membre partage une conversation en lecture ; ses collègues la voient se dérouler et peuvent la reprendre à leur compte (copie). Un panneau « Aperçu » montre le pipeline en construction et se met à jour au fil des actions.

**Architecture:** Une colonne `shared` sur la session ; quatre commandes `assistant_session_*` (le propriétaire/lecteur est imposé par `team_rules` comme pour les autres) ; l'aperçu est purement côté interface : il déduit le pipeline visé des cartes d'actions, relit `pipeline_detail` à chaque action qui modifie, et dessine un graphe en SVG.

**Tech Stack:** Rust (forge-db, forge-runtime), React/TS.

**Spec:** docs/superpowers/specs/2026-12-06-assistant-harness-design.md (objectifs 8 et 10). Décisions du concepteur : le partage est tout ou rien (lecture de tous les tours, jamais d'écriture) ; un lecteur ne voit ni le détail des changements ni les boutons d'annulation ; la copie reçoit les tours (texte seul), pas le journal, et démarre en mode `ask`.

## Global Constraints

- Partage en **lecture seule** : un membre qui n'est pas propriétaire ne peut ni envoyer, ni renommer, ni supprimer, ni annuler, ni changer le mode ; une session non partagée (ou dé-partagée) répond « introuvable » aux autres, sans rien révéler.
- Seul le propriétaire partage ou arrête de partager ; le droit `Edit` est requis (comme pour envoyer).
- Une copie appartient au membre qui la prend : ses messages suivants agissent avec **ses** droits ; la copie ne reprend ni tâche en cours, ni résumé, ni journal.
- Mode local : pas de partage (aucun autre membre) ; l'interface masque ces commandes.
- Aperçu : aucune écriture ; il lit seulement ce que le membre peut déjà lire.
- Textes en français ; clippy `-D warnings`, `cargo test --workspace`, `tsc -b` propres.

## Review Focus

1. Un membre lit/anime/copie la session d'un collègue qui ne l'a pas partagée, ou qui a cessé de la partager (tâche 2).
2. Un lecteur envoie, annule, renomme, supprime ou change le mode d'une session partagée par un autre (tâche 2).
3. La copie emporte un état du propriétaire (tâche en cours, résumé, changements) ou lui laisse la main (tâche 2).
4. L'aperçu affiche un pipeline d'un autre nom que celui visé, ou plante sur un pipeline supprimé ou vide (tâche 4).

---

### Task 1: Colonne `shared` (forge-db)

**Files:** Create `crates/forge-db/migrations/0022_assistant_shared.sql` ; Modify `crates/forge-db/src/assistant.rs`.

**Interfaces — Produces:** `AssistantSession.shared: bool` ; `Db::assistant_session_set_shared(id, owner, shared: bool) -> DbResult<()>` (NotFound si pas le propriétaire) ; `Db::assistant_session_shared_list(viewer: &str) -> DbResult<Vec<(AssistantSession, String)>>` (sessions partagées d'autres, avec le nom du propriétaire, `updated_at` décroissant) ; `Db::assistant_session_get_shared(id, viewer) -> DbResult<(AssistantSession, String)>` (NotFound si non partagée ou si propre session).

- [ ] Tests : `sharing_is_off_by_default_and_only_the_owner_toggles_it` ; `the_shared_list_holds_other_members_shared_sessions_only` (la mienne et les non partagées absentes) ; `an_unshared_session_is_not_found_by_others`.
- [ ] Voir échouer, migration (`ALTER TABLE assistant_sessions ADD COLUMN shared INTEGER NOT NULL DEFAULT 0`), champ, requêtes (nom depuis `users.name`, repli sur « Membre » si absent) ; `cargo test -p forge-db assistant` ; commit.

### Task 2: Commandes de partage (forge-runtime)

**Files:** Modify `commands/assistant.rs`, `table.rs`. (`dispatch.rs` : le préfixe `assistant_session_` impose déjà `owner`.)

**Interfaces — Produces:** `assistant_session_share(session_id, shared: bool, owner) -> AssistantSession` (Edit) ; `assistant_session_shared_list(owner) -> Vec<SharedSession { session, owner_name }>` (Read) ; `assistant_session_shared_get(session_id, owner) -> SharedSessionWithTurns { session, owner_name, turns }` (Read, `changes` à 0) ; `assistant_session_fork(session_id, owner) -> AssistantSession` (Edit : nouvelle session du lecteur, titre « Copie de … », mode `ask`, tours non erreur copiés, texte seul).

- [ ] Tests : `a_colleague_reads_a_shared_session_and_not_an_unshared_one` ; `stopping_the_share_closes_the_door_at_once` ; `a_reader_cannot_send_rename_delete_undo_or_change_the_mode_of_a_shared_session` (chaque commande → NotFound) ; `a_copy_belongs_to_the_reader_and_carries_nothing_running` (propriétaire = lecteur, `running_task` vide, `summary` vide, mode `ask`, tours copiés) ; `the_share_commands_force_the_caller_as_owner` (via `dispatch` avec un `owner` falsifié dans les arguments).
- [ ] Implémenter, `cargo test -p forge-runtime assistant`, clippy ; commit.

### Task 3: Interface du partage

**Files:** Modify `ui/src/lib/api.ts`, `mock.ts`, `SessionList.tsx`, `AssistantView.tsx`.

**Interfaces:** `api.assistantSessionShare`, `assistantSessionSharedList`, `assistantSessionSharedGet`, `assistantSessionFork` ; type `SharedSession`.

- [ ] En équipe seulement : bouton « Partager » (icône) dans l'en-tête de la conversation ouverte (propriétaire) avec libellé d'état ; rubrique « Partagées avec moi » sous la liste (nom du propriétaire, date relative) ; ouverture en lecture seule : bandeau « Lecture seule · de X » + bouton « Reprendre à mon compte » (copie puis ouverture de la copie) ; zone de saisie, mode, annulation masqués ; relecture toutes les 3 s tant que la session visionnée a un tour en cours, et sur retour au premier plan.
- [ ] Mode démonstration cohérent ; `npx tsc -b` ; commit.

### Task 4: Aperçu en direct

**Files:** Create `ui/src/components/assistant/preview.ts` (+ `ui/checks/preview.check.ts`), `PipelinePreview.tsx` ; Modify `AssistantView.tsx`.

**Interfaces — Produces:** `previewTarget(cards: Card[]): string | null` (nom ou identifiant du dernier pipeline cité par `create_pipeline`, `add_agent_to_pipeline`, `set_pipeline_mode`, `describe_pipeline`, `link_agents` n'a pas de pipeline → ignoré) ; `layoutPreview(agentIds, edges, size): { nodes: { id, x, y }[]; edges: { from, to, kind }[] }` (colonnes par profondeur depuis les agents sans lien entrant, cycles tolérés, agents isolés rangés à la suite).

- [ ] Vérifications `preview.check.ts` : cible = dernier pipeline cité ; aucun pipeline → `null` ; mise en page d'une chaîne A→B→C (x croissants), d'un cycle A→B→A (termine), d'un agent isolé, d'un graphe vide.
- [ ] Panneau à droite, ouvert dès qu'une cible existe (bouton pour le fermer/rouvrir) ; relit `pipeline_list` + `pipeline_detail` + agents à chaque carte de modification terminée et à la fin du tour ; un pipeline supprimé ou introuvable → message « introuvable », pas d'erreur ; lien « Ouvrir dans le Studio ».
- [ ] Aperçu en mode démonstration ; `npx tsc -b` ; les quatre checks + `preview.check.ts` ; commit.

### Task 5: Documentation, validation, revue, push

- [ ] `docs/src/assistant.md` : sections « Partager une conversation » et « Aperçu du pipeline » ; mise à jour de « Où en est-on ? ».
- [ ] Validation complète ; revue finale (fable) ; une passe de corrections ; push ; lancer `tauri dev` si l'utilisateur l'a demandé de nouveau.
