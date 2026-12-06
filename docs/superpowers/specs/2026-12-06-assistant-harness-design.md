# Refonte de l'Assistant en « harnais » — conception

## Intention

L'Assistant sert à construire et modifier des agents, pipelines et skills en conversation. Aujourd'hui c'est une
seule conversation gardée dans le navigateur : le message part, un agent travaille en arrière-plan, la liste de ses
actions défile, et la réponse arrive d'un bloc à la fin. On ne peut ni suivre son texte en direct, ni lui parler
pendant qu'il travaille, ni valider ce qu'il modifie, ni revenir en arrière, ni reprendre une conversation ailleurs.

L'utilisateur veut qu'il se comporte comme Claude Code Desktop, OpenCode ou T3, et laisse les choix d'amélioration
au concepteur. La raison de fond : pouvoir **lui confier plus de travail en confiance**, seul comme en équipe.
Confiance = voir ce qu'il fait, pouvoir l'arrêter, contrôler ce qu'il change, annuler.

## Objectifs

1. **Sessions** : plusieurs conversations, titrées automatiquement, retrouvables, enregistrées côté serveur
   (donc les mêmes sur le poste et en équipe), propres à chaque membre.
2. **Texte en direct** : la réponse s'écrit au fil de l'eau (les fragments `Delta` existent déjà sur le bus).
3. **Actions lisibles** : chaque appel d'outil est une carte repliable (ce qu'il a lu, créé, modifié), avec résultat
   ou erreur ; un lien ouvre l'élément concerné dans le Studio.
4. **Reprise en main** : bouton Arrêter ; écrire pendant qu'il travaille met le message en file, envoyé à la fin
   du tour.
5. **Modes de permission** (choisis par session, visibles dans la barre d'état) :
   - « Demander » : toute modification (création, changement, suppression) attend un accord, avec avant/après.
   - « Accepter les modifications » : il agit seul (comportement actuel).
   - « Plan seulement » : il lit et propose, ne modifie rien.
   Défaut en équipe : « Demander » ; en local : « Accepter ».
6. **Points de retour** : sous chaque message de l'Assistant, « Annuler ces changements » remet agents, pipelines et
   liens modifiés dans l'état d'avant ce tour, et supprime ce qu'il a créé.
7. **Contexte à la demande** : `@agent`, `@pipeline`, `@base` joignent l'élément au message ; `/` ouvre des
   commandes (nouveau pipeline, expliquer, optimiser, auditer les coûts).
8. **Aperçu en direct** : panneau à droite montrant le pipeline en cours de construction, qui se met à jour au fil
   des actions.
9. **Barre d'état** : modèle, mode de permission, coût et jetons de la session, remplissage du contexte ; résumé
   automatique de l'historique quand il est plein.
10. **Partage en équipe** : une session peut être partagée en lecture ; un collègue la voit se dérouler et peut la
    reprendre à son compte (copie).

## Hors périmètre

- Exécuter du code ou des commandes sur la machine : l'Assistant reste l'agent de la plateforme (ses outils actuels).
- Pièces jointes et dictée : plus tard, une fois les sessions en place.
- Chat des bases de connaissance et exécution sur poste : chantiers séparés, à la suite.

## Anti-objectifs

- Une interface plus belle mais qui lui laisse modifier sans contrôle en équipe.
- Perdre l'historique actuel : la conversation gardée dans le navigateur est importée comme première session.
- Un second moteur d'agent : l'Assistant continue de tourner par le même orchestrateur (tâche, étapes, bus).

## Contraintes

- Droits d'équipe : lire une session = droit de lecture ; envoyer = `Edit` (déjà le cas) ; les actions de
  l'Assistant s'exécutent avec les droits du membre qui l'a lancé, jamais plus.
- Aucun secret dans les sessions : les arguments d'outil sont enregistrés comme aujourd'hui dans les étapes.
- Mode local inchangé dans son principe : mêmes écrans, sessions dans la base locale.
- Textes en français ; clippy `-D warnings`, `cargo test --workspace`, `tsc -b` propres.

## Approches envisagées

- **A. Habillage seul** : garder le fonctionnement actuel, ajouter dans l'interface sessions (navigateur), cartes
  d'actions et texte en direct. Rapide, mais sessions propres à chaque navigateur, aucun contrôle des
  modifications, pas d'annulation : insuffisant en équipe.
- **B. Sessions côté serveur + contrôle des modifications (retenue)** : sessions en base, porte d'accord et
  points de retour dans le moteur de l'Assistant, interface en harnais. Plus de travail, mais c'est ce qui rend la
  confiance possible ; et tout passe par les mécanismes existants (tâches, étapes, `Delta`, demandes d'accord
  humaines, historique de versions).
- **C. Brancher un harnais générique** (agent à usage général pour le code) : hors sujet ; l'Assistant n'a pas
  besoin de fichiers ni de shell, il a besoin de connaître la plateforme.

Choix : **B** (décision du concepteur, à la demande de l'utilisateur).

## Décisions du concepteur

- Une session = une suite de tours ; chaque tour = une tâche de l'orchestrateur (comme aujourd'hui), reliée à sa
  session. L'historique est reconstitué depuis la base, plus depuis le navigateur.
- La porte d'accord réutilise le mécanisme « demande d'accord humaine » existant ; l'interface y ajoute l'avant/après.
- Les points de retour s'appuient sur l'historique de versions existant des agents et pipelines (restaurer la
  version d'avant le tour ; supprimer les éléments créés pendant le tour). Un élément modifié par quelqu'un d'autre
  depuis n'est pas écrasé : le retour le signale et le saute.
- Livraison en trois lots, chacun utilisable seul :
  1. sessions, texte en direct, cartes d'actions, arrêt et file d'attente, import de l'ancien historique ;
  2. modes de permission, avant/après, points de retour ;
  3. `@` et `/`, aperçu en direct, barre d'état et résumé, partage de session.

## Laissé au réalisateur

Schéma exact des tables de sessions, forme des cartes d'actions par outil, format de l'avant/après, texte des
commandes `/`, règles de titre automatique, seuil du résumé automatique.

## Critères de réussite

Un membre lance une construction de pipeline, voit le texte et les cartes en direct, refuse une modification, en
accepte une autre, annule le tour entier, ferme le navigateur, retrouve la session sur un autre poste, et un
collègue voit les changements apparaître dans le Studio sans que rien n'ait été écrasé.
