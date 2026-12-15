use super::*;

pub struct SynthesizeSpeechTool;
#[async_trait]
impl Tool for SynthesizeSpeechTool {
    fn name(&self) -> &str {
        "synthesize_speech"
    }
    fn description(&self) -> &str {
        super::speech::SPEECH_DESCRIPTION
    }
    fn parameters_schema(&self) -> Value {
        speech_schema()
    }
    fn evaluate_risk(&self, _ctx: &ToolContext, _input: &Value) -> Risk {
        Risk {
            level: RiskLevel::Medium,
            reason: "synthesize speech".into(),
        }
    }
    async fn execute(&self, ctx: &ToolContext, raw: Value) -> Result<Value, ToolError> {
        let input: SpeechInput = parse_input(raw)?;
        if input.input.trim().is_empty() {
            return Err(ToolError::InvalidInput("input must not be blank".into()));
        }
        let media = config(ctx)?;
        let preferred = if media.tts_model.trim().is_empty() {
            "grok-tts"
        } else {
            &media.tts_model
        };
        let model = tokio::select! {
            biased;
            _ = ctx.cancellation.cancelled() => return Err(super::speech::cancelled()),
            result = selected_model(media, "tts", input.model.clone(), preferred) => result?,
        };
        let baseline = speech_schema_for(media, &model);
        let body = super::speech::request_body(media, model, input, &baseline)?;
        validate_parameters(
            media,
            "synthesize_speech",
            body["model"].as_str().unwrap(),
            &body,
            &baseline,
        )?;
        super::speech::validate_tags(
            media,
            body["model"].as_str().unwrap(),
            body["input"].as_str().unwrap(),
        )?;
        let request = client()?
            .post(url(media, "/audio/speech"))
            .bearer_auth(&media.api_key)
            .json(&ModelFirstRequest(&body))
            .send();
        let response = tokio::select! {
            biased;
            _ = ctx.cancellation.cancelled() => return Err(super::speech::cancelled()),
            result = request => result.map_err(|e| ToolError::ExecutionFailed(format!("speech request: {e}")))?,
        };
        if !response.status().is_success() {
            return Err(ToolError::ExecutionFailed(format!(
                "speech provider returned HTTP {}",
                response.status().as_u16()
            )));
        }
        let format = body["response_format"].as_str().unwrap();
        let mime = super::speech::response_mime(format, &response);
        let bytes = super::speech::read_response(ctx, response).await?;
        let extension = if format
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            format
        } else {
            "bin"
        };
        let path = save_bytes(ctx, extension, &bytes)?;
        Ok(json!({"kind":"audio","path":path,"mimeType":mime}))
    }
}

pub struct TranscribeAudioTool;
#[async_trait]
impl Tool for TranscribeAudioTool {
    fn name(&self) -> &str {
        "transcribe_audio"
    }
    fn description(&self) -> &str {
        "Transcribe a local audio or video file into text. Optionally pass start and/or end (in seconds) to extract and transcribe only a specific clip using ffmpeg."
    }
    fn parameters_schema(&self) -> Value {
        serde_json::to_value(schemars::schema_for!(TranscribeInput)).unwrap()
    }
    fn evaluate_risk(&self, ctx: &ToolContext, input: &Value) -> Risk {
        path_risk(ctx, input, RiskLevel::Low, "transcribe local media")
    }
    async fn execute(&self, ctx: &ToolContext, raw: Value) -> Result<Value, ToolError> {
        let input: TranscribeInput = parse_input(raw)?;
        validate_transcribe_window(input.start, input.end)?;
        let media = config(ctx)?;
        let path = ctx
            .resolve_read_path(&input.path)
            .map_err(|e| ToolError::SandboxDenied(e.to_string()))?;
        let (bytes, file_name) = if input.start.is_some() || input.end.is_some() {
            let wav = extract_audio_window(ctx, &path, input.start, input.end).await?;
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("clip");
            (wav, format!("{stem}.wav"))
        } else {
            let bytes = tokio::fs::read(&path)
                .await
                .map_err(|e| ToolError::ExecutionFailed(format!("read audio: {e}")))?;
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            (bytes, name)
        };
        let part = reqwest::multipart::Part::bytes(bytes).file_name(file_name);
        let mut form = reqwest::multipart::Form::new()
            .text(
                "model",
                input
                    .model
                    .unwrap_or_else(|| media.transcription_model.clone()),
            )
            .part("file", part);
        if let Some(lang) = input.language {
            form = form.text("language", lang);
        }
        let value = response_json(
            client()?
                .post(url(media, "/audio/transcriptions"))
                .bearer_auth(&media.api_key)
                .multipart(form)
                .send()
                .await
                .map_err(|e| ToolError::ExecutionFailed(format!("transcription request: {e}")))?,
        )
        .await?;
        let mut out =
            json!({"kind":"transcript","text":value.get("text").cloned().unwrap_or(value)});
        if input.start.is_some() || input.end.is_some() {
            out["windowSeconds"] = json!([input.start.unwrap_or(0.0), input.end]);
        }
        Ok(out)
    }
}

fn validate_transcribe_window(start: Option<f64>, end: Option<f64>) -> Result<(), ToolError> {
    if let Some(s) = start {
        if !s.is_finite() || s < 0.0 {
            return Err(ToolError::InvalidInput(
                "start must be a finite number >= 0".into(),
            ));
        }
    }
    if let Some(e) = end {
        if !e.is_finite() || e <= 0.0 {
            return Err(ToolError::InvalidInput(
                "end must be a finite number > 0".into(),
            ));
        }
        if let Some(s) = start {
            if e <= s {
                return Err(ToolError::InvalidInput(
                    "end must be greater than start".into(),
                ));
            }
        }
    }
    Ok(())
}

async fn extract_audio_window(
    ctx: &ToolContext,
    path: &std::path::Path,
    start: Option<f64>,
    end: Option<f64>,
) -> Result<Vec<u8>, ToolError> {
    let binaries = crate::media_binaries::ensure_ffmpeg_ready(ctx).await?;
    let mut command = miniq_local::subprocess::async_command(&binaries.ffmpeg);
    command.args(["-v", "error"]);
    let start_sec = start.unwrap_or(0.0);
    if start_sec > 0.0 {
        command.args(["-ss", &format!("{start_sec:.6}")]);
    }
    command.arg("-i").arg(path);
    if let Some(end_sec) = end {
        let duration = end_sec - start_sec;
        command.args(["-t", &format!("{duration:.6}")]);
    }
    command.args(["-vn", "-ac", "1", "-ar", "16000", "-f", "wav", "pipe:1"]);
    let wav = crate::video_visual::run_media_command(ctx, "ffmpeg", &mut command).await?;
    if wav.len() <= 44 {
        return Err(ToolError::ExecutionFailed(
            "extracted audio window is empty (file may have no audio track)".into(),
        ));
    }
    Ok(wav)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_transcribe_time_windows() {
        assert!(validate_transcribe_window(None, None).is_ok());
        assert!(validate_transcribe_window(Some(0.0), Some(12.5)).is_ok());
        assert!(validate_transcribe_window(Some(5.0), None).is_ok());
        assert!(validate_transcribe_window(None, Some(10.0)).is_ok());
        assert!(validate_transcribe_window(Some(-1.0), Some(5.0)).is_err());
        assert!(validate_transcribe_window(Some(5.0), Some(5.0)).is_err());
        assert!(validate_transcribe_window(Some(6.0), Some(5.0)).is_err());
        assert!(validate_transcribe_window(None, Some(0.0)).is_err());
    }
}
