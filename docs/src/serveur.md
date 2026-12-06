# Le mode serveur (sans interface, Docker)

`agentforge-server` fait tourner AgentForge **sans fenêtre** : sur un serveur, dans un conteneur, ou en tâche de fond. Il exécute les mêmes pipelines que l'application de bureau, avec le même moteur :

- les **planifications et déclencheurs** des pipelines (heure fixe, intervalle, dossier surveillé, Jira, Slack, e-mail) tournent en continu ;
- une **API HTTP** lance des pipelines, suit les exécutions et répond aux validations.

On conçoit et on met au point ses pipelines dans l'application de bureau ; le serveur les exécute.

## 1. Préparer les données

Le serveur lit un dossier de données qui contient **`agentforge.db`**, la base de l'application de bureau.

1. Fermez l'application de bureau (ou utilisez une sauvegarde : Paramètres → *Sauvegardes*).
2. Copiez `agentforge.db` (ou un fichier de `sauvegardes/`, renommé `agentforge.db`) dans le dossier de données du serveur.

Les **clés et jetons ne sont pas dans la base** : ils restent dans le trousseau de votre poste. Le serveur les lit dans des variables d'environnement :

| Secret | Variable |
|---|---|
| Clé d'un fournisseur de modèles | `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `MISTRAL_API_KEY`… (`<FOURNISSEUR>_API_KEY`) |
| Jeton d'un connecteur global | `AGENTFORGE_SECRET_CONNECTOR_GITHUB`, `…_GITLAB`, `…_JIRA`, `…_BRAVE` |
| Jeton d'une connexion nommée | `AGENTFORGE_SECRET_CONNECTOR_CONN_<IDENTIFIANT>` |

## 2. Lancer avec Docker

```sh
mkdir serveur-data && cp /chemin/vers/agentforge.db serveur-data/
printf 'AGENTFORGE_API_KEY=une-longue-chaine-secrete\nANTHROPIC_API_KEY=...\n' > .env
docker compose up -d --build
curl http://127.0.0.1:8788/api/health
```

Sans Compose :

```sh
docker build -t agentforge-server .
docker run -d -p 127.0.0.1:8788:8788 -v "$PWD/serveur-data:/data" \
  -e AGENTFORGE_API_KEY=une-longue-chaine-secrete -e ANTHROPIC_API_KEY=... agentforge-server
```

## 3. Lancer sans Docker

```sh
cargo build --release -p forge-runtime
./target/release/agentforge-server --data ./serveur-data --port 8788
```

| Option | Variable | Défaut |
|---|---|---|
| `--data <dossier>` | `AGENTFORGE_DATA` | `./data` |
| `--host <adresse>` | `AGENTFORGE_HOST` | `127.0.0.1` |
| `--port <n>` | `PORT` | `8788` |
| — | `AGENTFORGE_API_KEY` | aucune |

Dès que le serveur écoute ailleurs que sur la machine locale (`--host 0.0.0.0`, comme dans l'image Docker), **`AGENTFORGE_API_KEY` est obligatoire** : le serveur refuse de démarrer sans elle.

## 4. L'API

Toutes les routes sauf `/api/health` exigent la clé, dans l'en-tête `X-API-Key` ou `Authorization: Bearer`.

| Méthode et route | Rôle |
|---|---|
| `GET /api/health` | État du serveur, nombre d'agents et de pipelines |
| `GET /api/pipelines` | Liste des pipelines |
| `POST /api/pipelines/{id ou nom}/runs` | Lance un pipeline. Corps : `{"input": "…", "title": "…", "wait": false}` |
| `GET /api/tasks?limit=50` | Dernières exécutions |
| `GET /api/tasks/{id}` | Statut, résultat ou erreur d'une exécution |
| `GET /api/tasks/{id}/steps` | Trace détaillée (étapes des agents) |
| `POST /api/tasks/{id}/cancel` | Arrête une exécution |
| `POST /api/tasks/{id}/resume` | Reprend une exécution échouée (`{"from_agent_id": "…"}` facultatif) |
| `GET /api/approvals` | Validations et questions en attente d'une personne |
| `POST /api/approvals/{tâche}/{agent}` | Décide d'une validation : `{"approve": true, "edited": "…"}` ou `{"approve": false, "feedback": "…"}` |
| `POST /api/questions/{id}` | Répond à une question d'un agent : `{"answer": "…"}` |
| `POST /api/hooks/{id du pipeline}` | **Webhook** : le corps de la requête devient la consigne. S'ouvre avec le jeton de webhook, pas avec la clé de l'API (voir ci-dessous) |

Exemple :

```sh
# Lancer et attendre le résultat
curl -X POST http://127.0.0.1:8788/api/pipelines/Jira%20%E2%86%92%20MR/runs \
  -H "X-API-Key: $AGENTFORGE_API_KEY" -H "Content-Type: application/json" \
  -d '{"input": "Corrige le ticket PAY-42", "wait": true}'

# Lancer sans attendre (réponse 202), puis suivre
curl -X POST http://127.0.0.1:8788/api/pipelines/<id>/runs -H "X-API-Key: $AGENTFORGE_API_KEY" \
  -H "Content-Type: application/json" -d '{"input": "…"}'
curl http://127.0.0.1:8788/api/tasks/<id de la tâche> -H "X-API-Key: $AGENTFORGE_API_KEY"
```

## 5. Webhook : laisser un service tiers lancer un pipeline

La clé de l'API donne tous les droits. Pour un service extérieur (Teams via Power Automate, Zapier, GitHub, un formulaire…), utilisez plutôt le **webhook** : il ne peut que lancer les pipelines dont le déclencheur est « Webhook ».

1. Dans le studio, donnez au pipeline le déclencheur **Webhook** et créez le jeton (il est commun à tous les pipelines).
2. Sur le serveur, fournissez ce jeton dans la variable `AGENTFORGE_SECRET_WEBHOOK_TOKEN`.
3. Appelez la route, le texte de la requête étant la consigne :

```sh
curl -X POST https://votre-serveur/api/hooks/<id du pipeline>   -H "X-AgentForge-Token: $JETON" --data "Résume la demande suivante : …"
```

La réponse (202) contient `task_id`. Avec **Teams**, créez dans Power Automate un flux « Lorsqu'un nouveau message est publié dans un canal » suivi d'une action **HTTP** `POST` vers cette adresse, avec l'en-tête `X-AgentForge-Token` et le texte du message pour corps.

Les déclencheurs **Slack** et **e-mail (IMAP)** n'ont besoin d'aucune adresse publique : le serveur interroge lui-même le canal ou la boîte. Leurs secrets se fournissent par `AGENTFORGE_SECRET_CONNECTOR_SLACK` (jeton du bot) et `AGENTFORGE_SECRET_TRIGGER_EMAIL_<ID DU PIPELINE>` (mot de passe de la boîte ; l'identifiant en majuscules, tirets remplacés par `_`).

## À savoir

- **Validations humaines** : un pipeline qui contient un lien « validation », ou un agent autorisé à poser une question, attend une réponse. Sur un serveur, donnez-la par l'API (`/api/approvals`, `/api/questions`), sinon l'exécution reste en attente.
- **Dossier de travail** : par défaut `/data/workspace`. Un chemin Windows enregistré dans les Paramètres du poste n'existe pas dans le conteneur : montez un volume et réglez le dossier de travail en conséquence avant de copier la base.
- **Webhook local** : le petit serveur de webhook de l'application de bureau (`/hook/<id>`) n'écoute que sur la machine elle-même ; depuis l'extérieur, utilisez `POST /api/hooks/{id}` du mode serveur.
- **Serveurs MCP et scripts** : les commandes configurées doivent exister dans l'image (ajoutez-les à votre propre `Dockerfile` basé sur celui-ci).
- **Bac à sable Docker des agents** : il demande l'accès au démon Docker de l'hôte ; il est inactif dans le conteneur par défaut.
- **Droits sur le volume** : dans le conteneur, le serveur tourne sous un compte sans privilèges (uid 10001). Sous Linux, donnez-lui le dossier monté : `sudo chown -R 10001 serveur-data`.
- **HTTPS** : le serveur parle HTTP. Pour l'exposer, placez-le derrière un proxy qui chiffre (Caddy, nginx, Traefik) ; le `docker-compose.yml` fourni en contient un (profil `https`).
- **À plusieurs** : le même serveur devient un [espace d'équipe](equipe.md) dès qu'on y crée des comptes.
- **Une seule instance par base** : ne faites pas tourner le serveur et l'application de bureau sur le même fichier `agentforge.db`.
