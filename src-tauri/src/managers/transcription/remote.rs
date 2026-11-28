use crate::settings::{AppSettings, RemoteAudioFormat, RemoteProviderInput};
use anyhow::{anyhow, Result};
use reqwest::{multipart, Client, Url};
use serde::Deserialize;
use std::io::Cursor;
use std::time::Duration;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
const PRIMARY_WITH_FALLBACK_TIMEOUT: Duration = Duration::from_secs(12);
const PRIMARY_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Deserialize)]
struct OpenAiResponse {
    text: String,
}

#[derive(Deserialize)]
struct RawWavResponse {
    #[serde(alias = "text")]
    transcription: String,
}

struct Provider<'a> {
    endpoint: Url,
    key: Option<&'a str>,
    model: &'a str,
    language: &'a str,
    format: RemoteAudioFormat,
}

pub(super) struct Output {
    pub text: String,
    pub used_fallback: bool,
}

struct AttemptError {
    message: anyhow::Error,
    unavailable: bool,
}

impl AttemptError {
    fn transport(role: &str, error: reqwest::Error) -> Self {
        let unavailable = error.is_connect() || error.is_timeout();
        Self {
            message: anyhow!("{role}: {}", error.without_url()),
            unavailable,
        }
    }

    fn other(message: anyhow::Error) -> Self {
        Self {
            message,
            unavailable: false,
        }
    }
}

fn endpoint(raw: &str, format: RemoteAudioFormat) -> Result<Url> {
    let mut url =
        Url::parse(raw.trim()).map_err(|_| anyhow!("Invalid transcription server URL"))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(anyhow!("Invalid transcription server URL"));
    }
    if format == RemoteAudioFormat::RawWav {
        return Ok(url);
    }
    let path = url.path().trim_end_matches('/');
    let path = if path.ends_with("/audio/transcriptions") {
        path.to_owned()
    } else {
        format!("{path}/audio/transcriptions")
    };
    url.set_path(&path);
    Ok(url)
}

fn cloud_endpoint(url: &str, format: RemoteAudioFormat, key: &str, model: &str) -> Result<Url> {
    let cloud = endpoint(url, format)?;
    if cloud.scheme() != "https" || cloud.query().is_some() {
        return Err(anyhow!("Use an HTTPS cloud URL without query parameters"));
    }
    if key.trim().is_empty() || model.trim().is_empty() {
        return Err(anyhow!("Enter a cloud API key and model"));
    }
    Ok(cloud)
}

fn distinct_endpoints(primary: Option<&Url>, cloud: &Url) -> Result<()> {
    if primary.is_some_and(|primary| {
        primary.origin() == cloud.origin()
            && primary.path().trim_end_matches('/') == cloud.path().trim_end_matches('/')
    }) {
        return Err(anyhow!("Cloud fallback must use a different endpoint"));
    }
    Ok(())
}

pub(crate) fn validate_providers(
    primary: &RemoteProviderInput,
    fallback: &RemoteProviderInput,
) -> Result<()> {
    let primary_endpoint = if primary.enabled {
        Some(endpoint(&primary.url, primary.format)?)
    } else {
        None
    };
    if fallback.enabled {
        let cloud = cloud_endpoint(
            &fallback.url,
            fallback.format,
            &fallback.api_key,
            &fallback.model,
        )?;
        distinct_endpoints(primary_endpoint.as_ref(), &cloud)?;
    }
    Ok(())
}

fn encode_wav(audio: &[f32]) -> Result<Vec<u8>> {
    let mut cursor = Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::new(&mut cursor, spec)?;
    for sample in audio {
        writer.write_sample((sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)?;
    }
    writer.finalize()?;
    Ok(cursor.into_inner())
}

async fn attempt(
    client: &Client,
    provider: &Provider<'_>,
    wav: &[u8],
    timeout: Duration,
    role: &str,
) -> std::result::Result<String, AttemptError> {
    let request = client.post(provider.endpoint.clone()).timeout(timeout);
    let mut request = match provider.format {
        RemoteAudioFormat::OpenAi => {
            let part = multipart::Part::bytes(wav.to_vec())
                .file_name("recording.wav")
                .mime_str("audio/wav")
                .map_err(|e| AttemptError::other(e.into()))?;
            let mut form = multipart::Form::new().part("file", part);
            if !provider.model.is_empty() {
                form = form.text("model", provider.model.to_owned());
            }
            if !provider.language.is_empty() {
                form = form.text("language", provider.language.to_owned());
            }
            request.multipart(form)
        }
        RemoteAudioFormat::RawWav => {
            let params: Vec<_> = [("model", provider.model), ("language", provider.language)]
                .into_iter()
                .filter(|(_, value)| !value.is_empty())
                .collect();
            request
                .query(&params)
                .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                .body(wav.to_vec())
        }
    };
    if let Some(key) = provider.key.filter(|key| !key.is_empty()) {
        request = request.bearer_auth(key);
    }
    let response = request
        .send()
        .await
        .map_err(|e| AttemptError::transport(role, e))?;
    let status = response.status();
    if !status.is_success() {
        // Capture the status before reading the body. A slow 401/422 must
        // never be reclassified as an outage even if its body times out.
        let detail = if role == "Primary" {
            response
                .json::<serde_json::Value>()
                .await
                .ok()
                .and_then(|body| body.get("detail")?.as_str().map(str::to_owned))
                .map(|text| text.chars().take(300).collect::<String>())
        } else {
            // Cloud responses may echo credentials or user content.
            None
        };
        return Err(AttemptError {
            message: match detail {
                Some(detail) => anyhow!("{role} transcription returned HTTP {status}: {detail}"),
                None => anyhow!("{role} transcription returned HTTP {status}"),
            },
            unavailable: status.is_server_error(),
        });
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|e| AttemptError::transport(role, e))?;
    match provider.format {
        RemoteAudioFormat::OpenAi => {
            serde_json::from_slice::<OpenAiResponse>(&bytes).map(|body| body.text)
        }
        RemoteAudioFormat::RawWav => {
            serde_json::from_slice::<RawWavResponse>(&bytes).map(|body| body.transcription)
        }
    }
    .map_err(|_| AttemptError::other(anyhow!("{role} returned an invalid transcription response")))
}

async fn wait_for_cancel(cancelled: &impl Fn() -> bool) {
    while !cancelled() {
        tokio::time::sleep(Duration::from_millis(35)).await;
    }
}

async fn route(
    primary: Provider<'_>,
    fallback: Option<Provider<'_>>,
    wav: &[u8],
    primary_timeout: Duration,
    cancelled: impl Fn() -> bool,
) -> Result<Option<Output>> {
    let client = Client::builder()
        .connect_timeout(if fallback.is_some() {
            PRIMARY_CONNECT_TIMEOUT
        } else {
            REQUEST_TIMEOUT
        })
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let primary_result = tokio::select! {
        biased;
        _ = wait_for_cancel(&cancelled) => return Ok(None),
        result = attempt(&client, &primary, wav, primary_timeout, "Primary") => result,
    };
    let primary_error = match primary_result {
        Ok(text) => {
            return Ok(Some(Output {
                text,
                used_fallback: false,
            }))
        }
        Err(error) => error,
    };
    let Some(fallback) = fallback.filter(|_| primary_error.unavailable) else {
        return Err(primary_error.message);
    };
    let result = tokio::select! {
        biased;
        _ = wait_for_cancel(&cancelled) => return Ok(None),
        result = attempt(&client, &fallback, wav, REQUEST_TIMEOUT, "Cloud fallback") => result,
    };
    let text = result.map_err(|error| anyhow!("{}; {}", primary_error.message, error.message))?;
    Ok(Some(Output {
        text,
        used_fallback: true,
    }))
}

pub(super) async fn transcribe(
    audio: &[f32],
    settings: &AppSettings,
    allow_fallback: bool,
    cancelled: impl Fn() -> bool,
) -> Result<Option<Output>> {
    if cancelled() {
        return Ok(None);
    }
    if audio.is_empty()
        || audio
            .iter()
            .all(|sample| sample.abs() < 1.0 / i16::MAX as f32)
    {
        return Ok(Some(Output {
            text: String::new(),
            used_fallback: false,
        }));
    }
    let primary = Provider {
        endpoint: endpoint(
            &settings.remote_transcription_url,
            settings.remote_transcription_format,
        )?,
        key: settings
            .remote_transcription_api_keys
            .get("remote")
            .map(String::as_str),
        model: &settings.remote_transcription_model,
        language: &settings.remote_transcription_language,
        format: settings.remote_transcription_format,
    };
    let fallback = if allow_fallback && settings.remote_transcription_fallback_enabled {
        let key = settings
            .remote_transcription_api_keys
            .get("fallback")
            .map_or("", String::as_str);
        let format = settings.remote_transcription_fallback_format;
        match cloud_endpoint(
            &settings.remote_transcription_fallback_url,
            format,
            key,
            &settings.remote_transcription_fallback_model,
        )
        .and_then(|cloud| {
            distinct_endpoints(Some(&primary.endpoint), &cloud)?;
            Ok(cloud)
        }) {
            Ok(endpoint) => Some(Provider {
                endpoint,
                key: Some(key),
                model: &settings.remote_transcription_fallback_model,
                language: &settings.remote_transcription_fallback_language,
                format,
            }),
            Err(error) => {
                log::warn!("Cloud fallback skipped: {error}");
                None
            }
        }
    } else {
        None
    };
    let timeout = if fallback.is_some() {
        PRIMARY_WITH_FALLBACK_TIMEOUT
    } else {
        REQUEST_TIMEOUT
    };
    let wav = encode_wav(audio)?;
    route(primary, fallback, &wav, timeout, cancelled).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    fn serve(
        expected_key: &'static str,
        model: &'static str,
        delay: Duration,
        status: &'static str,
        body: &'static str,
    ) -> (String, std::thread::JoinHandle<()>) {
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
            let raw_wav = model == "pulse";
            let expected = if raw_wav {
                "POST /waves/v1/stt/?model=pulse&language=hi HTTP/1.1"
            } else {
                "POST /api/v1/audio/transcriptions HTTP/1.1"
            };
            assert_eq!(header.trim_end(), expected);

            let mut content_length = None;
            let mut authorized = false;
            let mut binary_content_type = false;
            loop {
                header.clear();
                assert_ne!(reader.read_line(&mut header).unwrap(), 0);
                if header == "\r\n" {
                    break;
                }
                if let Some((key, value)) = header.trim_end().split_once(':') {
                    if key.eq_ignore_ascii_case("authorization") {
                        authorized = value.trim() == format!("Bearer {expected_key}");
                    }
                    if key.eq_ignore_ascii_case("content-type") {
                        binary_content_type = value.trim() == "application/octet-stream";
                    }
                    if key.eq_ignore_ascii_case("content-length") {
                        content_length = Some(value.trim().parse().unwrap());
                    }
                }
            }
            assert!(authorized);
            let mut bytes = vec![0; content_length.unwrap()];
            reader.read_exact(&mut bytes).unwrap();
            if raw_wav {
                assert!(binary_content_type);
                assert_eq!(bytes, encode_wav(&[0.2, -0.2]).unwrap());
            } else {
                let request = String::from_utf8_lossy(&bytes);
                assert!(request.contains("name=\"file\""));
                assert!(
                    request.contains("Content-Type: audio/wav")
                        || request.contains("content-type: audio/wav")
                );
                assert!(request.contains("RIFF"));
                assert!(request.contains("name=\"model\""));
                assert!(request.contains(model));
            }

            std::thread::sleep(delay);
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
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

    fn primary(status: &'static str, body: &'static str) -> (String, std::thread::JoinHandle<()>) {
        serve("test-key", "test-model", Duration::ZERO, status, body)
    }

    fn cloud(status: &'static str, body: &'static str) -> (String, std::thread::JoinHandle<()>) {
        serve("cloud-key", "cloud-model", Duration::ZERO, status, body)
    }

    async fn with_fallback(
        base: &str,
        cloud_url: &str,
        timeout: Duration,
        cancelled: impl Fn() -> bool,
    ) -> Result<Option<Output>> {
        route(
            Provider {
                endpoint: endpoint(base, RemoteAudioFormat::OpenAi)?,
                key: Some("test-key"),
                model: "test-model",
                language: "",
                format: RemoteAudioFormat::OpenAi,
            },
            Provider {
                endpoint: endpoint(cloud_url, RemoteAudioFormat::OpenAi)?,
                key: Some("cloud-key"),
                model: "cloud-model",
                language: "",
                format: RemoteAudioFormat::OpenAi,
            }
            .into(),
            &encode_wav(&[0.2, -0.2])?,
            timeout,
            cancelled,
        )
        .await
    }

    #[tokio::test]
    async fn remote_transcription_sends_openai_multipart_and_returns_text() {
        let (base, worker) = primary("200 OK", r#"{"text":"test dictation"}"#);
        let output = transcribe(&[0.2, -0.2], &test_settings(base), true, || false)
            .await
            .unwrap()
            .unwrap();
        worker.join().unwrap();
        assert_eq!(output.text, "test dictation");
        assert!(!output.used_fallback);
    }

    #[tokio::test]
    async fn remote_transcription_preserves_server_error_detail_with_fallback_off() {
        let (base, worker) = primary(
            "503 Service Unavailable",
            r#"{"detail":"Transcription model is unavailable"}"#,
        );
        let settings = test_settings(format!("{base}/audio/transcriptions"));
        let error = transcribe(&[0.2, -0.2], &settings, true, || false)
            .await
            .err()
            .unwrap();
        worker.join().unwrap();
        assert!(error
            .to_string()
            .contains("Transcription model is unavailable"));
    }

    #[tokio::test]
    async fn remote_fallback_uses_its_own_credentials_on_outage_or_timeout() {
        for (status, delay) in [
            ("503 Service Unavailable", Duration::ZERO),
            ("200 OK", Duration::from_millis(500)),
        ] {
            let (base, worker) = serve(
                "test-key",
                "test-model",
                delay,
                status,
                r#"{"text":"primary"}"#,
            );
            let (cloud_url, cloud_worker) = cloud("200 OK", r#"{"text":"cloud dictation"}"#);
            let output = with_fallback(&base, &cloud_url, Duration::from_millis(250), || false)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(output.text, "cloud dictation");
            assert!(output.used_fallback);
            worker.join().unwrap();
            cloud_worker.join().unwrap();
        }
    }

    #[tokio::test]
    async fn remote_fallback_covers_connection_refusal() {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/api/v1", socket.local_addr().unwrap());
        drop(socket);
        let (cloud_url, worker) = cloud("200 OK", r#"{"text":"cloud dictation"}"#);
        let output = with_fallback(&base, &cloud_url, REQUEST_TIMEOUT, || false)
            .await
            .unwrap()
            .unwrap();
        assert!(output.used_fallback);
        worker.join().unwrap();
    }

    #[tokio::test]
    async fn remote_fallback_skips_client_errors_silence_success_and_cancellation() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let cloud_url = format!("http://{}/api/v1", listener.local_addr().unwrap());
        for (status, body, expected) in [
            (
                "422 Unprocessable Entity",
                r#"{"detail":"No speech"}"#,
                None,
            ),
            ("401 Unauthorized", "{}", None),
            ("200 OK", r#"{"text":""}"#, Some("")),
            ("200 OK", r#"{"text":"primary"}"#, Some("primary")),
        ] {
            let (base, worker) = primary(status, body);
            let result = with_fallback(&base, &cloud_url, REQUEST_TIMEOUT, || false).await;
            assert_eq!(
                result.ok().flatten().map(|output| output.text).as_deref(),
                expected
            );
            worker.join().unwrap();
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
        }
        let (base, worker) = serve(
            "test-key",
            "test-model",
            Duration::from_millis(400),
            "503 Service Unavailable",
            "{}",
        );
        let started = std::time::Instant::now();
        let output = with_fallback(&base, &cloud_url, REQUEST_TIMEOUT, || {
            started.elapsed() >= Duration::from_millis(150)
        })
        .await
        .unwrap();
        assert!(output.is_none());
        worker.join().unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        let output = transcribe(
            &[0.0; 64],
            &test_settings("unused".to_owned()),
            true,
            || false,
        )
        .await
        .unwrap()
        .unwrap();
        assert!(output.text.is_empty());
    }

    #[tokio::test]
    async fn remote_raw_wav_works_as_primary_and_as_openai_fallback() {
        let audio = [0.2, -0.2];
        for is_fallback in [false, true] {
            let (base, worker) = serve(
                "pulse-key",
                "pulse",
                Duration::ZERO,
                "200 OK",
                r#"{"transcription":"mixed dictation"}"#,
            );
            let url = format!("{}/waves/v1/stt/", base.strip_suffix("/api/v1").unwrap());
            let result = if is_fallback {
                let (base, primary_worker) = primary("503 Service Unavailable", "{}");
                let result = route(
                    Provider {
                        endpoint: endpoint(&base, RemoteAudioFormat::OpenAi).unwrap(),
                        key: Some("test-key"),
                        model: "test-model",
                        language: "",
                        format: RemoteAudioFormat::OpenAi,
                    },
                    Some(Provider {
                        endpoint: endpoint(&url, RemoteAudioFormat::RawWav).unwrap(),
                        key: Some("pulse-key"),
                        model: "pulse",
                        language: "hi",
                        format: RemoteAudioFormat::RawWav,
                    }),
                    &encode_wav(&audio).unwrap(),
                    REQUEST_TIMEOUT,
                    || false,
                )
                .await;
                primary_worker.join().unwrap();
                result
            } else {
                let settings: AppSettings = serde_json::from_value(serde_json::json!({
                    "remote_transcription_url": url,
                    "remote_transcription_api_keys": {"remote": "pulse-key"},
                    "remote_transcription_model": "pulse",
                    "remote_transcription_language": "hi",
                    "remote_transcription_format": "raw_wav"
                }))
                .unwrap();
                transcribe(&audio, &settings, true, || false).await
            }
            .unwrap()
            .unwrap();
            worker.join().unwrap();
            assert_eq!(result.text, "mixed dictation");
            assert_eq!(result.used_fallback, is_fallback);
        }
    }

    #[test]
    fn remote_fallback_requires_https_separate_endpoint_and_credentials() {
        let format = RemoteAudioFormat::OpenAi;
        let primary = endpoint("https://chronicle.test/api/v1", format).unwrap();
        assert!(cloud_endpoint("https://cloud.test/v1", format, "key", "model").is_ok());
        assert!(cloud_endpoint("http://cloud.test/v1", format, "key", "model").is_err());
        assert!(cloud_endpoint("https://cloud.test/v1", format, "", "model").is_err());
        let same = cloud_endpoint(
            "https://chronicle.test/api/v1/audio/transcriptions/",
            RemoteAudioFormat::RawWav,
            "key",
            "model",
        )
        .unwrap();
        assert!(distinct_endpoints(Some(&primary), &same).is_err());
    }
}
