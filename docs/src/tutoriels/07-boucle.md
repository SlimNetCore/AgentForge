# 7. Boucler jusqu'à une condition

**Objectif** : un développeur écrit du code, un testeur le vérifie, on recommence **jusqu'à ce que les tests passent**. **Durée** : 15 minutes.

## Pourquoi pas une *revue* ?

Ici le critère est un **fait** (les tests passent), pas un avis. On veut un mot-clé de sortie personnalisé, et en cas d'échec persistant on préfère garder la meilleure tentative plutôt que tout faire échouer : c'est la relation **Boucle jusqu'à condition**.

## Agents

**Développeur** :

```text
Tu écris une fonction Python correspondant à la demande, avec ses tests pytest, dans un seul bloc de code.
Si tu reçois le résultat d'une exécution de tests, corrige le code en conséquence et renvoie le code complet.
```

**Testeur** (avec l'outil d'exécution de commandes de l'espace de travail activé) :

```text
Tu reçois du code et ses tests. Écris-les dans l'espace de travail, lance pytest.
Si tous les tests passent, réponds exactement : TESTS OK
Sinon, renvoie la sortie d'erreur utile (pas plus de 40 lignes).
```

## Lien

**Développeur → Testeur**, type **Boucle jusqu'à condition**, *Itérations max.* `5`, *Condition d'arrêt* `TESTS OK`.

## Déroulé

```text
Dev  → code v1
Test → 2 tests échouent (erreur…)
Dev  → code v2 (corrigé avec le retour)
Test → TESTS OK        ← arrêt
```

Si la limite de 5 est atteinte sans `TESTS OK`, le pipeline **continue avec le dernier code** (sans échec) ; ajoutez ensuite un agent qui signale le résultat incomplet, ou une *Approbation* humaine.

## Variante : boucle de rédaction

Même schéma pour « traducteur ↔ vérificateur de glossaire » (arrêt : `GLOSSAIRE OK`), « générateur de SQL ↔ exécution sur base de test » (arrêt : `REQUETE OK`), etc.

<div class="af-box exo">

#### Exercice

<label><input type="checkbox" data-af="t7-a"> Réalisez une boucle « Rédacteur de JSON ↔ Vérificateur » avec la condition d'arrêt `JSON VALIDE`.</label>
<label><input type="checkbox" data-af="t7-b"> Comparez avec une **Revue** : quelle différence en cas de dépassement de la limite de tours ?</label>
</div>

<div class="af-done" data-tuto="t7"></div>

Suite : [8. Un dialogue entre deux agents](08-dialogue.md).
