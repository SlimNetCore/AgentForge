# Les fournisseurs de modèles

| Fournisseur | Identifiant | Authentification | Remarques |
|---|---|---|---|
| **OpenAI** | `openai` | clé API | Modèles GPT |
| **Anthropic** | `anthropic` | clé API | Modèles Claude |
| **Google Gemini** | `gemini` | clé API | Modèles Gemini |
| **Ollama** | `ollama` | aucune | Modèles locaux, gratuits, hors ligne |
| **Claude Code** | `claude_code` | abonnement Claude, via la CLI `claude` | Utilise votre abonnement au lieu d'une clé API |

## Clés API

Saisissez-les dans **Connecteurs & Paramètres**. Elles sont stockées dans le **trousseau du système**. Elles n'apparaissent ni dans la base, ni dans les exports, ni dans les journaux.

## Claude Code (abonnement)

Le fournisseur `claude_code` lance la commande `claude -p` en arrière-plan. Prérequis :

1. Installer Claude Code et se connecter une fois (`claude` dans un terminal).
2. Vérifier que la commande `claude` est dans le `PATH`.
3. Choisir un nom de modèle complet (par ex. `claude-sonnet-5-5`) ; les alias courts dépendent de votre version de la CLI.

Les outils de la plateforme sont exposés à la CLI par un protocole texte (`<tool_calls>[…]</tool_calls>`). Une erreur « Failed to authenticate » signifie que la CLI n'est pas connectée.

## Choisir un modèle

- **Tri, extraction, reformulation** : petit modèle ou Ollama.
- **Raisonnement, code complexe, orchestration** : grand modèle.
- **Revue** : un modèle *différent* de celui qui écrit donne souvent de meilleurs retours.

Le bouton **Modèle pour tous** change tout un pipeline d'un coup ; le **banc d'essai** compare des modèles sur vos propres entrées ; **Analyser** estime jetons et coûts.
