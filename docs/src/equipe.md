# L'espace d'équipe (travailler à plusieurs)

Un **espace d'équipe** est un serveur AgentForge sur lequel plusieurs personnes se connectent, chacune avec son compte, pour travailler sur **les mêmes agents et les mêmes pipelines**. Les exécutions tournent sur le serveur : tous les membres connectés les voient avancer en direct.

On y accède de deux façons, au choix de chacun :

- depuis un **navigateur**, à l'adresse de l'espace ;
- depuis l'**application de bureau** : Paramètres → *Espace d'équipe* → saisir l'adresse → *Rejoindre*.

Vos données locales ne sont jamais envoyées ni modifiées : l'application de bureau affiche soit vos données, soit celles de l'espace. *Revenir au mode local* vous ramène aux vôtres.

> **Où en est-on ?** Comptes, rôles, données partagées, exécutions visibles par tous, et Studio en temps réel (qui est là, pointeurs, modifications en direct). Le fil d'activité, les invitations par lien et les groupes arrivent dans les versions suivantes.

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

## 3. Travailler à plusieurs

- **Exécutions** : lancées par n'importe quel membre, elles s'affichent en direct chez tous (canevas, console, suivi, notifications, validations en attente).
- **Qui est là** : en haut du Studio, une pastille par collègue connecté (estompée s'il regarde une autre page ou un autre pipeline) et le nombre de personnes en ligne.
- **Sur le canevas** : le pointeur de chaque collègue présent sur le même pipeline, avec son nom ; l'agent qu'il a ouvert porte un liseré à sa couleur et son nom ; un agent qu'il déplace bouge chez vous pendant son geste.
- **Modifications en direct** : un agent, un lien, une note ou un pipeline créé, modifié ou supprimé par un collègue apparaît chez vous sans recharger.
- **Même agent, à deux** : chacun enregistre ses champs. Si vous modifiez le nom pendant qu'un collègue enregistre les instructions, les deux sont conservés, et ses instructions s'affichent chez vous sans toucher à votre saisie. Si vous modifiez tous les deux le même champ, un bandeau vous le dit (« Amine vient de modifier le nom… ») : *Garder ma version* ou *Prendre la sienne*. Rien n'est écrasé en silence.
- **Pipelines** : si deux personnes modifient les réglages du même pipeline, la seconde à enregistrer est prévenue et choisit de recharger ou d'enregistrer quand même.
- **Coupure de réseau** : l'indicateur à côté de votre nom passe à « Hors ligne… » ; la liaison reprend seule et l'affichage se remet à jour.
- **Session** : 30 jours. Passé ce délai, ou si un administrateur ferme votre session, l'écran de connexion revient sans que la page soit rechargée.

## Votre propre abonnement Claude

Chaque membre peut faire tourner ses exécutions avec **son** abonnement Claude, sans clé d'API partagée.

- Choisissez le fournisseur **Claude Code (abonnement)** pour un agent. Sur le poste, installez Claude Code et connectez-vous une fois (`claude` puis `/login`).
- Ouvrez l'**application de bureau** et connectez-la à l'espace : sous votre nom apparaît « Abonnement Claude : actif » (ou « CLI claude introuvable »).
- Quand vous lancez un pipeline, le serveur envoie chaque appel au modèle de **votre** exécution à **votre** application, qui l'exécute avec votre CLI. L'abonnement d'un collègue ne sert jamais à votre exécution, ni l'inverse.
- Laissez l'application ouverte tant que l'exécution tourne : si elle se ferme ou perd le lien, l'exécution échoue tout de suite avec un message clair.
- Les **déclencheurs** (webhook, planification, e-mail, dossier) et les exécutions lancées par la clé d'API n'ont pas de membre : un agent « abonnement » y échoue avec un message clair. Donnez à ces pipelines des agents avec un fournisseur à clé d'API.
- Un navigateur seul ne peut pas relayer : il faut l'application de bureau.

## Limites d'un espace d'équipe

- **Claude Code (abonnement)** : voir « Votre propre abonnement Claude » ci-dessous. Hors pipelines lancés par un membre (test d'agent, Assistant, chat de connaissance, déclencheurs), utilisez un fournisseur avec clé d'API.
- **Les clés ne sont jamais réaffichées** : un administrateur peut les remplacer ou les supprimer, pas les relire.
- **Commandes sur le serveur** : l'outil `shell_run` et les nœuds *script* sont refusés, car ils s'exécuteraient sur la machine partagée. Un administrateur du serveur peut les rouvrir avec `AGENTFORGE_ALLOW_HOST_COMMANDS=1`.
- **Fichiers** : import/export de paquets, export en application, restauration d'une sauvegarde et « ouvrir dans l'explorateur » n'existent qu'en mode local pour l'instant. Les dossiers des bases de connaissance sont pris dans l'espace de travail du serveur.
- **Dossiers surveillés** : le dossier d'un déclencheur « dossier » se trouve dans l'espace de travail du serveur, comme ceux des bases de connaissance.
- **API HTTP** : dès que l'espace a des comptes, les routes `/api/…` du [mode serveur](serveur.md) demandent la clé d'API ou le jeton de session d'un membre.
- **Sécurité** : exposez toujours l'espace en HTTPS (profil `https` fourni). Cinq échecs de connexion depuis une même provenance bloquent ce compte pour elle pendant un quart d'heure.
