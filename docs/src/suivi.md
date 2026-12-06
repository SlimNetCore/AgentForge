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

## Observabilité (OpenTelemetry)

Paramètres → *Observabilité* : AgentForge peut envoyer chaque exécution terminée à votre outil de supervision (Jaeger, Grafana Tempo, Honeycomb, Datadog, Langfuse…) au format **OTLP sur HTTP**.

- **Une trace par exécution** ; un span par passage d'agent (ou de nœud) et un span par appel d'outil, avec durées et erreurs.
- **Attributs** : nom et version du pipeline, modèle et fournisseur (`gen_ai.request.model`, `gen_ai.provider.name`), jetons (`gen_ai.usage.input_tokens`, `gen_ai.usage.output_tokens`) et coût (`agentforge.cost_usd`).
- **Contenu** : par défaut, aucune consigne ni résultat ne quitte la machine. L'option « Joindre le contenu » les ajoute aux spans (tronqués à 4 000 caractères).
- **Authentification** : les en-têtes exigés par le collecteur sont gardés dans le trousseau du système.
- Le bouton « Envoyer une trace d'essai » vérifie l'adresse et les en-têtes ; le résultat du dernier envoi est affiché.

En mode serveur, sans réglage enregistré, les variables standard `OTEL_EXPORTER_OTLP_ENDPOINT`, `OTEL_EXPORTER_OTLP_HEADERS` et `OTEL_SERVICE_NAME` sont utilisées.

## Vue en cascade

Dans le détail d'une exécution, l'onglet **Cascade** la présente comme une trace distribuée :

- **Une ligne par passage d'agent**, dans l'ordre de démarrage. Chaque barre est découpée entre le **modèle**, les **outils** et l'**attente d'une personne**.
- **Qui a attendu qui** : un trait pointillé relie un passage à celui dont il attendait la fin ; deux barres qui se chevauchent ont tourné en parallèle.
- **Où part le temps** et **où part l'argent** : deux barres de synthèse, par nature de travail et par agent (en jetons si aucun tarif n'est configuré).
- Dépliez une ligne pour voir chaque appel d'outil et sa durée ; cliquez le nom pour ouvrir le détail du passage.

## Couleurs d'état

Une couleur a la même signification sur le canevas, dans la console d'un agent, dans le suivi et sur le tableau de bord :

| Couleur | Signification | Exemples |
|---|---|---|
| **Bleu** | en cours | nœud qui travaille, exécution « En cours », texte en train de s'écrire |
| **Vert** | réussi | nœud terminé, exécution « Réussie », test réussi |
| **Rouge** | erreur | nœud en échec, étape en erreur, exécution « Échec » |
| **Ambre** | vous êtes attendu, ou attention | validation, question, point d'arrêt, pause, avertissement, durée dépassée |
| **Gris** | en attente ou annulé | exécution pas encore démarrée, exécution annulée |

L'état d'une exécution porte toujours une icône et un libellé en plus de la couleur. Les teintes s'adaptent au thème clair et au thème sombre.

## Largeur de la liste des exécutions

La liste de gauche se redimensionne : faites glisser le trait qui la sépare du détail (ou placez-y le focus et utilisez les flèches gauche et droite). Un double-clic rétablit la largeur d'origine. Sur un panneau étroit, le titre passe sur deux lignes et l'état passe sous le nom du pipeline, sans défilement horizontal.
