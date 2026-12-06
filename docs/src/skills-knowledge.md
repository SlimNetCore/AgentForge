# Skills, connaissance et connecteurs

## Skills

Un skill est un document (Markdown) qui explique **comment faire** quelque chose. Attachez-le à un ou plusieurs agents : son contenu est ajouté à leur contexte quand c'est utile.

- **Statique** : écrit par vous (onglet *Skills* du Studio, avec un éditeur assisté).
- **Appris** : proposé automatiquement à partir d'exécutions réussies ; il reste *en attente* jusqu'à votre **approbation** ou votre rejet.
- **Importable / exportable** seul ou dans un paquet.

## Connaissance (RAG)

Dans **Connaissance & Chat**, indexez des dossiers ou documents : ils sont découpés et indexés localement. Les agents (et le chat) peuvent les interroger et citer leurs sources. La portée peut être **par agent** ou **pour l'équipe**. L'indexation supporte de grands volumes avec suivi de progression.

### Le chat de connaissance

Chaque réponse cite ses sources `[n]` ; cliquez un numéro pour retrouver l'extrait.

- **Arrêter** : coupe la réponse en cours côté serveur (le texte déjà reçu est conservé). Seul celui qui a posé la question peut l'arrêter.
- **Régénérer** (ou **avec plus de contexte**, 25 extraits au lieu de 10), **Modifier** une question envoyée (elle revient dans la zone de saisie, la suite est retirée), **Copier**, et 👍 / 👎 sur chaque réponse.
- **Bases interrogées** : quand l'agent a plusieurs bases, choisissez lesquelles interroger (toutes par défaut ; le choix est mémorisé par agent). Une base que l'agent n'a pas le droit d'interroger est ignorée.
- **Précision renforcée** : le modèle relit les extraits trouvés, écarte ceux qui n'aident pas et trie les autres. Plus précis, un peu plus lent ; désactivé par défaut. Si ce tri échoue, la question est traitée normalement.
- Les extraits voisins d'un même fichier sont fusionnés : le modèle lit un passage continu.
- **Exporter** : la conversation en fichier Markdown (questions, réponses, sources avec chemin et lignes, notes ; jamais les extraits de code).
- **Partager** (espace d'équipe) : la conversation devient lisible par les autres membres dans « Partagées avec moi » ; ils peuvent la **reprendre à leur compte** (copie), jamais l'écrire. Arrêter le partage la referme aussitôt.

Les conversations (30 au plus par agent et par membre, 2 Mo chacune) sont enregistrées côté application : chaque membre retrouve les siennes. En application locale, l'ancien historique est repris une fois ; sur un espace d'équipe il reste en place, sans propriétaire connu, et n'est pas repris.

## Connecteurs

| Connecteur | Usage |
|---|---|
| **Espace de travail** | Dossier où les agents lisent/écrivent des fichiers (confiné : ils ne sortent pas de ce dossier) |
| **Web** | Recherche et lecture de pages |
| **MCP** | Serveurs [Model Context Protocol] globaux ou **propres à un agent** |
| **Déclencheurs** | Jira (JQL), etc., pour lancer un pipeline automatiquement |

[Model Context Protocol]: https://modelcontextprotocol.io

Donnez à chaque agent **uniquement** les outils dont il a besoin : moins d'outils, c'est moins de jetons et moins de risques.
