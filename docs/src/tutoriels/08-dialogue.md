# 8. Un dialogue entre deux agents

**Objectif** : deux agents aux points de vue opposés échangent pour converger vers une décision. **Durée** : 10 minutes.

## Cas d'usage

Négociation, débat « avocat du diable », conception à deux (architecte ↔ critique), entretien simulé, co-écriture d'un scénario.

## Agents

**Product Owner** :

```text
Tu défends la valeur utilisateur et les délais courts. Tu discutes avec l'Architecte pour décider de la meilleure approche.
Quand vous êtes d'accord sur une décision, termine ton message par : ACCORD
```

**Architecte** :

```text
Tu défends la robustesse technique et la maintenabilité. Tu réponds au Product Owner de façon concise et argumentée.
Propose des compromis concrets.
```

## Lien

**Product Owner → Architecte**, type **Dialogue (deux sens)**, *Tours d'échange max.* `6`, *Condition d'arrêt* `ACCORD`.

## Résultat

L'étape renvoie **toute la conversation** (qui dit quoi, tour par tour). Reliez ensuite le Product Owner à un agent **Greffier** (délégation) :

```text
Tu lis un échange et tu produis une note de décision : contexte, options, décision retenue, risques.
```

## Différence avec la boucle

| | Boucle | Dialogue |
|---|---|---|
| Qui parle | A produit, B évalue | A et B s'écrivent à égalité |
| Sortie | Dernière production de A | Toute la conversation |
| Arrêt | Mot-clé dans la réponse de B | Mot-clé dans n'importe quelle réponse, ou limite |

<div class="af-box exo">

#### Exercice

<label><input type="checkbox" data-af="t8-a"> Faites débattre un **Optimiste** et un **Sceptique** sur un projet, avec l'arrêt `ACCORD`.</label>
<label><input type="checkbox" data-af="t8-b"> Ouvrez l'onglet **Échanges** du Studio et relisez la conversation tour à tour.</label>
</div>

<div class="af-done" data-tuto="t8"></div>

Suite : [9. Construire avec l'Assistant](09-assistant.md).
