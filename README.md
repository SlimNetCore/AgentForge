# AgentForge

Application de bureau (Tauri v2 : Rust + React) pour **créer, paramétrer et suivre des équipes d'agents IA** : Studio visuel, relations riches entre agents (délégation, parallèle, revue, boucle jusqu'à condition, dialogue, approbation, map), mode harnais autonome, Assistant qui construit les pipelines en discutant, fournisseurs OpenAI / Anthropic / Gemini / Ollama / Claude Code, export/import complet et sauvegardes.

## Documentation

Le guide complet (concepts, tutoriels du plus simple à une équipe complexe, exemples, aide-mémoire) est dans [`docs/`](docs/src/introduction.md).

```powershell
cargo install mdbook --locked
mdbook serve docs --open     # consultation locale sur http://localhost:3000
```

Le site est aussi construit et publié par GitHub Actions (workflow *Documentation*).

## Développement

```powershell
cd ui; npm ci; cd ..
./ui/node_modules/.bin/tauri dev
```

| Vérification | Commande |
|---|---|
| Lint Rust | `cargo clippy --workspace --all-targets` |
| Tests Rust | `cargo test --workspace` |
| Interface | `cd ui; npx tsc -b; npm run build` |

## Paquets

Le workflow *Paquets* (`.github/workflows/release.yml`) construit les installeurs **Windows, Linux et macOS**. Poussez un tag `v*` pour créer un brouillon de release, ou lancez-le à la main depuis l'onglet *Actions*.

## Structure

| Dossier | Contenu |
|---|---|
| `crates/forge-core` | Modèles, fournisseurs LLM, outils |
| `crates/forge-orchestrator` | Moteur de pipelines, relations, harnais, outils de l'Assistant |
| `crates/forge-db` | SQLite, migrations, versions |
| `crates/forge-skills` / `forge-rag` / `forge-connectors` / `forge-serve` | Skills, connaissance, connecteurs, application autonome |
| `crates/forge-runtime` | Moteur commun (outils, orchestrateur, déclencheurs) et serveur sans interface `agentforge-server` (voir `Dockerfile`) |
| `src-tauri` | Application Tauri et commandes |
| `ui` | Interface React/TypeScript |
| `docs` | Documentation mdBook |
