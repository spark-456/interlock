//! Templates: checked-in Flow JSON under `templates_dir` (`<id>.json`), listed for the gallery and
//! copied into a workspace on use or selected individually for offline builds.

use std::collections::BTreeSet;
use std::path::{Path as FsPath, PathBuf};

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use il_core::dto::{BuildRequest, TemplateSummary};
use il_core::events::{RunEvent, RunEventKind};
use il_core::{Flow, Run, RunStatus};
use il_sdk::Services;
use il_sdk::services::architect::OfflineTemplates;
use il_sdk::services::{FileStore, Store};
use serde_json::Value;

use super::{ApiErr, ApiResult, Ws};
use crate::wiring::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/templates", get(list)).route("/api/templates/{id}/use", post(use_template))
}

/// Every template as `(id, flow)`, sorted by id. A missing directory means no templates.
pub(super) async fn load_all(dir: &str) -> ApiResult<Vec<(String, Flow)>> {
    let mut entries = match tokio::fs::read_dir(dir).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(ApiErr::internal(error)),
    };
    let mut out = Vec::new();
    while let Some(entry) = entries.next_entry().await.map_err(ApiErr::internal)? {
        let path = entry.path();
        if let Some(id) = template_id(&path) {
            out.push((id, read(&path).await?));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// Offline source backed by the same checked-in files as the gallery.
pub(crate) struct Library {
    pub dir: String,
    pub services: Services,
}

fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|word| word.len() >= 3).map(str::to_lowercase).collect()
}

fn closest(templates: Vec<(String, Flow)>, req: &BuildRequest) -> Option<(String, Flow)> {
    let goal = words(&req.goal);
    templates.into_iter().max_by_key(|(_, flow)| {
        let description = words(&format!("{} {}", flow.name, flow.meta.goal.as_deref().unwrap_or("")));
        let matches = goal.intersection(&description).count();
        (req.kind == Some(flow.kind), matches, std::cmp::Reverse(flow.name.clone()))
    })
}

#[async_trait::async_trait]
impl OfflineTemplates for Library {
    async fn select(&self, workspace_id: &str, req: &BuildRequest) -> Result<(String, Flow), String> {
        let templates = load_all(&self.dir).await.map_err(|e| e.1.error.message)?;
        let (id, flow) = closest(templates, req).ok_or("No templates are available for an offline build.")?;
        let flow = instance(&self.dir, self.services.files.as_ref(), flow, workspace_id)
            .await
            .map_err(|e| e.1.error.message)?;
        Ok((id, flow))
    }

    async fn import_recording(&self, id: &str, flow: &Flow) -> Result<(), String> {
        import_run(&self.dir, self.services.store.as_ref(), id, flow).await.map_err(|e| e.1.error.message)
    }
}

/// Stores a recorded run (its run events) as a finished replay run of `flow`, so the flow's
/// history shows it and the run view replays it.
async fn import_run(dir: &str, store: &dyn Store, id: &str, flow: &Flow) -> ApiResult<()> {
    let Ok(bytes) = tokio::fs::read(recorded(dir, id)).await else { return Ok(()) };
    let mut events: Vec<RunEvent> = serde_json::from_slice(&bytes).map_err(ApiErr::internal)?;
    let (Some(first), Some(last)) = (events.first(), events.last()) else { return Ok(()) };
    let (status, cost_usd, error) = match &last.kind {
        RunEventKind::RunSucceeded { cost_usd, .. } => (RunStatus::Succeeded, *cost_usd, None),
        RunEventKind::RunFailed { error } => (RunStatus::Failed, 0.0, Some(error.clone())),
        _ => (RunStatus::Succeeded, 0.0, None),
    };
    let run = Run {
        id: il_sdk::id("run"),
        flow_id: flow.id.clone(),
        workspace_id: flow.workspace_id.clone(),
        flow_version: flow.version,
        status,
        trigger: "replay".into(),
        started_at: first.ts,
        finished_at: Some(last.ts),
        cost_usd,
        error,
        replay: true,
        state: Value::Null,
    };
    store.put_run(&run).await.map_err(ApiErr::internal)?;
    for event in &mut events {
        event.run_id = run.id.clone();
        if let RunEventKind::RunStarted { flow_id, trigger, .. } = &mut event.kind {
            *flow_id = flow.id.clone();
            *trigger = run.trigger.clone();
        }
        store.append_run_event(event).await.map_err(ApiErr::internal)?;
    }
    Ok(())
}

/// A copy of `flow` for `workspace_id`, with a fresh id, not yet saved.
async fn instance(dir: &str, files: &dyn FileStore, mut flow: Flow, workspace_id: &str) -> ApiResult<Flow> {
    flow.id = il_sdk::id("flw");
    flow.workspace_id = workspace_id.into();
    flow.version = 0;
    attach_sample_files(dir, files, &mut flow).await?;
    for node in &mut flow.nodes {
        if node.settings["apiTools"]["spec"] == "@fixture/larkspur.openapi.json" {
            let path = FsPath::new(dir).parent().unwrap_or(FsPath::new(".")).join("apis/larkspur.openapi.json");
            let bytes = tokio::fs::read(path).await.map_err(ApiErr::internal)?;
            let file = files
                .put_for_workspace(workspace_id, "larkspur.openapi.json", "application/json", bytes.into())
                .await
                .map_err(ApiErr::internal)?;
            node.settings["apiTools"]["spec"] = Value::String(file.id);
        }
    }
    Ok(flow)
}

/// A trigger's sample items name their files (`"files": {"attachment": "invoice.txt"}`); each
/// is stored from `<templates_dir>/../samples/` and replaced by its file reference.
async fn attach_sample_files(dir: &str, store: &dyn FileStore, flow: &mut Flow) -> ApiResult<()> {
    let dir = FsPath::new(dir).parent().unwrap_or(FsPath::new(".")).join("samples");
    for node in &mut flow.nodes {
        let Some(samples) = node.settings.get_mut("sampleItems").and_then(Value::as_array_mut) else { continue };
        for files in samples.iter_mut().filter_map(|s| s.get_mut("files").and_then(Value::as_object_mut)) {
            for file in files.values_mut() {
                let Some(name) = file.as_str().filter(|n| !n.contains(['/', '\\']) && !n.starts_with('.')) else {
                    continue;
                };
                let bytes = tokio::fs::read(dir.join(name)).await.map_err(ApiErr::internal)?;
                let mime = mime_guess::from_path(name).first_or_octet_stream().to_string();
                let stored = store
                    .put_for_workspace(&flow.workspace_id, name, &mime, bytes.into())
                    .await
                    .map_err(ApiErr::internal)?;
                *file = serde_json::to_value(stored).map_err(ApiErr::internal)?;
            }
        }
    }
    Ok(())
}

fn template_id(path: &FsPath) -> Option<String> {
    (path.extension()? == "json").then(|| path.file_stem()?.to_str().map(String::from))?
}

async fn read(path: &FsPath) -> ApiResult<Flow> {
    let bytes = tokio::fs::read(path).await.map_err(ApiErr::internal)?;
    serde_json::from_slice(&bytes).map_err(ApiErr::internal)
}

/// Recorded runs sit beside the templates: `<templates_dir>/../recorded/<id>.json`.
fn recorded(dir: &str, id: &str) -> PathBuf {
    FsPath::new(dir).parent().unwrap_or(FsPath::new(".")).join("recorded").join(format!("{id}.json"))
}

async fn list(State(state): State<AppState>, _ws: Ws) -> ApiResult<Json<Vec<TemplateSummary>>> {
    let dir = &state.config.server.templates_dir;
    let catalog = il_sdk::registry::catalog();
    let apps_of = |flow: &Flow| -> Vec<String> {
        let mut apps: BTreeSet<_> = flow
            .nodes
            .iter()
            .filter_map(|n| catalog.iter().find(|m| m.type_id == n.node_type).and_then(|m| m.app.clone()))
            .collect();
        if flow.nodes.iter().any(|n| {
            n.node_type == "human.approval"
                && n.settings["channels"].as_array().is_some_and(|cs| cs.iter().any(|c| c == "slack"))
        }) {
            apps.insert("slack".to_owned());
        }
        apps.into_iter().collect()
    };
    let mut out = Vec::new();
    for (id, flow) in load_all(dir).await? {
        out.push(TemplateSummary {
            has_recorded_run: tokio::fs::try_exists(recorded(dir, &id)).await.unwrap_or(false),
            description: flow.meta.goal.clone().unwrap_or_default(),
            apps: apps_of(&flow),
            name: flow.name,
            kind: flow.kind,
            id,
        });
    }
    Ok(Json(out))
}

async fn use_template(State(state): State<AppState>, ws: Ws, Path(id): Path<String>) -> ApiResult<Json<Flow>> {
    let dir = &state.config.server.templates_dir;
    let path = FsPath::new(dir).join(format!("{id}.json"));
    if template_id(&path).as_deref() != Some(id.as_str()) || !tokio::fs::try_exists(&path).await.unwrap_or(false) {
        return Err(ApiErr::not_found("Template"));
    }
    let mut flow = instance(dir, state.services.files.as_ref(), read(&path).await?, ws.id()).await?;
    flow.version = state.services.store.put_flow(&flow).await.map_err(ApiErr::internal)?;
    import_run(dir, state.services.store.as_ref(), &id, &flow).await?;
    Ok(Json(flow))
}

#[cfg(test)]
#[tokio::test]
async fn q43_short_goals_select_the_hero_and_social_templates() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/templates");
    let sources = load_all(dir).await.unwrap();
    for (goal, expected) in [
        ("Make weekly Shopify promo videos for Reels with captions", "tpl_promos"),
        ("Reply to support emails and ask in Slack about refunds", "tpl_support_inbox"),
        ("A support chat agent that answers from documents", "tpl_support_agent"),
        ("Draft social posts for Bluesky, LinkedIn and X with approval", "tpl_social_launch"),
    ] {
        let req: BuildRequest = serde_json::from_value(serde_json::json!({"goal": goal})).unwrap();
        assert_eq!(closest(sources.clone(), &req).unwrap().0, expected, "{goal}");
    }
}
