//! Map Gmail's full MIME payload onto the fields used by the support inbox.

use base64::{
    Engine,
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
};
use il_core::Item;
use serde_json::{Value, json};

fn header<'a>(part: &'a Value, name: &str) -> &'a str {
    part["headers"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|h| h["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))
        .and_then(|h| h["value"].as_str())
        .unwrap_or_default()
        .trim()
}

/// Only an inline, decodable plain-text part can stand in for the customer's message.
fn plain_body(part: &Value) -> Option<String> {
    let disposition = header(part, "Content-Disposition").split(';').next()?.trim();
    if disposition.eq_ignore_ascii_case("attachment")
        || part["filename"].as_str().is_some_and(|name| !name.is_empty())
        || part["body"]["attachmentId"].is_string()
    {
        return None;
    }
    let mime = part["mimeType"].as_str()?.split(';').next()?.trim();
    if mime.split_once('/').is_some_and(|(kind, _)| kind.eq_ignore_ascii_case("multipart")) {
        return part["parts"].as_array()?.iter().find_map(plain_body);
    }
    if !mime.eq_ignore_ascii_case("text/plain") {
        return None;
    }
    let data = part["body"]["data"].as_str()?.trim();
    let decoder = if data.ends_with('=') { URL_SAFE } else { URL_SAFE_NO_PAD };
    let body = String::from_utf8(decoder.decode(data).ok()?).ok()?;
    (!body.trim().is_empty()).then_some(body)
}

/// Keep the original payload and snippet for existing flows. A snippet can omit crucial context,
/// so leave the body empty if the sender's plain text is unavailable.
pub(super) fn item(id: &str, mut message: Value) -> Item {
    let payload = message.get_mut("payload").map(Value::take).unwrap_or_default();
    let body = plain_body(&payload).unwrap_or_default();
    let mut fields = json!({
        "messageId": id, "threadId": message["threadId"], "snippet": message["snippet"],
        "subject": header(&payload, "Subject"), "from": header(&payload, "From"), "body": body,
    });
    fields["text"] = Value::String(body);
    fields["payload"] = payload;
    Item::json(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn q46_accepts_inline_padded_base64url_and_preserves_whitespace() {
        let text = "Hello\r\nWorld!";
        let payload = json!({"mimeType":"Text/Plain; charset=utf-8", "body":{"data":URL_SAFE.encode(text)}});
        let item = item("id", json!({"payload":payload}));
        assert_eq!(item.json["body"], text);
        assert_eq!(item.json["text"], text);
        assert_eq!(item.json["subject"], "");
        assert_eq!(item.json["from"], "");
    }

    #[test]
    fn q46_never_promotes_snippets_attachments_forwarded_mail_or_invalid_text_to_the_body() {
        let body = json!({"data": URL_SAFE_NO_PAD.encode("not the message")});
        let attachment = json!({"name":"content-disposition", "value":"Attachment; filename=file.txt"});
        for payload in [
            Value::Null,
            json!({"mimeType":"text/html","body":body}),
            json!({"mimeType":"text/plain","body":{"data":"not base64"}}),
            json!({"mimeType":"text/plain","body":{"data":URL_SAFE_NO_PAD.encode([0xff])}}),
            json!({"mimeType":"text/plain","body":{"attachmentId":"file"}}),
            json!({"mimeType":"text/plain","body":body,"headers":[attachment]}),
            json!({"mimeType":"message/rfc822","parts":[{"mimeType":"text/plain","body":body}]}),
        ] {
            let item = item("id", json!({"snippet":"partial", "payload":payload}));
            assert_eq!(item.json["snippet"], "partial");
            assert_eq!(item.json["payload"], payload);
            assert_eq!(item.json["body"], "");
            assert_eq!(item.json["text"], "");
        }
    }
}
