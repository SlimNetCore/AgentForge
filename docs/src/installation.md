# Installation et premier lancement

## Installer l'application

Téléchargez le paquet correspondant à votre système depuis la page **Releases** du dépôt GitHub (produit par l'action *Paquets*) :

| Système | Fichier |
|---|---|
| Windows | `AgentForge_x.y.z_x64-setup.exe` ou `.msi` |
| Linux | `.AppImage`, `.deb` ou `.rpm` |
| macOS | `.dmg` (Apple Silicon et Intel) |

## Lancer depuis les sources

Prérequis : [Rust](https://rustup.rs), [Node.js](https://nodejs.org) 20+, et les [prérequis Tauri](https://tauri.app/start/prerequisites/) de votre système.

```powershell
cd ui
npm ci
cd ..
./ui/node_modules/.bin/tauri dev
```

L'interface est servie sur `http://localhost:1420`. Ouverte dans un navigateur simple, elle utilise un *backend simulé* (utile pour développer l'interface) ; la vraie application utilise la base SQLite locale et les vrais modèles.

## Premier lancement

1. Ouvrez **Connecteurs & Paramètres** et renseignez la clé API du fournisseur choisi (OpenAI, Anthropic, Gemini). Les clés sont rangées dans le **trousseau du système** (Windows Credential Manager, Keychain, Secret Service) : elles ne sont jamais écrites dans la base ni dans les exports.
2. Avec **Ollama**, aucune clé : installez Ollama et téléchargez un modèle (`ollama pull qwen2.5-coder`).
3. Avec **Claude Code**, connectez-vous une fois dans un terminal (`claude`) : AgentForge utilise ensuite votre abonnement via la ligne de commande.
4. Retournez au **Studio** : un état vide guidé vous propose de créer un pipeline à partir d'un modèle, ou ouvrez l'**Assistant** pour en faire construire un.

### Le guide « Premiers pas »

Sur une installation neuve, un bandeau **Premiers pas** reste affiché en haut de la fenêtre tant que les quatre étapes ne sont pas faites. Chaque étape se coche toute seule, d'après l'état réel de l'application :

1. **Connecter un modèle** : une clé d'API est enregistrée (ou un agent utilise Ollama ou Claude Code, qui n'en demandent pas).
2. **Créer un pipeline** : le bouton ouvre directement les modèles prêts à l'emploi.
3. **Lancer une exécution** : depuis le Studio, bouton « Lancer ».
4. **Lire le suivi** : ouvrez le suivi une fois qu'une exécution existe.

Le bandeau n'affiche que l'étape en cours, avec son bouton. La croix le masque ; pour le revoir, ouvrez la palette (`Ctrl+K`) et choisissez **Afficher le guide de premiers pas**. Il ne s'affiche pas sur une installation déjà utilisée.

Les écrans encore vides (suivi, tableau de bord) expliquent ce qu'ils montreront et proposent l'action qui les remplit.

## Où sont mes données ?

La base `agentforge.db` se trouve dans le dossier de données de l'application (sous Windows : `%APPDATA%\dev.agentforge.app\`). Des sauvegardes automatiques sont créées dans le sous-dossier `sauvegardes/` ; voir [Export, import et sauvegardes](export-import.md).
