# L'Assistant (chat)

La rubrique **Assistant** est un chat avec un agent intégré à la plateforme. Il joue deux rôles :

1. **Assistant de travail**, comme un harnais de développement : il répond à vos questions, lit les fichiers de l'espace de travail, exécute des commandes autorisées, cherche sur le web.
2. **Constructeur de pipelines** : si vous décrivez une équipe, il **crée les agents, les skills et les liens**, règle le mode, vérifie le résultat, puis **ouvre le pipeline dans le Studio**.

## Utilisation

1. Choisissez le **fournisseur** et le **modèle** en haut (obligatoire).
2. Écrivez votre demande (Ctrl+Entrée pour envoyer).
3. Pendant que l'assistant travaille, sa réponse s'écrit au fil de l'eau et chaque action apparaît sous forme de carte (« Création d'un agent », « Liaison des agents »…) ; un clic sur une carte montre ses arguments et son résultat. Le bouton *Arrêter* interrompt. Si vous écrivez pendant qu'il travaille, votre message est mis **en file d'attente** (grisé, avec « retirer ») et part à la fin de son tour. La file est propre à la conversation et survit à un changement de rubrique (le message part quand vous revenez sur la conversation) ; elle est perdue si vous rechargez la page.
4. À la fin, un bouton **Ouvrir « Nom » dans le Studio** apparaît ; avec l'option *Ouvrir le pipeline construit* (activée par défaut), le Studio s'ouvre tout seul.

## Conversations

Les conversations sont enregistrées **par l'application ou le serveur**, pas par le navigateur : la colonne de gauche liste vos conversations (recherche, renommage, suppression). *Nouvelle conversation* en démarre une autre sans perdre les précédentes ; le titre est tiré du premier message. L'assistant se souvient des derniers échanges de la conversation en cours. Vous pouvez fermer la page pendant qu'il travaille : sa réponse est enregistrée et vous la retrouvez à la réouverture.

Sur un espace d'équipe, chaque membre ne voit **que ses propres conversations** dans cette rubrique. Attention : une demande à l'Assistant est aussi une exécution, qui apparaît dans le *Suivi des agents* comme les autres exécutions de l'espace (avec ce qui lui a été demandé) ; ne lui confiez pas ce que vos collègues ne doivent pas lire. L'ancienne conversation gardée dans le navigateur est reprise automatiquement comme première conversation.

> **Où en est-on ?** Cette version apporte les conversations, le texte en direct, les cartes d'actions et la file d'attente. Les modes de permission (demander avant de modifier), l'avant/après, les points de retour, les mentions `@` et commandes `/`, l'aperçu en direct et le partage de conversation arrivent ensuite.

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
