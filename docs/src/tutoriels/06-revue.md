# 6. Rédaction avec relecture en boucle

**Objectif** : un rédacteur écrit, un relecteur critique, le rédacteur corrige, jusqu'à approbation. **Durée** : 10 minutes.

## Agents

**Rédacteur** (modèle créatif) :

```text
Tu rédiges un article clair et structuré sur le sujet demandé.
Quand tu reçois des remarques d'un relecteur, tu les appliques toutes et tu renvoies l'article complet corrigé.
```

**Relecteur** (idéalement un autre modèle) :

```text
Tu relis l'article : exactitude, clarté, structure, orthographe.
Si l'article est prêt à publier, réponds exactement : APPROVED
Sinon, liste précisément les corrections à faire (numérotées).
```

## Lien

Tirez **Rédacteur → Relecteur**, puis dans l'inspecteur choisissez le type **Revue** et **Itérations max. = 4**.

## Exécution

Lancez avec « Les avantages du télétravail ». Dans le suivi, vous voyez des tours successifs : version 1 → remarques → version 2 → … → `APPROVED`. La sortie du pipeline est la **dernière version approuvée**.

## Points d'attention

- Si le relecteur n'approuve jamais, la limite de 4 tours **fait échouer** l'étape : c'est voulu pour la *revue* (la qualité n'est pas garantie). Pour garder le dernier résultat quoi qu'il arrive, utilisez une **boucle** (tutoriel suivant).
- Un relecteur trop sévère boucle sans fin : demandez-lui de ne signaler que les **vrais défauts**.

<div class="af-box exo">

#### Exercice

<label><input type="checkbox" data-af="t6-a"> Réalisez la paire Rédacteur ↔ Relecteur et réglez la limite à **2 tours** : que se passe-t-il si le relecteur reste exigeant ?</label>
<label><input type="checkbox" data-af="t6-b"> Changez le critère du relecteur (« refuse tout texte de plus de 120 mots ») et observez les corrections.</label>
</div>

<div class="af-done" data-tuto="t6"></div>

Suite : [7. Boucler jusqu'à une condition](07-boucle.md).
