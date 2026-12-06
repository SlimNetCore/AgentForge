# Le Studio

Le Studio est l'écran de conception. À gauche, la liste des **agents** ; au centre, le **canevas** ; en haut, la barre d'actions du pipeline.

## Construire un pipeline

1. **Créez ou choisissez un pipeline** dans le sélecteur en haut (bouton *Pipeline*), ou partez d'un **Modèle**.
2. **Ajoutez des agents** : bouton *Nouvel agent* (panneau de gauche), puis glissez-les sur le canevas. Un clic sur un agent ouvre son éditeur (prompt, modèle, skills, outils, comportement, banc d'essai).
3. **Reliez-les** : tirez d'un point de connexion à un autre. Un clic sur un lien ouvre son inspecteur pour changer son **type**, son nombre d'itérations, sa **condition d'arrêt**.
4. **Ranger** : le bouton « Ranger les agents en colonnes » dispose automatiquement le graphe dans l'ordre d'exécution.
5. **Lancer** : bouton *Lancer*, saisissez l'entrée. Le canevas s'anime (chronomètre par agent, statut) si *Supervision live* est activée.

## La barre d'actions

| Bouton | Effet |
|---|---|
| **Importer / Exporter** | Échanger des pipelines, skills, ou le *paquet* complet ([voir](export-import.md)) |
| **Modèles** | Démarrer depuis un pipeline type |
| **Analyser** | Conseils d'optimisation : jetons, vitesse, serveurs MCP |
| **Évaluer** | Jeux d'essais et notation du pipeline |
| **Modèle pour tous** | Mettre tous les agents sur le même fournisseur/modèle d'un coup |
| **Mode d'exécution** | Graphe fixe ou harnais autonome |
| **Déclencheur** | Lancer automatiquement : planification, dossier, webhook, Slack, e-mail, Jira ([détail](#déclencheurs)) |
| **Historique** | Versions du pipeline, retour en arrière |
| **Paramètres** | Paramètres d'entrée du pipeline, budget, options |

## Déclencheurs

Un pipeline « Actif » peut partir tout seul. Le bouton **Déclencheur** propose :

| Type | Ce qui lance une exécution |
|---|---|
| **Planifié** | Un intervalle en minutes et/ou une heure fixe chaque jour |
| **Nouveau fichier dans un dossier** | Un fichier nouveau ou modifié ; son chemin et son contenu deviennent la consigne |
| **Webhook** | Une requête HTTP portant le jeton ; en mode serveur, utilisable depuis Teams (Power Automate), Zapier, GitHub… ([voir](serveur.md)) |
| **Message dans un canal Slack** | Un message posté dans le canal (filtrable par mot-clé) ; le résultat peut être renvoyé dans le fil |
| **E-mail reçu (IMAP)** | Un nouveau message dans la boîte (filtrable par expéditeur et objet) ; expéditeur, objet et texte deviennent la consigne |
| **Tickets Jira (JQL)** | Un ticket correspondant à la requête, une seule fois par ticket |

**Slack** : créez une application sur api.slack.com avec les droits `channels:history` (`groups:history` pour un canal privé) et `chat:write`, installez-la dans l'espace de travail, invitez le bot dans le canal, puis collez son jeton (`xoxb-…`) et l'identifiant du canal. Le canal est lu une fois par minute.

**E-mail** : indiquez le serveur IMAP (connexion chiffrée, port 993), l'identifiant et un mot de passe — Gmail, Outlook et la plupart des fournisseurs exigent un « mot de passe d'application ». La boîte est lue une fois par minute en lecture seule : rien n'est marqué comme lu, ni déplacé, ni supprimé. Les pièces jointes sont ignorées.

Dans les deux cas, les messages déjà présents au moment de l'activation ne déclenchent rien, un même message n'est jamais traité deux fois, et le bouton de test vérifie l'accès avant d'enregistrer. Si un passage échoue (jeton refusé, serveur injoignable…), l'erreur s'affiche en haut de la fenêtre Déclencheur.

## Organiser le canevas

La petite barre en haut à gauche du canevas sert à le rendre lisible ; rien de ce qu'elle ajoute ne change l'exécution.

- **Note** : une note adhésive (texte libre, couleur, taille réglable) pour expliquer un choix ou laisser une consigne à l'équipe.
- **Groupe** : un cadre titré et coloré — une équipe, une étape, un couloir. Déplacer le groupe par son bandeau emmène les agents et les notes qu'il contient ; le chevron le **replie** et masque son contenu, avec ses liens, pour alléger un grand pipeline.
- **Annuler / Rétablir** (`Ctrl+Z`, `Ctrl+Y`) : reviennent sur la mise en page — déplacements, disposition automatique, notes et groupes. La création ou la suppression d'agents et de liens n'en fait pas partie (utilisez l'**Historique** des versions).
- **Copier / Coller** (`Ctrl+C`, `Ctrl+V`) : copie l'agent ou le nœud sélectionné avec ses réglages (modèle, prompt, options, outils autorisés, connexions) et le colle dans ce pipeline ou dans un autre, sous un nom distinct. Les liens ne sont pas copiés.

La **mini-carte** (en bas à droite) et le bouton **Disposer** (rangement automatique en colonnes) complètent l'ensemble.

## Écrire les instructions d'un agent

Le champ **Prompt système** de la fiche d'un agent aide à écrire et à vérifier les instructions.

**Variables.** Tapez `{{` : la liste des variables s'ouvre, filtrée à mesure que vous écrivez (flèches pour choisir, Entrée ou Tab pour insérer, Échap pour fermer). Elles sont remplacées par le moteur au moment où l'agent démarre :

| Variable | Remplacée par |
|---|---|
| `{{tache}}` | la consigne de la tâche, sans les sorties des agents précédents |
| `{{sortie}}` | la sortie de l'agent précédent (ou la tâche s'il n'y en a pas) |
| `{{sortie:Nom}}` | la sortie d'un agent précédent précis |
| `{{sortie.champ}}` | un champ du JSON rendu par l'agent précédent, par exemple `{{sortie.client.nom}}` |
| `{{entree}}` | tout ce que l'agent reçoit |
| `{{date}}`, `{{heure}}` | la date et l'heure de l'exécution |
| `{{agent}}`, `{{role}}`, `{{modele}}`, `{{pipeline}}` | le nom de l'agent, son rôle, son modèle, le nom du pipeline |

Une variable inconnue, ou un champ absent de ce que l'agent a reçu, est laissée telle quelle dans le texte : l'agent démarre quand même. Le champ signale en ambre les variables qu'il ne reconnaît pas.

**Compteur.** Sous le champ, le nombre de caractères et une estimation des jetons (environ 4 caractères par jeton).

**Aperçu et essai.** Le bouton ouvre une fenêtre plus grande, avec à droite :

- **Prompt final** : ce que le modèle reçoit vraiment à chaque appel, découpé par origine (vos instructions, les règles ajoutées par la plateforme, la mémoire, les skills, les définitions d'outils) avec le poids de chaque partie. Une consigne d'exemple, facultative, remplit `{{tache}}` et `{{sortie}}` dans l'aperçu.
- **Essai immédiat** : l'agent tourne seul sur votre consigne avec les instructions en cours d'écriture, même non enregistrées. C'est un vrai appel au modèle.

## Lire un nœud d'un coup d'œil

Chaque nœud du canevas résume l'agent sans ouvrir son éditeur :

- **Pendant et après une exécution** (supervision live) : son état et sa durée, les jetons envoyés (↑) et produits (↓), le coût du passage si des tarifs sont configurés, puis le début de sa dernière réponse.
- **Hors exécution** : ses moyennes par passage tirées de l'historique (durée, jetons, coût), précédées de `~`.
- **Ampoule** en haut à droite : le conseiller a une remarque sur cet agent (ambre si elle est importante). Survolez pour la lire, cliquez pour ouvrir les **Conseils**.

## Nœuds sans IA

« Ajouter un nœud sans IA » pose dans le pipeline une étape déterministe, sans modèle ni coût : **Condition** (oriente la suite sur `[[VRAI]]` / `[[FAUX]]`), **Transformation** (gabarit), **Requête HTTP**, **Script**, **Attente** et **Sous-pipeline**.

Le nœud **Sous-pipeline** lance un autre pipeline comme une seule étape : choisissez le pipeline et, si besoin, la consigne à lui passer (par défaut, la donnée reçue). Il tourne comme une exécution à part, visible dans le suivi avec sa trace, ses validations et son coût ; le nœud attend sa fin et rend son résultat. Son échec fait échouer le nœud, et arrêter l'exécution parente l'arrête aussi. Un pipeline ne peut pas se rappeler lui-même, même indirectement, et l'imbrication est limitée à 5 niveaux. Ce nœud ne fonctionne qu'en mode graphe (pas au banc d'essai ni en mode harnais).

## Contrôles avant lancement

Avant chaque lancement, des **vérifications préalables** signalent : agent sans modèle, clé manquante, agent isolé, lien incohérent, boucle sans condition de sortie utile. Corrigez les erreurs (rouges) ; les avertissements (orange) n'empêchent pas le lancement.

## Agents : l'éditeur

- **Identité** : nom, rôle, prompt système.
- **Modèle** : fournisseur, modèle, température, itérations max.
- **Skills** : ceux que l'agent peut utiliser.
- **Comportement** : outils autorisés, MCP propres à l'agent, politique d'approbation.
- **Banc d'essai** : testez l'agent seul sur plusieurs jeux d'entrées et comparez des modèles côte à côte.
