//! Pinned HTTPS client. Authentication is sent only after certificate pin and
//! handshake signatures have been verified. Never redirects or falls back to LAN.
use crate::monitor::{Sample, Shared, now};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD},
};
use rustls::{
    DigitallySignedStruct, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::OpenOptions,
    io::Write,
    io::{self, Read},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct CloudConfig {
    pub url: String,
    pub token: String,
    #[serde(rename = "certificateSHA256")]
    pub certificate_sha256: String,
    #[serde(default = "enabled")]
    pub enabled: bool,
}
fn enabled() -> bool {
    true
}
impl std::fmt::Debug for CloudConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudConfig")
            .field("url", &self.url)
            .field("token", &"[redacted]")
            .finish()
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CloudProfile {
    pub name: String,
    pub config: CloudConfig,
    pub last_used: f64,
}
impl CloudConfig {
    pub fn parse(code: &str) -> io::Result<Self> {
        let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        let code = compact.as_str();
        if code.len() > 4096 {
            return Err(io::Error::other("Код подключения слишком длинный"));
        }
        let encoded = code
            .strip_prefix("GLASS1.")
            .ok_or_else(|| io::Error::other("Вставьте код GLASS1 из установщика VPS"))?;
        let bytes = URL_SAFE_NO_PAD
            .decode(encoded)
            .or_else(|_| URL_SAFE.decode(encoded))
            .or_else(|_| STANDARD.decode(encoded))
            .map_err(|_| io::Error::other("Код подключения повреждён"))?;
        let mut config: Self = serde_json::from_slice(&bytes)
            .map_err(|_| io::Error::other("Код подключения повреждён"))?;
        config.certificate_sha256 = config.certificate_sha256.to_lowercase().replace(':', "");
        config.enabled = true;
        config.validate()?;
        Ok(config)
    }
    pub fn validate(&self) -> io::Result<()> {
        let url = reqwest::Url::parse(&self.url)
            .map_err(|_| io::Error::other("Неверный адрес сервера"))?;
        if url.scheme() != "https"
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != "/v1/snapshot"
        {
            return Err(io::Error::other("Нужен HTTPS-адрес API сервера"));
        }
        if !(32..=256).contains(&self.token.len())
            || !self
                .token
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        {
            return Err(io::Error::other("Неверный ключ доступа"));
        }
        if self.certificate_sha256.len() != 64
            || !self
                .certificate_sha256
                .bytes()
                .all(|c| c.is_ascii_hexdigit())
        {
            return Err(io::Error::other("В коде нет отпечатка сертификата"));
        }
        Ok(())
    }
}
pub fn remember(profiles: &mut Vec<CloudProfile>, config: &CloudConfig, name: &str) {
    let name = name.trim();
    if let Some(p) = profiles.iter_mut().find(|p| p.config.url == config.url) {
        p.config = config.clone();
        p.last_used = now();
        if !name.is_empty() {
            p.name = name.to_owned();
        }
    } else {
        profiles.push(CloudProfile {
            name: if name.is_empty() {
                "Мой сервер".into()
            } else {
                name.into()
            },
            config: config.clone(),
            last_used: now(),
        });
    }
    profiles.sort_by(|a, b| b.last_used.total_cmp(&a.last_used));
}
#[derive(Debug)]
struct Pinned {
    digest: [u8; 32],
    algorithms: rustls::crypto::WebPkiSupportedAlgorithms,
}
impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let actual: [u8; 32] = Sha256::digest(end_entity.as_ref()).into();
        if actual != self.digest {
            return Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ));
        }
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        s: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, s, &self.algorithms)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        s: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, s, &self.algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}
pub fn client(config: &CloudConfig) -> io::Result<reqwest::blocking::Client> {
    config.validate()?;
    let mut digest = [0u8; 32];
    for (i, pair) in config
        .certificate_sha256
        .as_bytes()
        .chunks_exact(2)
        .enumerate()
    {
        digest[i] =
            u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).map_err(io::Error::other)?;
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Pinned {
        digest,
        algorithms: provider.signature_verification_algorithms,
    };
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    reqwest::blocking::Client::builder()
        .use_preconfigured_tls(tls)
        .redirect(reqwest::redirect::Policy::none())
        .https_only(true)
        .timeout(Duration::from_secs(12))
        .connect_timeout(Duration::from_secs(5))
        .no_proxy()
        .build()
        .map_err(io::Error::other)
}
#[derive(Clone, Debug, Deserialize)]
pub struct CloudForecast {
    pub runtime_minutes: Option<f64>,
    pub charge_minutes: Option<f64>,
    pub runtime_scenario: bool,
    pub charge_scenario: bool,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub matching_cycles: usize,
    #[serde(default)]
    pub observed_hours: f64,
    #[serde(default)]
    pub charge_complete: bool,
}
#[derive(Deserialize)]
pub struct Payload {
    pub schema_version: u32,
    pub timestamp: Option<f64>,
    pub connected: bool,
    pub fresh: bool,
    pub values: std::collections::BTreeMap<String, f64>,
    pub forecast: Option<CloudForecast>,
}
pub fn fetch(client: &reqwest::blocking::Client, config: &CloudConfig) -> io::Result<Payload> {
    let response = client
        .get(&config.url)
        .bearer_auth(&config.token)
        .send()
        .map_err(|_| {
            io::Error::other(
                "Нет защищённого соединения с сервером. Проверьте сеть и код подключения.",
            )
        })?;
    if response.status().as_u16() == 401 {
        return Err(io::Error::other(
            "Ключ доступа не подходит. Обновите код подключения.",
        ));
    }
    if !response.status().is_success() {
        return Err(io::Error::other("Сервер не отдал показания"));
    }
    let mut bytes = Vec::new();
    response.take(65537).read_to_end(&mut bytes)?;
    if bytes.len() > 65536 {
        return Err(io::Error::other("Слишком большой ответ сервера"));
    }
    let body: Payload = serde_json::from_slice(&bytes)
        .map_err(|_| io::Error::other("Некорректный ответ сервера"))?;
    if body.schema_version != 1
        || body
            .timestamp
            .is_some_and(|t| !t.is_finite() || t <= 0. || t > now() + 60.)
        || body.values.values().any(|v| !v.is_finite())
    {
        return Err(io::Error::other("Некорректные показания сервера"));
    }
    Ok(body)
}
#[derive(Deserialize)]
pub struct HistoryPayload {
    pub schema_version: u32,
    pub resolution_seconds: f64,
    pub samples: Vec<Sample>,
    pub calibration: Vec<crate::forecast::Terminal>,
}
fn api_url(config: &CloudConfig, path: &str) -> io::Result<reqwest::Url> {
    let mut url = reqwest::Url::parse(&config.url).map_err(io::Error::other)?;
    url.set_path(path);
    url.set_query(None);
    Ok(url)
}
pub fn fetch_history(
    client: &reqwest::blocking::Client,
    config: &CloudConfig,
) -> io::Result<HistoryPayload> {
    let mut url = api_url(config, "/v1/history")?;
    url.set_query(Some("hours=168&points=2800"));
    let response = client
        .get(url)
        .bearer_auth(&config.token)
        .send()
        .map_err(io::Error::other)?;
    if !response.status().is_success() {
        return Err(io::Error::other(
            "История недоступна. Обновите серверный сборщик до 0.2.",
        ));
    }
    let mut bytes = Vec::new();
    response.take(2_000_001).read_to_end(&mut bytes)?;
    if bytes.len() > 2_000_000 {
        return Err(io::Error::other("Слишком большая история"));
    }
    let body: HistoryPayload = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    if body.schema_version != 1
        || !(5.0..=7200.0).contains(&body.resolution_seconds)
        || body.samples.len() > 3201
        || body.samples.iter().any(|p| {
            ![p.ts, p.load, p.pv, p.grid, p.battery, p.voltage]
                .iter()
                .all(|v| v.is_finite())
                || p.ts <= 0.
                || p.ts > now() + 60.
        })
        || body.samples.windows(2).any(|p| p[0].ts >= p[1].ts)
    {
        return Err(io::Error::other("Некорректная история сервера"));
    }
    Ok(body)
}
pub fn calibrate(config: &CloudConfig, kind: &str) -> io::Result<()> {
    if !["full", "empty", "undo"].contains(&kind) {
        return Err(io::Error::other("Неизвестная отметка"));
    }
    let response = client(config)?
        .post(api_url(config, "/v1/calibration")?)
        .bearer_auth(&config.token)
        .header("Content-Type", "application/json")
        .body(serde_json::json!({"kind":kind,"confirmed":true}).to_string())
        .send()
        .map_err(io::Error::other)?;
    if !response.status().is_success() {
        return Err(io::Error::other(
            "Отметка не принята. Нужны свежие данные: полный заряд ≥27 В, окончание разряда ≤24 В. Проверьте версию сборщика.",
        ));
    }
    Ok(())
}
pub fn forecast_text(minutes: Option<f64>) -> String {
    let Some(m) = minutes.filter(|m| m.is_finite() && *m >= 0.) else {
        return "Нет данных".into();
    };
    let rounded = (m / 15.).round() * 15.;
    if rounded == 0. {
        "Меньше 15 минут".into()
    } else {
        crate::battery::duration_minutes(rounded as u64)
    }
}
pub fn run(config: &CloudConfig, state: &Shared, stop: &AtomicBool, dir: &Path) -> io::Result<()> {
    let client = client(config)?;
    let mut history_due = std::time::Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let body = fetch(&client, config)?;
        {
            let mut s = state.lock().unwrap();
            s.cloud_connected = Some(body.connected && body.fresh);
            s.cloud_forecast = body.forecast;
            s.values = body.values;
            s.last_update = body.timestamp;
            s.protocol = Some(1);
            s.error.clear();
            s.status = if body.timestamp.is_none() {
                "Сервер · ждём логгер"
            } else if !body.fresh || !body.connected {
                "Сервер · старые данные"
            } else {
                "Сервер на связи"
            }
            .into();
            if let Some(ts) = body.timestamp {
                if body.fresh && body.connected && s.history.last().is_none_or(|p| ts > p.ts) {
                    let sample = Sample {
                        ts,
                        load: s.v("output_power").unwrap_or(0.),
                        pv: s.v("pv_power").unwrap_or(0.),
                        grid: s.v("grid_power").unwrap_or(0.),
                        battery: s.v("battery_average_power").unwrap_or(0.),
                        voltage: s.v("battery_voltage").unwrap_or(0.),
                        soc: s.v("battery_percent"),
                    };
                    s.history.push(sample.clone());
                    s.history.retain(|p| p.ts > now() - 604800.);
                    let mut file = OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(dir.join("cloud-history.jsonl"))?;
                    writeln!(file, "{}", serde_json::to_string(&sample)?)?;
                }
            }
        }
        if std::time::Instant::now() >= history_due {
            let result = fetch_history(&client, config);
            let mut s = state.lock().unwrap();
            match result {
                Ok(h) => {
                    let last = h.samples.last().map(|p| p.ts).unwrap_or(0.);
                    let live: Vec<_> = s
                        .history
                        .iter()
                        .filter(|p| {
                            p.ts > last
                                && s.cloud_connected == Some(true)
                                && s.last_update == Some(p.ts)
                        })
                        .cloned()
                        .collect();
                    s.history = h.samples;
                    s.history.extend(live);
                    s.marks = h.calibration;
                    s.history_resolution_seconds = h.resolution_seconds;
                    s.history_error.clear();
                    if let Ok(mut file) = std::fs::File::create(dir.join("cloud-history.jsonl")) {
                        for point in &s.history {
                            if let Ok(line) = serde_json::to_string(point) {
                                let _ = writeln!(file, "{line}");
                            }
                        }
                    }
                }
                Err(e) => s.history_error = e.to_string(),
            }
            history_due = std::time::Instant::now() + Duration::from_secs(300);
        }
        crate::monitor::sleep_stop(stop, Duration::from_secs(5));
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> CloudConfig {
        CloudConfig {
            url: "https://127.0.0.1:42721/v1/snapshot".into(),
            token: "a".repeat(43),
            certificate_sha256: "b".repeat(64),
            enabled: true,
        }
    }
    #[test]
    fn parse_and_reject_http() {
        let c = config();
        let code = format!(
            "GLASS1.{}",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&c).unwrap())
        );
        assert!(CloudConfig::parse(&code).is_ok());
        assert!(CloudConfig::parse(&format!("  {}\n{}  ", &code[..64], &code[64..])).is_ok());
        let mut bad = c;
        bad.url = bad.url.replace("https:", "http:");
        assert!(bad.validate().is_err());
    }
    #[test]
    fn remember_updates_same_server_without_duplicate() {
        let mut p = vec![];
        let mut c = config();
        remember(&mut p, &c, "Дом");
        c.token = "c".repeat(43);
        remember(&mut p, &c, "");
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].name, "Дом");
        assert_eq!(p[0].config.token, c.token);
    }
    #[test]
    fn readable_time() {
        assert_eq!(forecast_text(Some(465.)), "7 часов 45 минут");
        assert_eq!(forecast_text(None), "Нет данных");
    }
}
