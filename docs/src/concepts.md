# Les concepts

## Agent

Un agent est un **rôle** défini par :

- un **nom** et un **rôle** (ex. « Reviewer sécurité »),
- un **prompt système** (ses consignes),
- un **fournisseur et un modèle** (ex. `gemini` / `gemini-2.5-pro`),
- une **température** et un nombre maximal d'itérations de son raisonnement,
- des **skills** (savoir-faire réutilisables) et des **outils** (fichiers, web, MCP…).

## Pipeline

Un pipeline est un **graphe d'agents** relié par des **relations**. Une exécution (*tâche*) part d'une entrée (texte, ticket, fichier…) et produit une sortie. Chaque pipeline a un **mode** : *graphe fixe* (l'ordre est celui que vous dessinez) ou *harnais autonome* ([voir](harness.md)).

## Relation (lien)

Une flèche entre deux agents. Son **type** définit comment ils collaborent : transmettre un résultat, travailler en parallèle, relire, boucler, dialoguer… Voir [Les types de relations](relations.md).

## Skill

Un bloc de connaissances/consignes réutilisable (« comment écrire un changelog », « checklist de revue Rust »). Un agent peut en porter plusieurs. Les skills peuvent être **statiques** (écrits par vous) ou **appris** (proposés par la plateforme après des exécutions, à valider).

## Tâche et étapes

Lancer un pipeline crée une **tâche**. Chaque action d'un agent (appel du modèle, appel d'outil, message) est une **étape** enregistrée : c'est ce que montrent le Dashboard et le Suivi des agents.

## Fournisseur

OpenAI, Anthropic, Gemini, Ollama ou Claude Code. Chaque agent choisit le sien : on peut mélanger un modèle local bon marché pour le tri et un grand modèle pour la rédaction.

## Les rubriques de l'application

| Rubrique | Rôle |
|---|---|
| **Studio** | Concevoir pipelines, agents, skills, relations ; lancer, évaluer, exporter |
| **Dashboard** | Historique des tâches, coûts, reprise, approbations humaines |
| **Suivi des agents** | Vue en direct de ce que font les agents |
| **Assistant** | Chat : questions + construction de pipelines |
| **Connaissance & Chat** | Indexer des documents et les interroger |
| **Connecteurs & Paramètres** | Clés, MCP, espace de travail, budget, sauvegardes |
