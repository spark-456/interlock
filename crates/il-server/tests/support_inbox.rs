//! F-B support inbox routing and review against the checked-in template.

use axum::{Router, body::Body, http::Request};
use il_core::{ApprovalDecision, Decision, Flow, Item, NodeRun, RunStatus};
use il_sdk::services::{FlowRunner, StartRun, Store, knowledge::SearchHit};
use il_sdk::testkit::FakeServices;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn post(app: &Router, path: &str, body: Value) -> Value {
    let request =
        Request::post(path).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert!(response.status().is_success(), "{path} returned {}", response.status());
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
    if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() }
}

fn preview<'a>(steps: &'a [NodeRun], id: &str) -> &'a Value {
    let step = steps.iter().find(|n| n.node_id == id).unwrap();
    let test = &step.output["out"][0].json["testRun"];
    assert!(test["skipped"].is_string());
    &test["would"]
}

#[tokio::test]
async fn q45_refund_uses_recorded_policies_and_logs_the_exact_approved_reply() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let example = include_str!("../../../config/interlock.example.toml");
    let mut config = serde_json::to_value(toml::from_str::<toml::Value>(example).unwrap()).unwrap();
    let data = tempfile::tempdir().unwrap();
    config["server"]["templates_dir"] = json!(root.join("fixtures/templates"));
    config["storage"]["path"] = json!(data.path());
    let mut config = il_server::Config::from_value(config).unwrap();
    config.providers = "fake".into();
    let state = il_server::wiring::build_state_persistent(config).await.unwrap();
    let app = il_server::app(state.clone());
    let flow = post(&app, "/api/templates/tpl_support_inbox/use", json!({})).await;
    let path = format!("/api/flows/{}/test", flow["id"].as_str().unwrap());
    let run = post(&app, &path, json!({"items":[]})).await;
    let id = run["runId"].as_str().unwrap();
    assert_eq!(state.engine.wait(id).await, RunStatus::Waiting);
    let store = &state.services.store;
    let pending = store.list_approvals(flow["workspaceId"].as_str().unwrap(), true).await.unwrap();
    assert_eq!(pending.len(), 1);
    let review = &pending[0];
    assert_eq!(review.channels, ["inapp"]);
    assert!(review.title.contains("Refund for my annual plan"));
    assert_eq!(review.payload, json!({"body": review.message}));
    let before = store.node_runs(id).await.unwrap();
    let draft = &before.iter().find(|n| n.node_id == "n_draft").unwrap().output["out"][0].json;
    assert!(
        draft["hits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["url"] == "https://help.larkspur.example/refund-policy-2026")
    );
    assert_eq!(review.message, draft["body"]);
    assert_ne!(review.message, draft["text"]);
    assert!(!before.iter().any(|n| n.node_id.starts_with("n_reply") || n.node_id == "n_log"));

    let mut edited = review.payload.clone();
    let reply = "You can request a refund within 30 days of the invoice date (Larkspur refund policy).";
    edited["body"] = json!(reply);
    // The original trigger still owns the destination and sender for the log.
    edited["threadId"] = json!("unrelated");
    edited["messageId"] = json!("newer");
    edited["from"] = json!("other@example.com");
    let decision = json!({"decision":"approve","payload":edited});
    post(&app, &format!("/api/approvals/{}/decide", review.id), decision).await;
    assert_eq!(state.engine.wait(id).await, RunStatus::Succeeded);
    let steps = store.node_runs(id).await.unwrap();
    let gmail = preview(&steps, "n_reply_approved");
    assert_eq!(gmail["threadId"], "thr_sample");
    assert_eq!(gmail["messageId"], "msg_sample");
    assert_eq!(gmail["body"], reply);
    let row = &preview(&steps, "n_log")["values"];
    assert_eq!(row["Reply"], reply);
    assert_eq!(row["From"], "maya@northfield.example");
}

#[tokio::test]
async fn q45_auto_reply_requires_a_supported_confident_simple_question() {
    il_server::wiring::link_all();
    let flow: Flow = serde_json::from_str(include_str!("../../../fixtures/templates/tpl_support_inbox.json")).unwrap();
    let review = &flow.node("n_ask").unwrap().settings;
    assert!(review["channels"].as_array().unwrap().contains(&json!("slack")));
    assert_eq!(review["slackChannel"], "#support");
    let thread = Some("thread");
    for (label, score, subject, body, thread_id, grounded, expected) in [
        ("question", Some(0.95), "Shipping", "When does it arrive?", thread, true, "n_reply"),
        ("question", Some(0.80), "Shipping", "When does it arrive?", thread, true, "review"),
        ("question", None, "Shipping", "When does it arrive?", thread, true, "review"),
        ("question", Some(0.95), "Shipping", "When does it arrive?", thread, false, "review"),
        ("question", Some(0.99), "Shipping", "When does it arrive?", None, true, "review"),
        ("question", Some(0.99), "Shipping", "  ", thread, true, "review"),
        ("question", Some(0.99), "REFUND", "Can you help?", thread, true, "review"),
        ("question", Some(0.99), "Feedback", "This is a complaint.", thread, true, "review"),
        ("complaint", Some(0.99), "Broken", "The mug arrived cracked.", thread, true, "review"),
        ("billing", Some(0.99), "Order", "I need my money back.", thread, true, "review"),
        ("spam", Some(0.99), "Win", "Free prize", thread, true, "n_spam"),
    ] {
        let fakes = FakeServices::default();
        if grounded {
            fakes.knowledge.hits.lock().unwrap().push(SearchHit {
                text: "Delivery in two days".into(),
                title: "Delivery".into(),
                score: 0.99,
                source_id: "src".into(),
                section: None,
                url: None,
            });
        }
        let mut classification = json!({"label":label});
        if let Some(score) = score {
            classification["confidence"] = json!(score);
        }
        fakes.models.push_json(classification).push_text("Two days (Delivery).");
        let engine = il_engine::Engine::new(fakes.services(), Default::default(), Default::default());
        fakes.store.put_flow(&flow).await.unwrap();
        let item = json!({"subject":subject,"body":body,"threadId":thread_id,"messageId":"msg","confidence":1});
        let request = StartRun {
            flow_id: flow.id.clone(),
            trigger: "test".into(),
            items: vec![Item::json(item)],
            version: None,
            trigger_node: None,
            only: None,
        };
        let run = engine.invoke(request).await.unwrap().run;
        if expected == "review" {
            assert_eq!(run.status, RunStatus::Waiting, "{label} {subject} {score:?} {thread_id:?} {:?}", run.error);
            let pending = fakes.store.list_approvals(&flow.workspace_id, true).await.unwrap();
            assert_eq!(pending.len(), 1);
            let reject = ApprovalDecision { decision: Decision::Reject, payload: None, comment: None };
            engine.decide(&pending[0].id, reject, None).await.unwrap();
            assert_eq!(engine.wait(&run.id).await, RunStatus::Succeeded);
            let steps = fakes.store.node_runs(&run.id).await.unwrap();
            assert!(!steps.iter().any(|n| n.node_id.starts_with("n_reply") || n.node_id == "n_log"));
        } else {
            assert_eq!(run.status, RunStatus::Succeeded, "{:?}", run.error);
            let steps = fakes.store.node_runs(&run.id).await.unwrap();
            if expected == "n_reply" {
                assert_eq!(preview(&steps, expected)["messageId"], "msg");
                assert_eq!(preview(&steps, expected)["body"], "Two days (Delivery).");
                assert_eq!(preview(&steps, "n_log")["values"]["Reply"], "Two days (Delivery).");
            } else {
                assert_eq!(preview(&steps, expected)["messageId"], "msg");
                assert!(!steps.iter().any(|n| n.node_id == "n_draft" || n.node_id == "n_log"));
            }
        }
    }
}
