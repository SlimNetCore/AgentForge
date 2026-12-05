# Aide-mémoire

## Relations

| Type | Identifiant | Famille | Option(s) |
|---|---|---|---|
| Délégation | `delegation` | flux | condition |
| Parallèle | `parallel` | flux | condition |
| Approbation | `approval` | flux | — |
| Map | `map` | flux | — |
| Revue | `review` | boucle | itérations max. |
| Boucle jusqu'à condition | `loop` | boucle | itérations max., condition d'arrêt |
| Dialogue | `dialogue` | boucle | tours max., condition d'arrêt |

Conditions : `contains:MOT` ou `not_contains:MOT` (insensible aux détails de mise en forme de la réponse).

## Raccourcis

| Raccourci | Action |
|---|---|
| `Ctrl+K` | Palette de commandes |
| `Ctrl+1` … `Ctrl+6` | Aller aux rubriques (Studio, Dashboard, Suivi, Assistant, Connaissance, Paramètres) |
| `Ctrl+Entrée` | Envoyer un message dans l'Assistant |

## Fournisseurs

`openai`, `anthropic`, `gemini`, `ollama`, `claude_code`.

## Fichiers

| Élément | Emplacement |
|---|---|
| Base de données | `%APPDATA%\dev.agentforge.app\agentforge.db` (Windows) |
| Sauvegardes | `sauvegardes/` à côté de la base |
| Clés API | Trousseau du système |
| Conversation de l'Assistant | Stockage local de l'application (`agentforge.assistant`) |

## Outils de l'Assistant constructeur

`platform_overview`, `create_agent`, `create_skill`, `create_pipeline`, `add_agent_to_pipeline`, `link_agents`, `set_pipeline_mode`, `describe_pipeline`, `open_in_studio`.
