# Export, import et sauvegardes

## Le « Paquet AgentForge »

Un **paquet** contient tout ce qu'il faut pour reproduire une équipe sur une autre machine : pipelines, agents, relations, skills, paramètres de pipeline et mode. Les **clés API ne sont jamais incluses**.

- **Exporter** : bouton *Exporter* du Studio → choisir *Paquet AgentForge* et les éléments à inclure (liste de sélection).
- **Importer** : bouton *Importer* → choisir le fichier ; un aperçu liste ce qui sera créé ou remplacé avant validation.

D'autres formats d'export existent : définitions de workflow lisibles (les relations de boucle et de dialogue y sont décrites en clair), et **application autonome** (le pipeline empaqueté dans un exécutable/serveur) ; elle se livre en chat autonome, en iframe ou en bulle de chat intégrable : voir [Application exportée](application-exportee.md).

## Sauvegardes

La base est sauvegardée automatiquement dans `sauvegardes/` à côté de `agentforge.db` (Paramètres → *Sauvegardes*). Vous pouvez en créer une à la demande, **restaurer** une version précédente, ou supprimer les anciennes.

> Un bandeau d'alerte système apparaît si un problème est détecté (base vide alors que des sauvegardes existent, par exemple). **Fermez l'application avant de copier ou modifier `agentforge.db` à la main**, et faites toujours une copie d'abord.
