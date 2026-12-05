# 1. Un premier agent

**Objectif** : créer un pipeline d'un seul agent qui résume un texte. **Durée** : 5 minutes.

## Étapes

1. Ouvrez le **Studio** et créez un pipeline nommé `Résumeur` (bouton *Pipeline* → nouveau).
2. Cliquez *Nouvel agent* et remplissez :
   - **Nom** : `Résumeur`
   - **Rôle** : `Synthèse de textes`
   - **Prompt système** :
     ```text
     Tu résumes le texte fourni en 5 puces maximum, en français, sans rien inventer.
     Si le texte est trop court pour être résumé, dis-le.
     ```
   - **Fournisseur / modèle** : par exemple `ollama` / `qwen2.5-coder` (gratuit) ou `gemini` / un modèle Flash.
3. Placez l'agent sur le canevas.
4. Cliquez **Lancer** et collez un article comme entrée.
5. Observez l'exécution (un seul nœud) puis consultez la sortie dans le **Dashboard**.

## Ce que vous avez appris

- Un pipeline peut ne contenir qu'un agent.
- Les **vérifications préalables** vous préviennent si le modèle ou la clé manque.
- Chaque exécution est enregistrée avec son coût et ses étapes.

## Pour aller plus loin

Ouvrez le **banc d'essai** de l'agent, ajoutez trois textes de longueurs différentes comme *jeu d'entrées*, et comparez deux modèles.
