# L'espace d'équipe (travailler à plusieurs)

Un **espace d'équipe** est un serveur AgentForge sur lequel plusieurs personnes se connectent, chacune avec son compte, pour travailler sur **les mêmes agents et les mêmes pipelines**. Les exécutions tournent sur le serveur : tous les membres connectés les voient avancer en direct.

On y accède de deux façons, au choix de chacun :

- depuis un **navigateur**, à l'adresse de l'espace ;
- depuis l'**application de bureau** : Paramètres → *Espace d'équipe* → saisir l'adresse → *Rejoindre*.

Vos données locales ne sont jamais envoyées ni modifiées : l'application de bureau affiche soit vos données, soit celles de l'espace. *Revenir au mode local* vous ramène aux vôtres.

> **Où en est-on ?** Tout est là : comptes et rôles, données partagées, Studio en temps réel, abonnement personnel de chaque membre, fil d'activité, invitations par lien, groupes, pipelines réservés à certains membres, et publication d'un pipeline local vers l'espace.

## 1. Ouvrir un espace

Il faut une machine joignable par l'équipe (un petit serveur loué suffit) et, pour un accès par Internet, un nom de domaine qui pointe vers elle.

Dans le dossier du projet, créez un fichier `.env` :

```
AGENTFORGE_API_KEY=une-longue-chaine-secrete
AGENTFORGE_SETUP_TOKEN=un-jeton-pour-creer-le-premier-compte
AGENTFORGE_MASTER_KEY=une-longue-chaine-qui-chiffre-les-cles
AGENTFORGE_DOMAIN=agentforge.monequipe.fr
```

puis lancez :

```bash
docker compose --profile https up -d --build
```

Ouvrez `https://agentforge.monequipe.fr` : l'écran *Créer l'espace d'équipe* demande le jeton d'installation, votre nom, votre e-mail et un mot de passe (10 caractères au moins). Ce premier compte est **administrateur**.

| Variable | Rôle |
|---|---|
| `AGENTFORGE_SETUP_TOKEN` | Autorise la création du **premier** compte. Sans elle, personne ne peut s'approprier un espace vide. Elle ne sert plus ensuite. |
| `AGENTFORGE_MASTER_KEY` | Chiffre les clés des modèles et jetons saisis dans Paramètres (`secrets.enc`). Sans elle, les secrets ne se fournissent que par variables d'environnement. **Conservez-la** : perdue, les secrets saisis sont illisibles. |
| `AGENTFORGE_DOMAIN` | Nom de domaine pour lequel Caddy obtient le certificat HTTPS. |
| `AGENTFORGE_API_KEY` | Clé de l'[API HTTP](serveur.md) pour les scripts et services ; elle agit avec les droits d'un opérateur. |
| `AGENTFORGE_ALLOW_HOST_COMMANDS=1` | Autorise les agents à lancer des commandes directement sur le serveur (voir « Limites »). |

Pour partir de vos pipelines existants, copiez votre `agentforge.db` dans `serveur-data/` **avant** le premier démarrage ([préparer les données](serveur.md)). Les clés des modèles se saisissent ensuite dans Paramètres.

Pour un essai sur votre poste, sans Docker ni HTTPS :

```bash
AGENTFORGE_SETUP_TOKEN=essai AGENTFORGE_MASTER_KEY=essai AGENTFORGE_UI=ui/dist agentforge-server --data ./espace-essai
```

puis ouvrez `http://127.0.0.1:8788` (après `npm run build` dans `ui/`).

## 2. Ajouter des membres

Paramètres → *Espace d'équipe* → *Membres* (administrateurs seulement) : nom, e-mail, mot de passe provisoire, rôle. Transmettez à la personne l'adresse de l'espace, son e-mail et ce mot de passe ; elle le change au même endroit.

| Rôle | Peut |
|---|---|
| **Lecteur** | Tout consulter : pipelines, agents, exécutions en direct, historique. |
| **Opérateur** | En plus : lancer et arrêter des exécutions, répondre aux validations, interroger les bases de connaissance (chat). |
| **Éditeur** | En plus : créer et modifier agents, pipelines, skills et bases de connaissance ; utiliser l'Assistant (qui crée et modifie pour vous) ; régler un pipeline (paramètres, garde-fous, évaluations). |
| **Administrateur** | En plus : membres, clés des modèles, connecteurs et connexions, serveurs MCP, déclencheurs e-mail, bases Confluence, réglages de l'espace, sauvegardes. |

Désactiver un membre ou réinitialiser son mot de passe ferme aussitôt ses sessions. L'espace garde toujours au moins un administrateur actif.

### Inviter par un lien

Paramètres → *Espace d'équipe* → *Invitations par lien* : choisissez le rôle (éditeur, opérateur ou lecteur — jamais administrateur : on le nomme depuis la liste des membres) et la durée (1, 7 ou 30 jours), puis *Créer un lien*.

- **Ouvrez l'espace par son adresse publique** (celle en HTTPS de votre nom de domaine, pas `localhost`) avant de créer le lien : il reprend l'adresse par laquelle vous êtes connecté. Le jeton est dans la partie après le `#`, que le navigateur n'envoie pas avec la page ; pour le vérifier, l'application le poste dans le corps d'une requête (jamais dans l'adresse), donc il n'apparaît pas dans les journaux d'un proxy.
- **Copiez le lien tout de suite** : il n'est affiché qu'une fois. Le serveur n'en garde qu'une empreinte et ne peut pas le retrouver.
- La personne ouvre le lien (ou, dans l'application de bureau, le colle dans *Espace d'équipe* → *Rejoindre*), choisit son nom, son e-mail et son mot de passe : son compte est créé avec le rôle prévu et elle est connectée.
- **Un lien ne sert qu'une fois.** Utilisé, expiré ou révoqué, il répond la même chose qu'un lien qui n'a jamais existé. Une adresse e-mail déjà prise ne consomme pas le lien, et qui a déjà un compte peut choisir *J'ai déjà un compte : me connecter* sur la page d'arrivée. L'administrateur voit les invitations en attente et peut les *révoquer*.

### Groupes

*Groupes* (même carte) : créez un groupe, cochez ses membres. Un groupe sert à réserver un pipeline à une équipe sans citer chaque personne.

## 3. Travailler à plusieurs

- **Exécutions** : lancées par n'importe quel membre, elles s'affichent en direct chez tous (canevas, console, suivi, notifications, validations en attente).
- **Qui est là** : en haut du Studio, une pastille par collègue connecté (estompée s'il regarde une autre page ou un autre pipeline) et le nombre de personnes en ligne.
- **Sur le canevas** : le pointeur de chaque collègue présent sur le même pipeline, avec son nom ; l'agent qu'il a ouvert porte un liseré à sa couleur et son nom ; un agent qu'il déplace bouge chez vous pendant son geste.
- **Modifications en direct** : un agent, un lien, une note ou un pipeline créé, modifié ou supprimé par un collègue apparaît chez vous sans recharger.
- **Même agent, à deux** : chacun enregistre ses champs. Si vous modifiez le nom pendant qu'un collègue enregistre les instructions, les deux sont conservés, et ses instructions s'affichent chez vous sans toucher à votre saisie. Si vous modifiez tous les deux le même champ, un bandeau vous le dit (« Amine vient de modifier le nom… ») : *Garder ma version* ou *Prendre la sienne*. Rien n'est écrasé en silence.
- **Pipelines** : si deux personnes modifient les réglages du même pipeline, la seconde à enregistrer est prévenue et choisit de recharger ou d'enregistrer quand même.
- **Coupure de réseau** : l'indicateur à côté de votre nom passe à « Hors ligne… » ; la liaison reprend seule et l'affichage se remet à jour.
- **Activité** : la vue *Activité* (menu de gauche) liste en direct qui a fait quoi — « Sara a lancé le pipeline « Support » », « Amine a modifié l'agent « Dev » »… — avec *Charger plus* pour remonter. Seules les actions sont gardées (2000 au plus), jamais le contenu des échanges, des instructions ni des réglages. Dans le détail d'une exécution, « Lancée par Sara » dit qui l'a démarrée.
- **Session** : 30 jours. Passé ce délai, ou si un administrateur ferme votre session, l'écran de connexion revient sans que la page soit rechargée.

## Réserver un pipeline à certains membres

Dans le Studio, un administrateur ouvre *Accès* sur un pipeline et coche les membres ou les groupes qui peuvent le voir. Tant que rien n'est coché, tout l'espace le voit.

- Pour les autres membres, le pipeline **n'existe pas** : il manque aux listes, répond « introuvable » si on le demande par son identifiant, et ses exécutions, étapes, notifications, mémoire et lignes d'activité ne leur parviennent pas non plus (ni en direct, ni par l'API HTTP).
- Les **administrateurs voient toujours tout**, listés ou non, ainsi que la clé d'API.
- La restriction ne porte que sur le pipeline : les agents, skills et bases de connaissance restent communs. Les chiffres globaux du tableau de bord (nombre d'exécutions, coût total) comptent tout l'espace.
- Retirer un accès prend effet en quelques secondes, sans reconnexion. *Ouvrir à tous* lève la restriction.

## Publier un pipeline local vers l'espace

Vous avez construit un pipeline sur votre machine et voulez le donner à l'équipe : dans l'application de bureau, en mode local, Paramètres → *Espace d'équipe* → *Publier un pipeline vers un espace*. Choisissez le pipeline, saisissez l'adresse de l'espace, votre e-mail et votre mot de passe (non conservés : la connexion ne dure que le temps de l'envoi).

- L'espace reçoit une **copie** (pipeline, agents, compétences, liens, réglages du pipeline) sous de nouveaux identifiants. Votre pipeline local ne bouge pas. Si le nom existe déjà dans l'espace, la copie s'appelle « Support (2) » : rien n'est jamais écrasé.
- **Tout ou rien** : si l'envoi échoue en route, rien n'est resté dans l'espace.
- **Ne partent pas** : les clés API et jetons, les mémoires des agents et du pipeline, et les réglages de votre machine (espace de travail, bac à sable, accès web). Les serveurs MCP et connexions ne sont pas importés : un administrateur les ajoute dans Paramètres avec leurs jetons. Saisissez les clés des modèles dans les Paramètres de l'espace.
- Il faut le droit de modifier (éditeur ou administrateur). Un pipeline déclenché par une boîte aux lettres ne peut être publié que par un administrateur.

## Votre propre abonnement Claude

Chaque membre peut faire tourner ses exécutions avec **son** abonnement Claude, sans clé d'API partagée.

- Choisissez le fournisseur **Claude Code (abonnement)** pour un agent. Sur le poste, installez Claude Code et connectez-vous une fois (`claude` puis `/login`).
- Ouvrez l'**application de bureau** et connectez-la à l'espace : sous votre nom apparaît « Abonnement Claude : actif » (ou « CLI claude introuvable »).
- Quand vous lancez un pipeline, le serveur envoie chaque appel au modèle de **votre** exécution à **votre** application, qui l'exécute avec votre CLI. L'abonnement d'un collègue ne sert jamais à votre exécution, ni l'inverse.
- Laissez l'application ouverte tant que l'exécution tourne : si elle se ferme ou perd le lien, l'exécution échoue tout de suite avec un message clair.
- Les **déclencheurs** (webhook, planification, e-mail, dossier) et les exécutions lancées par la clé d'API n'ont pas de membre : un agent « abonnement » y échoue avec un message clair. Donnez à ces pipelines des agents avec un fournisseur à clé d'API.
- Un navigateur seul ne peut pas relayer : il faut l'application de bureau.

## Limites d'un espace d'équipe

- **Claude Code (abonnement)** : voir « Votre propre abonnement Claude » ci-dessus. Hors pipelines lancés par un membre (test d'agent, Assistant, chat de connaissance, déclencheurs), utilisez un fournisseur avec clé d'API.
- **Les clés ne sont jamais réaffichées** : un administrateur peut les remplacer ou les supprimer, pas les relire.
- **Commandes sur le serveur** : l'outil `shell_run` et les nœuds *script* sont refusés, car ils s'exécuteraient sur la machine partagée. Un administrateur du serveur peut les rouvrir avec `AGENTFORGE_ALLOW_HOST_COMMANDS=1`.
- **Fichiers** : import/export de paquets, export en application, restauration d'une sauvegarde et « ouvrir dans l'explorateur » n'existent qu'en mode local pour l'instant. Les dossiers des bases de connaissance sont pris dans l'espace de travail du serveur. Pour donner un pipeline à l'équipe, utilisez plutôt « Publier un pipeline vers un espace » (ci-dessus).
- **Dossiers surveillés** : le dossier d'un déclencheur « dossier » se trouve dans l'espace de travail du serveur, comme ceux des bases de connaissance.
- **API HTTP** : dès que l'espace a des comptes, les routes `/api/…` du [mode serveur](serveur.md) demandent la clé d'API ou le jeton de session d'un membre.
- **Sécurité** : exposez toujours l'espace en HTTPS (profil `https` fourni). Cinq échecs de connexion depuis une même provenance bloquent ce compte pour elle pendant un quart d'heure.
