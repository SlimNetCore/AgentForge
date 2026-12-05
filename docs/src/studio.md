# Le Studio

Le Studio est l'écran de conception. À gauche, la liste des **agents** ; au centre, le **canevas** ; en haut, la barre d'actions du pipeline.

## Construire un pipeline

1. **Créez ou choisissez un pipeline** dans le sélecteur en haut (bouton *Pipeline*), ou partez d'un **Modèle**.
2. **Ajoutez des agents** : bouton *Nouvel agent* (panneau de gauche), puis glissez-les sur le canevas. Un clic sur un agent ouvre son éditeur (prompt, modèle, skills, outils, comportement, banc d'essai).
3. **Reliez-les** : tirez d'un point de connexion à un autre. Un clic sur un lien ouvre son inspecteur pour changer son **type**, son nombre d'itérations, sa **condition d'arrêt**.
4. **Ranger** : le bouton « Ranger les agents en colonnes » dispose automatiquement le graphe dans l'ordre d'exécution.
5. **Lancer** : bouton *Lancer*, saisissez l'entrée. Le canevas s'anime (chronomètre par agent, statut) si *Supervision live* est activée.

## La barre d'actions

| Bouton | Effet |
|---|---|
| **Importer / Exporter** | Échanger des pipelines, skills, ou le *paquet* complet ([voir](export-import.md)) |
| **Modèles** | Démarrer depuis un pipeline type |
| **Analyser** | Conseils d'optimisation : jetons, vitesse, serveurs MCP |
| **Évaluer** | Jeux d'essais et notation du pipeline |
| **Modèle pour tous** | Mettre tous les agents sur le même fournisseur/modèle d'un coup |
| **Mode d'exécution** | Graphe fixe ou harnais autonome |
| **Déclencheur** | Lancer automatiquement (ex. nouveaux tickets Jira par JQL) |
| **Historique** | Versions du pipeline, retour en arrière |
| **Paramètres** | Paramètres d'entrée du pipeline, budget, options |

## Contrôles avant lancement

Avant chaque lancement, des **vérifications préalables** signalent : agent sans modèle, clé manquante, agent isolé, lien incohérent, boucle sans condition de sortie utile. Corrigez les erreurs (rouges) ; les avertissements (orange) n'empêchent pas le lancement.

## Agents : l'éditeur

- **Identité** : nom, rôle, prompt système.
- **Modèle** : fournisseur, modèle, température, itérations max.
- **Skills** : ceux que l'agent peut utiliser.
- **Comportement** : outils autorisés, MCP propres à l'agent, politique d'approbation.
- **Banc d'essai** : testez l'agent seul sur plusieurs jeux d'entrées et comparez des modèles côte à côte.
