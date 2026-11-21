//! `GET /api/leaks` and `PUT /api/leaks/{id}`: findings masked, hidden in the stored text, or
//! dismissed wherever the same value appears; the clear value is never in an answer.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::needless_pass_by_value,
    unreachable_pub,
    reason = "integration test: a panic is a test failure, and helpers are crate-private anyway"
)]

mod common;

use common::{Api, api};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

/// Synthetic, built at run time so no file holds a key-shaped string.
fn key() -> String {
    "sk-proj-".to_owned() + "q8Zt2Lw9XkP4vR7mN3cBy6Hd"
}

async fn prompt(api: &Api, prompt_id: &str, text: &str) {
    api.ingest("claude-code", json!({"hook_event_name": "UserPromptSubmit", "prompt_id": prompt_id, "session_id": "s", "prompt": text}))
        .await;
}

fn ids(list: &Value) -> Vec<String> {
    list.as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap().to_owned()).collect()
}

async fn decide(api: &Api, id: &str, state: Value) -> common::Resp {
    api.put(&format!("/api/leaks/{id}")).dashboard().json(json!({ "state": state })).send().await
}

#[tokio::test]
async fn a_finding_is_listed_masked_with_what_was_checked() {
    let api = api();
    prompt(&api, "p1", &format!("use {} please", key())).await;
    let board = api.json("/api/leaks").await;
    assert_eq!(board["open"][0]["kind"], "OpenAI API key");
    assert_eq!(board["open"][0]["masked"], "sk-…y6Hd");
    assert_eq!(board["open"][0]["place"], "prompt");
    assert_eq!(board["checked"]["prompts"], 1);
    assert!(!board.to_string().contains("q8Zt2Lw9XkP4vR7mN3cB"), "never the clear value");
}

#[tokio::test]
async fn not_sensitive_dismisses_the_value_everywhere_and_can_be_undone() {
    let api = api();
    prompt(&api, "p1", &format!("use {}", key())).await;
    prompt(&api, "p2", &format!("again {}", key())).await;
    let open = ids(&api.json("/api/leaks").await["open"]);
    assert_eq!(open.len(), 2);

    let saved = decide(&api, &open[0], json!("not_sensitive")).await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    let board = api.json("/api/leaks").await;
    assert_eq!((board["open"].as_array().unwrap().len(), ids(&board["dismissed"]).len()), (0, 2), "the same value in another prompt too");

    assert_eq!(decide(&api, &open[0], Value::Null).await.status, 200);
    assert_eq!(ids(&api.json("/api/leaks").await["open"]).len(), 2);
}

#[tokio::test]
async fn hidden_replaces_the_value_in_what_the_reader_gets_and_stays_listed() {
    let api = api();
    prompt(&api, "p1", &format!("use {} please", key())).await;
    let id = ids(&api.json("/api/leaks").await["open"])[0].clone();

    let saved = decide(&api, &id, json!("hidden")).await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    assert!(saved.json()["updated"].as_u64().unwrap() >= 1);

    let prompts = api.json("/api/prompts").await;
    let detail = api.json(&format!("/api/prompts/{}", prompts[0]["id"])).await;
    assert!(!detail.to_string().contains("q8Zt2Lw9XkP4vR7mN3cB"), "the value is gone from the stored text");
    assert!(detail.to_string().contains("[hidden OpenAI API key]"));
    let board = api.json("/api/leaks").await;
    assert_eq!((ids(&board["open"]).len(), ids(&board["hidden"])), (0, vec![id]));
    assert_eq!(board["hidden"][0]["masked"], "sk-…y6Hd");
}

#[tokio::test]
async fn an_unknown_finding_a_bad_body_and_a_write_without_the_header_are_refused() {
    let api = api();
    assert_eq!(decide(&api, "0123456789abcdef", json!("not_sensitive")).await.status, 404);
    assert_eq!(decide(&api, "0123456789abcdef", Value::Null).await.status, 404);
    assert_eq!(decide(&api, "0123456789abcdef", json!("maybe")).await.status, 422);
    let bare = api.put("/api/leaks/0123456789abcdef").json(json!({"state": "hidden"})).send().await;
    assert_eq!(bare.status, 403);
}

#[tokio::test]
async fn a_value_on_the_allow_list_is_never_shown() {
    let api = api();
    prompt(&api, "p1", "mail marie.curie@dupont.io about it").await;
    assert_eq!(ids(&api.json("/api/leaks").await["open"]).len(), 1);
    let saved = api.put("/api/settings").dashboard().json(json!({"leak_allow": ["Marie.Curie@dupont.io"]})).send().await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    assert_eq!(api.json("/api/leaks").await["open"], json!([]));
}

#[tokio::test]
async fn a_word_of_your_own_list_becomes_a_finding_you_can_hide() {
    let api = api();
    prompt(&api, "p1", "ship Project Falcon today").await;
    assert_eq!(api.json("/api/leaks").await["open"], json!([]));
    let saved = api.put("/api/settings").dashboard().json(json!({"private_terms": "project falcon"})).send().await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    let board = api.json("/api/leaks").await;
    assert_eq!((&board["open"][0]["kind"], &board["open"][0]["masked"]), (&json!("private term"), &json!("P…")));
    let id = ids(&board["open"])[0].clone();
    assert_eq!(decide(&api, &id, json!("hidden")).await.status, 200);
    let prompts = api.json("/api/prompts").await;
    let detail = api.json(&format!("/api/prompts/{}", prompts[0]["id"])).await.to_string();
    assert!(detail.contains("[hidden private term]") && !detail.contains("Falcon"), "{detail}");
}

#[tokio::test]
async fn open_findings_lead_worth_a_look_and_count_in_the_key_figures() {
    let api = api();
    prompt(&api, "p1", &format!("use {}", key())).await;
    let feed = api.json("/api/attention").await;
    assert_eq!(feed["worth_a_look"][0]["kind"], "possible_leak");
    assert_eq!(feed["worth_a_look"][0]["action"]["type"], "hide_values");
    assert_eq!(feed["worth_a_look"][0]["target"], json!({"page": "leaks"}));
    assert_eq!(api.json_with("/api/stats", &[("key_figures", "true")]).await["possible_leaks"], 1);
}

#[tokio::test]
async fn a_hidden_value_is_gone_from_the_reader_and_from_an_export() {
    let api = api();
    // A phone number: exports do not hide it on their own, so only Hide removes it.
    prompt(&api, "p1", "call me on +49 30 1234567 tomorrow").await;
    let id = ids(&api.json("/api/leaks").await["open"])[0].clone();
    assert_eq!(decide(&api, &id, json!("hidden")).await.status, 200);

    let prompts = api.json("/api/prompts").await;
    let detail = api.json(&format!("/api/prompts/{}", prompts[0]["id"])).await.to_string();
    assert!(!detail.contains("1234567") && detail.contains("[hidden phone number]"), "{detail}");
    let export = api.get("/api/export/session").query(&[("id", "s"), ("format", "json"), ("prompt_text", "true")]).send().await;
    assert_eq!(export.status, 200, "{}", export.text());
    assert!(!export.text().contains("1234567") && export.text().contains("[hidden phone number]"), "{}", export.text());
}

#[tokio::test]
async fn a_decision_tells_whoever_shows_the_open_findings() {
    let api = api();
    prompt(&api, "p1", &format!("use {}", key())).await;
    let id = ids(&api.json("/api/leaks").await["open"])[0].clone();
    let mut notices = api.service().bus().subscribe();
    assert_eq!(decide(&api, &id, json!("not_sensitive")).await.status, 200);
    assert!(notices.try_next().is_some(), "a reload notice after the decision");
}

// --- where a finding is in its turn -------------------------------------------------------------------

async fn tool_event(api: &Api, tool: &str, input: Value, response: Value) {
    let payload = json!({"hook_event_name": "PostToolUse", "prompt_id": "p1", "session_id": "s", "tool_name": tool, "tool_input": input, "tool_response": response});
    api.ingest("claude-code", payload).await;
}

/// The spot of the only open finding of `kind`, and the turn's detail.
async fn spot_of(api: &Api, kind: &str) -> (Value, Value) {
    let board = api.json("/api/leaks").await;
    let leak = board["open"].as_array().unwrap().iter().find(|l| l["kind"] == kind).expect("a finding of that kind").clone();
    let spot = api.json(&format!("/api/leaks/{}/spot", leak["id"].as_str().unwrap())).await;
    (spot, api.json(&format!("/api/prompts/{}", leak["prompt"])).await)
}

/// The text the spot points at, cut as JavaScript would (UTF-16 indexes), from the event the
/// reader already has.
fn pointed(detail: &Value, spot: &Value) -> String {
    let event = detail["events"].as_array().unwrap().iter().find(|e| e["id"] == spot["event"]).expect("the spot's event");
    let text: Vec<u16> = event["raw"].pointer(spot["pointer"].as_str().unwrap()).unwrap().as_str().unwrap().encode_utf16().collect();
    let at = |key: &str| usize::try_from(spot[key].as_u64().unwrap()).unwrap();
    let (start, end) = (at("start"), at("end"));
    String::from_utf16(&text[start..end]).unwrap()
}

#[tokio::test]
async fn a_finding_in_a_tool_output_points_at_its_event_string_and_range() {
    let api = api();
    prompt(&api, "p1", "check the config").await;
    tool_event(&api, "Bash", json!({"command": "cat config"}), json!({"stdout": format!("naïve 🚀 line\nOPENAI={}\n", key())})).await;
    let (spot, detail) = spot_of(&api, "OpenAI API key").await;
    assert_eq!((spot["place"].as_str(), spot["tool"].as_str()), (Some("tool_output"), Some("Bash")));
    assert_eq!(spot["pointer"], "/tool_response/stdout");
    assert_eq!(pointed(&detail, &spot), key(), "UTF-16 offsets, past an accent and an emoji");
    assert!(!spot.to_string().contains("q8Zt2Lw9XkP4vR7mN3cB"), "never the clear value");
}

#[tokio::test]
async fn a_sensitive_file_points_at_the_path_the_tool_was_given() {
    let api = api();
    prompt(&api, "p1", "read the env").await;
    tool_event(&api, "Read", json!({"file_path": "/work/app/.env"}), json!({"file": {"content": "DEBUG=1"}})).await;
    let board = api.json("/api/leaks").await;
    let kind = board["open"][0]["kind"].as_str().expect("a sensitive file finding").to_owned();
    let (spot, detail) = spot_of(&api, &kind).await;
    assert_eq!((spot["place"].as_str(), spot["pointer"].as_str()), (Some("tool_input"), Some("/tool_input/file_path")));
    assert_eq!(pointed(&detail, &spot), ".env");
}

#[tokio::test]
async fn a_finding_in_the_prompt_points_into_its_text() {
    let api = api();
    prompt(&api, "p1", &format!("use {} please", key())).await;
    let (spot, _) = spot_of(&api, "OpenAI API key").await;
    assert_eq!(spot, json!({"place": "prompt", "pointer": "", "start": 4, "end": 4 + key().len()}));
}

#[tokio::test]
async fn an_unknown_finding_has_no_spot() {
    assert_eq!(api().get("/api/leaks/nope/spot").send().await.status, 404);
}
