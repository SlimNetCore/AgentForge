# 2. Une chaîne de deux agents

**Objectif** : enchaîner deux agents (*délégation*) puis ajouter une branche conditionnelle et du parallélisme. **Durée** : 15 minutes.

## A. Délégation simple : « Analyste → Rédacteur »

1. Créez l'agent **Analyste** : *« Tu extrais d'un texte les faits clés, sous forme de liste numérotée. »*
2. Créez l'agent **Rédacteur** : *« À partir d'une liste de faits, tu rédiges un court paragraphe fluide. »*
3. Tirez un lien **Analyste → Rédacteur** : le type par défaut est *Délégation*.
4. Lancez avec un texte : la sortie de l'Analyste devient l'entrée du Rédacteur.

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
