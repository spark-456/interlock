use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use il_sdk::{
    TriggerCtx,
    poll::Poller,
    services::Credential,
    testkit::{FakeRunner, FakeServices},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};
use tokio_util::sync::CancellationToken;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path, path_regex, query_param},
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
    let (unseen, cursor) = poll_window(&page, Some(&previous));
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
    let (_, cursor) = poll_window(&original, None);
    let (_, after_archive) = poll_window(&page(1), Some(&cursor));
    let (unseen, _) = poll_window(&original, Some(&after_archive));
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

#[tokio::test]
async fn q46_delivers_the_101st_message_in_order_and_stops_at_the_cursor() {
    let server = MockServer::start().await;
    let list = "/gmail/v1/users/me/messages";
    let messages = (2..=101).rev().map(|n| json!({"id":format!("msg{n}")})).collect::<Vec<_>>();
    Mock::given(path(list))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"messages":messages,"nextPageToken":"next +/="})))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(path(list))
        .and(query_param("pageToken", "next +/="))
        .and(query_param("labelIds", "INBOX"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "messages":[{"id":"msg2"},{"id":"msg1"},{"id":"marker"},{"id":"older"}],
            "nextPageToken":"unused"
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path_regex("^/gmail/v1/users/me/messages/msg[0-9]+$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"threadId":"thread"})))
        .expect(101)
        .mount(&server)
        .await;
    let (items, cursor) = super::GmailPoller.poll(&trigger(&server), Some(json!("marker"))).await.unwrap();
    assert_eq!(items.len(), 101);
    for (i, item) in items.iter().enumerate() {
        assert_eq!(item.json["messageId"], format!("msg{}", i + 1));
    }
    assert_eq!(cursor.unwrap()[0], "msg101");
}

#[tokio::test]
async fn q46_baseline_ignores_older_pages_and_errors_or_overflow_leave_the_cursor_unchanged() {
    for status in [503, 200] {
        let server = MockServer::start().await;
        let list = "/gmail/v1/users/me/messages";
        Mock::given(path(list))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"messages":[{"id":"baseline"}],"nextPageToken":"skip"})),
            )
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(path(list))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"messages":[{"id":"new"}],"nextPageToken":"more"})),
            )
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(path(list))
            .and(query_param("pageToken", "more"))
            .respond_with(
                ResponseTemplate::new(status).set_body_json(json!({"messages":[{"id":"new"}],"nextPageToken":"more"})),
            )
            .expect(1..=(super::MAX_PAGES as u64 - 1))
            .mount(&server)
            .await;
        let ctx = trigger(&server);
        let poll = || il_sdk::poll::poll_once(&ctx, "app.gmail.new_email", "cursor", &super::GmailPoller);
        assert_eq!(poll().await.unwrap(), 0);
        let error = poll().await.unwrap_err();
        assert!(!error.to_string().contains("pageToken"));
        assert_eq!(ctx.services.store.kv_get("cursor").await.unwrap(), Some(json!(["baseline"])));
    }
}

fn poll_window(response: &Value, cursor: Option<&Value>) -> (Vec<String>, Value) {
    let mut scan = super::Scan::new(cursor);
    assert_eq!(scan.page(response).unwrap(), None);
    scan.finish()
}
