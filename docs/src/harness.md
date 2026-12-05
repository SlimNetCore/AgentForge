# Le mode harnais autonome

En **graphe fixe**, l'ordre d'exécution est celui que vous dessinez. En **harnais autonome**, un *orchestrateur* (un agent virtuel) lit la description de l'équipe et **décide lui-même** qui appeler, dans quel ordre, avec quelles consignes, et quand s'arrêter.

## Quand l'utiliser

- La tâche est **ouverte** : on ne sait pas à l'avance combien d'étapes il faudra.
- Le chemin dépend des résultats intermédiaires (diagnostic → choix de l'expert).
- Vous voulez qu'un agent se comporte comme un chef de projet.

Préférez le graphe fixe quand le processus est connu : il est **prévisible, moins cher et reproductible**.

## Comment ça marche

1. Les relations du pipeline sont présentées à l'orchestrateur comme un **organigramme** (« A peut déléguer à B », « B relit le travail de A en boucle », « A et B peuvent dialoguer »…).
2. L'orchestrateur dispose d'outils : appeler un agent, lire/écrire des fichiers de l'espace de travail, chercher sur le web, demander une validation humaine, terminer.
3. Il itère jusqu'à pouvoir fournir la réponse finale, ou jusqu'à sa limite d'itérations.

## L'activer

Bouton **Mode d'exécution** dans le Studio → *Harnais autonome*. Choisissez le fournisseur et le modèle de l'orchestrateur (un modèle capable de bien utiliser des outils). Les agents gardent chacun leur propre modèle.

## Bonnes pratiques

- Donnez à chaque agent un **rôle clair en une phrase** : c'est ce que lit l'orchestrateur pour choisir.
- Mettez un **nombre d'itérations raisonnable** et surveillez le budget.
- Utilisez le mode **Approbation** pour les actions sensibles.
