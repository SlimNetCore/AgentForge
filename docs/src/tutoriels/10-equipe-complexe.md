# 10. Une équipe complète sur une tâche complexe

**Niveau** : avancé. **Durée** : 30 minutes. Ce tutoriel réutilise tout ce que vous avez vu : [enchaînements](02-chaine.md), [connexions](03-connexions.md), [mémoire](04-memoire.md), [skills](05-skills.md), [revue](06-revue.md), [boucle](07-boucle.md) et [dialogue](08-dialogue.md).

**Objectif** : combiner tout ce qui précède pour traiter une tâche de bout en bout : **« À partir d'un ticket de fonctionnalité, produire le code testé, relu et documenté, prêt pour une merge request. »**

## Vue d'ensemble

```text
                       ┌────────────── Parallèle ──────────────┐
 Ticket ─► Product  ─►│ Architecte   Sécurité   Expérience UX │─► Planificateur
           Owner      └───────────────────────────────────────┘        │
                                                                       ▼ Map (1 tâche / sous-tâche)
                                                                 ┌───────────┐
                                                                 │ Développeur│◄── Boucle « TESTS OK » ──► Testeur
                                                                 └─────┬─────┘
                                                                       ▼
                                                  Relecteur ◄── Revue (APPROVED, 3 tours) ── Développeur senior
                                                                       │
                                                                       ▼
                                                       Documentaliste ─► Approbation humaine ─► Livraison
```

## Les agents

| Agent | Rôle | Modèle conseillé |
|---|---|---|
| **Product Owner** | Clarifie le ticket, critères d'acceptation | grand modèle |
| **Architecte / Sécurité / UX** | Trois avis **en parallèle** sur la conception | modèles variés |
| **Planificateur** | Découpe en sous-tâches, **une par ligne** | grand modèle |
| **Développeur** | Implémente une sous-tâche | modèle de code |
| **Testeur** | Écrit/lance les tests, répond `TESTS OK` ou l'erreur | petit modèle + outil de commande |
| **Développeur senior** | Assemble les résultats des sous-tâches | grand modèle |
| **Relecteur** | Revue de code, répond `APPROVED` ou des corrections | autre fournisseur que le dev |
| **Documentaliste** | README, changelog | petit modèle |

## Les liens

| De → Vers | Type | Réglage |
|---|---|---|
| Product Owner → Architecte, Sécurité, UX | **Parallèle** | — |
| (les trois) → Planificateur | Délégation | — |
| Planificateur → Développeur | **Map** | une exécution par sous-tâche |
| Développeur ↔ Testeur | **Boucle jusqu'à condition** | max 5, arrêt `TESTS OK` |
| Développeur → Développeur senior | Délégation | réunit les résultats |
| Développeur senior → Relecteur | **Revue** | max 3 |
| Architecte ↔ Sécurité | **Dialogue** (optionnel) | max 4, arrêt `ACCORD` : concilient avant le planning |
| Relecteur → Documentaliste | Délégation | — |
| Documentaliste → Livraison | **Approbation** | validation humaine avant publication |

## Ce qui rend l'équipe efficace

| Ingrédient | Application ici |
|---|---|
| **Connexions** ([3](03-connexions.md)) | Le Développeur a le *dossier du projet* (modifiable) ; l'Architecte le *dépôt en lecture seule* ; le Testeur seul peut lancer des commandes |
| **Mémoire** ([4](04-memoire.md)) | Mémoire partagée : « la branche principale est protégée, tout passe par une MR », « les tests d'intégration exigent Docker » |
| **Skills** ([5](05-skills.md)) | Développeur : `conventions_code` + `ecriture_tests` ; Relecteur : `revue_securite` + `checklist_relecture` ; Documentaliste : `style_maison` |
| **Approbation** | Personne ne publie sans un feu vert humain |

<div class="af-fig">

![Le Studio avec un pipeline d'équipe](../images/studio.png)

*Le pipeline « Jira → MR » de la démonstration : Product Owner, Développeur, Reviewer et QA reliés par délégation, revue et parallèle.*
</div>

## Mise en route

**Option 1 — avec l'Assistant** : collez la description ci-dessus (tableaux compris) et demandez : *« Construis ce pipeline, avec les liens et réglages indiqués. »*

**Option 2 — à la main** : créez les agents (modèles du tableau), tracez les liens, réglez chaque type dans l'inspecteur.

## Avant de lancer

1. Activez l'**espace de travail** (dossier du projet) et l'outil de commande pour **Testeur** uniquement.
2. Fixez un **budget** : une exécution complète appelle beaucoup de modèles (parallèle × map × boucles).
3. Cliquez **Analyser** : estimation des jetons et conseils (modèles plus petits pour Documentaliste et Testeur, MCP inutiles).
4. Lancez d'abord sur un **ticket simple** pour valider la chaîne.

## L'approbation humaine, pas à pas

Quand l'exécution atteint le lien **Approbation**, elle se **met en pause** et une demande apparaît dans **Validations** (pastille orange dans le menu) et dans le Dashboard.

<div class="af-fig">

![Validations en attente](../images/validations.png)

*Quatre sortes de demandes : accord avant une action sensible, validation de la sortie d'un agent, question posée par un agent, skill appris à valider.*
</div>

- **Approuver** laisse la suite démarrer ; vous pouvez d'abord modifier le résumé.
- **Refuser** arrête la branche, avec la raison que vous donnez.
- Pour limiter les risques, réglez aussi les **Garde-fous** du pipeline : outils interdits, accords obligatoires, masquage des secrets, journal d'audit.

<div class="af-fig">

![Les garde-fous d'un pipeline](../images/studio-garde-fous.png)

*Les garde-fous s'appliquent à toute l'équipe, quels que soient les prompts.*
</div>

## Pendant et après

- Suivez le canevas : les chronomètres montrent où le temps passe (souvent la boucle Développeur ↔ Testeur).
- À l'**Approbation**, relisez le résumé, modifiez-le si besoin, validez.
- Dans le **Dashboard**, comparez coût et durée avec les précédentes exécutions ; utilisez **Évaluer** avec 5–10 tickets types pour mesurer l'effet d'un changement de modèle.
- Satisfait ? **Exportez le paquet** pour le partager ou le sauvegarder.

## Variantes

- **Version autonome** : mettez le pipeline en **harnais** et laissez l'orchestrateur décider des appels ; gardez les boucles comme « outils » de qualité.
- **Déclencheur Jira** : branchez un déclencheur JQL pour que chaque ticket « À faire » lance le pipeline.
- **Économique** : modèles locaux (Ollama) pour Testeur/Documentaliste, grands modèles seulement pour Product Owner, Architecte et Relecteur.

<div class="af-box exo">

#### Exercice

<label><input type="checkbox" data-af="t10-a"> Construisez la version **réduite** : Product Owner → Développeur ↔ Testeur (boucle) → Relecteur (revue) → Approbation.</label>
<label><input type="checkbox" data-af="t10-b"> Ajoutez une mémoire partagée de trois règles de votre projet, puis un skill pour le Relecteur.</label>
<label><input type="checkbox" data-af="t10-c"> Lancez sur un ticket simple, approuvez à la validation, puis comparez coût et durée dans le <strong>Dashboard</strong>.</label>
<label><input type="checkbox" data-af="t10-d"> Cliquez <strong>Analyser</strong> et appliquez une économie proposée (modèle plus petit pour le Testeur).</label>

<details><summary>Mon équipe boucle trop longtemps</summary>

Réduisez la limite de tours des liens de boucle (3 à 5), fixez un **budget** sur le pipeline et vérifiez que le prompt du Testeur demande bien de répondre exactement `TESTS OK` quand tout passe.
</details>
</div>

<div class="af-done" data-tuto="t10"></div>

Bravo, vous maîtrisez l'essentiel. Pour aller plus loin : [Exemples prêts à l'emploi](../exemples.md), [Le mode harnais autonome](../harness.md), [L'espace d'équipe](../equipe.md).
