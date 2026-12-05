# 7. Une équipe complète sur une tâche complexe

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

## Mise en route

**Option 1 — avec l'Assistant** : collez la description ci-dessus (tableaux compris) et demandez : *« Construis ce pipeline, avec les liens et réglages indiqués. »*

**Option 2 — à la main** : créez les agents (modèles du tableau), tracez les liens, réglez chaque type dans l'inspecteur.

## Avant de lancer

1. Activez l'**espace de travail** (dossier du projet) et l'outil de commande pour **Testeur** uniquement.
2. Fixez un **budget** : une exécution complète appelle beaucoup de modèles (parallèle × map × boucles).
3. Cliquez **Analyser** : estimation des jetons et conseils (modèles plus petits pour Documentaliste et Testeur, MCP inutiles).
4. Lancez d'abord sur un **ticket simple** pour valider la chaîne.

## Pendant et après

- Suivez le canevas : les chronomètres montrent où le temps passe (souvent la boucle Développeur ↔ Testeur).
- À l'**Approbation**, relisez le résumé, modifiez-le si besoin, validez.
- Dans le **Dashboard**, comparez coût et durée avec les précédentes exécutions ; utilisez **Évaluer** avec 5–10 tickets types pour mesurer l'effet d'un changement de modèle.
- Satisfait ? **Exportez le paquet** pour le partager ou le sauvegarder.

## Variantes

- **Version autonome** : mettez le pipeline en **harnais** et laissez l'orchestrateur décider des appels ; gardez les boucles comme « outils » de qualité.
- **Déclencheur Jira** : branchez un déclencheur JQL pour que chaque ticket « À faire » lance le pipeline.
- **Économique** : modèles locaux (Ollama) pour Testeur/Documentaliste, grands modèles seulement pour Product Owner, Architecte et Relecteur.
