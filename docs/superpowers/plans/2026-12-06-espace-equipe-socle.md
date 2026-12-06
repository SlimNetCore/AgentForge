# Espace d'équipe, étape 1 (socle) — plan de réalisation

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** plusieurs personnes, chacune avec son compte, se connectent à un même `agentforge-server` depuis l'application de bureau ou un navigateur, travaillent sur les mêmes données et voient les mêmes consoles ; le mode local reste identique.

**Architecture:** le corps des ~122 commandes quitte `src-tauri` pour une crate `forge-commands` appelée par un répartiteur unique `dispatch(runtime, appelant, nom, arguments JSON)`. Tauri l'appelle par une commande `rpc`, le serveur par `POST /api/rpc/{nom}` ; les événements passent par l'événement Tauri en local et par un WebSocket en équipe. L'interface choisit son transport au démarrage.

**Tech Stack:** Rust (axum 0.8 + fonction `ws`, sqlx/SQLite, tokio), React/TypeScript. Dépendances nouvelles, toutes légères : `argon2`, `aes-gcm`, `tower-http` (fonction `fs`). `sha2` et `rand` sont déjà dans l'arbre.

**Spec:** `docs/superpowers/specs/2026-12-06-espace-equipe-design.md` (sections 1, 2, 3, 5, 7 et « Précisions »). Les étapes 2 à 5 de la spec auront chacune leur plan.

## Global Constraints

- Le mode local ne régresse pas : mêmes fonctions, mêmes données, `cargo test --workspace` vert à chaque tâche.
- Aucune clé de modèle ni jeton de connecteur n'est renvoyé à un client en mode équipe.
- Aucune écriture périmée n'est acceptée en silence (agents, pipelines, liaisons).
- En équipe, l'outil shell est refusé sans bac à sable ; les outils fichiers restent dans l'espace de travail du serveur.
- Rôles : `admin`, `editor`, `operator`, `viewer`. Permissions : `read`, `run`, `edit`, `admin`.
- Le premier compte se crée avec le jeton `AGENTFORGE_SETUP_TOKEN`, jamais au premier venu.
- Validation : `CARGO_INCREMENTAL=0 cargo clippy --workspace --all-targets -- -D warnings`, `CARGO_INCREMENTAL=0 cargo test --workspace`, `npx tsc -b` dans `ui`. Pas de `.unwrap()` dans les fonctions d'aide des tests.
- Textes d'interface et commentaires en français. Un commit par tâche, poussé sur `main`.
- Disque presque plein : ne rien ajouter d'autre comme dépendance.

## Review Focus

1. Jeton de session expiré ou révoqué pendant qu'un client est connecté : le client revient à l'écran de connexion sans perdre la page, le WebSocket se ferme (test en tâche 4).
2. Coupure réseau puis reprise : le WebSocket se reconnecte et l'état en direct est rattrapé (`hydrateLive`), sans événements en double (tâche 8).
3. Commande inconnue, arguments mal formés ou champ manquant envoyés à `/api/rpc` : erreur 400 lisible, pas de panique (tâche 1).
4. Deux enregistrements simultanés du même agent : le second reçoit un conflit et rien n'est écrasé (tâche 7).
5. Rôle `viewer` qui appelle directement une commande d'écriture par HTTP : refus 403, quelle que soit l'interface (tâche 6).

---

### Task 1 : crate `forge-commands` et répartiteur

**Files:**
- Create: `crates/forge-commands/Cargo.toml`, `src/lib.rs`, `src/caller.rs`, `src/dispatch.rs`, `src/error.rs`, `src/stream.rs`
- Move: `src-tauri/src/commands/*.rs` → `crates/forge-commands/src/` (mêmes noms de fichiers)
- Modify: `src-tauri/src/main.rs`, `src-tauri/src/error.rs` (réexporte), `Cargo.toml` (membre), `ui/src/lib/mock.ts`

**Interfaces — Produces:**
```rust
pub enum Role { Admin, Editor, Operator, Viewer }
pub enum Permission { Read, Run, Edit, Admin }
pub struct Caller { pub user_id: Option<String>, pub name: String, pub role: Role, pub team: bool }
impl Caller { pub fn local() -> Self; pub fn allows(&self, p: Permission) -> bool }
pub trait StreamSink: Send + Sync { fn send(&self, event: serde_json::Value); }
pub async fn dispatch(rt: &Runtime, caller: &Caller, cmd: &str, args: Value, sink: Option<Arc<dyn StreamSink>>) -> CommandResult<Value>;
pub fn permission_of(cmd: &str) -> Option<Permission>;
```
`CommandError` gagne `Forbidden(String)`, `Unknown(String)`, `Conflict(String)`, `Unavailable(String)`.

- [ ] Test : `dispatch` de `agent_list` sur une base en mémoire renvoie `[]` ; commande `nope` → `Unknown` ; `agent_get` sans `id` → `Invalid` mentionnant `id`.
- [ ] Déplacer les modules ; chaque commande devient `pub async fn nom(rt: &Runtime, caller: &Caller, …args) -> CommandResult<T>` ; `tauri::async_runtime::spawn` → `tokio::spawn` ; les deux commandes à `Channel` (`kb_index`, chat de connaissance) prennent `Arc<dyn StreamSink>`.
- [ ] Table unique dans `dispatch.rs` par une macro `commands! { perm nom(arg: Type, …); … }` qui génère, par commande, une structure d'arguments `#[serde(rename_all = "camelCase")]`, le bras du `match` et `permission_of`. Permission par défaut selon le préfixe : lecture (`*_list`, `*_get`, `*_detail`, `*_pending`, stats) = `Read` ; `pipeline_run`, `task_*`, `approval_decide`, `human_answer`, `debug_*`, essais d'agent = `Run` ; créations/modifications/suppressions = `Edit` ; secrets, paramètres, sauvegardes, nettoyage, déploiement = `Admin`.
- [ ] `src-tauri` : une commande `rpc(cmd, args)` et une `rpc_stream(cmd, args, on_event: Channel<Value>)` qui appellent `dispatch` avec `Caller::local()` ; `generate_handler!` ne liste plus qu'elles.
- [ ] `mock.ts` : `handle` reçoit `rpc`/`rpc_stream` et délègue à l'ancien `switch` avec `payload.cmd`, `payload.args`.
- [ ] `ui/src/lib/api.ts` : `invoke(nom, args)` → `call(nom, args)` défini provisoirement comme `invoke('rpc', { cmd: nom, args })` (remplacé en tâche 8).
- [ ] Clippy, tests, `tsc`, application lancée : Studio, exécution et chat de connaissance fonctionnent. Commit.

### Task 2 : comptes et sessions dans la base

**Files:** Create `crates/forge-db/migrations/0018_team.sql`, `crates/forge-db/src/users.rs` ; Modify `crates/forge-db/src/lib.rs`.

**Produces:**
```rust
pub struct User { pub id: String, pub email: String, pub name: String, pub role: String, pub disabled: bool, pub created_at: DateTime<Utc> }
impl Db {
  pub async fn user_count(&self) -> DbResult<i64>;
  pub async fn user_create(&self, email: &str, name: &str, role: &str, password_hash: &str) -> DbResult<User>;
  pub async fn user_by_email(&self, email: &str) -> DbResult<Option<(User, String)>>; // avec le haché
  pub async fn user_list(&self) -> DbResult<Vec<User>>;
  pub async fn user_update(&self, id: &str, name: &str, role: &str, disabled: bool) -> DbResult<User>;
  pub async fn user_set_password(&self, id: &str, password_hash: &str) -> DbResult<()>;
  pub async fn session_create(&self, user_id: &str, token_hash: &str, expires_at: DateTime<Utc>) -> DbResult<()>;
  pub async fn session_user(&self, token_hash: &str) -> DbResult<Option<User>>; // None si expirée ou compte désactivé
  pub async fn session_delete(&self, token_hash: &str) -> DbResult<()>;
  pub async fn sessions_delete_for(&self, user_id: &str) -> DbResult<()>;
}
```
Migration : tables `users` (email unique, insensible à la casse), `sessions` ; colonnes `version INTEGER NOT NULL DEFAULT 1` sur `agents`, `pipelines`, `pipeline_edges` ; `started_by TEXT` sur `tasks`.

- [ ] Tests : e-mail en double refusé ; session expirée → `None` ; désactiver un compte invalide ses sessions ; la migration s'applique à une base existante (les lignes ont `version = 1`).
- [ ] Implémenter, clippy, tests. Commit.

### Task 3 : authentification

**Files:** Create `crates/forge-runtime/src/auth.rs` ; Modify `crates/forge-runtime/Cargo.toml` (`argon2`), `lib.rs`.

**Produces:**
```rust
pub fn hash_password(pw: &str) -> anyhow::Result<String>;      // Argon2id, sel aléatoire
pub fn verify_password(pw: &str, hash: &str) -> bool;
pub fn new_token() -> (String /* clair, 32 octets en base64url */, String /* SHA-256 hex */);
pub fn token_hash(clear: &str) -> String;
pub struct LoginLimiter;  // 5 échecs par e-mail et par adresse sur 15 min → blocage 15 min
impl LoginLimiter { pub fn check(&self, key: &str) -> bool; pub fn failed(&self, key: &str); pub fn succeeded(&self, key: &str); }
pub const SESSION_DAYS: i64 = 30;
```
Mot de passe : 10 caractères minimum.

- [ ] Tests : bon/mauvais mot de passe ; deux hachés du même mot de passe diffèrent ; 6ᵉ tentative bloquée, réussite remet à zéro.
- [ ] Implémenter, clippy, tests. Commit.

### Task 4 : serveur — connexion, RPC, WebSocket, interface servie

**Files:** Create `crates/forge-runtime/src/team.rs` ; Modify `server.rs`, `main.rs`, `Cargo.toml` (axum `ws`, `tower-http` `fs`), `Dockerfile`, `docker-compose.yml`.

**Routes (toutes en JSON) :**
- `GET /api/team/info` → `{ team: true, needs_setup: bool, version }` (public)
- `POST /api/team/setup { token, email, name, password }` → crée le premier `admin` ; refuse si un compte existe ou si le jeton diffère de `AGENTFORGE_SETUP_TOKEN`
- `POST /api/team/login { email, password }` → `{ token, user }` ; `POST /api/team/logout` ; `GET /api/team/me`
- `POST /api/rpc/{cmd}` corps = arguments ; en-tête `Authorization: Bearer <jeton>` → `dispatch` avec le `Caller` de la session (`team: true`)
- `GET /api/live?token=…` WebSocket : diffuse chaque `BusEvent` en `{ "t": "event", "e": … }` ; accepte `{ "t": "stream", "id", "cmd", "args" }` et répond `{ "t": "chunk", "id", "e" }` puis `{ "t": "done", "id", "result" | "error" }` ; ferme (code 4401) dès que la session n'est plus valide (revérifiée toutes les 60 s)
- Tout autre chemin : fichiers de `AGENTFORGE_UI` (défaut `/app/ui`), repli sur `index.html`
- Les routes existantes et `AGENTFORGE_API_KEY` restent : la clé agit comme `Caller { name: "API", role: Operator, team: true }` et vaut aussi sur `/api/rpc`.

Codes : `Invalid`/`Unknown` → 400, non authentifié → 401, `Forbidden` → 403, `Conflict` → 409, `Unavailable` → 422.

- [ ] Tests (routeur en mémoire) : setup refusé sans jeton puis accepté une seule fois ; login faux → 401 ; RPC sans jeton → 401 ; `agent_list` avec jeton → 200 ; arguments mal formés → 400 ; jeton révoqué → 401.
- [ ] Implémenter ; `Dockerfile` ajoute une étape Node qui compile `ui` et copie `dist` dans `/app/ui` ; `docker-compose.yml` ajoute Caddy (HTTPS automatique, variable `AGENTFORGE_DOMAIN`).
- [ ] Clippy, tests. Commit.

### Task 5 : secrets côté serveur

**Files:** Modify `crates/forge-core/src/secrets.rs`, `crates/forge-core/Cargo.toml` (`aes-gcm`), `crates/forge-runtime/src/lib.rs`, `crates/forge-commands/src/secrets.rs`.

**Produces:** `SecretStore::encrypted(path: PathBuf, master_key: &str) -> CoreResult<Self>` ; `SecretStore::new()` garde le trousseau. Fichier `secrets.enc` dans le dossier de données, AES-256-GCM, clé dérivée de `AGENTFORGE_MASTER_KEY` par SHA-256, nonce aléatoire par écriture. Lecture : fichier, puis variable d'environnement (comportement actuel). `Runtime::init_team(data_dir, master_key)`.

- [ ] Tests : écrire/relire/supprimer ; mauvaise clé maîtresse → erreur claire ; repli sur la variable d'environnement.
- [ ] En équipe (`caller.team`), toute commande qui renverrait la valeur d'un secret renvoie `Unavailable` ; `secret_exists` reste disponible.
- [ ] Le serveur refuse de démarrer en écoute réseau sans `AGENTFORGE_MASTER_KEY`. Clippy, tests. Commit.

### Task 6 : droits et restrictions du mode équipe

**Files:** Modify `crates/forge-commands/src/dispatch.rs`, `caller.rs`, les modules concernés ; `crates/forge-orchestrator` (drapeau de bac à sable obligatoire).

- [ ] Test paramétré : pour chaque rôle, une commande de chaque permission → autorisée ou `Forbidden` selon la grille (`viewer` : Read ; `operator` : Read+Run ; `editor` : +Edit ; `admin` : tout).
- [ ] Test : toutes les commandes de la table ont une permission (aucune oubliée).
- [ ] `dispatch` vérifie la permission avant d'exécuter.
- [ ] Indisponibles en équipe (`Unavailable`) : sauvegardes et restauration locales, ouverture d'un dossier dans l'explorateur, nettoyage du disque, fournisseur « Claude Code (abonnement) » (retiré aussi de la liste des fournisseurs).
- [ ] Chemins : en équipe, tout chemin reçu en argument est résolu sous `data_dir/workspace` et refusé s'il en sort (test avec `..` et chemin absolu).
- [ ] Shell : en équipe, exécution refusée avec un message clair si le bac à sable Docker est absent (test).
- [ ] Commandes d'administration nouvelles (`Admin`) : `user_list`, `user_create(email, name, role, password)`, `user_update(id, name, role, disabled)`, `user_reset_password(id, password)` ; `me_change_password(current, new)` (`Read`). Impossible de désactiver ou rétrograder le dernier `admin` (test).
- [ ] `pipeline_run` enregistre `started_by`. Clippy, tests. Commit.

### Task 7 : versions et refus des écritures périmées

**Files:** Modify `crates/forge-db` (agents, pipelines, liaisons), `crates/forge-commands`, `ui/src/lib/types.ts`, éditeurs du Studio.

- [ ] `Agent`, `Pipeline`, `PipelineEdge` exposent `version: i64` (défaut 1 à la désérialisation).
- [ ] Tests : mise à jour avec la version courante → version + 1 ; avec une version ancienne → `DbError::Conflict` et la ligne est inchangée ; déplacement d'un agent sur le canevas (position seule) n'exige pas la version et ne l'incrémente pas.
- [ ] `UPDATE … WHERE id = ? AND version = ?`, zéro ligne → conflit. `CommandError::Conflict` porte « Modifié entre-temps par quelqu'un d'autre ».
- [ ] Interface : sur conflit, l'éditeur garde la saisie, affiche le message et propose « Recharger » ou « Enregistrer quand même » (relit la version puis réenvoie).
- [ ] Clippy, tests, `tsc`. Commit.

### Task 8 : transport réseau dans l'interface

**Files:** Create `ui/src/lib/transport.ts`, `ui/src/stores/session.ts` ; Modify `ui/src/lib/api.ts`, `ui/src/stores/live.ts`, `ui/src/main.tsx`.

**Produces:**
```ts
export interface Transport {
  call<T>(cmd: string, args?: Record<string, unknown>): Promise<T>
  stream<T, E>(cmd: string, args: Record<string, unknown>, onEvent: (e: E) => void): Promise<T>
  subscribe(onEvent: (e: BusEvent) => void): Promise<() => void>
}
export function tauriTransport(): Transport
export function httpTransport(baseUrl: string, getToken: () => string | null, onUnauthorized: () => void): Transport
export function setTransport(t: Transport): void
export const call, stream, subscribe
```
`useSession` : `{ mode: 'local' | 'team', serverUrl, token, user, connected }`, persistance `agentforge.team` (adresse et jeton ; jamais le mot de passe).

- [ ] `httpTransport` : `call` = `POST {base}/api/rpc/{cmd}` ; erreur = champ `error` du JSON ; 401 → `onUnauthorized`. Un seul WebSocket partagé pour `subscribe` et `stream`, reconnexion avec délai croissant (1 s → 30 s) ; à chaque reconnexion, relancer `hydrateLive` et ignorer les étapes déjà connues (par `id`).
- [ ] `api.ts` et `live.ts` n'importent plus `@tauri-apps/api` directement.
- [ ] `main.tsx` : dans un navigateur hors Tauri et hors maquette → transport HTTP sur l'origine de la page ; dans Tauri → local, ou équipe si une session est enregistrée.
- [ ] `tsc` ; maquette inchangée. Commit.

### Task 9 : écrans — rejoindre, compte, membres

**Files:** Create `ui/src/components/team/JoinScreen.tsx`, `AccountMenu.tsx`, `MembersPanel.tsx` ; Modify `ui/src/App.tsx`, `SettingsView.tsx`, `CommandPalette.tsx`, `mock.ts`.

- [ ] `JoinScreen` (`data-testid="team-join"`) : adresse du serveur (champ masqué dans un navigateur), e-mail, mot de passe ; si `needs_setup`, formulaire du premier compte avec le jeton d'installation. Messages d'erreur : serveur injoignable, identifiants refusés, trop de tentatives.
- [ ] Application de bureau : Paramètres → « Espace d'équipe » : « Rejoindre un espace d'équipe » / « Revenir au mode local ». Le changement recharge l'interface.
- [ ] `AccountMenu` en bas du menu (`data-testid="team-account"`) : nom, rôle, adresse de l'espace, pastille connecté/déconnecté, « Changer de mot de passe », « Se déconnecter ». Absent en mode local.
- [ ] `MembersPanel` (admin) : liste, création, rôle, désactivation, réinitialisation du mot de passe.
- [ ] Selon le rôle et le mode : boutons d'écriture désactivés avec info-bulle « Votre rôle ne permet pas… » ; fonctions indisponibles en équipe masquées ; champs de secrets en écriture seule.
- [ ] Vérifier sur la maquette (mode équipe simulé par `?team=1`), `tsc`. Commit.

### Task 10 : vérification à deux clients et documentation

**Files:** Create `docs/src/equipe.md` ; Modify `docs/src/SUMMARY.md`, `docs/src/serveur.md`.

- [ ] Lancer `agentforge-server` en local sur une copie de base vide, créer le premier compte, un second compte `editor`.
- [ ] Deux onglets du navigateur, un par compte : A crée un agent, B le voit après actualisation ; A lance un pipeline, B voit la même console en direct ; une validation traitée par B disparaît chez A ; B (`viewer` ensuite) ne peut plus modifier.
- [ ] Mode local : parcours habituel dans l'application de bureau.
- [ ] `equipe.md` : héberger (Docker, domaine, variables `AGENTFORGE_SETUP_TOKEN`, `AGENTFORGE_MASTER_KEY`, `AGENTFORGE_DOMAIN`), premier compte, membres et rôles, ce qui diffère du mode local, limites de l'étape 1 (pas encore de présence ni de mise à jour instantanée du canevas).
- [ ] Clippy, tests, `tsc`. Commit et push.
