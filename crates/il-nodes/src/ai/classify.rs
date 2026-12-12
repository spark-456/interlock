//! `ai.classify` — Classify.
//!

use super::common;
use il_sdk::services::ModelRole;

const PROMPT: &str = include_str!("../../../../prompts/nodes/classify.md");

use il_sdk::prelude::*;

/// Classify node.
#[derive(Debug, Default)]
pub struct AiClassify;

static MANIFEST: LazyLock<NodeManifest> = LazyLock::new(|| {
    NodeManifest::new(
        "ai.classify",
        Category::Ai,
        "Classify",
        "Routes each item to its label and includes the model's confidence from 0 to 1 when available.",
    )
    .icon("tag")
    .status(NodeStatus::Ready)
    .outputs(&[])
    .dynamic_outputs("labels")
    .cost(CostHint::Low)
    .settings_schema(json!({
        "type": "object",
        "required": [
            "input",
            "labels"
        ],
        "properties": {
            "input": {
                "type": "string",
                "title": "Input",
                "x-widget": "expression"
            },
            "labels": {
                "type": "array",
                "title": "Labels",
                "items": {
                    "type": "object",
                    "title": "Label",
                    "properties": {
                        "name": {
                            "type": "string",
                            "title": "Name"
                        },
                        "description": {
                            "type": "string",
                            "title": "Description"
                        }
                    },
                    "required": [
                        "name"
                    ]
                }
            },
            "model": {
                "type": "string",
                "title": "Model",
                "enum": [
                    "architect",
                    "agent",
                    "fast"
                ],
                "default": "fast",
                "x-widget": "model-role"
            }
        }
    }))
    .example(
        "Support email type",
        json!({
            "input": "{{ item.subject }}\n{{ item.body }}",
            "labels": [
                {
                    "name": "question"
                },
                {
                    "name": "billing"
                },
                {
                    "name": "complaint"
                },
                {
                    "name": "spam"
                }
            ]
        }),
    )
});

#[async_trait]
impl NodeExecutor for AiClassify {
    fn manifest(&self) -> &NodeManifest {
        &MANIFEST
    }

    async fn execute(&self, ctx: &mut NodeCtx, input: NodeInput) -> Result<NodeOutput, NodeError> {
        let labels =
            ctx.settings["labels"].as_array().ok_or_else(|| NodeError::Failed("labels must be a list".into()))?;
        let names: Vec<&str> = labels.iter().filter_map(|entry| entry["name"].as_str()).collect();
        if names.is_empty() {
            return Err(NodeError::Failed("at least one label is required".into()));
        }
        let schema = json!({
            "type":"object", "required":["label"], "additionalProperties":false,
            "properties":{
                "label":{"type":"string","enum":names},
                "confidence":{"type":"number","minimum":0,"maximum":1}
            }
        });
        let system = format!(
            "{}\nLabels: {}",
            PROMPT.trim(),
            serde_json::to_string(labels).map_err(|e| NodeError::Failed(e.to_string()))?
        );
        let response =
            common::complete(ctx, ModelRole::Fast, system, common::input_text(&ctx.settings, &input), Some(schema))
                .await?;
        let parsed = response.json().map_err(|e| NodeError::Failed(e.to_string()))?;
        let label = parsed["label"].as_str().ok_or_else(|| NodeError::Failed("model returned no label".into()))?;
        if !names.contains(&label) {
            return Err(NodeError::Failed("model returned an unknown label".into()));
        }
        let mut item = input.main().first().cloned().unwrap_or_default();
        if !item.json.is_object() {
            item.json = json!({});
        }
        item.json["label"] = json!(label);
        // Always overwrite an input score. A missing or invalid estimate must never grant a confident route.
        item.json["confidence"] = json!(parsed["confidence"].as_f64().filter(|v| (0.0..=1.0).contains(v)));
        Ok(NodeOutput::port(label, vec![item]))
    }
}

inventory::submit! { NodeFactory::new(|| Box::new(AiClassify)) }

#[cfg(test)]
mod tests {
    use il_sdk::testkit::NodeHarness;
    use serde_json::json;

    #[test]
    fn manifest_is_valid() {
        il_sdk::testkit::assert_manifest_valid(&super::AiClassify);
    }

    #[tokio::test]
    async fn b07_classify_routes_to_named_port() {
        let harness = NodeHarness::new(super::AiClassify)
            .settings(json!({"input":"{{ item.subject }}","labels":[{"name":"billing"},{"name":"support"}]}))
            .input_json(vec![json!({"subject":"Invoice"})]);
        harness.fakes.models.push_json(json!({"label":"billing"}));
        assert_eq!(harness.run().await.unwrap().ports["billing"][0].json["label"], "billing");
    }

    #[tokio::test]
    async fn q45_classify_confidence_comes_only_from_a_valid_model_score() {
        let cases = [json!(0.0), json!(0.91), json!(1.0), json!(-1), json!(1.01), json!("1"), json!(null)];
        let harness = NodeHarness::new(super::AiClassify)
            .settings(json!({"input":"{{ item.subject }}","labels":[{"name":"question"}]}))
            .input_json(vec![json!({"subject":"Shipping","confidence":1}); cases.len() + 1]);
        for score in cases {
            harness.fakes.models.push_json(json!({"label":"question","confidence":score}));
        }
        harness.fakes.models.push_json(json!({"label":"question"}));
        let output = harness.run().await.unwrap();
        let scores: Vec<_> = output.ports["question"].iter().map(|i| &i.json["confidence"]).collect();
        assert_eq!(json!(scores), json!([0.0, 0.91, 1.0, null, null, null, null, null]));
        let calls = harness.fakes.models.calls();
        let schema = calls[0].1.json_schema.as_ref().unwrap();
        assert_eq!(schema["properties"]["confidence"]["type"], "number");
    }
}
