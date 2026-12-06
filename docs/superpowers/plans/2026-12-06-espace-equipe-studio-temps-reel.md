# Espace d'équipe — étape 2 : Studio en temps réel — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Dans le Studio d'un espace d'équipe, chacun voit qui est là, où il pointe, ce qu'il a ouvert, et toute modification d'un collègue apparaît sans recharger, sans jamais perdre une saisie en cours.

**Architecture:** Le WebSocket `/api/live` existant transporte deux nouveaux flux. (1) La **présence** (vue, pipeline, sélection, pointeur, glissement d'agent) vit en mémoire dans un `PresenceHub` du serveur et n'est jamais persistée. (2) Les **modifications** : le répartiteur `dispatch` publie un `BusEvent::Changed` après chaque commande d'écriture réussie d'un appelant d'équipe ; l'interface relit l'élément concerné. L'éditeur d'agent fusionne champ par champ (fusion à trois voies côté client, écriture vérifiée par version côté serveur).

**Tech Stack:** Rust (axum WebSocket, tokio broadcast), React/TypeScript (zustand, @xyflow/react).

**Spec:** `docs/superpowers/specs/2026-12-06-espace-equipe-design.md` (§4 « Studio en temps réel », « Rôle des versions »).

## Global Constraints

- Le mode local ne change pas : aucun événement `changed`, aucune présence, aucun appel réseau en plus.
- Jamais d'écrasement silencieux : une saisie locale non enregistrée n'est jamais remplacée sans que la personne le voie.
- La présence est visible de tout membre connecté ; diffuser un glissement d'agent demande le droit de modifier.
- Aucun secret dans un événement `changed` (ni valeur de réglage, ni contenu) : seulement type, identifiant, auteur, version.
- Textes en français ; `clippy -D warnings`, `cargo test --workspace`, `tsc -b` propres.

## Review Focus

1. Deux personnes modifient deux champs différents du même agent : les deux modifications sont conservées (tâche 4).
2. Deux personnes modifient le même champ : la seconde saisie l'emporte, la première personne voit « modifié par Nom » et peut reprendre sa version ; sa saisie en cours n'est pas effacée (tâche 4).
3. Un membre ferme l'onglet ou perd le réseau : il disparaît de la présence chez les autres (tâche 1, test WebSocket).
4. Un lecteur envoie un message de glissement : il est ignoré (tâche 1).
5. Rafale de modifications (import d'un modèle : dizaines de commandes) : l'interface ne relit pas l'état des dizaines de fois (tâche 3, regroupement).

---

### Task 1: Présence sur le serveur

**Files:**
- Create: `crates/forge-runtime/src/presence.rs`
- Modify: `crates/forge-runtime/src/team.rs` (boucle `live_loop`), `crates/forge-runtime/src/server.rs` (`ServerState.presence`), `crates/forge-runtime/src/lib.rs`, `crates/forge-runtime/Cargo.toml` (dev : `tokio-tungstenite`)

**Interfaces:**
- Produces (Rust) : `PresenceHub::default()`, `join(&self, user_id: Option<String>, name: String) -> u64`, `update(&self, conn: u64, view: String, pipeline: Option<String>, selected: Option<String>)`, `cursor(&self, conn: u64, x: f64, y: f64)`, `drag(&self, conn: u64, agent: String, x: f64, y: f64)`, `leave(&self, conn: u64)`, `subscribe(&self) -> broadcast::Receiver<Signal>`, `peers(&self) -> Value` ; `Signal { from: u64, pipeline: Option<String>, message: Value }` (`pipeline: None` = pour tous).
- Produces (protocole) — client → serveur : `{"t":"presence","view","pipeline","selected"}`, `{"t":"cursor","x","y"}`, `{"t":"drag","agent","x","y"}` ; serveur → client : `{"t":"peers","you":<conn>,"peers":[{"conn","user_id","name","view","pipeline","selected"}]}`, `{"t":"cursor","conn","x","y"}`, `{"t":"drag","conn","agent","x","y"}`.

- [ ] Tests (`presence.rs`) : `peers_follow_joins_updates_and_leaves` ; `a_pointer_only_reaches_people_on_the_same_pipeline` (le `Signal` porte le pipeline de l'émetteur ; `cursor` sans pipeline ouvert n'émet rien) ; `long_or_odd_values_are_bounded` (chaînes coupées à 100 caractères, coordonnées non finies ignorées).
- [ ] Test WebSocket (`team.rs`, avec `tokio-tungstenite`) : `two_members_see_each_other_and_a_closed_tab_disappears` — deux connexions authentifiées reçoivent `peers` à 2 entrées ; `presence` de l'une arrive chez l'autre ; un `drag` envoyé par un lecteur n'arrive pas, celui d'un éditeur arrive ; fermeture de l'une → `peers` à 1 entrée chez l'autre. Et `a_refused_token_closes_with_4401`.
- [ ] Les voir échouer, implémenter, les voir passer. `live_loop` : `join` après authentification, branche `select!` sur `presence.subscribe()` (ne pas renvoyer à l'émetteur ; filtrer par pipeline), `leave` à toute sortie de boucle (garde `Drop`).
- [ ] Commit.

### Task 2: Événement `changed`

**Files:**
- Modify: `crates/forge-orchestrator/src/events.rs`, `crates/forge-runtime/src/commands/caller.rs` (`Caller.client: Option<String>`), `crates/forge-runtime/src/commands/dispatch.rs`, `crates/forge-runtime/src/team.rs` (en-tête `x-client-id`)

**Interfaces:**
- Produces : `BusEvent::Changed { entity: String, id: Option<String>, by: String, client: Option<String>, version: Option<i64> }` ; `entity` ∈ `agent | pipeline | skill | knowledge | setting | member | other`. Pour `setting`, `id` = la clé. `client` = identifiant de page de l'auteur (pour ignorer son propre écho).
- Règle : émis par `dispatch` quand `caller.team`, la commande a réussi et sa permission est `Edit` ou `Admin`. `agent_move` compte (entity `agent`).

- [ ] Test (`dispatch.rs`) : `a_team_write_tells_everyone_what_changed_and_who_did_it` — abonné au bus : `agent_create` par « Sara » → `Changed{entity:"agent", id, by:"Sara", version:Some(1)}` ; `agent_list` → rien ; `settings_set` → `entity:"setting"`, `id` = clé, et l'événement sérialisé ne contient pas la valeur ; même écriture par `Caller::local()` → rien.
- [ ] Le voir échouer, implémenter (`changed_entity(cmd) -> &'static str` par préfixe de commande ; identifiant pris dans le résultat puis dans les arguments `id`, `agentId`, `pipelineId`, `agent.id`, `pipeline.id`, `key`), le voir passer.
- [ ] Commit.

### Task 3: Interface — présence et mises à jour en direct

**Files:**
- Create: `ui/src/stores/presence.ts`, `ui/src/components/team/PresenceBar.tsx`, `ui/src/components/canvas/PeerCursors.tsx`
- Modify: `ui/src/lib/transport.ts` (`signal(msg)`, `onSignal(fn)`, en-tête `x-client-id`), `ui/src/stores/live.ts` (événement `changed`), `ui/src/stores/app.ts` (`changeTick`), `ui/src/components/studio/PipelineStudio.tsx`, `ui/src/components/canvas/PipelineCanvas.tsx`, `ui/src/components/canvas/AgentNode.tsx`

**Interfaces:**
- Consumes : protocole de la tâche 1, `BusEvent::Changed` de la tâche 2.
- Produces : `usePresence` `{ you, peers: Peer[], cursors: Record<conn,{x,y}>, drags: Record<agentId,{x,y,conn}> }`, `announce(view, pipeline, selected)`, `sendCursor(x,y)`, `sendDrag(agent,x,y)` (limités à ~20 messages/s), `peerColor(userId|conn)` ; `useAppStore.changeTick: Record<entity, number>`.
- Comportement : `changed` venu d'une autre page (`client` différent) → relecture regroupée (150 ms) : `agent`/`pipeline` → `refreshAgents` + `refreshPipelines` + `changeTick` ; le Studio relit le détail du pipeline ouvert quand `changeTick.agent|pipeline` bouge ; `setting` → `changeTick.setting`.
- Affichage : pastilles des présents dans la barre du Studio (`data-testid="presence-bar"`, « N en ligne ») ; pointeur nommé sur le canevas (`data-testid="peer-cursor"`) pour les personnes sur le même pipeline ; liseré de couleur et nom sur l'agent ouvert par un collègue (`data-testid="peer-selection"`) ; un agent glissé par un collègue bouge pendant le glissement.

- [ ] Implémenter ; `npx tsc -b`.
- [ ] Commit.

### Task 4: Éditeur d'agent — fusion par champ

**Files:**
- Create: `ui/src/lib/merge.ts`, `ui/src/lib/merge.test.ts` (si un lanceur de tests existe, sinon vérification par script `node`)
- Modify: `ui/src/components/studio/AgentEditor.tsx`

**Interfaces:**
- Produces : `mergeFields<T>(base: T, mine: T, theirs: T): { merged: T; conflicts: (keyof T)[] }` — pour chaque champ : si je ne l'ai pas modifié (`mine == base`) → la valeur de `theirs` ; sinon la mienne ; `conflicts` = champs modifiés des deux côtés avec des valeurs différentes. Les champs `version`, `updated_at`, `pos_x`, `pos_y` viennent toujours de `theirs`.
- Comportement : quand `agent` (prop) change pendant une saisie, le brouillon devient `merged` (les champs non touchés suivent, les miens restent) ; s'il y a des conflits, bandeau `data-testid="field-conflict"` : « Nom a modifié : <champs> » avec « Garder ma version » (ferme le bandeau) et « Prendre la sienne » (ces champs reprennent la valeur du serveur). À l'enregistrement en équipe : relire l'agent, fusionner, écrire avec la version relue ; un conflit de version restant retombe sur le bandeau de l'étape 1.

- [ ] Tests de `mergeFields` : champs différents → les deux conservés, aucun conflit ; même champ → ma valeur, champ listé en conflit ; même valeur des deux côtés → pas de conflit.
- [ ] Les voir échouer, implémenter, les voir passer ; brancher l'éditeur ; `npx tsc -b`.
- [ ] Commit.

### Task 5: Vérification à deux et documentation

- [ ] Serveur local sur données vides, deux comptes (`/` et `/?profil=b`) : présence et pointeur visibles ; agent créé par l'un visible chez l'autre sans recharger ; glissement suivi en direct ; deux champs différents du même agent fusionnés ; même champ → bandeau.
- [ ] Mode local (maquette) : Studio inchangé, pas de barre de présence.
- [ ] `docs/src/equipe.md` : section « Travailler à plusieurs » mise à jour, encadré « Où en est-on ? » corrigé.
- [ ] `clippy`, `cargo test --workspace`, `tsc -b` ; commit ; push.
