# Export en application : chat complet, widget et iframe

Statut : design approuvé par l'utilisateur le 2026-12-06 (spec et plan réunis, projet de taille « projet »).

## Intention

L'export « application autonome » (`deploy.rs` + `crates/forge-serve`) livre un chat minimal. L'utilisateur veut
(1) une interface très soignée avec toutes les fonctions du chat de connaissance de l'app, (2) un chatbot
intégrable aux applications existantes d'une entreprise (script ou iframe) ou autonome.

Objectifs : mêmes fonctions que `ui/src/components/chat` ; trois livraisons (app, iframe, widget script) ; sécurité
du widget par clé dédiée et origines autorisées. Hors périmètre : comptes des utilisateurs finaux, historique
côté serveur, partage de conversations.

## Approches

1. **JS/CSS natif embarqué (retenue)** : aucun build, un seul exécutable, un moteur de chat décliné en trois enveloppes.
2. Second build Vite réutilisant les composants React : réutilise du code mais ajoute une chaîne de build et du poids.

Sécurité : clé de widget + origines (retenue) plutôt que les origines seules (l'en-tête Origin ne protège pas hors navigateur).

## Design

- `/` application autonome (barre latérale d'historique, thème clair/sombre) ; `/embed` même chat compact ;
  `/widget.js` script d'une ligne qui crée une bulle flottante ouvrant `/embed` en iframe (isolation CSS).
  La clé passe dans le fragment d'URL (`#k=…`), jamais envoyée dans une requête.
- Fonctions : flux, citations `[n]` cliquables, question réécrite, filtre de fichiers, choix des bases de l'agent,
  « plus de contexte », re-classement, modifier une question, régénérer, 👍/👎, export Markdown, historique `localStorage`.
- API : `GET /api/agents/{id}/files` ; `ChatBody` accepte `files`, `kbs`, `wide`, `rerank` (bases bornées à l'accès de l'agent).
- Config `agentforge-app.json` : bloc `widget { key, origins[], title, accent, greeting, position }`.
- Clé de widget (en-tête `X-Widget-Key`) : n'ouvre que `info`, `agents`, `files`, `chat`, `chat/stream`. Jamais
  `search`, réindexation. Une requête portant `Origin` étrangère (ni l'hôte du serveur ni `origins`) est refusée.
  CORS : l'origine est renvoyée seulement si autorisée (jamais `*` avec clé). `/embed` porte
  `Content-Security-Policy: frame-ancestors 'self' <origins>` (aucune origine : `'self'` seul).
- Export : clé aléatoire générée, `integration.html` (snippets script et iframe), `LISEZMOI.md` mis à jour ;
  `DeployDialog` : origines, titre, couleur ; snippets affichés après l'export.

## Plan (tâches)

1. Serveur : `widget.rs` (config, clé, origines, CSP), routes `files`, options de chat, assets. Tests Rust.
2. Interface `chat.html` / `chat.js` / `chat.css` / `widget.js`.
3. Export : config, `integration.html`, `DeployDialog`, `api.ts`, commande `app_export`.
4. Documentation `docs/src/serveur.md` (+ `export-import.md`), validation clippy / test / tsc, commit.

Choix du concepteur : clé stockée en clair dans le JSON exporté ; sans origine déclarée, tout appel cross-origin est refusé.
