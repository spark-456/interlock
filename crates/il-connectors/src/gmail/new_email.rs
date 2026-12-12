//! `app.gmail.new_email` — New email (Gmail).

mod payload;

use il_sdk::prelude::*;
use il_sdk::{
    TriggerCtx, TriggerHandle,
    poll::{Poller, spawn_polling},
};
use std::{sync::Arc, time::Duration};

/// New email (Gmail) node.
#[derive(Debug, Default)]
pub struct AppGmailNewEmail;

static MANIFEST: LazyLock<NodeManifest> = LazyLock::new(|| {
    NodeManifest::new(
        "app.gmail.new_email",
        Category::Trigger,
        "New email (Gmail)",
        "Starts the flow for each matching email. Provides subject, from, messageId, threadId, snippet, payload and plain text in body and text (empty if unavailable).",
    )
    .icon("mail")
    .app("gmail")
    .trigger()
    .status(NodeStatus::Ready)
    .credential(cred(
        "google",
        "google",
        CredentialKind::OAuth2,
        "Google account",
        &["https://www.googleapis.com/auth/gmail.modify"],
    ))
    .settings_schema(json!({
        "type": "object",
        "properties": {
            "label": {
                "type": "string",
                "title": "Label",
                "default": "INBOX"
            },
            "query": {
                "type": "string",
                "title": "Search",
                "description": "Gmail search, e.g. `to:support@larkspur.example`."
            },
            "pollMinutes": {
                "type": "integer",
                "title": "Check every (min)",
                "default": 1,
                "minimum": 1,
                "maximum": 60
            }
        }
    }))
    .example(
        "Support inbox",
        json!({
            "label": "INBOX",
            "query": "to:support@larkspur.example"
        }),
    )
});

#[async_trait]
impl NodeExecutor for AppGmailNewEmail {
    fn manifest(&self) -> &NodeManifest {
        &MANIFEST
    }

    async fn execute(&self, _ctx: &mut NodeCtx, input: NodeInput) -> Result<NodeOutput, NodeError> {
        Ok(NodeOutput::out(input.main().to_vec()))
    }

    fn as_trigger(&self) -> Option<&dyn TriggerNode> {
        Some(self)
    }
}

#[async_trait]
impl TriggerNode for AppGmailNewEmail {
    async fn start(&self, ctx: TriggerCtx) -> Result<TriggerHandle, NodeError> {
        let minutes = ctx.settings["pollMinutes"].as_u64().unwrap_or(1).clamp(1, 60);
        Ok(spawn_polling(ctx, "app.gmail.new_email", Duration::from_secs(minutes * 60), Arc::new(GmailPoller)))
    }
}

struct GmailPoller;

const PAGE_SIZE: usize = 100;
const MAX_PAGES: usize = 5;
// Leave room for archived IDs even when older messages backfill a full page.
const CURSOR_LIMIT: usize = 2 * PAGE_SIZE;

/// Gmail returns newest first. Record the first previously seen ID and keep
/// the rest of its page, in case the newest message is archived before the next poll.
struct Scan<'a> {
    previous: Vec<&'a str>,
    ids: Vec<String>,
    boundary: Option<usize>,
}

impl<'a> Scan<'a> {
    fn new(cursor: Option<&'a Value>) -> Self {
        let (previous, boundary) = match cursor {
            Some(Value::String(id)) => (vec![id.as_str()], None), // Legacy single-ID cursor.
            Some(Value::Array(ids)) => (ids.iter().filter_map(Value::as_str).take(CURSOR_LIMIT).collect(), None),
            // Even an empty first page is a baseline. Deliver the next arrival.
            _ => (Vec::new(), Some(0)),
        };
        Self { previous, ids: Vec::new(), boundary }
    }

    fn page<'p>(&mut self, response: &'p Value) -> Result<Option<&'p str>, NodeError> {
        let messages = match response.get("messages") {
            Some(Value::Array(messages)) if messages.len() <= PAGE_SIZE => messages.as_slice(),
            None if response.is_object() => &[],
            _ => return Err(NodeError::Failed("Invalid Gmail message list".into())),
        };
        for id in messages.iter().filter_map(|message| super::common::id(message["id"].as_str()?).ok()) {
            if self.previous.contains(&id) {
                self.boundary.get_or_insert(self.ids.len());
            }
            if !self.ids.iter().any(|seen| seen == id) {
                self.ids.push(id.to_owned());
            }
        }
        if self.boundary.is_some() {
            return Ok(None);
        }
        match response.get("nextPageToken") {
            None => Ok(None),
            Some(Value::String(token)) if !token.is_empty() => Ok(Some(token)),
            _ => Err(NodeError::Failed("Invalid Gmail page token".into())),
        }
    }

    fn finish(mut self) -> (Vec<String>, Value) {
        let mut recent: Vec<_> = self.ids.iter().take(CURSOR_LIMIT).map(String::as_str).collect();
        for id in self.previous {
            if recent.len() == CURSOR_LIMIT {
                break;
            }
            if !id.is_empty() && !recent.contains(&id) {
                recent.push(id);
            }
        }
        let cursor = json!(recent);
        if let Some(n) = self.boundary {
            self.ids.truncate(n);
        }
        (self.ids, cursor)
    }
}

async fn get_json(ctx: &TriggerCtx, token: &str, url: &str) -> Result<Value, NodeError> {
    ctx.services
        .http
        .get(url)
        .map_err(|e| NodeError::Failed(e.to_string()))?
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| NodeError::Retryable(e.without_url().to_string()))?
        .error_for_status()
        .map_err(|e| NodeError::Failed(e.without_url().to_string()))?
        .json()
        .await
        .map_err(|e| NodeError::Failed(e.without_url().to_string()))
}

async fn new_ids(
    ctx: &TriggerCtx,
    token: &str,
    url: &url::Url,
    cursor: Option<&Value>,
) -> Result<(Vec<String>, Value), NodeError> {
    let mut scan = Scan::new(cursor);
    let mut page_url = url.clone();
    for _ in 0..MAX_PAGES {
        let response = get_json(ctx, token, page_url.as_str()).await?;
        let Some(next) = scan.page(&response)? else {
            return Ok(scan.finish());
        };
        page_url = url.clone();
        page_url.query_pairs_mut().append_pair("pageToken", next);
    }
    Err(NodeError::Failed("Gmail scan exceeded five pages. Narrow the search or label.".into()))
}

#[async_trait]
impl Poller for GmailPoller {
    async fn poll(&self, ctx: &TriggerCtx, cursor: Option<Value>) -> Result<(Vec<Item>, Option<Value>), NodeError> {
        let token = crate::oauth::google_token(&ctx.services, &ctx.workspace_id, &ctx.credential_ids).await?;
        let token = token.as_str();
        #[cfg(test)]
        let base = ctx.settings["_base"].as_str().unwrap_or("https://gmail.googleapis.com");
        #[cfg(not(test))]
        let base = "https://gmail.googleapis.com";
        let mut url = url::Url::parse(&format!("{base}/gmail/v1/users/me/messages"))
            .map_err(|e| NodeError::Failed(e.to_string()))?;
        url.query_pairs_mut()
            .append_pair("maxResults", &PAGE_SIZE.to_string())
            .append_pair("labelIds", ctx.settings["label"].as_str().unwrap_or("INBOX"));
        if let Some(query) = ctx.settings["query"].as_str() {
            url.query_pairs_mut().append_pair("q", query);
        }
        let (unseen, next) = new_ids(ctx, token, &url, cursor.as_ref()).await?;
        let mut items = Vec::with_capacity(unseen.len());
        for id in unseen.into_iter().rev() {
            let detail = get_json(ctx, token, &format!("{base}/gmail/v1/users/me/messages/{id}?format=full")).await?;
            items.push(payload::item(&id, detail));
        }
        Ok((items, Some(next)))
    }
}

inventory::submit! { NodeFactory::new(|| Box::new(AppGmailNewEmail)) }

#[cfg(test)]
mod tests;
