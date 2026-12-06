# 3. Donner accès à vos données : les connexions

**Objectif** : permettre à un agent de lire vos fichiers, de travailler dans un dossier, de consulter un dépôt GitHub ou d'interroger vos documents. **Durée** : 15 minutes. **Niveau** : débutant.

Par défaut, un agent ne connaît que le texte que vous lui donnez. Une **connexion** est une porte ouverte, et **limitée**, vers un lieu où se trouvent vos données. Vous décidez quel agent a le droit d'ouvrir quelle porte.

## Les types de connexion

| Connexion | Ce que l'agent peut faire |
|---|---|
| **Dossier local** | Lire et écrire des fichiers dans ce dossier, et seulement celui-là |
| **Fichier (lecture seule)** | Lire un document précis (cahier des charges, tableur…) |
| **Dépôt GitHub / projet GitLab** | Lire des fichiers, consulter et ouvrir des *pull requests* |
| **Jira** | Lire et mettre à jour des tickets |
| **Serveur MCP** | Utiliser des outils externes (agenda, base de données…) via le [Model Context Protocol](../skills-knowledge.md#connecteurs) |
| **Base de connaissance** | Rechercher dans des documents que vous avez indexés ([voir](../skills-knowledge.md#connaissance-rag)) |

## Étape 1 : déclarer la connexion (une fois pour toutes)

1. Ouvrez **Connecteurs & Paramètres**.
2. Dans la carte **Connexions des agents**, ajoutez par exemple un *Dossier local* `Brouillons` pointant vers un dossier de votre disque. Pour GitHub ou Jira, collez un jeton d'accès : il est rangé dans le trousseau du système, jamais dans la base ni dans les exports.
3. Utilisez le bouton **Tester la connexion** avant d'enregistrer.

<div class="af-fig">

![Connecteurs et paramètres](../images/parametres.png)

*L'écran des paramètres : clés des modèles, connexions, serveurs MCP, budget, sauvegardes.*
</div>

## Étape 2 : l'attribuer à un agent

1. Dans le **Studio**, cliquez l'agent concerné.
2. Descendez à **Connexions de l'agent** et cochez la ou les connexions utiles.

<div class="af-fig">

![Connexions d'un agent](../images/agent-connexions.png)

*Cochez uniquement ce dont l'agent a besoin. Sans case cochée, il utilise les connecteurs globaux.*
</div>

> **Règle d'or** — Donnez à chaque agent **le minimum** : moins d'outils, c'est moins de jetons dépensés et moins de risques. Un agent qui rédige n'a pas besoin d'écrire dans votre dépôt.

## Étape 3 : une base de connaissance

Pour que vos agents répondent d'après *vos* documents (règlements, procédures, documentation) :

1. Ouvrez **Connaissance & Chat**, créez une base et indexez un dossier : les documents sont découpés et indexés localement.
2. Dans la fiche de l'agent, cochez la base sous **Bases de connaissance de l'agent**.
3. Dans le prompt, demandez : *« Réponds uniquement à partir de la base de connaissance et cite tes sources. »*

<div class="af-fig">

![Connaissance et chat](../images/connaissance.png)

*Interrogez vos documents directement : chaque réponse cite ses sources.*
</div>

## Mise en pratique : un agent « Analyste de cahier des charges »

1. Déclarez une connexion **Fichier** vers un cahier des charges (PDF, texte…).
2. Créez l'agent **Analyste** avec ce prompt :
   ```text
   Tu lis le cahier des charges auquel tu as accès.
   Tu listes les exigences, une par ligne, en les classant :
   OBLIGATOIRE / SOUHAITABLE. Ne reformule pas, cite le document.
   ```
3. Cochez la connexion sur l'agent, puis lancez avec l'entrée « Liste les exigences ».

<div class="af-box astuce">

#### À savoir

- Le dossier de travail est **confiné** : l'agent ne peut pas sortir du dossier choisi.
- Vous pouvez demander une **confirmation** avant chaque action sensible (écrire un fichier, publier) : réglage *Actions à faire confirmer* dans la fiche de l'agent.
- Les [Garde-fous](../studio.md) du pipeline permettent aussi d'interdire certains outils pour toute l'équipe.
</div>

<div class="af-box exo">

#### Exercice

<label><input type="checkbox" data-af="t3-a"> Créez un *Dossier local* et attribuez-le à un seul agent.</label>
<label><input type="checkbox" data-af="t3-b"> Demandez à cet agent d'écrire un fichier `compte-rendu.md` dans le dossier, puis vérifiez qu'il apparaît sur votre disque.</label>
<label><input type="checkbox" data-af="t3-c"> Dans les <strong>Garde-fous</strong>, interdisez l'écriture de fichiers à un autre agent et constatez le refus.</label>

<details><summary>Que se passe-t-il si je coche deux dossiers modifiables ?</summary>

Un seul dossier de travail est pris en compte : le premier coché. La fiche de l'agent l'indique en orange.
</details>
</div>

<div class="af-done" data-tuto="t3"></div>

Suite : [4. La mémoire](04-memoire.md).
