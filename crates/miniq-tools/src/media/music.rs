use super::*;
use miniq_models::ChatAudio;

pub struct GenerateMusicTool;
#[async_trait]
impl Tool for GenerateMusicTool {
    fn name(&self) -> &str {
        "generate_music"
    }
    fn description(&self) -> &str {
        "Start music generation and preserve all returned clips[].id values. Poll them with get_music_clips; do not submit the same generation twice."
    }
    fn parameters_schema(&self) -> Value {
        music_schema()
    }
    fn evaluate_risk(&self, _ctx: &ToolContext, _input: &Value) -> Risk {
        Risk {
            level: RiskLevel::High,
            reason: "generate music".into(),
        }
    }
    async fn execute(&self, _ctx: &ToolContext, raw: Value) -> Result<Value, ToolError> {
        // Null optional values request the same defaults as omitted values.
        // Normalize the parsing copy because MusicInput's bool rejects null.
        let mut parsed = raw.clone();
        if parsed.get("instrumental").is_some_and(Value::is_null) {
            parsed.as_object_mut().unwrap().remove("instrumental");
        }
        let input: MusicInput = parse_input(parsed)?;
        let media = config(_ctx)?;
        let model = selected_model(media, "music", input.model, &media.music_model).await?;
        let mode = input
            .mode
            .map(Value::String)
            .unwrap_or_else(|| music_default(media, &model, "mode", json!("simple")));
        let mode = mode.as_str().ok_or_else(|| {
            ToolError::InvalidInput("mode default must be simple or custom".into())
        })?;
        let instrumental = if raw
            .get("instrumental")
            .is_some_and(|value| !value.is_null())
        {
            input.instrumental
        } else {
            music_default(media, &model, "instrumental", json!(false))
                .as_bool()
                .ok_or_else(|| {
                    ToolError::InvalidInput("instrumental default must be a boolean".into())
                })?
        };
        if !matches!(mode, "simple" | "custom") {
            return Err(ToolError::InvalidInput(
                "mode must be simple or custom".into(),
            ));
        }
        let prompt = (!input.prompt.trim().is_empty()).then_some(input.prompt);
        let style = nonempty_string(input.style, "style")?;
        let title = nonempty_string(input.title, "title")?;
        if mode == "custom" {
            if style.is_none() || title.is_none() {
                return Err(ToolError::InvalidInput(
                    "custom music mode requires style and title".into(),
                ));
            }
            if !instrumental && prompt.is_none() {
                return Err(ToolError::InvalidInput(
                    "custom vocal music requires prompt lyrics".into(),
                ));
            }
        }
        if mode == "simple" && prompt.is_none() {
            return Err(ToolError::InvalidInput(
                "simple music mode requires prompt".into(),
            ));
        }
        let vocal_gender = input.vocal_gender;
        let mut body = json!({
            "model": model,
            "mode": mode,
            "prompt": prompt.unwrap_or_default(),
            "instrumental": instrumental,
        });
        for (field, value) in [
            ("style", style),
            ("title", title),
            ("negative_style", input.negative_style),
            ("vocal_gender", vocal_gender),
        ] {
            if let Some(value) = value {
                body[field] = value.into();
            }
        }
        if let Some(value) = input.style_weight {
            body["style_weight"] = json!(value);
        }
        if let Some(value) = input.weirdness {
            body["weirdness"] = json!(value);
        }
        validate_parameters(media, "generate_music", &model, &body, &music_schema())?;
        let value = response_json(
            client()?
                .post(url(media, "/music/generations"))
                .bearer_auth(&media.api_key)
                .json(&ModelFirstRequest(&body))
                .send()
                .await
                .map_err(|e| ToolError::ExecutionFailed(format!("music request: {e}")))?,
        )
        .await?;
        Ok(json!({"kind":"music_task","task":value,"resume":true}))
    }
}

fn collect_audio_urls(value: &Value, urls: &mut Vec<String>) {
    match value {
        Value::Array(values) => values
            .iter()
            .for_each(|value| collect_audio_urls(value, urls)),
        Value::Object(fields) => {
            if let Some(url) = fields.get("audio_url").and_then(Value::as_str) {
                if !url.trim().is_empty() && !urls.iter().any(|known| known == url) {
                    urls.push(url.to_owned());
                }
            }
            fields
                .values()
                .for_each(|value| collect_audio_urls(value, urls));
        }
        _ => {}
    }
}

fn replace_audio_urls(value: &mut Value, assets: &[(String, String, String)]) {
    match value {
        Value::Array(values) => values
            .iter_mut()
            .for_each(|value| replace_audio_urls(value, assets)),
        Value::Object(fields) => {
            if let Some(url) = fields.get_mut("audio_url") {
                if let Some(raw) = url.as_str() {
                    if let Some((_, path, _)) = assets.iter().find(|(source, _, _)| source == raw) {
                        *url = Value::String(path.clone());
                    }
                }
            }
            fields
                .values_mut()
                .for_each(|value| replace_audio_urls(value, assets));
        }
        _ => {}
    }
}

fn audio_files(assets: &[(String, String, String)]) -> Vec<Value> {
    assets
        .iter()
        .map(|(_, path, mime)| {
            json!({
                "path": path,
                "mimeType": mime,
                "format": audio_extension(mime, path),
            })
        })
        .collect()
}

pub struct GetMusicGenerationTool;
#[async_trait]
impl Tool for GetMusicGenerationTool {
    fn name(&self) -> &str {
        "get_music_generation"
    }
    fn description(&self) -> &str {
        "Query the status and result of a music clip by its clip id."
    }
    fn parameters_schema(&self) -> Value {
        serde_json::to_value(schemars::schema_for!(MusicGenerationQueryInput)).unwrap()
    }
    fn evaluate_risk(&self, _ctx: &ToolContext, _input: &Value) -> Risk {
        Risk {
            level: RiskLevel::Low,
            reason: "query music generation".into(),
        }
    }
    async fn execute(&self, ctx: &ToolContext, raw: Value) -> Result<Value, ToolError> {
        let input: MusicGenerationQueryInput = parse_input(raw)?;
        if !valid_music_clip_id(&input.clip_id) {
            return Err(ToolError::InvalidInput(
                "clip_id must be a non-empty path-safe identifier".into(),
            ));
        }
        let media = config(ctx)?;
        let value = response_json(
            client()?
                .get(url(media, &format!("/music/clips/{}", input.clip_id)))
                .bearer_auth(&media.api_key)
                .send()
                .await
                .map_err(|e| ToolError::ExecutionFailed(format!("music status request: {e}")))?,
        )
        .await?;
        Ok(json!({"kind":"music_task","task":value,"resume":true}))
    }
}

pub struct GetMusicClipsTool;
#[async_trait]
impl Tool for GetMusicClipsTool {
    fn name(&self) -> &str {
        "get_music_clips"
    }
    fn description(&self) -> &str {
        "Query 1 to 20 music clips by their ids. Poll every 10 to 20 seconds while pending, partial or running. Stop at succeeded or failed; use non-empty audio_url on success and error.message on failure."
    }
    fn parameters_schema(&self) -> Value {
        serde_json::to_value(schemars::schema_for!(MusicClipsQueryInput)).unwrap()
    }
    fn evaluate_risk(&self, _ctx: &ToolContext, _input: &Value) -> Risk {
        Risk {
            level: RiskLevel::Low,
            reason: "query music generation clips".into(),
        }
    }
    async fn execute(&self, ctx: &ToolContext, raw: Value) -> Result<Value, ToolError> {
        let input: MusicClipsQueryInput = parse_input(raw)?;
        if input.clip_ids.is_empty()
            || input.clip_ids.len() > 20
            || input.clip_ids.iter().any(|id| !valid_music_clip_id(id))
        {
            return Err(ToolError::InvalidInput(
                "clip_ids must contain 1 to 20 non-empty path-safe identifiers".into(),
            ));
        }
        let media = config(ctx)?;
        let ids = input.clip_ids.join(",");
        let value = response_json(
            client()?
                .get(url(media, &format!("/music/clips?ids={ids}")))
                .bearer_auth(&media.api_key)
                .send()
                .await
                .map_err(|e| ToolError::ExecutionFailed(format!("music clips request: {e}")))?,
        )
        .await?;
        let mut task = value;
        let mut sources = Vec::new();
        collect_audio_urls(&task, &mut sources);
        let mut assets = Vec::with_capacity(sources.len());
        for source in sources {
            let (path, mime) = download_audio_asset(ctx, media, &source).await?;
            assets.push((source, path, mime));
        }
        replace_audio_urls(&mut task, &assets);
        let mut output = json!({"kind":"music_task","task":task,"resume":true});
        if !assets.is_empty() {
            output["audioFiles"] = Value::Array(audio_files(&assets));
            output["audio"] = output["audioFiles"][0].clone();
        }
        Ok(output)
    }

    fn output_audios(&self, _ctx: &ToolContext, output: &Value) -> Vec<ChatAudio> {
        output
            .get("audioFiles")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|audio| {
                let path = audio.get("path")?.as_str()?;
                Some(ChatAudio {
                    path: path.to_owned(),
                    mime_type: audio
                        .get("mimeType")
                        .and_then(Value::as_str)
                        .unwrap_or("audio/mpeg")
                        .to_owned(),
                    format: audio
                        .get("format")
                        .and_then(Value::as_str)
                        .unwrap_or("mp3")
                        .to_owned(),
                    label: None,
                })
            })
            .collect()
    }
}

fn music_default(media: &MediaConfig, model: &str, field: &str, fallback: Value) -> Value {
    media
        .capabilities
        .as_ref()
        .and_then(|registry| registry.snapshot(&media.base_url))
        .and_then(|snapshot| {
            snapshot
                .parameter_schema("generate_music", model, field)?
                .get("default")
                .cloned()
        })
        .unwrap_or(fallback)
}
