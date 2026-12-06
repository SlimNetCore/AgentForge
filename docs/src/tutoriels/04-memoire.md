# 4. La mémoire : retenir d'une exécution à l'autre

**Objectif** : faire retenir à un agent des faits durables (« notes de mémoire »), puis partager des faits entre tous les agents d'un pipeline. **Durée** : 10 minutes. **Niveau** : intermédiaire.

Sans mémoire, chaque exécution repart de zéro. Avec la mémoire, un agent **se souvient** de ce qu'il a appris : les conventions de votre équipe, un piège rencontré, une préférence. Il n'a plus besoin qu'on le lui répète.

## Deux mémoires

| Mémoire | Qui la lit ? | Où la gérer ? |
|---|---|---|
| **Mémoire de l'agent** | Cet agent uniquement | Fiche de l'agent, section *Mémoire* |
| **Mémoire partagée du pipeline** | Tous les agents du pipeline | Bouton **Mémoire** de la barre du Studio |

Dans les deux cas, les **40 notes les plus récentes** sont rappelées à l'agent au début de chaque exécution.

## La mémoire d'un agent

<div class="af-fig">

![La mémoire d'un agent](../images/agent-memoire.png)

*Chaque note est une phrase courte, modifiable. La corbeille la fait oublier.*
</div>

Il y a deux façons d'y ajouter des notes :

1. **Vous-même** : écrivez un fait dans « Ajouter un fait à retenir… » puis **Ajouter**.
2. **L'agent lui-même** : quand il apprend un fait durable pendant une exécution, il l'enregistre avec son outil `remember`. La note apparaît dans le panneau sans recharger la page.

> **Bonne note** : *« Les tickets du projet PAY sont toujours prioritaires. »* — un fait, court, vrai longtemps.
> **Mauvaise note** : *« Aujourd'hui il pleut »* (éphémère) ou *« Voici tout le contrat… »* (trop long : utilisez plutôt une [base de connaissance](03-connexions.md)).

## La mémoire partagée du pipeline

Le bouton **Mémoire** de la barre du Studio ouvre les notes communes à *tous* les agents du pipeline. Un agent en écrit une avec l'outil `share_memory`. Chaque note indique **qui** l'a écrite et **quand**.

<div class="af-fig">

![La mémoire partagée d'un pipeline](../images/memoire-pipeline.png)

*Ici, trois notes : une écrite par vous, deux par des agents pendant une exécution. On peut filtrer, corriger ou tout effacer.*
</div>

> **Attention** — Une note erronée serait répétée à **chaque** exécution. Relisez la mémoire de temps en temps et corrigez ce qui est faux. La mémoire ne part pas dans les exports partagés d'un espace d'équipe : chacun garde la sienne.

## Mise en pratique

1. Prenez l'agent **Résumeur** du tutoriel 1.
2. Dans sa mémoire, ajoutez : `Nos lecteurs sont des élèves de collège : phrases courtes, pas de jargon.`
3. Lancez-le sur un texte technique : le résumé tient compte de la consigne, sans que vous ayez modifié le prompt.
4. Retirez la note et relancez : comparez.

## Mémoire, skill ou connaissance ?

| Je veux… | J'utilise… |
|---|---|
| Un fait court, que l'agent doit toujours savoir | **Mémoire** |
| Une méthode (« comment faire X »), réutilisable par plusieurs agents | **Skill** ([tutoriel 5](05-skills.md)) |
| Tout un document de référence à consulter | **Base de connaissance** ([tutoriel 3](03-connexions.md)) |

<div class="af-box exo">

#### Exercice

<label><input type="checkbox" data-af="t4-a"> Ajoutez une note à la mémoire d'un agent et vérifiez son effet sur la sortie.</label>
<label><input type="checkbox" data-af="t4-b"> Ouvrez la <strong>Mémoire partagée</strong> du pipeline et ajoutez une règle valable pour toute l'équipe (par exemple « Toujours répondre en français »).</label>
<label><input type="checkbox" data-af="t4-c"> Après une exécution, regardez si un agent a ajouté une note de lui-même ; corrigez-la si elle est imprécise.</label>

<details><summary>Pourquoi mon agent n'ajoute-t-il rien tout seul ?</summary>

Il n'enregistre une note que s'il juge avoir appris un fait *durable*. Pour l'y encourager, ajoutez dans son prompt : « Si tu apprends une règle ou une préférence qui vaudra pour les prochaines fois, retiens-la. »
</details>
</div>

<div class="af-done" data-tuto="t4"></div>

Suite : [5. Plusieurs skills](05-skills.md).
