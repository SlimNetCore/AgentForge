<div align="center">

# AgentForge

**Créez, reliez et suivez des équipes d'agents IA — sans écrire une ligne de code.**

Dessinez votre équipe sur un canevas, choisissez le modèle de chaque agent, lancez, puis regardez-les travailler ensemble.

[![CI](https://github.com/SlimNetCore/AgentForge/actions/workflows/ci.yml/badge.svg)](https://github.com/SlimNetCore/AgentForge/actions/workflows/ci.yml)
[![Documentation](https://github.com/SlimNetCore/AgentForge/actions/workflows/docs.yml/badge.svg)](https://github.com/SlimNetCore/AgentForge/actions/workflows/docs.yml)
![Licence MIT](https://img.shields.io/badge/licence-MIT-blue)
![Windows · Linux · macOS](https://img.shields.io/badge/Windows%20·%20Linux%20·%20macOS-lightgrey)
![Tauri v2](https://img.shields.io/badge/Tauri-v2-24C8DB)
![Rust](https://img.shields.io/badge/Rust-backend-orange)

[Documentation](https://slimnetcore.github.io/AgentForge/) · [Tutoriels](docs/src/parcours.md) · [Installation](#installation) · [Démarrage rapide](#démarrage-rapide)

<img src="docs/src/images/studio.png" alt="Le Studio d'AgentForge : un pipeline de quatre agents sur le canevas" width="900">

</div>

---

## Pourquoi AgentForge ?

Un seul assistant IA ne suffit plus dès qu'une tâche demande plusieurs compétences : analyser, rédiger, relire, tester, valider. AgentForge vous permet de **composer une équipe** où chaque agent a un rôle, un modèle et des outils précis, et de décider **comment ils collaborent**.

- **Visuel** — un canevas, des agents, des flèches. Pas de code, pas de fichier de configuration.
- **Maîtrisé** — budget, validations humaines, garde-fous, journal d'audit : vous gardez la main.
- **Libre** — OpenAI, Anthropic, Gemini, Ollama (100 % local et gratuit) ou votre abonnement Claude Code. Vos clés restent dans le trousseau de votre système.
- **Progressif** — un agent seul le premier jour, une équipe complète avec relectures et approbations la semaine suivante.

## Fonctionnalités

| | |
|---|---|
| 🎨 **Studio visuel** | Canevas, notes, groupes, mini-carte, annuler/rétablir, copier/coller d'agents, rangement automatique, modèles prêts à l'emploi |
| 🔗 **7 types de relations** | Délégation · Parallèle · Approbation · Map (une exécution par élément) · Revue · Boucle jusqu'à condition · Dialogue — avec conditions d'aiguillage |
| 🧠 **Mémoire** | Notes retenues par chaque agent et mémoire partagée du pipeline, rappelées à chaque exécution |
| 🧩 **Skills** | Compétences réutilisables (Markdown), écrites à la main ou **apprises** puis validées par vous |
| 🔌 **Connexions** | Dossiers, fichiers, GitHub, GitLab, Jira, serveurs MCP, web — attribuées **agent par agent** |
| 📚 **Connaissance (RAG)** | Indexez vos documents, interrogez-les avec des réponses **sourcées** |
| 🛠️ **Assistant** | Décrivez l'équipe en discutant : les agents, skills et liens sont créés pour vous |
| 🤖 **Mode harnais** | Un orchestrateur autonome décide quels agents appeler et quand |
| ✋ **Humain dans la boucle** | Approbations, questions posées par les agents, confirmation des actions sensibles |
| 📈 **Suivi et coûts** | Suivi en direct, tableau de bord, budgets, estimation des jetons, comparaison de modèles, évaluations |
| ⏱️ **Déclencheurs** | Planification, nouveau fichier, webhook, Slack, e-mail, tickets Jira |
| 👥 **Espace d'équipe** | Serveur partagé : comptes, rôles, activité, invitations, pipelines réservés |
| 📦 **Export & sauvegardes** | Paquet complet importable, sauvegardes automatiques de la base |
| 🐳 **Mode serveur** | Version sans interface (`agentforge-server`) pour Docker, API HTTP incluse |

## Aperçu

### Concevoir l'équipe

Chaque agent a son prompt, son modèle, ses skills, ses connexions et sa mémoire. Les liens se règlent d'un clic.

<table>
<tr>
<td width="50%"><img src="docs/src/images/agent-editeur.png" alt="La fiche d'un agent"></td>
<td width="50%"><img src="docs/src/images/skill-editeur.png" alt="L'éditeur de skills"></td>
</tr>
<tr>
<td align="center"><sub>La fiche d'un agent : modèle, skills, connexions, outils, comportement</sub></td>
<td align="center"><sub>L'éditeur de skills, avec vérifications et aperçu</sub></td>
</tr>
</table>

### Construire en discutant

<img src="docs/src/images/assistant.png" alt="L'Assistant AgentForge" width="900">

### Garder le contrôle

<table>
<tr>
<td width="50%"><img src="docs/src/images/validations.png" alt="Les validations en attente"></td>
<td width="50%"><img src="docs/src/images/memoire-pipeline.png" alt="La mémoire partagée du pipeline"></td>
</tr>
<tr>
<td align="center"><sub>Approbations, questions des agents, skills appris à valider</sub></td>
<td align="center"><sub>Mémoire partagée par les agents d'un pipeline</sub></td>
</tr>
</table>

### Suivre et maîtriser les coûts

<img src="docs/src/images/dashboard.png" alt="Le tableau de bord : tâches, succès, coûts par jour" width="900">

## Installation

### Paquets prêts à l'emploi

Téléchargez l'installeur de votre système depuis la page [**Releases**](https://github.com/SlimNetCore/AgentForge/releases) :

| Système | Fichier |
|---|---|
| Windows | `AgentForge_x.y.z_x64-setup.exe` ou `.msi` |
| Linux | `.AppImage`, `.deb` ou `.rpm` |
| macOS | `.dmg` (Apple Silicon et Intel) |

### Depuis les sources

Prérequis : [Rust](https://rustup.rs), [Node.js](https://nodejs.org) 20+ et les [prérequis Tauri](https://tauri.app/start/prerequisites/) de votre système.

```powershell
git clone https://github.com/SlimNetCore/AgentForge.git
cd AgentForge/ui
npm ci
cd ..
./ui/node_modules/.bin/tauri dev
```

> **Essayer l'interface sans rien configurer** : `npm --prefix ui run dev` puis ouvrez <http://localhost:1420> dans un navigateur. L'application utilise alors un *mode démonstration* avec des données fictives (c'est de là que viennent les captures ci-dessus).

## Démarrage rapide

1. **Connectez un modèle** — dans *Connecteurs & Paramètres*, saisissez la clé d'OpenAI, Anthropic ou Gemini. Ou installez [Ollama](https://ollama.com) pour travailler gratuitement en local (`ollama pull qwen2.5-coder`). Avec un abonnement Claude Code, connectez-vous une fois avec `claude`.
2. **Créez un agent** — *Studio* → *+ Pipeline* → *Nouvel agent* : un nom, un rôle, un prompt (« Tu résumes le texte en 5 puces… »).
3. **Lancez** — bouton *Lancer*, collez un texte, observez l'exécution sur le canevas, puis consultez le résultat dans le *Dashboard*.
4. **Enchaînez** — ajoutez un second agent, tirez un lien du premier vers le second : le résultat de l'un devient l'entrée de l'autre.
5. **Allez plus loin** — suivez le [parcours de dix tutoriels](docs/src/parcours.md) : connexions, mémoire, plusieurs skills, relectures en boucle, approbation humaine, équipe complète.

## Documentation

Le guide complet est un site [mdBook](https://rust-lang.github.io/mdBook/) :

| Pour… | Allez à |
|---|---|
| Apprendre pas à pas | [Parcours d'apprentissage](docs/src/parcours.md) (10 tutoriels avec exercices) |
| Comprendre les notions | [Les concepts](docs/src/concepts.md) · [Les relations](docs/src/relations.md) · [Le Studio](docs/src/studio.md) |
| S'inspirer | [Exemples prêts à l'emploi](docs/src/exemples.md) |
| Travailler à plusieurs | [Espace d'équipe](docs/src/equipe.md) · [Mode serveur](docs/src/serveur.md) |
| Chercher une option | [Aide-mémoire](docs/src/reference.md) · [Dépannage](docs/src/depannage.md) |

Consultation locale :

```powershell
cargo install mdbook --locked
mdbook serve docs --open     # http://localhost:3000
```

Le site est aussi construit et publié par GitHub Actions (workflow *Documentation*).

## Pour l'équipe de développement

| Vérification | Commande |
|---|---|
| Lint Rust | `cargo clippy --workspace --all-targets` |
| Tests Rust | `cargo test --workspace` |
| Interface | `cd ui; npx tsc -b; npm run build` |
| Documentation | `mdbook build docs` |

Le workflow *Paquets* (`.github/workflows/release.yml`) construit les installeurs **Windows, Linux et macOS** : poussez un tag `v*` pour créer un brouillon de release, ou lancez-le depuis l'onglet *Actions*.

### Structure du dépôt

| Dossier | Contenu |
|---|---|
| `crates/forge-core` | Modèles, fournisseurs LLM, outils |
| `crates/forge-orchestrator` | Moteur de pipelines, relations, harnais, outils de l'Assistant |
| `crates/forge-db` | SQLite, migrations, versions |
| `crates/forge-skills` · `forge-rag` · `forge-connectors` · `forge-serve` | Skills, connaissance, connecteurs, application autonome |
| `crates/forge-runtime` | Moteur commun (outils, orchestrateur, déclencheurs) et serveur sans interface `agentforge-server` (voir `Dockerfile`) |
| `src-tauri` | Application Tauri et commandes |
| `ui` | Interface React / TypeScript |
| `docs` | Documentation mdBook |

## Contribuer

Les idées, remarques et corrections sont les bienvenues : ouvrez une *issue* pour discuter d'un changement, ou une *pull request* accompagnée des vérifications ci-dessus. Une amélioration de la documentation (une phrase plus claire, une capture à jour) est tout aussi précieuse qu'une nouvelle fonctionnalité.

## Licence

Distribué sous licence **MIT**.
