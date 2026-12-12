//! `media.captions` — Add captions.
//!
//! Writes caption text to a temporary file so ffmpeg never parses user text as a filter.

use il_sdk::prelude::*;
use std::path::PathBuf;

struct Cue {
    timing: (f64, f64),
    text: String,
}

fn installed_font() -> Option<PathBuf> {
    std::env::var_os("IL_MEDIA_FONT_FILE").map(PathBuf::from).filter(|path| path.is_file()).or_else(|| {
        [
            "C:/Windows/Fonts/arial.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
        ]
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
    })
}

fn timecode(value: &str) -> Option<f64> {
    let mut parts = value.trim().split(':');
    let hours = parts.next()?.parse::<f64>().ok()?;
    let minutes = parts.next()?.parse::<f64>().ok()?;
    let seconds = parts.next()?.replace(',', ".").parse::<f64>().ok()?;
    Some(hours * 3600.0 + minutes * 60.0 + seconds)
}

fn cues_from(text: &str, duration: f64) -> Result<Vec<Cue>, NodeError> {
    if !text.contains("-->") {
        return Ok(split_cue(text, 0.0, duration));
    }
    let mut cues = Vec::new();
    for block in text.replace("\r\n", "\n").split("\n\n").filter(|block| !block.trim().is_empty()) {
        let mut lines = block.lines();
        let first = lines.next().ok_or_else(|| NodeError::Failed("invalid SRT cue".into()))?;
        let timing = if first.trim().chars().all(|c| c.is_ascii_digit()) { lines.next() } else { Some(first) }
            .ok_or_else(|| NodeError::Failed("SRT cue time missing".into()))?;
        let (start, end) = timing.split_once("-->").ok_or_else(|| NodeError::Failed("invalid SRT cue time".into()))?;
        let start = timecode(start).ok_or_else(|| NodeError::Failed("invalid SRT start time".into()))?;
        let end = timecode(end).ok_or_else(|| NodeError::Failed("invalid SRT end time".into()))?;
        let caption = lines.collect::<Vec<_>>().join("\n");
        if !start.is_finite() || !end.is_finite() || end <= start || caption.trim().is_empty() {
            return Err(NodeError::Failed("invalid SRT cue".into()));
        }
        cues.extend(split_cue(&caption, start, end));
    }
    Ok(cues)
}

// Budget about 15 em per line in thirds of an em. Keep room for wide glyphs,
// including text without spaces, without needing another font library.
fn width(c: char) -> usize {
    match c {
        ' ' | 'i' | 'l' | 'I' | '.' | ',' | '!' => 1,
        'm' | 'w' | 'M' | 'W' | '%' | '@' => 3,
        'a'..='z' | '0'..='9' => 2,
        _ => 3,
    }
}

/// Keep word boundaries where possible, then divide the original time span by text length.
fn split_cue(text: &str, start: f64, end: f64) -> Vec<Cue> {
    const LIMIT: usize = 45;
    let mut lines = Vec::new();
    let mut line = String::new();
    let (mut units, mut words) = (0, 0);
    for word in text.split_whitespace() {
        if !line.is_empty() {
            if words == 6
                || line.ends_with(['.', '!', '?'])
                || units + 1 + word.chars().map(width).sum::<usize>() > LIMIT
            {
                lines.push(std::mem::take(&mut line));
                (units, words) = (0, 0);
            } else {
                line.push(' ');
                units += 1;
            }
        }
        for c in word.chars() {
            if units + width(c) > LIMIT {
                lines.push(std::mem::take(&mut line));
                (units, words) = (0, 0);
            }
            line.push(c);
            units += width(c);
        }
        words += 1;
    }
    if !line.is_empty() {
        lines.push(line);
    }
    let total: usize = lines.iter().map(|line| line.chars().count()).sum();
    let mut used = 0;
    let mut at = start;
    lines
        .into_iter()
        .map(|text| {
            used += text.chars().count();
            let until = start + (end - start) * (used as f64 / total as f64);
            let cue = Cue { timing: (at, until), text };
            at = until;
            cue
        })
        .collect()
}

/// Cues from transcript segments (`{start, end, text}`), split into short lines timed by their length.
/// `{{ item.segments }}` renders to the list, or to its JSON inside longer text.
fn timed_cues(value: &Value) -> Result<Vec<Cue>, NodeError> {
    let parsed;
    let list = match value {
        Value::Array(list) => list,
        Value::String(text) if text.trim_start().starts_with('[') => {
            parsed = serde_json::from_str::<Vec<Value>>(text)
                .map_err(|e| NodeError::Failed(format!("timed segments are not a list: {e}")))?;
            &parsed
        }
        _ => return Ok(Vec::new()),
    };
    let mut cues = Vec::new();
    for segment in list {
        let (Some(start), Some(end), Some(text)) =
            (segment["start"].as_f64(), segment["end"].as_f64(), segment["text"].as_str())
        else {
            return Err(NodeError::Failed("each timed segment needs start, end and text".into()));
        };
        // Whisper hears "." or "..." in silence; those are not captions.
        let spoken = text.chars().any(char::is_alphanumeric);
        if !spoken || !start.is_finite() || !end.is_finite() || end <= start {
            continue;
        }
        cues.extend(split_cue(text, start, end));
    }
    Ok(cues)
}

/// Add captions node.
#[derive(Debug, Default)]
pub struct MediaCaptions;

static MANIFEST: LazyLock<NodeManifest> = LazyLock::new(|| {
    NodeManifest::new(
        "media.captions",
        Category::Media,
        "Add captions",
        "Burns captions into a video from text, SRT, or timed segments from Transcribe audio so they follow the voiceover.",
    )
    .icon("captions")
    .status(NodeStatus::Ready)
    .settings_schema(json!({
        "type": "object",
        "required": [
            "video"
        ],
        "properties": {
            "video": {
                "type": "string",
                "title": "Video",
                "default": "{{ item.files.video }}",
                "x-widget": "file"
            },
            "text": {
                "type": "string",
                "title": "Captions (text or SRT)",
                "x-widget": "expression"
            },
            "segments": {
                "type": "string",
                "title": "Timed segments",
                "description": "Optional. {{ item.segments }} from Transcribe audio on the voiceover; used instead of the text.",
                "x-widget": "expression"
            },
            "position": {
                "type": "string",
                "title": "Position",
                "enum": [
                    "bottom",
                    "center",
                    "top"
                ],
                "default": "bottom",
                "x-widget": "select"
            },
            "style": {
                "type": "string",
                "title": "Style",
                "enum": [
                    "clean",
                    "bold"
                ],
                "default": "bold",
                "x-widget": "select"
            }
        }
    }))
    .example(
        "Burn script",
        json!({
            "video": "{{ item.files.video }}",
            "text": "{{ item.script }}"
        }),
    )
    .example(
        "Follow the voiceover",
        json!({
            "video": "{{ item.files.video }}",
            "segments": "{{ item.segments }}"
        }),
    )
});

#[async_trait]
impl NodeExecutor for MediaCaptions {
    fn manifest(&self) -> &NodeManifest {
        &MANIFEST
    }

    async fn execute(&self, ctx: &mut NodeCtx, input: NodeInput) -> Result<NodeOutput, NodeError> {
        let id = super::ffmpeg::file_id(ctx, &input, "video")?;
        let source = super::ffmpeg::input_path(ctx, &id).await?;
        let duration = super::ffmpeg::duration(&source).await?;
        let mut cues = timed_cues(&ctx.settings["segments"])?;
        if cues.is_empty() {
            let text = ctx.settings["text"].as_str().filter(|t| !t.trim().is_empty());
            cues = cues_from(
                text.ok_or_else(|| NodeError::Failed("caption text or timed segments are required".into()))?,
                duration,
            )?;
        }
        let work = std::env::temp_dir().join(il_sdk::id("caption"));
        tokio::fs::create_dir(&work).await.map_err(|e| NodeError::Failed(e.to_string()))?;
        let result = async {
            let font = installed_font()
                .ok_or_else(|| NodeError::Failed("no caption font found; set IL_MEDIA_FONT_FILE".into()))?;
            tokio::fs::copy(font, work.join("caption-font.ttf")).await.map_err(|e| NodeError::Failed(e.to_string()))?;
            let position = match ctx.settings["position"].as_str().unwrap_or("bottom") {
                "top" => "min(40,h/10)",
                "center" => "(h-text_h)/2",
                _ => "h-text_h-min(40,h/10)",
            };
            let size = if ctx.settings["style"].as_str() == Some("clean") { 36 } else { 48 };
            let mut filters = Vec::new();
            // A 1 fps recording may otherwise never display later cues.
            let rate = cues.iter().map(|cue| 1.0 / (cue.timing.1 - cue.timing.0)).fold(1.0, f64::max).ceil().min(24.0);
            if rate > 1.0 {
                filters.push(format!("fps='max(source_fps,{rate})'"));
            }
            for (index, cue) in cues.into_iter().enumerate() {
                let name = format!("caption-{index}.txt");
                tokio::fs::write(work.join(&name), cue.text).await.map_err(|e| NodeError::Failed(e.to_string()))?;
                let (start, end) = cue.timing;
                filters.push(format!(
                    "drawtext=fontfile=caption-font.ttf:textfile={name}:expansion=none:fontcolor=white:\
                    fontsize='min({size},min(w/18,h/8))':box=1:boxborderw=2:boxcolor=black@0.6:\
                    x=(w-text_w)/2:y='{position}':enable='gte(t,{start})*lt(t,{end})'"
                ));
            }
            let filter = filters.join(",");
            let target = work.join("captioned.mp4");
            let args = vec![
                "-i".into(),
                source.into_os_string(),
                "-vf".into(),
                filter.into(),
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "veryfast".into(),
                "-c:a".into(),
                "aac".into(),
                "-movflags".into(),
                "+faststart".into(),
                target.as_os_str().into(),
            ];
            super::ffmpeg::run(ctx, &args, Some(duration), Some(&work)).await?;
            super::ffmpeg::save(ctx, &target, "captioned.mp4", "video/mp4").await
        }
        .await;
        let _ = tokio::fs::remove_dir_all(&work).await;
        Ok(super::ffmpeg::with_file(input, "captioned", result?))
    }
}

inventory::submit! { NodeFactory::new(|| Box::new(MediaCaptions)) }

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn manifest_is_valid() {
        il_sdk::testkit::assert_manifest_valid(&super::MediaCaptions);
    }

    #[test]
    fn q44_split_srt_preserves_unicode_and_original_time_window() {
        let caption = "今日は本当に素晴らしいお天気ですね。";
        let srt = format!("1\r\n00:00:02,000 --> 00:00:05,500\r\n{caption}");
        let cues = super::cues_from(&srt, 10.0).unwrap();
        assert!(cues.len() > 1);
        assert_eq!(cues.iter().map(|c| c.text.as_str()).collect::<String>(), caption);
        assert_eq!(cues.first().unwrap().timing.0, 2.0);
        assert!(cues.windows(2).all(|pair| pair[0].timing.1 == pair[1].timing.0));
        assert_eq!(cues.last().unwrap().timing.1, 5.5);
    }

    #[test]
    fn timed_segments_become_short_lines_that_follow_the_voice() {
        let segments = json!([
            {"start": 0.0, "end": 4.0, "text": "Meet the Ember mug. It keeps your coffee hot"},
            {"start": 4.5, "end": 5.0, "text": " . "},
            {"start": 5.0, "end": 6.5, "text": "for three hours."}
        ]);
        let cues = super::timed_cues(&json!(segments.to_string())).unwrap();
        let lines: Vec<_> = cues.iter().map(|c| (c.text.as_str(), c.timing)).collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].0, "Meet the Ember mug.");
        assert_eq!(lines[1].0, "It keeps your coffee hot");
        assert_eq!(lines[0].1.0, 0.0);
        assert!((lines[0].1.1 - lines[1].1.0).abs() < 1e-9 && lines[0].1.1 > 1.5);
        assert!((lines[1].1.1 - 4.0).abs() < 1e-9);
        assert_eq!(lines[2], ("for three hours.", (5.0, 6.5)));
        assert!(super::timed_cues(&json!("")).unwrap().is_empty());
        assert!(super::timed_cues(&json!([{"text": "no times"}])).is_err());
    }
}
