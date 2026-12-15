use std::path::Path;

use base64::Engine;

use crate::{ChatAudio, ProviderError};

/// Bound raw audio bytes embedded into a single provider request block.
pub(crate) const MAX_PROVIDER_AUDIO_BYTES: usize = 12 * 1024 * 1024;

#[derive(Clone)]
pub(crate) struct EncodedAudio {
    pub mime_type: String,
    pub format: String,
    pub base64: String,
}

pub(crate) fn encode_audio(audio: &ChatAudio) -> Result<EncodedAudio, ProviderError> {
    let path = Path::new(&audio.path);
    let metadata = std::fs::metadata(path).map_err(|error| ProviderError::Attachment {
        path: audio.path.clone(),
        detail: error.to_string(),
    })?;
    if !metadata.is_file() {
        return Err(ProviderError::Attachment {
            path: audio.path.clone(),
            detail: "audio attachment is not a regular file".into(),
        });
    }
    if metadata.len() > MAX_PROVIDER_AUDIO_BYTES as u64 {
        return Err(ProviderError::RequestTooLarge {
            bytes: Some(metadata.len()),
            limit: Some(MAX_PROVIDER_AUDIO_BYTES as u64),
        });
    }
    let bytes = std::fs::read(path).map_err(|error| ProviderError::Attachment {
        path: audio.path.clone(),
        detail: error.to_string(),
    })?;
    if bytes.is_empty() {
        return Err(ProviderError::Attachment {
            path: audio.path.clone(),
            detail: "audio attachment is empty".into(),
        });
    }
    Ok(EncodedAudio {
        mime_type: audio.mime_type.clone(),
        format: audio.format.clone(),
        base64: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

pub(crate) fn estimated_wire_bytes(audio: &ChatAudio) -> usize {
    let Ok(metadata) = std::fs::metadata(&audio.path) else {
        return 0;
    };
    let raw = usize::try_from(metadata.len()).unwrap_or(MAX_PROVIDER_AUDIO_BYTES);
    raw.saturating_mul(4) / 3 + 128
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_wav_file_and_rejects_missing_or_empty() {
        let dir = tempfile::tempdir().unwrap();
        let wav_path = dir.path().join("clip.wav");
        std::fs::write(&wav_path, b"RIFFdemo").unwrap();
        let encoded = encode_audio(&ChatAudio {
            path: wav_path.to_string_lossy().into_owned(),
            mime_type: "audio/wav".into(),
            format: "wav".into(),
            label: Some("Audio samples".into()),
        })
        .unwrap();
        assert_eq!(encoded.mime_type, "audio/wav");
        assert_eq!(encoded.format, "wav");
        assert_eq!(encoded.base64, "UklGRmRlbW8=");

        let empty_path = dir.path().join("empty.wav");
        std::fs::write(&empty_path, b"").unwrap();
        assert!(encode_audio(&ChatAudio {
            path: empty_path.to_string_lossy().into_owned(),
            mime_type: "audio/wav".into(),
            format: "wav".into(),
            label: None,
        })
        .is_err());
    }
}
