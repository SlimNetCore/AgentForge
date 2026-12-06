# Introduction

**AgentForge** est une application de bureau (Windows, Linux, macOS) pour **créer, paramétrer et suivre des équipes d'agents IA**. Vous dessinez une équipe sur un canevas (le *Studio*), vous reliez les agents entre eux, vous choisissez le modèle de chacun, puis vous lancez le tout et suivez l'exécution en direct.

## Ce que fait la plateforme

| Besoin | Fonctionnalité |
|---|---|
| Décrire une équipe d'agents | **Studio** : canevas, agents, relations, skills |
| Faire collaborer les agents | **Relations** : délégation, parallèle, revue, boucle, dialogue, approbation, map |
| Laisser un agent piloter le travail | **Mode harnais** : un orchestrateur autonome qui délègue |
| Construire une équipe en parlant | **Assistant** : décrivez le pipeline, il est créé et affiché dans le Studio |
| Utiliser le modèle de votre choix | OpenAI, Anthropic, Google Gemini, Ollama (local), abonnement Claude Code |
| Donner des compétences et du contexte | **Skills**, **connaissance** (RAG), **connecteurs** (MCP, fichiers, web) |
| Maîtriser les coûts | **Budget**, quotas, estimation de jetons, comparaison de modèles |
| Vérifier la qualité | **Évaluation** et **bancs d'essai** par agent |
| Partager et sauvegarder | **Paquet AgentForge** (export/import complet), **sauvegardes** de la base |

## Comment lire ce guide

- Nouveau ? Lisez [Installation](installation.md) puis [Les concepts](concepts.md), puis suivez le [parcours d’apprentissage](parcours.md) (**dix tutoriels dans l’ordre**) : on part d'un seul agent et on termine avec une équipe qui traite une tâche très complexe.
- Vous cherchez une option précise ? Allez à l'[Aide-mémoire](reference.md).
- Un problème ? Voir le [Dépannage](depannage.md).

## Consulter cette documentation en local

La documentation est un site [mdBook](https://rust-lang.github.io/mdBook/) généré depuis le dossier `docs/` du dépôt.

```powershell
cargo install mdbook --locked   # une seule fois
mdbook serve docs --open        # http://localhost:3000, rechargement automatique
```

Pour obtenir un site statique à ouvrir sans serveur : `mdbook build docs`, puis ouvrez `docs/book/index.html`. À chaque modification poussée sur GitHub, une action construit et publie aussi le site (voir [Construire les paquets et la documentation](build.md)).
