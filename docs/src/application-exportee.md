# Application exportée : chat, widget et iframe

*Exporter en application autonome* (bouton **Exporter** du chat de connaissance) crée un dossier qui fonctionne sans AgentForge : les agents choisis, leurs bases de connaissance indexées et `agentforge-serve`, un serveur qui contient tout. Chaque agent emporte les bases marquées « dans le chat · exportée » dans le panneau Connaissance.

Ce dossier se livre de trois façons, avec la **même interface de chat**.

| Livraison | Adresse | Usage |
|---|---|---|
| Application autonome | `http://hôte:port/` | Page de chat complète, avec historique des conversations |
| Iframe | `http://hôte:port/embed` | Le chat dans une page ou un intranet existant |
| Widget (script) | `http://hôte:port/widget.js` | Une bulle de chat flottante à ajouter à n'importe quelle application web |

L'API REST et sa documentation Swagger (`/docs`) restent disponibles pour une intégration sur mesure.

## Les fonctions du chat

Ce sont celles du chat de connaissance d'AgentForge :

- réponse **en flux**, avec des citations `[n]` cliquables qui ouvrent l'extrait (fichier, lignes) ; la **question réécrite** pour la recherche est indiquée sous la réponse ;
- **filtre de fichiers** : limiter la recherche à certains fichiers, avec une recherche dans la liste ;
- **bases interrogées** : parmi celles de l'agent (toutes par défaut), plus *plus de contexte* (25 extraits au lieu de 10) et *re-classement* par le modèle ;
- **modifier** une question envoyée, **régénérer** (aussi avec plus de contexte), **arrêter**, **copier**, noter 👍 / 👎 ;
- **exporter** la conversation en Markdown ;
- **historique** des conversations, conservé dans le navigateur de l'utilisateur (40 au plus) ; thème clair ou sombre ;
- plusieurs agents : un sélecteur apparaît dès qu'il y en a deux ou plus.

## Intégrer le chat dans une application existante

Dans la fenêtre d'export, la section **Intégration** demande :

- les **origines autorisées** : les pages (`https://intranet.exemple.fr`, `https://crm.exemple.fr`…) qui pourront afficher le chat ; une origine s'écrit `https://hôte[:port]`, sans chemin ;
- le **titre** de la bulle et sa **couleur** d'accent (facultatifs).

L'export génère une **clé de widget** aléatoire et affiche les deux extraits à copier ; le fichier `integration.html` du dossier les reprend.

```html
<!-- Bulle de chat : à coller avant </body> -->
<script src="https://assistant.exemple.fr/widget.js" data-key="CLÉ" defer></script>

<!-- Ou le chat dans la page -->
<iframe src="https://assistant.exemple.fr/embed#k=CLÉ" title="Assistant" style="width:100%;height:640px;border:0"></iframe>
```

Remplacez l'adresse par celle de votre serveur (derrière un proxy HTTPS en production). Le script accepte `data-title`, `data-accent` (couleur) et `data-position="left"`. Le chat s'ouvre dans une iframe : les styles de votre page ne l'affectent pas, et il n'affecte pas les vôtres.

### Sécurité

- La **clé de widget** est publique par nature (elle est dans la page de votre application). Elle n'ouvre que le chat (`/api/info`, `/api/agents`, fichiers d'un agent, `/api/chat`, `/api/chat/stream`) : jamais la recherche brute, la liste des bases ni la réindexation, qui restent réservées à la clé d'API (`AGENTFORGE_API_KEY`). Dans l'iframe, elle passe dans le fragment d'URL (`#k=…`) : elle n'est jamais envoyée dans une requête de page.
- Les **origines autorisées** sont vérifiées par le serveur : une requête de navigateur qui ne vient ni du serveur lui-même ni d'une origine déclarée est refusée (403), et les en-têtes CORS ne sont renvoyés que pour les origines déclarées. La page `/embed` n'accepte d'être mise en iframe que par ces origines (`frame-ancestors`) ; la page `/` ne l'accepte par personne d'autre qu'elle-même.
- Définissez **`AGENTFORGE_API_KEY`** dès que le serveur est joignable depuis le réseau : sans elle, l'API reste ouverte à toute machine qui peut atteindre le serveur, et la clé de widget n'est pas exigée.
- Les origines se modifient après coup dans `agentforge-app.json`, bloc `widget` (`key`, `origins`, `title`, `accent`, `greeting`, `position`) ; redémarrez le serveur. Pour changer la clé, remplacez `key` (et la valeur `data-key` des pages).
- Un utilisateur du chat voit toutes les bases de l'agent, et lui seul : l'accès n'est jamais élargi par la demande (une base hors accès est ignorée).

## Ce que le serveur ajoute à l'API

- `GET /api/agents/{id}/files` : les fichiers indexés que l'agent peut interroger (pour le filtre).
- `POST /api/chat` et `/api/chat/stream` acceptent en plus `files`, `kbs`, `wide` et `rerank` (voir `/docs`).
- En-tête `X-Widget-Key` : la clé du widget, en plus de `X-API-Key` / `Authorization: Bearer`.
