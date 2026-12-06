# Assistant en harnais, lot 3a (contexte à la demande, barre d'état, résumé) — plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:executing-plans (inline). Steps use checkbox syntax.

**Goal:** Joindre un agent, un pipeline ou une base au message (`@`), lancer des commandes (`/`), voir coût, jetons et remplissage du contexte, et résumer automatiquement l'historique quand il est plein.

**Architecture:** Les mentions sont envoyées avec le message (`mentions: [{kind, id}]`) et résolues par le serveur en un bloc « Éléments joints » placé dans la consigne ; l'historique reçoit un résumé enregistré dans la session. L'usage d'une conversation se calcule depuis les étapes `usage` de ses tâches. Les commandes `/` sont des modèles de message côté interface.

**Tech Stack:** Rust (forge-db, forge-runtime, forge-rag), React/TS.

**Spec:** docs/superpowers/specs/2026-12-06-assistant-harness-design.md (objectifs 7 et 9). Le lot 3 est coupé en 3a (ceci) et 3b (aperçu en direct, partage de conversation), décision du concepteur : 3b touche aux droits d'équipe et mérite sa revue propre.

## Global Constraints

- Les mentions sont lues avec les droits du membre (Edit déjà requis pour envoyer) ; une mention inconnue est ignorée avec une ligne « introuvable » dans le bloc, jamais une erreur.
- Aucun secret : le bloc d'un agent ne contient ni clés ni variables d'environnement (nom, rôle, instructions, modèle, outils seulement).
- Coût absent (aucun prix réglé) : afficher « — », jamais 0.
- Résumé automatique : au plus un appel de résumé par envoi ; en cas d'échec, on continue avec l'historique tronqué comme avant.
- Textes en français ; clippy `-D warnings`, `cargo test --workspace`, `tsc -b` propres.

## Review Focus

1. Une mention d'un élément supprimé ou inexistant ne fait pas échouer l'envoi (tâche 3).
2. Le bloc d'un agent ne contient aucun secret (tâche 3).
3. Le résumé ne perd pas les derniers tours et ne se redéclenche pas à chaque message (tâche 2).
4. Le total d'usage inclut le tour en cours et ne compte pas deux fois un tour (tâche 2).
5. Un membre ne lit pas l'usage de la conversation d'un autre (tâche 2).

---

### Task 1: Résumé enregistré dans la session (forge-db)

**Files:** Create `crates/forge-db/migrations/0021_assistant_summary.sql` ; Modify `crates/forge-db/src/assistant.rs`.

**Interfaces — Produces:** `AssistantSession.summary: String`, `summary_upto: i64` (numéro `seq` du dernier tour résumé) ; `Db::assistant_session_set_summary(id: &str, summary: &str, upto: i64) -> DbResult<()>`.

- [ ] Test `a_summary_is_stored_with_the_last_turn_it_covers` : création → `summary == ""`, `summary_upto == 0` ; `set_summary("S", 4)` puis `get` rend `("S", 4)`.
- [ ] Voir échouer (compilation), puis migration (`ALTER TABLE assistant_sessions ADD COLUMN summary TEXT NOT NULL DEFAULT ''` et `summary_upto INTEGER NOT NULL DEFAULT 0`), champs, `session_row`, méthode.
- [ ] `cargo test -p forge-db assistant` ; commit.

### Task 2: Usage, contexte et résumé (forge-runtime)

**Files:** Modify `crates/forge-runtime/src/commands/assistant.rs`, `table.rs`, `dispatch.rs` (propriétaire imposé pour `assistant_session_usage`).

**Interfaces — Produces:**
- `fn context_limit(model: &str) -> u64` : préfixes `claude` → 200 000, `gemini` → 1 000 000, `gpt` → 128 000, sinon 32 000.
- `fn estimate_tokens(text: &str) -> u64` : `chars / 4`, arrondi au supérieur.
- `fn context_tokens(summary: &str, turns: &[AssistantTurn], summary_upto: i64) -> u64` : résumé + tours non erreur de `seq > summary_upto` (mêmes coupes que `history_prompt`).
- `fn needs_summary(used: u64, limit: u64, pending_turns: usize) -> bool` : vrai si `used * 10 >= limit * 7` et `pending_turns > 8`.
- `history_prompt(summary: &str, summary_upto: i64, turns, message)` : si `summary` non vide, ajoute `# Résumé de la conversation avant\n{summary}\n\n` ; ne garde que les tours `seq > summary_upto` (puis les règles actuelles).
- Commande `assistant_session_usage(session_id, owner) -> SessionUsage { input_tokens, output_tokens, cost_usd: Option<f64>, context_tokens, context_limit }` (Read). Somme des étapes `usage` des `task_id` de tous les tours **plus** `running_task`, chaque tâche comptée une fois ; `cost_usd` = somme des coûts présents, `None` si aucune étape n'en a.
- `assistant_send` : avant de construire la consigne, si `needs_summary`, résume tous les tours sauf les 6 derniers (appel du modèle de la session, une fois), enregistre `set_summary(résumé, seq du dernier tour résumé)` ; échec → journalisé, historique tronqué.

- [ ] Tests (noms exacts) :
  - `context_limit_follows_the_model_family`, `estimate_tokens_rounds_up`.
  - `history_prompt_starts_from_the_summary_and_drops_covered_turns` (résumé « R », upto 4 : les tours 1–4 absents, 5+ présents, « R » présent).
  - `a_summary_is_requested_only_when_the_context_is_nearly_full` : `needs_summary` faux sous 70 %, faux avec 8 tours en attente ou moins, vrai sinon.
  - `usage_adds_the_running_turn_and_counts_each_task_once` : deux tâches avec étapes `usage` (une avec coût, une sans), l'une aussi `running_task` → totaux attendus ; sans aucun coût → `None`.
  - `a_member_cannot_read_another_members_usage` (NotFound).
- [ ] Implémenter, `cargo test -p forge-runtime assistant`, clippy ; commit.

### Task 3: Mentions `@` (forge-runtime)

**Files:** Modify `commands/assistant.rs`, `table.rs` (argument `mentions` de `assistant_send`).

**Interfaces — Produces:** `#[derive(Deserialize)] struct Mention { kind: String /* agent|pipeline|kb */, id: String }` ; `assistant_send(session_id, message, mentions: Option<Vec<Mention>>, owner)` ; `async fn mentions_block(state, mentions, query) -> String` : titre `# Éléments joints par l'utilisateur`, puis pour chaque mention :
- agent : nom, rôle, modèle, outils (liste), instructions (coupées à 4 000 caractères) ;
- pipeline : nom, description, agents (nom + rôle), liens (de → à, type) ;
- base : nom, puis jusqu'à 5 extraits `state.rag.search(&[id], query, 5)` (chemin, lignes, contenu coupé à 800 caractères), ou « aucun extrait trouvé » ;
- inconnu : « - `{kind}` introuvable (supprimé ?) ».
Le bloc est inséré entre l'historique et le nouveau message.

- [ ] Tests : `a_mention_of_a_missing_item_does_not_fail_the_send` (la fonction rend la ligne « introuvable ») ; `an_agent_mention_carries_no_secret` (agent avec une connexion/variable d'environnement : le texte n'en contient aucune valeur ; test sur un secret dans `system_prompt`-externe : valeur d'une variable d'env d'une connexion absente) ; `a_pipeline_mention_lists_agents_and_links`.
- [ ] Implémenter, tests, clippy ; commit.

### Task 4: Interface (`@`, `/`, barre d'état)

**Files:** Create `ui/src/components/assistant/composer.ts` (+ `ui/checks/composer.check.ts`), `StatusBar.tsx`, `MentionMenu.tsx` ; Modify `AssistantView.tsx`, `ui/src/lib/api.ts`, `mock.ts`.

**Interfaces:**
- `detectTrigger(text: string, caret: number): { kind: '@' | '/'; query: string; start: number } | null` : `@mot` n'importe où après un espace ou le début ; `/mot` seulement en tout début de message.
- `COMMANDS: { name; label; prompt(mentions) }[]` : `nouveau` (« Crée un pipeline pour : »), `expliquer` (exige un `@pipeline`/`@agent`), `optimiser`, `auditer` (coût et robustesse).
- `filterMentionItems(query, items)` : correspondance insensible à la casse et aux accents, max 8.
- `api.assistantSessionUsage(sessionId)`, `assistantSend(sessionId, message, mentions)`, `SessionUsage`.
- StatusBar : modèle · mode · « 12 400 jetons » · coût (« — » si absent) · jauge de contexte (couleur à partir de 70 %).

- [ ] Vérifications `composer.check.ts` : `detectTrigger` (cas `@`, `/`, e-mail `a@b` ignoré, `/` hors début ignoré), `filterMentionItems` (accents, max 8), commande `expliquer` sans mention → message d'aide.
- [ ] Composants et branchement ; relecture de l'usage à la fin de chaque tour et toutes les 3 s pendant un tour ; mock cohérent.
- [ ] `npx tsc -b`, les quatre `checks/*.check.ts` ; commit.

### Task 5: Vérification et documentation

- [ ] Aperçu en mode démonstration : `@`, `/`, barre d'état ; docs `docs/src/assistant.md` (mentions, commandes, barre d'état, résumé automatique ; « Où en est-on ? » → 3b) ; validation complète ; revue finale ; une passe de corrections ; push.
