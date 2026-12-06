# Exemples prêts à l'emploi

Des idées de pipelines, du plus simple au plus riche. Pour chacun, vous pouvez demander à l'[Assistant](assistant.md) de le construire en collant la description.

## Simples

| Exemple | Agents | Relations |
|---|---|---|
| **Traducteur** | Traducteur | — |
| **Résumé + titres** | Résumeur → Titreur | Délégation |
| **Correcteur** | Correcteur | — |

## Intermédiaires

| Exemple | Description | Relations clés |
|---|---|---|
| **Support client** | Tri (`URGENT`/`NORMAL`) → agent urgent ou standard | Délégation conditionnelle |
| **Comité d'avis** | Cadreur → Juriste / Technique / Marketing → Synthèse | Parallèle |
| **Traitement de lots** | Extracteur d'éléments → Analyseur → Rapport | Map |
| **Article relu** | Rédacteur ↔ Relecteur | Revue (`APPROVED`) |

## Avancés

| Exemple | Description | Relations clés |
|---|---|---|
| **Code qui passe les tests** | Développeur ↔ Testeur | Boucle (`TESTS OK`) |
| **Décision d'architecture** | PO ↔ Architecte, puis Greffier | Dialogue (`ACCORD`) |
| **Traduction contrôlée** | Traducteur ↔ Vérificateur de glossaire, puis relecture finale | Boucle puis Revue |
| **Audit de dépôt** | Cartographe → (Sécurité, Qualité, Dépendances) → Rapport, avec approbation | Parallèle + Approbation |

## Complexes

| Exemple | Description |
|---|---|
| **Ticket → merge request** | Voir le [tutoriel 10](tutoriels/10-equipe-complexe.md) |
| **Veille et publication** | Collecteurs parallèles (web, flux, MCP) → Analyste → Rédacteur ↔ Relecteur → Traducteur → Approbation → Publication |
| **Migration de code** | Cartographe → Map (un module par exécution) → Développeur ↔ Testeur (Boucle) → Revue → Rapport de migration |

## Modèles de prompts

**Relecteur à mot-clé** :

```text
Tu relis le texte fourni. Réponds exactement APPROVED s'il est publiable.
Sinon, liste au plus 5 corrections concrètes, numérotées, sans réécrire le texte.
```

**Testeur à condition d'arrêt** :

```text
Exécute les tests. Si tout passe, réponds uniquement : TESTS OK
Sinon, renvoie l'erreur la plus utile (30 lignes max) sans commentaire.
```

**Débatteur** :

```text
Tu défends la position X. Réponds en 5 phrases maximum, propose un compromis si l'argument adverse est valable.
Si vous êtes d'accord, termine par : ACCORD
```
