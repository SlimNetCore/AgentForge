# 2. Enchaîner des agents

**Objectif** : enchaîner deux agents (*délégation*) puis ajouter une branche conditionnelle, du parallélisme et le traitement d'une liste. **Durée** : 15 minutes. **Niveau** : débutant.

Une *relation* est une flèche entre deux agents. Son **type** dit comment ils collaborent. Ici, vous découvrez les quatre relations de « flux » ([toutes les relations](../relations.md)).

## A. Délégation simple : « Analyste → Rédacteur »

1. Créez l'agent **Analyste** : *« Tu extrais d'un texte les faits clés, sous forme de liste numérotée. »*
2. Créez l'agent **Rédacteur** : *« À partir d'une liste de faits, tu rédiges un court paragraphe fluide. »*
3. Tirez un lien **Analyste → Rédacteur** : le type par défaut est *Délégation*.
4. Lancez avec un texte : la sortie de l'Analyste devient l'entrée du Rédacteur.

<div class="af-fig">

![L'inspecteur d'un lien](../images/lien-delegation.png)

*Cliquez un lien pour ouvrir son inspecteur et changer son type.*
</div>

> **Astuce** — Dans le prompt du Rédacteur, la variable `{{sortie}}` désigne ce que l'Analyste a produit. Tapez `{{` dans le champ pour voir toutes les variables.

## B. Parallèle : plusieurs avis en même temps

1. Ajoutez **Juriste**, **Technique** et **Marketing**, trois agents qui commentent la même proposition.
2. Reliez un agent **Cadreur** à chacun avec le type **Parallèle**.
3. Reliez les trois à un agent **Synthèse** (délégation).

Les trois agents s'exécutent **simultanément** ; Synthèse reçoit les trois avis réunis.

## C. Aiguillage par condition

1. Un agent **Tri** répond par `URGENT` ou `NORMAL` à la première ligne.
2. Reliez **Tri → Traitement rapide** avec la condition `contains:URGENT`, et **Tri → File standard** avec `contains:NORMAL`.

Seule la branche dont la condition est vraie s'exécute.

## D. Traiter une liste avec *Map*

1. **Extracteur** produit une liste (un élément par ligne) d'adresses, de tickets…
2. Lien **Map** vers **Analyseur** : l'Analyseur s'exécute **une fois par élément**, en parallèle.
3. Lien vers **Rapport** : réunit tous les résultats.

## À retenir

Les liens de flux ne peuvent pas former de cycle. Pour « revenir en arrière », utilisez les relations de boucle (tutoriels suivants).

<div class="af-box exo">

#### Exercice

<label><input type="checkbox" data-af="t2-a"> Réalisez la chaîne **Analyste → Rédacteur** (partie A) et lancez-la sur un article de presse.</label>
<label><input type="checkbox" data-af="t2-b"> Ajoutez le « comité d'avis » (partie B) : trois agents en parallèle puis une synthèse.</label>
<label><input type="checkbox" data-af="t2-c"> Cliquez le bouton **Disposer** : les agents se rangent en colonnes, dans l'ordre d'exécution.</label>
<label><input type="checkbox" data-af="t2-d"> Utilisez la page « [Quel type de lien ?](../parcours.md#quel-type-de-lien-choisir-) » pour choisir le bon lien dans trois situations de votre quotidien.</label>
</div>

<div class="af-done" data-tuto="t2"></div>

Suite : [3. Donner accès à vos données](03-connexions.md).
