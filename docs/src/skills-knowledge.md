# Skills, connaissance et connecteurs

## Skills

Un skill est un document (Markdown) qui explique **comment faire** quelque chose. Attachez-le à un ou plusieurs agents : son contenu est ajouté à leur contexte quand c'est utile.

- **Statique** : écrit par vous (onglet *Skills* du Studio, avec un éditeur assisté).
- **Appris** : proposé automatiquement à partir d'exécutions réussies ; il reste *en attente* jusqu'à votre **approbation** ou votre rejet.
- **Importable / exportable** seul ou dans un paquet.

## Connaissance (RAG)

Dans **Connaissance & Chat**, indexez des dossiers ou documents : ils sont découpés et indexés localement. Les agents (et le chat) peuvent les interroger et citer leurs sources. La portée peut être **par agent** ou **pour l'équipe**. L'indexation supporte de grands volumes avec suivi de progression.

## Connecteurs

| Connecteur | Usage |
|---|---|
| **Espace de travail** | Dossier où les agents lisent/écrivent des fichiers (confiné : ils ne sortent pas de ce dossier) |
| **Web** | Recherche et lecture de pages |
| **MCP** | Serveurs [Model Context Protocol] globaux ou **propres à un agent** |
| **Déclencheurs** | Jira (JQL), etc., pour lancer un pipeline automatiquement |

[Model Context Protocol]: https://modelcontextprotocol.io

Donnez à chaque agent **uniquement** les outils dont il a besoin : moins d'outils, c'est moins de jetons et moins de risques.
