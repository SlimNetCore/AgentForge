# 6. Construire avec l'Assistant

**Objectif** : obtenir un pipeline complet en le décrivant, sans rien dessiner. **Durée** : 5 minutes.

## Étapes

1. Ouvrez **Assistant**. Choisissez un fournisseur et un modèle fiables pour l'usage d'outils.
2. Envoyez :

   > Crée un pipeline « Veille techno » : un Collecteur qui cherche sur le web les actualités du sujet donné, un Analyste qui garde les 5 plus importantes, un Rédacteur qui écrit une newsletter en français, et un Relecteur qui renvoie ses remarques au Rédacteur jusqu'à ce qu'il réponde APPROVED (4 tours max).

3. Regardez l'activité : *Lecture de l'existant → Création d'un agent (×4) → Création du pipeline → Liaison des agents → Vérification → Mise en page*.
4. Le Studio s'ouvre sur « Veille techno » : relisez les prompts, ajustez les modèles, lancez.

## Affiner par la conversation

> Ajoute à la fin un agent « Traducteur » qui produit aussi la version anglaise.

> Remplace le lien Rédacteur → Relecteur par une boucle qui s'arrête sur `PUBLIABLE`.

## Poser des questions

L'Assistant répond aussi comme un assistant de développement :

> Que contiennent mes pipelines actuels ?

> Lis le fichier `README.md` de l'espace de travail et dis-moi comment lancer les tests.

## Conseils

- Soyez **précis sur les liens** (qui relit qui, quand s'arrêter) : c'est ce qui fait la qualité de la structure.
- Pour un travail ouvert, demandez un pipeline en **mode harnais**.
- Vérifiez toujours le résultat dans le Studio avant un lancement coûteux.
