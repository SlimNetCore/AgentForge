//! Description OpenAPI 3 de l'API, servie sur `/openapi.json` et affichée par Swagger UI sur `/docs`.

use serde_json::{json, Value};

use crate::AppConfig;

fn json_body(schema: &str) -> Value {
    json!({ "required": true, "content": { "application/json": { "schema": { "$ref": format!("#/components/schemas/{schema}") } } } })
}

fn json_ok(description: &str, schema: Value) -> Value {
    json!({ "description": description, "content": { "application/json": { "schema": schema } } })
}

fn reference(schema: &str) -> Value {
    json!({ "$ref": format!("#/components/schemas/{schema}") })
}

fn errors(codes: &[(&str, &str)]) -> serde_json::Map<String, Value> {
    codes.iter().map(|(code, text)| ((*code).to_owned(), json_ok(text, reference("Error")))).collect()
}

fn responses(ok: Value, extra: &[(&str, &str)]) -> Value {
    let mut map = errors(extra);
    map.insert("200".into(), ok);
    Value::Object(map)
}

pub fn spec(config: &AppConfig, protected: bool) -> Value {
    let auth = [("401", "Clé d'API absente ou invalide.")];
    let upstream = [("401", "Clé d'API absente ou invalide."), ("400", "Requête invalide."), ("404", "Agent inconnu."), ("502", "Modèle de langage ou d'embedding injoignable (clé absente, service arrêté…).")];
    let security = if protected { json!([{ "ApiKey": [] }, { "Bearer": [] }]) } else { json!([]) };
    let intro = if config.description.trim().is_empty() { String::new() } else { format!("{}\n\n", config.description.trim()) };

    json!({
        "openapi": "3.0.3",
        "info": {
            "title": format!("{} — API", config.name),
            "version": env!("CARGO_PKG_VERSION"),
            "description": format!(
                "{intro}API d'une application exportée par AgentForge : des agents spécialisés qui répondent à partir de leurs bases de connaissance.\n\n\
                 - `POST /api/chat` : question → réponse complète avec ses sources.\n\
                 - `POST /api/chat/stream` : la même réponse, mot à mot (Server-Sent Events).\n\
                 - `POST /api/search` : les extraits les plus pertinents, sans appel au modèle de langage.\n\n\
                 {}",
                if protected { "Cette instance exige une clé : en-tête `X-API-Key: <clé>` ou `Authorization: Bearer <clé>` (bouton **Authorize**)." } else { "Cette instance n'exige pas de clé d'API. Définissez la variable d'environnement `AGENTFORGE_API_KEY` avant de l'exposer hors de votre machine." }
            )
        },
        "servers": [{ "url": "/" }],
        "security": security,
        "tags": [
            { "name": "Chat", "description": "Interroger un agent sur ses bases de connaissance." },
            { "name": "Connaissance", "description": "Rechercher dans les bases et les tenir à jour." },
            { "name": "Application", "description": "Agents disponibles et état du service." }
        ],
        "paths": {
            "/api/health": { "get": {
                "tags": ["Application"], "summary": "État du service", "operationId": "health", "security": [],
                "responses": { "200": json_ok("Le service répond.", reference("Health")) }
            }},
            "/api/info": { "get": {
                "tags": ["Application"], "summary": "Nom de l'application et agent par défaut", "operationId": "info",
                "responses": responses(json_ok("Informations générales.", reference("Info")), &auth)
            }},
            "/api/agents": { "get": {
                "tags": ["Application"], "summary": "Agents de l'application et leurs bases de connaissance", "operationId": "listAgents",
                "responses": responses(json_ok("Liste des agents.", json!({ "type": "array", "items": reference("Agent") })), &auth)
            }},
            "/api/agents/{id}/files": { "get": {
                "tags": ["Connaissance"], "summary": "Fichiers indexés qu'un agent peut interroger", "operationId": "agentFiles",
                "description": "Chemins exacts, utilisables dans le champ `files` de `/api/chat` pour limiter la recherche.",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" }, "description": "Identifiant ou nom de l'agent." }],
                "responses": responses(json_ok("Chemins des fichiers.", json!({ "type": "array", "items": { "type": "string" } })), &[("401", "Clé d'API ou de widget absente ou invalide."), ("404", "Agent inconnu.")])
            }},
            "/api/chat": { "post": {
                "tags": ["Chat"], "summary": "Poser une question (réponse complète)", "operationId": "chat",
                "description": "Recherche les extraits pertinents dans les bases de l'agent, puis fait répondre le modèle en citant ses sources `[n]`.",
                "requestBody": json_body("ChatRequest"),
                "responses": responses(json_ok("Réponse et sources.", reference("ChatReply")), &upstream)
            }},
            "/api/chat/stream": { "post": {
                "tags": ["Chat"], "summary": "Poser une question (réponse en flux)", "operationId": "chatStream",
                "description": "Même requête que `/api/chat`. La réponse est un flux `text/event-stream` :\n\n\
                    - `event: sources` — `{\"type\":\"sources\",\"citations\":[…]}`, envoyé en premier ;\n\
                    - `event: delta` — `{\"type\":\"delta\",\"text\":\"…\"}`, un fragment de la réponse ;\n\
                    - `event: done` — fin de la réponse ;\n\
                    - `event: error` — `{\"type\":\"error\",\"message\":\"…\"}`.",
                "requestBody": json_body("ChatRequest"),
                "responses": responses(json!({ "description": "Flux d'événements.", "content": { "text/event-stream": { "schema": { "type": "string" } } } }), &upstream)
            }},
            "/api/search": { "post": {
                "tags": ["Connaissance"], "summary": "Rechercher des extraits", "operationId": "search",
                "description": "Renvoie les extraits les plus proches de la requête dans les bases de l'agent, sans appeler le modèle de langage.",
                "requestBody": json_body("SearchRequest"),
                "responses": responses(json_ok("Extraits classés du plus proche au plus éloigné.", json!({ "type": "array", "items": reference("SearchHit") })), &upstream)
            }},
            "/api/knowledge": { "get": {
                "tags": ["Connaissance"], "summary": "Bases de connaissance embarquées", "operationId": "listKnowledge",
                "responses": responses(json_ok("Bases et volumes indexés.", json!({ "type": "array", "items": reference("KnowledgeBase") })), &auth)
            }},
            "/api/knowledge/{id}/index": { "post": {
                "tags": ["Connaissance"], "summary": "Réindexer une base depuis sa source", "operationId": "reindexKnowledge",
                "description": "Indexation incrémentale : seuls les fichiers nouveaux ou modifiés sont traités. La source (dossier, dépôt) doit être accessible depuis la machine qui exécute ce serveur.",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" }, "description": "Identifiant de la base." }],
                "responses": responses(json_ok("Bilan de l'indexation.", reference("IndexReport")), &[("401", "Clé d'API absente ou invalide."), ("404", "Base inconnue."), ("502", "Source ou modèle d'embedding injoignable.")])
            }}
        },
        "components": {
            "securitySchemes": {
                "ApiKey": { "type": "apiKey", "in": "header", "name": "X-API-Key" },
                "Bearer": { "type": "http", "scheme": "bearer" }
            },
            "schemas": {
                "Error": { "type": "object", "required": ["error"], "properties": { "error": { "type": "string" } } },
                "Health": { "type": "object", "properties": { "status": { "type": "string", "example": "ok" }, "name": { "type": "string" }, "version": { "type": "string" } } },
                "Info": { "type": "object", "properties": {
                    "name": { "type": "string" }, "description": { "type": "string" },
                    "default_agent": { "type": "string", "nullable": true, "description": "Identifiant de l'agent utilisé quand la requête n'en nomme pas." },
                    "version": { "type": "string" }
                }},
                "KnowledgeBase": { "type": "object", "properties": {
                    "id": { "type": "string" }, "name": { "type": "string" },
                    "embedding_model": { "type": "string", "example": "ollama:nomic-embed-text" },
                    "files": { "type": "integer", "description": "Fichiers indexés." },
                    "chunks": { "type": "integer", "description": "Extraits indexés." }
                }},
                "Agent": { "type": "object", "properties": {
                    "id": { "type": "string" }, "name": { "type": "string" }, "role": { "type": "string" },
                    "provider": { "type": "string", "enum": ["anthropic", "openai", "ollama", "gemini", "claude_code"] },
                    "model": { "type": "string" },
                    "knowledge_bases": { "type": "array", "items": reference("KnowledgeBase") }
                }},
                "Turn": { "type": "object", "required": ["role", "content"], "properties": {
                    "role": { "type": "string", "enum": ["user", "assistant"] }, "content": { "type": "string" }
                }},
                "ChatRequest": { "type": "object", "required": ["question"], "properties": {
                    "agent": { "type": "string", "description": "Identifiant ou nom de l'agent. Absent : agent par défaut." },
                    "question": { "type": "string", "example": "Quelles sont les conditions de résiliation ?" },
                    "history": { "type": "array", "items": reference("Turn"), "description": "Échanges précédents, du plus ancien au plus récent." },
                    "files": { "type": "array", "items": { "type": "string" }, "description": "Limiter la recherche à ces fichiers (chemins exacts, voir `/api/agents/{id}/files`). Vide : tous." },
                    "kbs": { "type": "array", "items": { "type": "string" }, "description": "Limiter la recherche à ces bases parmi celles de l'agent. Vide : toutes. Une base hors accès de l'agent est ignorée." },
                    "wide": { "type": "boolean", "description": "Davantage d'extraits pour cette question." },
                    "rerank": { "type": "boolean", "description": "Re-classer les extraits avec le modèle (plus précis, une requête de plus)." }
                }},
                "Citation": { "type": "object", "properties": {
                    "index": { "type": "integer", "description": "Numéro [n] utilisé dans la réponse." },
                    "path": { "type": "string" }, "start_line": { "type": "integer" }, "end_line": { "type": "integer" },
                    "snippet": { "type": "string" }
                }},
                "ChatReply": { "type": "object", "properties": {
                    "agent": { "type": "string" }, "answer": { "type": "string" },
                    "citations": { "type": "array", "items": reference("Citation") }
                }},
                "SearchRequest": { "type": "object", "required": ["query"], "properties": {
                    "agent": { "type": "string", "description": "Identifiant ou nom de l'agent. Absent : agent par défaut." },
                    "query": { "type": "string" },
                    "k": { "type": "integer", "minimum": 1, "maximum": 50, "default": 6, "description": "Nombre d'extraits voulus." }
                }},
                "SearchHit": { "type": "object", "properties": {
                    "path": { "type": "string" }, "start_line": { "type": "integer" }, "end_line": { "type": "integer" },
                    "content": { "type": "string" },
                    "distance": { "type": "number", "description": "Distance entre vecteurs normalisés : plus petit = plus proche." },
                    "knowledge_base_id": { "type": "string" }
                }},
                "IndexReport": { "type": "object", "properties": {
                    "files_indexed": { "type": "integer" }, "files_unchanged": { "type": "integer" }, "files_removed": { "type": "integer" },
                    "chunks_added": { "type": "integer" },
                    "files_skipped": { "type": "array", "items": { "type": "string" } },
                    "files_ocr": { "type": "array", "items": { "type": "string" } },
                    "seconds": { "type": "number" }, "cancelled": { "type": "boolean" }
                }}
            }
        }
    })
}
