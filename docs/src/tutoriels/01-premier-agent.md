# 1. Un premier agent

**Objectif** : créer un pipeline d'**un seul agent** qui résume un texte. **Durée** : 5 minutes. **Niveau** : débutant.

Un *agent* est un assistant IA à qui l'on donne un rôle et des consignes. Un *pipeline* est l'équipe d'agents qui traite une tâche. Le plus petit pipeline possible ne contient qu'un agent : c'est parfait pour comprendre les bases.

## Découvrir le Studio

Le **Studio** est l'écran de conception. À gauche, la liste des agents ; au centre, le canevas où l'on dessine l'équipe ; à droite, l'**inspecteur** qui montre l'élément sélectionné.

<div class="af-fig">

![Le Studio avec un pipeline de quatre agents](../images/studio.png)

*Le Studio. Vous y créez les agents, vous les reliez, puis vous cliquez sur « Lancer ».*
</div>

## Étapes

1. Ouvrez le **Studio** et créez un pipeline nommé `Résumeur` (bouton *+ Pipeline*).
2. Cliquez **Nouvel agent** (panneau de gauche). L'inspecteur s'ouvre à droite. Remplissez :
   - **Nom** : `Résumeur`
   - **Rôle** : `Synthèse de textes`
   - **Prompt système** (les consignes de l'agent) :
     ```text
     Tu résumes le texte fourni en 5 puces maximum, en français, sans rien inventer.
     Si le texte est trop court pour être résumé, dis-le.
     ```
   - **Fournisseur / modèle** : par exemple `Ollama` / `qwen2.5-coder` (gratuit, en local) ou `Gemini` / un modèle Flash.
3. Glissez l'agent sur le canevas.
4. Cliquez **Lancer**, donnez un titre à la tâche et collez un article comme entrée, puis **Exécuter**.
5. Observez l'exécution (un seul nœud) puis consultez la sortie dans le **Dashboard**.

<div class="af-fig">

![L'éditeur d'un agent](../images/agent-editeur.png)

*La fiche d'un agent : identité, modèle, compétences, connexions, outils et comportement. Seuls le nom, le rôle et le prompt sont indispensables.*
</div>

<div class="af-fig">

![La fenêtre Lancer](../images/studio-lancer.png)

*La fenêtre de lancement : un titre, l'entrée à traiter et, si vous le souhaitez, le mode « pas à pas ».*
</div>

## Ce que vous avez appris

- Un pipeline peut ne contenir qu'un agent.
- Le **prompt système** est le cœur d'un agent : il dit qui il est et comment répondre.
- Les **vérifications préalables** vous préviennent si le modèle ou la clé manque.
- Chaque exécution est enregistrée avec son coût et ses étapes.

<div class="af-box exo">

#### Exercice

<label><input type="checkbox" data-af="t1-a"> Changez le prompt pour obtenir un résumé en **3 phrases** au lieu de 5 puces, puis relancez.</label>
<label><input type="checkbox" data-af="t1-b"> Utilisez **Aperçu et essai** (dans l'éditeur) pour tester le prompt sans lancer tout le pipeline.</label>
<label><input type="checkbox" data-af="t1-c"> Ouvrez le **banc d'essai** de l'agent, ajoutez trois textes de longueurs différentes comme *jeu d'entrées* et comparez deux modèles.</label>

<details><summary>Un indice</summary>

Le bouton **Aperçu et essai** se trouve à droite du titre « Prompt système ». Il montre aussi ce que le modèle reçoit réellement.
</details>
</div>

<div class="af-done" data-tuto="t1"></div>

Suite : [2. Une chaîne d’agents](02-chaine.md).
