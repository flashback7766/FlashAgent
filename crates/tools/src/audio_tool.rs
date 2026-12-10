//! Audio file inspection tool (`read mode=audio`): extracts technical metadata
//! via `ffprobe`, signal stats via `ffmpeg`, and sends 16 kHz WAV chunks to the
//! local multimodal audio server (`FLASHAGENT_OMNI_URL`, default
//! `http://127.0.0.1:8099`, running Gemma 4 E2B + MTP).

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;

use super::ToolError;

/// How long a helper may run. A sound file on a network mount, or one that is
/// not a sound file at all, used to hold the turn with no deadline at all.
const HELPER_WAIT: Duration = Duration::from_secs(120);

fn audio_http_client() -> Result<&'static reqwest::Client, ToolError> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c);
    }
    let built = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .connect_timeout(Duration::from_secs(3))
        .build()
        .map_err(|e| ToolError::Other(format!("audio client: {e}")))?;
    Ok(CLIENT.get_or_init(|| built))
}

fn b64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

const DEFAULT_OMNI_URL: &str = "http://127.0.0.1:8099";
const CHUNK_SECS: u64 = 60;
const MAX_CHUNKS: usize = 3;

pub fn is_audio_ext(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "mp3" | "wav" | "ogg" | "opus" | "flac" | "m4a" | "aac" | "wma" | "aiff"
            )
        })
}

fn resolve_audio_path(cwd: &Path, raw: &str) -> Result<PathBuf, ToolError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ToolError::Other("read: mode audio needs one path".into()));
    }
    let p = Path::new(trimmed);
    let full = if p.is_absolute() {
        p.to_path_buf()
    } else {
        cwd.join(p)
    };
    if !full.is_file() {
        return Err(ToolError::Other(format!(
            "read mode=audio: file not found: {trimmed}"
        )));
    }
    Ok(full)
}

fn fmt_ts(sec: f64) -> String {
    let s = sec.max(0.0) as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}

async fn probe_meta(path: &Path) -> (f64, String) {
    let out = tokio::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=codec_name,sample_rate,channels,bit_rate",
            "-show_entries",
            "format=duration,bit_rate",
            "-of",
            "json",
        ])
        .arg(path)
        .kill_on_drop(true)
        .output();
    let Ok(out) = tokio::time::timeout(HELPER_WAIT, out).await else {
        return (0.0, String::new());
    };
    let Ok(out) = out else {
        return (0.0, String::new());
    };
    if !out.status.success() {
        return (0.0, String::new());
    }
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return (0.0, String::new());
    };
    let dur = val
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(|d| d.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);
    let stream = val
        .get("streams")
        .and_then(|s| s.as_array())
        .and_then(|a| a.first());
    let Some(st) = stream else {
        return (dur, String::new());
    };
    let mut bits = Vec::new();
    if let Some(c) = st.get("codec_name").and_then(|v| v.as_str()) {
        bits.push(c.to_string());
    }
    if let Some(sr) = st
        .get("sample_rate")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<u64>().ok())
    {
        bits.push(if sr % 1000 == 0 {
            format!("{} kHz", sr / 1000)
        } else {
            format!("{sr} Hz")
        });
    }
    if let Some(ch) = st.get("channels").and_then(|v| v.as_u64()) {
        bits.push(match ch {
            1 => "mono".into(),
            2 => "stereo".into(),
            n => format!("{n}ch"),
        });
    }
    let br = st
        .get("bit_rate")
        .or_else(|| val.get("format").and_then(|f| f.get("bit_rate")))
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    if br > 0 {
        bits.push(format!("{} kbps", br / 1000));
    }
    if dur > 0.0 {
        bits.push(fmt_ts(dur));
    }
    (dur, bits.join(", "))
}

async fn extract_wav_and_stats(path: &Path, start_sec: u64, wav_out: &Path) -> Result<String, ToolError> {
    let mut cmd = tokio::process::Command::new("ffmpeg");
    cmd.args(["-y", "-loglevel", "error"]);
    if start_sec > 0 {
        cmd.args(["-ss", &start_sec.to_string()]);
    }
    cmd.arg("-i")
        .arg(path)
        .args([
            "-vn",
            "-t",
            &CHUNK_SECS.to_string(),
            "-ar",
            "16000",
            "-ac",
            "1",
            "-f",
            "wav",
        ])
        .arg(wav_out);
    let status = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status();
    let Ok(status) = tokio::time::timeout(HELPER_WAIT, status).await else {
        return Err(ToolError::Other("read mode=audio: ffmpeg did not finish decoding in time".into()));
    };
    let status = status
        .map_err(|e| ToolError::Other(format!("read mode=audio: ffmpeg failed: {e}")))?;
    if !status.success() || !wav_out.is_file() {
        return Err(ToolError::Other(
            "read mode=audio: ffmpeg could not decode audio stream".into(),
        ));
    }
    let stats_out = tokio::time::timeout(
        HELPER_WAIT,
        tokio::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-nostats", "-i"])
            .arg(wav_out)
            .args(["-af", "volumedetect", "-f", "null", "-"])
            .kill_on_drop(true)
            .output(),
    )
    .await;
    let mut stats = String::new();
    if let Ok(Ok(out)) = stats_out {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let mut mean_v = None;
        let mut max_v = None;
        for line in stderr.lines() {
            if let Some(rest) = line.split("mean_volume:").nth(1) {
                mean_v = rest.split_whitespace().next().map(str::to_string);
            }
            if let Some(rest) = line.split("max_volume:").nth(1) {
                max_v = rest.split_whitespace().next().map(str::to_string);
            }
        }
        let mut parts = Vec::new();
        if let Some(m) = mean_v {
            parts.push(format!("ср. {m} dB"));
        }
        if let Some(mx) = max_v {
            parts.push(format!("пик {mx} dB"));
        }
        if !parts.is_empty() {
            stats = format!("Сигнал: {}", parts.join(", "));
        }
    }
    Ok(stats)
}

pub async fn read_audio(cwd: &Path, raw_path: &str) -> Result<String, ToolError> {
    let full = resolve_audio_path(cwd, raw_path)?;
    let (dur, meta_str) = probe_meta(&full).await;
    let omni_url = std::env::var("FLASHAGENT_OMNI_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_OMNI_URL.to_string());
    let omni_url = omni_url.trim_end_matches('/');

    let n_chunks = if dur <= CHUNK_SECS as f64 {
        1
    } else {
        ((dur / CHUNK_SECS as f64).ceil() as usize).clamp(1, MAX_CHUNKS)
    };

    let client = audio_http_client()?;

    let mut sections = Vec::new();
    let mut first_stats = String::new();

    for idx in 0..n_chunks {
        let start = (idx as u64) * CHUNK_SECS;
        let tmp = std::env::temp_dir().join(format!(
            "fa-audio-{}-{}-{idx}.wav",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        ));
        let stats_res = extract_wav_and_stats(&full, start, &tmp).await;
        let stats = match stats_res {
            Ok(s) => s,
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                if idx == 0 {
                    return Err(e);
                }
                break;
            }
        };
        if idx == 0 {
            first_stats = stats;
        }
        let wav_bytes = tokio::fs::read(&tmp).await.unwrap_or_default();
        let _ = tokio::fs::remove_file(&tmp).await;
        if wav_bytes.len() < 1000 {
            break;
        }
        let b64 = b64_encode(&wav_bytes);
        let payload = serde_json::json!({
            "model": "gemma4-e2b",
            "temperature": 0.3,
            "top_p": 0.9,
            "top_k": 40,
            "max_tokens": 500,
            "messages": [
                {
                    "role": "system",
                    "content": "You are a precise audio analyst. Listen carefully. NEVER hallucinate speech if there is no clear human voice. Reply concisely in Russian:\nРечь: <exact transcript or 'нет'>\nЗвуки/музыка: <honest short description of music, genre/mood, singing, noise, silence, or audio glitches>"
                },
                {
                    "role": "user",
                    "content": [
                        { "type": "input_audio", "input_audio": { "data": b64, "format": "wav" } },
                        { "type": "text", "text": "Analyze this audio clip." }
                    ]
                }
            ]
        });
        match client
            .post(format!("{omni_url}/v1/chat/completions"))
            .json(&payload)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    if let Some(txt) = val
                        .pointer("/choices/0/message/content")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        if n_chunks > 1 {
                            let end = (start + CHUNK_SECS) as f64;
                            let end = if dur > 0.0 { end.min(dur) } else { end };
                            sections.push(format!("[{}–{}]\n{txt}", fmt_ts(start as f64), fmt_ts(end)));
                        } else {
                            sections.push(txt.to_string());
                        }
                    }
                }
            }
            Ok(resp) => {
                if idx == 0 {
                    sections.push(format!("(аудио-модель вернула HTTP {})", resp.status()));
                }
                break;
            }
            Err(_) => {
                if idx == 0 {
                    sections.push("(локальный аудио-сервер недоступен)".into());
                }
                break;
            }
        }
    }

    let mut out = vec![format!("Аудио: {}", raw_path.trim())];
    if !meta_str.is_empty() {
        out.push(format!("Формат: {meta_str}"));
    }
    if !first_stats.is_empty() {
        out.push(first_stats);
    }
    if !sections.is_empty() {
        out.push(sections.join("\n"));
    }
    Ok(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_common_audio_extensions() {
        assert!(is_audio_ext("clip.mp3"));
        assert!(is_audio_ext("voice.OGG"));
        assert!(is_audio_ext("track.flac"));
        assert!(is_audio_ext("sound.wav"));
        assert!(!is_audio_ext("shot.png"));
        assert!(!is_audio_ext("main.rs"));
    }
}
