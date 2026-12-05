# Dépannage

| Symptôme | Cause probable | Solution |
|---|---|---|
| « Clé API manquante » au lancement | Clé non enregistrée pour ce fournisseur | Paramètres → renseigner la clé ; ou utiliser Ollama |
| Claude Code : « Failed to authenticate » | CLI non connectée | Lancer `claude` dans un terminal et se connecter |
| Claude Code : modèle inconnu | Alias court non supporté | Utiliser le nom complet du modèle |
| Une boucle ne s'arrête jamais | Le prompt du partenaire n'écrit pas le mot-clé | Demander explicitement le mot-clé exact ; baisser la limite de tours |
| Une *revue* échoue en fin de limite | Comportement voulu de la revue | Passer à une **boucle** pour conserver le dernier résultat |
| « Cycle détecté » en traçant un lien | Les liens de flux ne peuvent pas boucler | Utiliser une relation Boucle, Revue ou Dialogue |
| Coût trop élevé | Parallèle × map × boucles | Réduire les tours, petits modèles pour les rôles simples, budget, bouton *Analyser* |
| Application vide au démarrage | Base vide ou autre emplacement | Vérifier le bandeau système et le dossier `sauvegardes/`, restaurer |
| L'Assistant ne construit rien | Modèle peu fiable avec les outils | Essayer un modèle plus capable ; reformuler avec les rôles et les liens |
| Le Studio n'affiche pas le pipeline construit | Option désactivée | Activer *Ouvrir le pipeline construit* ou cliquer le bouton dans la réponse |

## Obtenir de l'aide

Ouvrez une *issue* sur le dépôt GitHub en joignant la version de l'application, le système, et l'extrait du journal de tâche concerné (sans clé API).
