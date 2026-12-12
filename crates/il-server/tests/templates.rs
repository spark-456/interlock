//! Every checked-in template (`fixtures/templates/*.json`) is a valid flow for the registered catalog,
//! and Test run on a fresh copy runs it end to end with its trigger's sample items (Q02).

use il_architect::catalog::Catalog;
use il_architect::validate::validate;
use il_core::Flow;

#[test]
fn every_template_validates_against_the_catalog() {
    il_server::wiring::link_all();
    let catalog = Catalog::registered();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/templates");
    let mut count = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let flow: Flow = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(validate(&flow, &catalog), vec![], "{}", path.display());
        assert!(flow.meta.goal.as_deref().is_some_and(|g| !g.is_empty()), "{} needs a goal", path.display());
        count += 1;
    }
    assert_eq!(count, 11, "the original gallery plus social launch posts (Q43)");
}

#[test]
fn recorded_runs_belong_to_their_templates() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let mut count = 0;
    for entry in std::fs::read_dir(root.join("recorded")).unwrap() {
        let path = entry.unwrap().path();
        let events: Vec<il_core::events::RunEvent> = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let template: Flow =
            serde_json::from_slice(&std::fs::read(root.join("templates").join(path.file_name().unwrap())).unwrap())
                .unwrap();
        for e in &events {
            if let Some(node) = &e.node_id {
                assert!(template.node(node).is_some(), "{}: no step {node}", path.display());
            }
        }
        assert!(events.windows(2).all(|w| w[0].seq < w[1].seq && w[0].ts <= w[1].ts), "{}", path.display());
        let last = &events.last().unwrap().kind;
        assert!(matches!(last, il_core::events::RunEventKind::RunSucceeded { .. }), "{}", path.display());
        count += 1;
    }
    assert_eq!(count, 2, "F-A and F-C have recorded runs (MK-3)");
}

#[test]
fn larkspur_samples_are_complete() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let spec = std::fs::read_to_string(root.join("apis/larkspur.openapi.json")).unwrap();
    let ops = il_connectors::openapi::spec::parse(&spec).unwrap();
    let mut ids: Vec<_> = ops.iter().map(|o| (o.id.as_str(), o.risky)).collect();
    ids.sort();
    assert_eq!(
        ids,
        [("delete_customer", true), ("list_invoices", false), ("lookup_customer", false), ("open_ticket", false)]
    );
    let mock: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("apis/larkspur.mock.json")).unwrap()).unwrap();
    for op in ops.iter().filter(|o| !o.risky) {
        assert!(
            mock["responses"][&op.id]["body"].is_object() || mock["responses"][&op.id]["body"].is_array(),
            "{}",
            op.id
        );
    }
    for doc in ["refund-policy-2026.md", "plans-and-limits.md", "help-center-2025.md", "support-voice-memo.mp3"] {
        assert!(root.join("docs").join(doc).metadata().unwrap().len() > 100, "{doc}");
    }
}

async fn call(app: &axum::Router, method: &str, path: &str) -> serde_json::Value {
    use tower::ServiceExt;
    let req = axum::http::Request::builder().method(method).uri(path).body(axum::body::Body::empty()).unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert!(resp.status().is_success(), "{method} {path}: {}", resp.status());
    serde_json::from_slice(&axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap()
}

#[tokio::test]
async fn q43_launch_webhook_ignores_invalid_input_and_never_posts_a_rejected_draft() {
    use axum::{body::Body, http::Request};
    use il_core::{ApprovalDecision, Decision, RunStatus};
    use serde_json::json;
    use tower::ServiceExt;

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/templates");
    let config = il_server::Config::from_value(json!({"server":{"templates_dir":dir}})).unwrap();
    let state = il_server::build_state(config);
    let router = il_server::app(state.clone());
    let flow = call(&router, "POST", "/api/templates/tpl_social_launch/use").await;
    let path = format!("/api/flows/{}", flow["id"].as_str().unwrap());
    let hooks = call(&router, "GET", &format!("{path}/hooks")).await;
    let hook = hooks[0]["path"].as_str().unwrap();
    call(&router, "POST", &format!("{path}/activate")).await;
    for announcement in ["  ", "The new print collection is here."] {
        let request = Request::post(hook)
            .header("content-type", "application/json")
            .body(Body::from(json!({"announcement":announcement}).to_string()))
            .unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), 202);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let response: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let id = response["runId"].as_str().unwrap();
        let status = state.engine.wait(id).await;
        let pending = call(&router, "GET", "/api/approvals").await;
        if announcement.trim().is_empty() {
            assert_eq!(status, RunStatus::Failed);
            assert_eq!(pending, json!([]));
            continue;
        }
        assert_eq!(status, RunStatus::Waiting);
        assert_eq!(pending[0]["payload"]["post"], announcement);
        let reject = ApprovalDecision { decision: Decision::Reject, payload: None, comment: None };
        state.runner.decide(pending[0]["id"].as_str().unwrap(), reject, None).await.unwrap();
        assert_eq!(state.engine.wait(id).await, RunStatus::Succeeded);
        let steps = state.services.store.node_runs(id).await.unwrap();
        assert!(steps.iter().all(|n| !matches!(n.node_id.as_str(), "n_bluesky" | "n_linkedin" | "n_x")));
    }
    call(&router, "POST", &format!("{path}/deactivate")).await;
}

#[tokio::test]
async fn every_template_test_runs_end_to_end_in_fake_mode() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let example = std::fs::read_to_string(root.join("config/interlock.example.toml")).unwrap();
    let mut config = serde_json::to_value(toml::from_str::<toml::Value>(&example).unwrap()).unwrap();
    let data = tempfile::tempdir().unwrap();
    config["server"]["templates_dir"] = root.join("fixtures/templates").to_str().unwrap().into();
    config["storage"]["path"] = data.path().to_str().unwrap().into();
    let state = il_server::build_state(il_server::Config::from_value(config).unwrap());
    let app = il_server::app(state.clone());
    let ffmpeg = std::process::Command::new("ffprobe").arg("-version").output().is_ok();
    for template in call(&app, "GET", "/api/templates").await.as_array().unwrap() {
        let id = template["id"].as_str().unwrap();
        let flow = call(&app, "POST", &format!("/api/templates/{id}/use")).await;
        let edits_media =
            flow["nodes"].as_array().unwrap().iter().any(|n| n["type"].as_str().unwrap().starts_with("media."));
        if edits_media && !ffmpeg {
            eprintln!("{id} skipped: its media steps need ffmpeg, which is unavailable");
            continue;
        }
        let run = call(&app, "POST", &format!("/api/flows/{}/test", flow["id"].as_str().unwrap())).await;
        let mut detail = serde_json::Value::Null;
        // Up to two minutes: with ffmpeg present, the promos template's media steps take ~15 s on Windows.
        for _ in 0..4800 {
            detail = call(&app, "GET", &format!("/api/runs/{}", run["runId"].as_str().unwrap())).await;
            if !["queued", "running"].contains(&detail["run"]["status"].as_str().unwrap()) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        let status = detail["run"]["status"].as_str().unwrap();
        assert!(["succeeded", "waiting"].contains(&status), "{id}: {status} {}", detail["run"]["error"]);
        let ran = detail["nodeRuns"].as_array().unwrap();
        assert!(!ran.is_empty(), "{id} ran its steps, not an empty run");
        assert!(ran.iter().all(|n| n["status"] != "failed"), "{id}: {ran:?}");
        if id == "tpl_promos" {
            assert_eq!(status, "waiting");
            check_promo_decisions(&app, &state, run["runId"].as_str().unwrap()).await;
        }
    }
}

/// Q42: exercise the second half of F-A with actual clips, mixed decisions and no connected accounts.
async fn check_promo_decisions(app: &axum::Router, state: &il_server::AppState, id: &str) {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::json;
    use tower::ServiceExt;

    let pending = call(app, "GET", "/api/approvals").await;
    let requests: Vec<_> = pending.as_array().unwrap().iter().filter(|a| a["runId"] == id).collect();
    assert_eq!(requests.len(), 3);
    let mut edited = requests[0]["payload"].clone();
    edited["post"] = json!("Edited by the reviewer");
    for (i, approval) in requests.iter().enumerate() {
        assert_eq!(approval["channels"], json!(["inapp"]));
        assert_eq!(approval["message"], approval["payload"]["post"]);
        for key in ["clip_9x16", "clip_1x1", "clip_16x9"] {
            assert_eq!(approval["payload"]["files"][key]["mime"], "video/mp4");
        }
        let body = match i {
            0 => json!({"decision":"approve","payload":edited}),
            1 => json!({"decision":"reject"}),
            _ => json!({"decision":"approve"}),
        };
        let req = Request::post(format!("/api/approvals/{}/decide", approval["id"].as_str().unwrap()))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::ACCEPTED);
    }
    let status = tokio::time::timeout(std::time::Duration::from_secs(15), state.engine.wait(id)).await.unwrap();
    let detail = call(app, "GET", &format!("/api/runs/{id}")).await;
    assert_eq!(status, il_core::RunStatus::Succeeded, "{}", detail["run"]["error"]);
    let runs = detail["nodeRuns"].as_array().unwrap();
    for platform in ["instagram", "tiktok", "linkedin", "youtube", "bluesky", "discord", "log"] {
        let step = runs.iter().find(|n| n["nodeId"] == format!("n_{platform}")).unwrap();
        let output = step["output"]["out"].as_array().unwrap();
        assert_eq!(output.len(), 2);
        assert!(output.iter().all(|item| item["json"]["title"] != requests[1]["payload"]["title"]));
        let item = output.iter().find(|item| item["json"]["title"] == edited["title"]).unwrap();
        let data = &item["json"];
        if matches!(platform, "instagram" | "tiktok" | "linkedin") {
            let preview = &data["dryRun"]["preview"];
            assert_eq!(data["dryRun"]["platform"], platform);
            assert_eq!(preview["text"], edited["post"]);
            let clip = if platform == "linkedin" { "clip_16x9" } else { "clip_9x16" };
            assert_eq!(preview["media"]["id"], edited["files"][clip]["id"]);
        } else {
            assert!(data["testRun"]["skipped"].is_string());
            let settings = &data["testRun"]["would"];
            match platform {
                "youtube" => assert_eq!(settings["description"], edited["post"]),
                "bluesky" => assert_eq!(settings["text"], edited["post"]),
                "discord" => assert_eq!(settings["content"], edited["post"]),
                _ => assert_eq!(settings["values"]["Status"], "approved"),
            }
        }
    }
}

#[test]
fn r05_support_template_declares_safe_invoice_tools_without_data_edges() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let flow: Flow =
        serde_json::from_slice(&std::fs::read(root.join("templates/tpl_support_agent.json")).unwrap()).unwrap();
    let billing = flow.node("n_billing").unwrap();
    assert_eq!(billing.settings["apiTools"]["operations"], serde_json::json!(["lookup_customer", "list_invoices"]));
    assert_eq!(billing.settings["apiTools"]["spec"], "@fixture/larkspur.openapi.json");
    assert!(flow.nodes.iter().all(|node| node.node_type != "data.openapi"));
}
