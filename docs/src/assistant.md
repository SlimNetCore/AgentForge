# L'Assistant (chat)

La rubrique **Assistant** est un chat avec un agent intégré à la plateforme. Il joue deux rôles :

1. **Assistant de travail**, comme un harnais de développement : il répond à vos questions, lit les fichiers de l'espace de travail, exécute des commandes autorisées, cherche sur le web.
2. **Constructeur de pipelines** : si vous décrivez une équipe, il **crée les agents, les skills et les liens**, règle le mode, vérifie le résultat, puis **ouvre le pipeline dans le Studio**.

## Utilisation

1. Choisissez le **fournisseur** et le **modèle** en haut (obligatoire).
2. Écrivez votre demande (Ctrl+Entrée pour envoyer).
3. Pendant que l'assistant travaille, ses actions s'affichent en direct (« Création d'un agent », « Liaison des agents »…). Le bouton *Arrêter* interrompt.
4. À la fin, un bouton **Ouvrir « Nom » dans le Studio** apparaît ; avec l'option *Ouvrir le pipeline construit* (activée par défaut), le Studio s'ouvre tout seul.

La conversation est conservée localement ; *Nouvelle conversation* repart de zéro. L'assistant se souvient des derniers échanges de la conversation en cours.

## Ce que l'assistant sait construire

| Outil | Effet |
|---|---|
| `platform_overview` | Lire les agents, skills et pipelines existants (pour réutiliser plutôt que dupliquer) |
| `create_agent` | Créer un agent (nom, rôle, prompt, modèle) |
| `create_skill` | Créer un skill |
| `create_pipeline` | Créer un pipeline |
| `add_agent_to_pipeline` | Placer un agent dans un pipeline |
| `link_agents` | Relier deux agents avec un type de relation (y compris `loop` et `dialogue`) |
| `set_pipeline_mode` | Graphe fixe ou harnais |
| `describe_pipeline` | Relire le pipeline pour vérifier |
| `open_in_studio` | Afficher le pipeline dans le Studio |

L'assistant **refuse** de créer un cycle de flux ; il propose alors une relation de boucle à la place.

## Bien formuler une demande

- Décrivez **les rôles** et **la façon dont ils collaborent** : « un rédacteur, un relecteur qui renvoie ses remarques jusqu'à approbation ».
- Précisez le **critère d'arrêt** pour les boucles : « jusqu'à ce que les tests passent ».
- Indiquez les **modèles** souhaités, sinon l'assistant utilise celui du chat.
- Vous pouvez affiner ensuite : « ajoute un agent qui traduit en anglais à la fin ».

> L'assistant crée des éléments dans votre base. Relisez le pipeline dans le Studio avant de le lancer, comme pour un pipeline fait à la main. L'export/sauvegarde permet de revenir en arrière.
