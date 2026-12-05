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

## Où sont mes données ?

La base `agentforge.db` se trouve dans le dossier de données de l'application (sous Windows : `%APPDATA%\dev.agentforge.app\`). Des sauvegardes automatiques sont créées dans le sous-dossier `sauvegardes/` ; voir [Export, import et sauvegardes](export-import.md).
