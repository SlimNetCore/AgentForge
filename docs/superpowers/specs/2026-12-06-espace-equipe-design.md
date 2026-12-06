# Espace d'équipe : AgentForge collaboratif en temps réel

Date : 2026-12-06. État : proposition à valider.

## Intention

AgentForge est aujourd'hui un outil personnel : une base SQLite et un moteur sur le poste de son utilisateur. Le propriétaire veut en faire une plateforme où il travaille avec ses collègues, des personnes de son choix ou un groupe, y compris à distance :

- le Studio s'édite à plusieurs en même temps, et l'on voit le nom de la personne qui agit ;
- pendant une exécution, tout le monde voit la même sortie de console ;
- plus largement, chacun voit les actions des autres, de façon réciproque.

## Objectifs

1. Un **serveur d'équipe** que l'on héberge soi-même, joignable par Internet, qui détient les données, les clés et exécute les pipelines.
2. Des **comptes nominatifs**, des invitations, des groupes et des rôles.
3. Le **Studio en temps réel** : présence, nom de la personne sur l'élément qu'elle modifie, changements visibles sans recharger.
4. Des **exécutions partagées** : mêmes consoles, mêmes étapes, mêmes validations, pour tous, avec le nom de qui a lancé et de qui a répondu.
5. Un **fil d'activité** : qui a fait quoi.
6. Le **mode local actuel reste intact** et reste le mode par défaut.

## Hors périmètre (première version)

- Co-écriture caractère par caractère dans un même champ de texte.
- Travail hors ligne puis resynchronisation avec le serveur.
- Plusieurs espaces de travail sur un même serveur (un serveur = un espace).
- Connexion par fournisseur d'identité (SSO, OIDC), commentaires et messagerie entre membres.
- Service hébergé par nous : chacun héberge son serveur.

## À éviter absolument

- Une clé de modèle ou un jeton de connecteur qui arrive sur le poste ou dans le navigateur d'un membre.
- Une modification perdue en silence parce que deux personnes ont enregistré le même élément.
- Une régression du mode local (performances, fonctions, données).
- Un membre qui obtient, par un agent doté d'outils fichiers ou shell, un accès libre à la machine serveur.

## Contraintes relevées dans le code

- `src-tauri` et `agentforge-server` partagent déjà le moteur : `AppState = forge_runtime::Runtime`.
- L'interface appelle environ 120 commandes Tauri (`ui/src/lib/api.ts`, un seul point d'entrée `invoke`), dont deux en flux (`Channel`). Leur code vit dans `src-tauri/src/commands/*.rs`, lié à `tauri::State`.
- Les événements en direct (`BusEvent` : étapes, texte en cours, validations, fin de tâche) passent par un bus interne puis l'événement Tauri `forge:event` ; le store `ui/src/stores/live.ts` les consomme.
- `agentforge-server` (axum 0.8) expose une petite API HTTP protégée par une clé unique, et lit les secrets dans des variables d'environnement. Sur le poste, les secrets sont dans le trousseau du système (`forge_core::secrets::SecretStore`).
- Un journal d'audit existe (migration `0016_audit_log.sql`), sans notion d'auteur humain.
- Certaines commandes n'ont de sens que sur un poste : choisir un dossier, ouvrir un fichier, sauvegardes locales, restauration.
- Disque du poste de développement presque plein : pas de dépendance lourde, compilation avec `CARGO_INCREMENTAL=0`.

## Approches considérées

**A. Serveur d'équipe (retenue par le propriétaire).** Le serveur Docker devient l'espace commun ; l'application de bureau s'y connecte, ou un navigateur. Disponible poste éteint, une seule console donc identique pour tous, clés saisies une fois, droits par personne. Coût : un serveur à héberger, et tout le trafic interface-moteur à faire passer par le réseau.

**B. Le poste du propriétaire héberge la session.** Rien à héberger en permanence, mais tout s'arrête poste éteint, il faut quand même un relais tiers pour être joignable, et les clés personnelles servent à tous. Presque le même chantier réseau pour un résultat plus fragile.

**C. Pair à pair avec synchronisation des bases.** Écartée : conflits fréquents, consoles partagées impossibles sans relais, clés par personne.

## Conception

### 1. Un seul jeu de commandes, deux transports

Le corps des commandes quitte `src-tauri` pour un module partagé (dans `forge-runtime`), sous la forme de fonctions ordinaires `(runtime, appelant, arguments) -> résultat`. L'« appelant » porte l'identité et le rôle ; en local c'est un appelant unique aux pleins droits.

- **Local** : les commandes Tauri deviennent des enveloppes d'une ligne. Rien ne change pour l'utilisateur.
- **Équipe** : le serveur expose `POST /api/rpc/{commande}` (arguments et résultats JSON identiques à ceux de Tauri) et un **WebSocket** `/api/live` pour les événements et les commandes en flux.

Côté interface, `api.ts` ne dépend plus de `invoke` mais d'un transport choisi au démarrage : Tauri, ou HTTP + WebSocket. Le reste de l'interface ne change pas. Le serveur sert aussi l'interface compilée, ce qui donne l'accès par navigateur.

Les commandes propres au poste (sélecteur de dossier, sauvegardes locales, trousseau) sont classées : *indisponibles en équipe* (masquées), ou *adaptées* (les chemins désignent alors l'espace de travail du serveur ; l'import et l'export passent par téléversement et téléchargement).

### 2. Comptes, invitations, groupes, rôles

- Tables nouvelles : `users`, `sessions`, `invitations`, `groups`, `group_members`, `pipeline_access`.
- Mot de passe haché avec Argon2 ; jeton de session aléatoire, stocké haché, révocable ; limitation des tentatives de connexion.
- Invitation par lien à usage unique et à durée limitée ; le premier compte créé au démarrage du serveur est le propriétaire.
- Rôles de l'espace : **Propriétaire/Administrateur** (membres, clés, paramètres), **Éditeur** (modifie et lance), **Opérateur** (lance et répond aux validations, ne modifie pas), **Lecteur** (voit tout, n'agit pas).
- Par défaut un membre voit tout l'espace, conformément à la demande de réciprocité. Un pipeline peut être restreint à des personnes ou à des groupes (`pipeline_access`).
- HTTPS assuré par un reverse proxy fourni dans `docker-compose.yml` (Caddy, certificat automatique).

### 3. Clés et secrets

En équipe, les secrets sont saisis par un administrateur dans les paramètres et conservés sur le serveur, chiffrés avec une clé maîtresse fournie au démarrage. Ils ne sont jamais renvoyés aux clients : l'interface n'affiche que « défini / non défini ». Les variables d'environnement actuelles restent acceptées.

### 4. Studio en temps réel

- **Présence** : chaque client annonce sur le WebSocket la vue, le pipeline ouvert, l'élément sélectionné et la position du pointeur sur le canevas. L'interface affiche les avatars des présents, un pointeur nommé sur le canevas et un liseré de couleur avec le nom sur l'agent ou la liaison qu'une personne a ouvert.
- **Changements** : toute commande qui modifie des données émet un événement `changed { type, id, auteur, version }`. Les clients mettent à jour l'élément concerné sans recharger. Les déplacements d'agents sur le canevas sont diffusés pendant le glissement.
- **Conflits** : chaque agent, pipeline et liaison porte un numéro de version. L'éditeur d'agent enregistre **par champ** : deux personnes qui modifient des champs différents du même agent ne se gênent pas. Sur le même champ, la dernière saisie l'emporte et l'autre personne voit « modifié par Nom » avec la possibilité de reprendre sa version. Jamais d'écrasement silencieux.

```
┌ Studio — Jira → MR ───────────────────── (S) (A) (M)  3 en ligne ┐
│   ┌─────────┐        ┌───────────┐                               │
│   │ Alice PO│───────▶│ Dev Rust  │◀─ liseré vert « Amine modifie »│
│   └─────────┘        └───────────┘                               │
│        ▲ pointeur « Meriem »                                     │
└──────────────────────────────────────────────────────────────────┘
```

### 5. Exécutions et consoles partagées

Le serveur exécute ; les `BusEvent` sont diffusés à tous les clients connectés autorisés à voir le pipeline. Un client qui arrive en cours de route rattrape l'état comme le fait déjà `hydrateLive`. Chaque tâche enregistre qui l'a lancée ; chaque validation, réponse ou arrêt enregistre qui l'a fait, et les autres le voient aussitôt (« Approuvé par Amine »). La boîte des validations est commune : une demande traitée par l'un disparaît chez tous.

### 6. Fil d'activité

Le journal d'audit reçoit l'auteur de chaque action. Un panneau « Activité » le montre en direct : modifications, lancements, validations, connexions.

### 7. Sécurité des outils d'agents

En équipe, les outils fichiers et shell s'exécutent sur le serveur. Ils sont confinés à l'espace de travail du serveur et le bac à sable Docker est imposé pour le shell ; seuls les administrateurs peuvent élargir ces limites.

### 8. Passer du local à l'équipe

Une action « Publier vers un espace d'équipe » envoie les pipelines et agents choisis (le format d'export existant) vers le serveur. Les clés ne sont pas transférées automatiquement.

## Précisions (choix du rédacteur, à corriger si besoin)

Ces points ne viennent pas du propriétaire ; ce sont mes choix, issus d'une relecture indépendante.

- **Nom du serveur** : `agentforge-server` est le binaire de `crates/forge-runtime` (pas `forge-serve`, qui publie une base de connaissance).
- **Fichiers et code des projets** : en équipe, les agents ne touchent plus aux dossiers du poste de chacun. Chaque pipeline a son dossier de travail **sur le serveur** ; le code y arrive par clonage Git (connecteurs GitHub/GitLab existants) ou par téléversement d'une archive, et repart par push ou téléchargement.
- **Bac à sable** : en équipe, l'outil shell est **refusé** si aucun bac à sable n'est disponible (plus de repli silencieux). Le `docker-compose.yml` fournit un démon Docker dédié et isolé (sidecar sans privilèges sur l'hôte) ; le socket Docker de l'hôte n'est jamais monté.
- **Pas d'écrasement silencieux dès l'étape 1** : les numéros de version et le refus d'une écriture périmée font partie du socle. L'étape 2 ajoute l'enregistrement par champ et l'affichage en direct.
- **Rôle des versions** : chaque modification envoie le champ modifié et la version connue. Si la version a changé mais pas ce champ, la modification est fusionnée. Si ce champ a changé, la dernière saisie l'emporte et l'autre personne est prévenue. Pipelines et liaisons suivent la même règle. Les autres données (skills, connaissances, paramètres, bibliothèque) restent en « dernier enregistrement », avec un événement `changed`. Le mode local utilise les mêmes commandes.
- **Comptes avant l'étape 4** : dès l'étape 1, l'administrateur crée les comptes à la main et les quatre rôles sont appliqués (chaque commande est rangée dans lire / lancer / modifier / administrer). L'étape 4 ajoute les liens d'invitation, les groupes et la restriction par pipeline.
- **Portée d'une restriction de pipeline** : le pipeline, ses exécutions, ses événements en direct, sa mémoire et ses entrées d'activité. Les agents, partagés entre pipelines, restent visibles. Les administrateurs voient tout.
- **Fournisseur « Claude Code (abonnement) »** : masqué en équipe (il utiliserait l'abonnement d'une seule personne pour tous).
- **Clé d'API unique existante** : conservée pour les déclencheurs et intégrations, comme un compte de service au rôle Opérateur, noté « API » dans l'activité.
- **Base existante** : mise à niveau sur place par migration ; les données existantes appartiennent à l'espace. Le premier compte propriétaire se crée avec un jeton d'installation fourni au démarrage du serveur, pas au premier venu.

## Étapes de livraison

Chaque étape est utilisable seule et laisse le mode local intact.

1. **Socle** : commandes partagées, RPC + WebSocket, comptes et connexion, mode « Rejoindre un espace d'équipe » dans l'application, interface servie au navigateur, secrets côté serveur. À ce stade on travaille déjà à plusieurs sur les mêmes données et l'on voit les mêmes consoles, sans présence ni mise à jour instantanée du canevas.
2. **Studio en temps réel** : présence, pointeurs, noms, événements `changed`, enregistrement par champ et gestion des conflits.
3. **Exécutions nominatives et fil d'activité**.
4. **Invitations, groupes, rôles fins et restriction par pipeline**.
5. **Publication local → équipe** et documentation d'hébergement.

## Laissé au réalisateur

Format exact des messages WebSocket, découpage des fichiers, cadence de diffusion du pointeur, couleurs attribuées aux personnes, stratégie de reconnexion, tests.

## Vérification attendue

- Tests Rust : authentification, droits par rôle sur chaque commande, versions et conflits, diffusion des événements.
- Deux clients connectés au même serveur local : modification visible chez l'autre, même console, validation commune.
- Mode local : suite de tests existante et parcours habituel inchangés.
