# Suivi, budget et évaluation

## Pendant l'exécution

- **Canevas animé** : statut de chaque agent et **chronomètre** par nœud.
- **Flux en direct** : le texte généré s'affiche au fil de l'eau.
- **Suivi des agents** : liste des agents actifs et de leurs dernières actions.
- **Approbations humaines** : une relation *Approbation* ou une demande de l'agent apparaît dans le Dashboard ; vous pouvez valider, refuser, ou **modifier le texte** avant de continuer.

## Dashboard

Historique des tâches (statut, durée, coût), détail étape par étape, **reprise** d'une tâche échouée, annulation, statistiques journalières. Chaque pipeline a une carte d'**usage et de tendance** (nombre d'exécutions, coût moyen, évolution).

## Budget et quotas

Le **budget** (Paramètres) fixe un plafond de dépense et de jetons par période ; la **jauge** du Studio montre la consommation. Les quotas empêchent un pipeline qui boucle de dépenser sans limite. Pensez-y pour les relations de **boucle** et le **harnais** : réglez toujours un nombre de tours maximal.

## Évaluation

- **Évaluer** (pipeline) : jeux de cas avec critères ; note chaque exécution, compare des versions.
- **Banc d'essai** (agent) : plusieurs **jeux d'entrées**, plusieurs modèles côte à côte, pour choisir le meilleur rapport qualité/prix.
- **Historique des versions** : revenez à une version antérieure d'un pipeline.
