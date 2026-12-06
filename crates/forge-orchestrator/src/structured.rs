//! Sorties structurées : la réponse finale d'un agent doit être un JSON conforme au schéma réglé sur l'agent.
//!
//! La vérification couvre l'essentiel de JSON Schema : `type`, `required`, `properties`, `items`, `enum`,
//! `minItems`, `additionalProperties: false`. Une réponse non conforme est renvoyée à l'agent avec la liste
//! des écarts ; les agents suivants reçoivent alors un JSON propre, sans texte autour.

use forge_core::models::AgentOptions;
use serde_json::Value;

/// Nombre de corrections demandées à l'agent avant d'abandonner.
pub const MAX_CORRECTIONS: usize = 2;
/// Nombre d'écarts rapportés à l'agent (au-delà, la liste n'aide plus).
const MAX_PROBLEMS: usize = 12;

/// Schéma réglé sur l'agent, s'il y en a un et qu'il est lisible.
pub fn schema_of(opts: &AgentOptions) -> Option<Value> {
    let text = opts.output_schema.as_deref().map(str::trim).filter(|s| !s.is_empty())?;
    match serde_json::from_str::<Value>(text) {
        Ok(v) if v.is_object() => Some(v),
        _ => {
            tracing::warn!("schéma de sortie illisible : ignoré");
            None
        }
    }
}

/// Consigne ajoutée à la tâche de l'agent.
pub fn instruction(schema: &Value) -> String {
    format!(
        "\n\n# Format de la réponse finale\nTa réponse finale doit être UNIQUEMENT un objet JSON valide, conforme à ce schéma, sans texte avant ni après :\n```json\n{}\n```",
        serde_json::to_string_pretty(schema).unwrap_or_default()
    )
}

/// Consigne de correction après une réponse non conforme.
pub fn correction(base_input: &str, answer: &str, problems: &str) -> String {
    format!(
        "{base_input}\n\n# Correction demandée\nTa réponse précédente n'est pas conforme au format demandé :\n{problems}\n\nTa réponse précédente :\n{answer}\n\nRends uniquement le JSON corrigé, sans refaire le travail déjà fait."
    )
}

/// Le JSON contenu dans une réponse : la réponse entière, un bloc ```json, ou le premier objet/tableau qu'elle contient.
pub fn extract_json(answer: &str) -> Option<Value> {
    let text = answer.trim();
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        return Some(v);
    }
    if let Some(start) = text.find("```") {
        let after = &text[start + 3..];
        let body = after.strip_prefix("json").unwrap_or(after);
        if let Some(end) = body.find("```")
            && let Ok(v) = serde_json::from_str::<Value>(body[..end].trim())
        {
            return Some(v);
        }
    }
    let open = text.find(['{', '['])?;
    let close = text.rfind(['}', ']'])?;
    (close > open).then(|| serde_json::from_str::<Value>(&text[open..=close]).ok()).flatten()
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "integer",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn type_matches(expected: &str, v: &Value) -> bool {
    let actual = type_name(v);
    expected == actual || (expected == "number" && actual == "integer")
}

fn walk(schema: &Value, value: &Value, path: &str, out: &mut Vec<String>) {
    if out.len() >= MAX_PROBLEMS {
        return;
    }
    let at = if path.is_empty() { "la réponse" } else { path };
    match schema.get("type") {
        Some(Value::String(t)) if !type_matches(t, value) => {
            out.push(format!("- {at} : type « {t} » attendu, « {} » reçu", type_name(value)));
            return;
        }
        Some(Value::Array(types)) if !types.iter().filter_map(Value::as_str).any(|t| type_matches(t, value)) => {
            out.push(format!("- {at} : type « {} » inattendu", type_name(value)));
            return;
        }
        _ => {}
    }
    if let Some(allowed) = schema.get("enum").and_then(Value::as_array)
        && !allowed.contains(value)
    {
        out.push(format!("- {at} : valeur {value} hors de la liste autorisée {}", Value::Array(allowed.clone())));
    }
    if let Some(obj) = value.as_object() {
        for key in schema.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            if !obj.contains_key(key) {
                out.push(format!("- {at} : champ obligatoire « {key} » absent"));
            }
        }
        let props = schema.get("properties").and_then(Value::as_object);
        for (key, v) in obj {
            let child = if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
            match props.and_then(|p| p.get(key)) {
                Some(sub) => walk(sub, v, &child, out),
                None if schema.get("additionalProperties") == Some(&Value::Bool(false)) => out.push(format!("- {child} : champ non prévu par le schéma")),
                None => {}
            }
        }
    }
    if let Some(items) = value.as_array() {
        if let Some(min) = schema.get("minItems").and_then(Value::as_u64)
            && (items.len() as u64) < min
        {
            out.push(format!("- {at} : au moins {min} élément(s) attendu(s), {} reçu(s)", items.len()));
        }
        if let Some(sub) = schema.get("items") {
            for (i, v) in items.iter().enumerate() {
                walk(sub, v, &format!("{path}[{i}]"), out);
            }
        }
    }
}

/// Écarts entre la valeur et le schéma (vide = conforme).
pub fn validate(schema: &Value, value: &Value) -> Vec<String> {
    let mut out = Vec::new();
    walk(schema, value, "", &mut out);
    out.truncate(MAX_PROBLEMS);
    out
}

/// Vérifie la réponse d'un agent. `Ok` : le JSON, seul et mis en forme. `Err` : les écarts, à renvoyer à l'agent.
pub fn check(schema: &Value, answer: &str) -> Result<String, String> {
    let Some(value) = extract_json(answer) else { return Err("- la réponse ne contient pas de JSON lisible".to_owned()) };
    let problems = validate(schema, &value);
    if problems.is_empty() { Ok(serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())) } else { Err(problems.join("\n")) }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::json;

    fn schema() -> Value {
        json!({
            "type": "object",
            "required": ["titre", "priorite", "taches"],
            "additionalProperties": false,
            "properties": {
                "titre": {"type": "string"},
                "priorite": {"enum": ["basse", "haute"]},
                "score": {"type": "number"},
                "taches": {"type": "array", "minItems": 1, "items": {"type": "object", "required": ["nom"], "properties": {"nom": {"type": "string"}, "jours": {"type": "integer"}}}}
            }
        })
    }

    #[test]
    fn json_is_found_alone_fenced_or_inside_text() {
        assert_eq!(extract_json(r#"{"a":1}"#).unwrap(), json!({"a": 1}));
        assert_eq!(extract_json("Voici :\n```json\n{\"a\": 1}\n```\nBonne lecture.").unwrap(), json!({"a": 1}));
        assert_eq!(extract_json("Résultat : [1, 2] fin").unwrap(), json!([1, 2]));
        assert!(extract_json("aucun json ici").is_none());
    }

    #[test]
    fn a_conforming_answer_is_returned_as_clean_json() {
        let answer = "Voilà :\n```json\n{\"titre\": \"T\", \"priorite\": \"haute\", \"score\": 3, \"taches\": [{\"nom\": \"a\", \"jours\": 2}]}\n```";
        let clean = check(&schema(), answer).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&clean).unwrap()["taches"][0]["nom"], "a");
        assert!(!clean.contains("Voilà"));
    }

    #[test]
    fn every_gap_is_reported_with_its_path() {
        let answer = r#"{"titre": 4, "priorite": "moyenne", "taches": [{"jours": 1.5}], "bonus": true}"#;
        let problems = check(&schema(), answer).unwrap_err();
        for expected in ["titre : type « string » attendu, « integer » reçu", "priorite : valeur \"moyenne\" hors de la liste", "taches[0] : champ obligatoire « nom » absent", "taches[0].jours : type « integer » attendu", "bonus : champ non prévu"] {
            assert!(problems.contains(expected), "{expected} manquant dans :\n{problems}");
        }
        assert_eq!(check(&schema(), r#"{"titre": "T", "priorite": "basse", "taches": []}"#).unwrap_err(), "- taches : au moins 1 élément(s) attendu(s), 0 reçu(s)");
        assert!(check(&schema(), "pas de json").unwrap_err().contains("JSON lisible"));
    }

    #[test]
    fn an_unreadable_schema_is_ignored() {
        let with = |s: &str| AgentOptions { output_schema: Some(s.to_owned()), ..AgentOptions::default() };
        assert!(schema_of(&with("  ")).is_none());
        assert!(schema_of(&with("{pas du json")).is_none());
        assert!(schema_of(&with(r#"{"type":"object"}"#)).is_some());
        assert!(schema_of(&AgentOptions::default()).is_none());
    }
}
