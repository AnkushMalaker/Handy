use crate::settings::AppSettings;
use anyhow::{anyhow, Result};
use log::debug;
use serde::Deserialize;
use std::io::Cursor;
use std::time::Duration;

#[derive(Deserialize)]
struct RemoteTranscriptionResponse {
    text: String,
}

pub(super) fn transcribe(audio: &[f32], settings: &AppSettings) -> Result<String> {
    let mut cursor = Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    {
        let mut writer = hound::WavWriter::new(&mut cursor, spec)?;
        for sample in audio {
            writer.write_sample((sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)?;
        }
        writer.finalize()?;
    }

    let endpoint = if settings
        .remote_transcription_url
        .ends_with("/audio/transcriptions")
    {
        settings.remote_transcription_url.clone()
    } else {
        format!(
            "{}/audio/transcriptions",
            settings.remote_transcription_url.trim_end_matches('/')
        )
    };
    let file = reqwest::blocking::multipart::Part::bytes(cursor.into_inner())
        .file_name("recording.wav")
        .mime_str("audio/wav")?;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()?;
    let mut form = reqwest::blocking::multipart::Form::new().part("file", file);
    if !settings.remote_transcription_model.is_empty() {
        form = form.text("model", settings.remote_transcription_model.clone());
    }
    debug!("Sending remote transcription request to {}", endpoint);
    let mut request = client.post(&endpoint).multipart(form);
    if let Some(api_key) = settings.remote_transcription_api_keys.get("remote") {
        if !api_key.is_empty() {
            request = request.bearer_auth(api_key);
        }
    }
    let response = request.send()?;
    let status = response.status();
    if !status.is_success() {
        // Toast the server's `detail` rather than reqwest's generic status line.
        let body = response.text().unwrap_or_default();
        let detail = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| {
                v.get("detail")
                    .and_then(|d| d.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_else(|| body.trim().to_string());
        return Err(if detail.is_empty() {
            anyhow!("Transcription server returned HTTP {status}")
        } else {
            anyhow!("{detail}")
        });
    }
    Ok(response.json::<RemoteTranscriptionResponse>()?.text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    fn serve(status: &'static str, body: &'static str) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/api/v1", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            assert_eq!(
                header.trim_end(),
                "POST /api/v1/audio/transcriptions HTTP/1.1"
            );

            let mut content_length = None;
            let mut authorized = false;
            loop {
                header.clear();
                assert_ne!(reader.read_line(&mut header).unwrap(), 0);
                if header == "\r\n" {
                    break;
                }
                if let Some((key, value)) = header.trim_end().split_once(':') {
                    if key.eq_ignore_ascii_case("authorization") {
                        authorized = value.trim() == "Bearer test-key";
                    }
                    if key.eq_ignore_ascii_case("content-length") {
                        content_length = Some(value.trim().parse().unwrap());
                    }
                }
            }
            assert!(authorized);
            let mut bytes = vec![0; content_length.unwrap()];
            reader.read_exact(&mut bytes).unwrap();
            let request = String::from_utf8_lossy(&bytes);
            assert!(request.contains("name=\"file\""));
            assert!(
                request.contains("Content-Type: audio/wav")
                    || request.contains("content-type: audio/wav")
            );
            assert!(request.contains("RIFF"));
            assert!(request.contains("name=\"model\""));
            assert!(request.contains("test-model"));

            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        (base, worker)
    }

    fn test_settings(url: String) -> AppSettings {
        serde_json::from_value(serde_json::json!({
            "remote_transcription_url": url,
            "remote_transcription_api_keys": {"remote": "test-key"},
            "remote_transcription_model": "test-model"
        }))
        .unwrap()
    }

    #[test]
    fn remote_transcription_sends_openai_multipart_and_returns_text() {
        let (base, worker) = serve("200 OK", r#"{"text":"test dictation"}"#);
        let text = transcribe(&[0.2, -0.2], &test_settings(base)).unwrap();
        worker.join().unwrap();
        assert_eq!(text, "test dictation");
    }

    #[test]
    fn remote_transcription_preserves_server_error_detail() {
        let (base, worker) = serve(
            "503 Service Unavailable",
            r#"{"detail":"Transcription model is unavailable"}"#,
        );
        let settings = test_settings(format!("{base}/audio/transcriptions"));
        let error = transcribe(&[0.2, -0.2], &settings).unwrap_err();
        worker.join().unwrap();
        assert_eq!(error.to_string(), "Transcription model is unavailable");
    }
}
