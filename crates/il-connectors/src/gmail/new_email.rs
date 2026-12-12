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
// Leave room for archived IDs even when older messages backfill a full page.
const CURSOR_LIMIT: usize = 2 * PAGE_SIZE;

/// Gmail returns newest first. Remember the whole page so archiving its first
/// message doesn't make every older message look new on the next poll.
fn poll_window<'a>(response: &'a Value, cursor: Option<&'a Value>) -> (Vec<&'a str>, Value) {
    let mut recent = Vec::new();
    for id in response["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .take(PAGE_SIZE)
        .filter_map(|message| super::common::id(message["id"].as_str()?).ok())
    {
        if !recent.contains(&id) {
            recent.push(id);
        }
    }
    let previous = match cursor {
        Some(Value::String(id)) => vec![id.as_str()], // Legacy single-ID cursor.
        Some(Value::Array(ids)) => ids.iter().filter_map(Value::as_str).collect(),
        // Even an empty first page is a baseline. Deliver the next arrival.
        _ => return (Vec::new(), json!(recent)),
    };
    let unseen = recent.iter().copied().take_while(|id| !previous.contains(id)).collect();
    // Keep recently archived IDs when there is room, including across an empty poll.
    for id in previous {
        if recent.len() == CURSOR_LIMIT {
            break;
        }
        if !id.is_empty() && !recent.contains(&id) {
            recent.push(id);
        }
    }
    (unseen, json!(recent))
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
        let response: Value = ctx
            .services
            .http
            .get(url.as_str())
            .map_err(|e| NodeError::Failed(e.to_string()))?
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| NodeError::Retryable(e.to_string()))?
            .error_for_status()
            .map_err(|e| NodeError::Failed(e.to_string()))?
            .json()
            .await
            .map_err(|e| NodeError::Failed(e.to_string()))?;
        let (unseen, next) = poll_window(&response, cursor.as_ref());
        let mut items = Vec::new();
        for id in unseen.into_iter().rev() {
            let detail: Value = ctx
                .services
                .http
                .get(&format!("{base}/gmail/v1/users/me/messages/{id}?format=full"))
                .map_err(|e| NodeError::Failed(e.to_string()))?
                .bearer_auth(token)
                .send()
                .await
                .map_err(|e| NodeError::Retryable(e.to_string()))?
                .error_for_status()
                .map_err(|e| NodeError::Failed(e.to_string()))?
                .json()
                .await
                .map_err(|e| NodeError::Failed(e.to_string()))?;
            items.push(payload::item(id, detail));
        }
        Ok((items, Some(next)))
    }
}

inventory::submit! { NodeFactory::new(|| Box::new(AppGmailNewEmail)) }

#[cfg(test)]
mod tests {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use il_sdk::{
        TriggerCtx,
        poll::Poller,
        services::Credential,
        testkit::{FakeRunner, FakeServices},
    };
    use serde_json::json;
    use std::{collections::BTreeMap, sync::Arc};
    use tokio_util::sync::CancellationToken;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path, query_param},
    };

    #[test]
    fn manifest_is_valid() {
        il_sdk::testkit::assert_manifest_valid(&super::AppGmailNewEmail);
    }

    fn trigger(server: &MockServer) -> TriggerCtx {
        let fakes = FakeServices::default();
        fakes.store.add_credential(Credential {
            id: "cred".into(),
            app: "google".into(),
            secret: json!({"access_token":"test"}),
            meta: json!({}),
        });
        TriggerCtx {
            flow_id: "flow".into(),
            workspace_id: "ws".into(),
            node_id: "n".into(),
            settings: json!({"_base":server.uri()}),
            credential_ids: BTreeMap::from([("google".into(), "cred".into())]),
            services: fakes.services(),
            runner: Arc::new(FakeRunner::default()),
            cancel: CancellationToken::new(),
        }
    }

    #[tokio::test]
    async fn c01_gmail_poller_uses_cursor() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/gmail/v1/users/me/messages"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"messages":[{"id":"msg2"},{"id":"msg1"}]})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/gmail/v1/users/me/messages/msg2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"threadId":"thread2","snippet":"Hello"})))
            .mount(&server)
            .await;
        let ctx = trigger(&server);
        let (items, cursor) = super::GmailPoller.poll(&ctx, None).await.unwrap();
        assert!(items.is_empty());
        assert_eq!(cursor, Some(json!(["msg2", "msg1"])));
        let (items, cursor) = super::GmailPoller.poll(&ctx, Some(json!("msg1"))).await.unwrap();
        assert_eq!(items[0].json["messageId"], "msg2");
        assert_eq!(cursor, Some(json!(["msg2", "msg1"])));
    }

    #[tokio::test]
    async fn q46_gmail_maps_nested_plain_text_and_keeps_the_original_payload() {
        let server = MockServer::start().await;
        let text = "Can I return my order? 👕";
        let payload = json!({
            "mimeType":"multipart/mixed",
            "headers":[{"name":"SUBJECT","value":"Order 42"},{"name":"from","value":"Mira <mira@example.com>"}],
            "parts":[
                {"mimeType":"text/plain","filename":"file.txt","body":{"data":URL_SAFE_NO_PAD.encode("attachment")}},
                {"mimeType":"multipart/alternative","parts":[
                    {"mimeType":"text/html","body":{"data":URL_SAFE_NO_PAD.encode("<b>Ignore</b>")}},
                    {"mimeType":"text/plain","body":{"data":URL_SAFE_NO_PAD.encode(text)}}
                ]}
            ]
        });
        Mock::given(method("GET"))
            .and(path("/gmail/v1/users/me/messages"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"messages":[{"id":"msg2"},{"id":"msg1"}]})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/gmail/v1/users/me/messages/msg2"))
            .and(query_param("format", "full"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "threadId":"thread2","snippet":"Can I","payload":payload
            })))
            .expect(1)
            .mount(&server)
            .await;
        let (items, _) = super::GmailPoller.poll(&trigger(&server), Some(json!("msg1"))).await.unwrap();
        assert_eq!(
            items[0].json,
            json!({
                "messageId":"msg2","threadId":"thread2","snippet":"Can I","payload":payload,
                "subject":"Order 42","from":"Mira <mira@example.com>","body":text,"text":text
            })
        );
    }

    #[tokio::test]
    async fn q46_gmail_delivers_the_first_message_after_an_empty_poll() {
        let server = MockServer::start().await;
        let list = "/gmail/v1/users/me/messages";
        Mock::given(path(list))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(path(list))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"messages":[{"id":"msg1"}]})))
            .mount(&server)
            .await;
        Mock::given(path(format!("{list}/msg1")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"snippet":"partial preview"})))
            .expect(1)
            .mount(&server)
            .await;
        assert_deliveries(&server, &[0, 1, 0]).await;
    }

    #[tokio::test]
    async fn q46_archiving_and_restoring_the_newest_message_never_redelivers_mail() {
        let server = MockServer::start().await;
        let list = "/gmail/v1/users/me/messages";
        for messages in [
            json!([{"id":"archived"},{"id":"older"}]),
            json!([{"id":"fresh"},{"id":"older"}]),
            json!([]),
            json!([{"id":"archived"},{"id":"older"}]),
        ] {
            Mock::given(path(list))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({"messages":messages})))
                .up_to_n_times(1)
                .mount(&server)
                .await;
        }
        Mock::given(path(format!("{list}/fresh")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"threadId":"new"})))
            .expect(1)
            .mount(&server)
            .await;
        assert_deliveries(&server, &[0, 1, 0, 0]).await;
    }

    #[test]
    fn q46_cursor_stays_bounded_and_skips_invalid_or_duplicate_ids() {
        let previous = json!((0..super::CURSOR_LIMIT).map(|n| n.to_string()).collect::<Vec<_>>());
        let page = json!({"messages":[{"id":""},{"id":"bad/id"},{"id":"new"},{"id":"new"},{"id":"0"}]});
        let (unseen, cursor) = super::poll_window(&page, Some(&previous));
        assert_eq!(unseen, ["new"]);
        assert_eq!(cursor.as_array().unwrap().len(), super::CURSOR_LIMIT);
        assert_eq!(cursor[0], "new");
    }

    #[test]
    fn q46_restoring_a_message_on_a_full_page_does_not_rerun_it() {
        let page = |start: usize| {
            let messages = (start..start + super::PAGE_SIZE).map(|n| json!({"id":n.to_string()})).collect::<Vec<_>>();
            json!({"messages":messages})
        };
        let original = page(0);
        let (_, cursor) = super::poll_window(&original, None);
        let (_, after_archive) = super::poll_window(&page(1), Some(&cursor));
        let (unseen, _) = super::poll_window(&original, Some(&after_archive));
        assert!(unseen.is_empty());
    }

    async fn assert_deliveries(server: &MockServer, expected: &[usize]) {
        let ctx = trigger(server);
        for &count in expected {
            assert_eq!(
                il_sdk::poll::poll_once(&ctx, "app.gmail.new_email", "cursor", &super::GmailPoller).await.unwrap(),
                count
            );
        }
    }
}
