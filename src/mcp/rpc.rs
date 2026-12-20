//! Plomberie MCP générique : tout ce qui ne dépend pas des outils d'un
//! service.
//!
//! Deux serveurs MCP s'en servent : celui de dashu (`crate::mcp`) et celui de
//! la mémoire de Claude (`crate::memoire::serveur::mcp`). Ici : la
//! description d'un outil (`Tool`, `Kind`) et sa mise en forme pour
//! `tools/list`, les résultats d'outil (`success`, `failure`), les réponses
//! JSON-RPC (un appel de fonction écrit en JSON) et la négociation de la
//! version du protocole.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

/// Versions du protocole que dashu sait parler, de la plus récente à la plus
/// ancienne. Un client qui en demande une autre reçoit la plus récente.
pub const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// Codes d'erreur de JSON-RPC 2.0.
pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;

/// La version du protocole à parler : celle que le client demande si on la
/// connaît, sinon la plus récente.
pub fn negotiate(asked: Option<&str>) -> &'static str {
    asked
        .and_then(|asked| PROTOCOL_VERSIONS.iter().find(|v| **v == asked).copied())
        .unwrap_or(PROTOCOL_VERSIONS[0])
}

/// Nature d'un outil, traduite en annotations MCP.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Ne change rien.
    Read,
    /// Crée ou modifie, sans rien perdre.
    Write,
    /// Supprime, remplace ou fait sortir d'un espace partagé.
    Destructive,
}

/// Description d'un outil, telle que `tools/list` la publie.
pub struct Tool {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub kind: Kind,
    /// Propriétés du schéma d'entrée (JSON Schema).
    pub properties: fn() -> Value,
    pub required: &'static [&'static str],
}

/// Réponse à `tools/list` : un tableau, un objet par outil, avec son schéma
/// d'entrée (aucune propriété inconnue admise) et ses annotations.
pub fn list<'a>(tools: impl IntoIterator<Item = &'a Tool>) -> Value {
    Value::Array(
        tools
            .into_iter()
            .map(|tool| {
                let (read_only, destructive) = match tool.kind {
                    Kind::Read => (true, false),
                    Kind::Write => (false, false),
                    Kind::Destructive => (false, true),
                };
                json!({
                    "name": tool.name,
                    "title": tool.title,
                    "description": tool.description,
                    "inputSchema": {
                        "type": "object",
                        "properties": (tool.properties)(),
                        "required": tool.required,
                        "additionalProperties": false,
                    },
                    "annotations": {
                        "title": tool.title,
                        "readOnlyHint": read_only,
                        "destructiveHint": destructive,
                        "idempotentHint": read_only,
                        "openWorldHint": false,
                    },
                })
            })
            .collect(),
    )
}

/// Résultat d'outil réussi : la réponse de l'API, en JSON.
pub fn success(value: Value) -> Value {
    json!({
        "content": [{ "type": "text", "text": serde_json::to_string_pretty(&value).unwrap_or_default() }],
        "isError": false,
    })
}

/// Résultat d'outil réussi, en texte brut (réponses compactes).
pub fn success_text(text: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false,
    })
}

/// Résultat d'outil en erreur : le message de l'API, que Claude peut lire.
pub fn failure(message: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": message }],
        "isError": true,
    })
}

/// Réponse JSON-RPC réussie.
pub fn result(id: &Value, result: Value) -> Response {
    Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
}

/// Réponse JSON-RPC en erreur.
pub fn error(id: &Value, code: i64, message: impl Into<String>) -> Response {
    Json(json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message.into() },
    }))
    .into_response()
}

/// Erreur HTTP (hors JSON-RPC) : `{ "error": message }`.
pub fn http_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiation_keeps_known_version() {
        assert_eq!(negotiate(Some("2024-11-05")), "2024-11-05");
        assert_eq!(negotiate(Some("2025-03-26")), "2025-03-26");
    }

    #[test]
    fn negotiation_falls_back_to_latest() {
        assert_eq!(negotiate(Some("1999-01-01")), PROTOCOL_VERSIONS[0]);
        assert_eq!(negotiate(None), PROTOCOL_VERSIONS[0]);
    }

    #[test]
    fn list_describes_tools() {
        const TOOLS: &[Tool] = &[Tool {
            name: "x",
            title: "X",
            description: "d",
            kind: Kind::Destructive,
            properties: || json!({ "a": { "type": "string" } }),
            required: &["a"],
        }];
        let listed = list(TOOLS);
        let tool = &listed[0];
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        assert_eq!(tool["inputSchema"]["required"], json!(["a"]));
        assert_eq!(tool["annotations"]["destructiveHint"], true);
        assert_eq!(tool["annotations"]["readOnlyHint"], false);
    }

    #[test]
    fn results_flag_errors() {
        assert_eq!(success(json!({}))["isError"], false);
        assert_eq!(success_text("ok")["content"][0]["text"], "ok");
        assert_eq!(failure("non")["isError"], true);
    }
}
