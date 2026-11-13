use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, UdpSocket},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const SCHEMA: &str = include_str!("../registers.json");
pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    pub ip: String,
    pub pn: String,
    pub interval: u64,
    #[serde(default = "default_scale")]
    pub scale: f32,
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub dark: bool,
    #[serde(default)]
    pub theme_revision: u8,
    #[serde(default = "cutoff_low")]
    pub cutoff_low: f64,
    #[serde(default = "cutoff_high")]
    pub cutoff_high: f64,
    #[serde(default)]
    pub battery: crate::battery::Profile,
    #[serde(default = "default_server_mode")]
    pub server_mode: bool,
    #[serde(default)]
    pub cloud: Option<crate::cloud::CloudConfig>,
    #[serde(default)]
    pub connection_history: Vec<crate::cloud::CloudProfile>,
}
fn default_server_mode() -> bool {
    true
}
fn cutoff_low() -> f64 {
    23.0
}
fn cutoff_high() -> f64 {
    23.4
}
fn default_scale() -> f32 {
    1.0
}
fn default_opacity() -> f32 {
    0.40
}
impl Default for Config {
    fn default() -> Self {
        Self {
            ip: "192.168.0.100".into(),
            pn: "".into(),
            interval: 5,
            scale: default_scale(),
            opacity: default_opacity(),
            dark: true,
            theme_revision: 2,
            cutoff_low: cutoff_low(),
            cutoff_high: cutoff_high(),
            battery: crate::battery::Profile::default(),
            server_mode: true,
            cloud: None,
            connection_history: Vec::new(),
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Sample {
    pub ts: f64,
    pub load: f64,
    pub pv: f64,
    pub grid: f64,
    pub battery: f64,
    pub voltage: f64,
    pub soc: Option<f64>,
}
#[derive(Clone)]
pub struct State {
    pub status: String,
    pub error: String,
    pub last_update: Option<f64>,
    pub protocol: Option<u16>,
    pub values: BTreeMap<String, f64>,
    pub config_values: BTreeMap<String, f64>,
    pub faults: BTreeMap<String, f64>,
    pub raw: BTreeMap<u16, u16>,
    pub history: Vec<Sample>,
    pub extras_updated: Option<f64>,
    pub demo: bool,
    pub marks: Vec<crate::forecast::Terminal>,
    pub cloud_mode: bool,
    pub cloud_connected: Option<bool>,
    pub cloud_forecast: Option<crate::cloud::CloudForecast>,
    pub history_resolution_seconds: f64,
    pub history_error: String,
}
impl State {
    pub fn new(demo: bool) -> Self {
        Self {
            status: "Подключение".into(),
            error: String::new(),
            last_update: None,
            protocol: None,
            values: BTreeMap::new(),
            config_values: BTreeMap::new(),
            faults: BTreeMap::new(),
            raw: BTreeMap::new(),
            history: Vec::new(),
            extras_updated: None,
            demo,
            marks: Vec::new(),
            cloud_mode: false,
            cloud_connected: None,
            cloud_forecast: None,
            history_resolution_seconds: 5.,
            history_error: String::new(),
        }
    }
    pub fn v(&self, key: &str) -> Option<f64> {
        self.values.get(key).copied()
    }
    pub fn stale(&self) -> bool {
        !self.demo
            && (self.cloud_connected == Some(false)
                || self.last_update.is_none_or(|ts| now() - ts > 18.0))
    }
    pub fn grid_supporting_home(&self) -> bool {
        let load=self.v("output_power").unwrap_or(0.).max(0.);
        let small=self.v("battery_average_power").unwrap_or(0.) >= -(75_f64.max(load*0.20));
        let bypass=self.v("operating_mode")==Some(2.) && self.v("grid_voltage").unwrap_or(0.)>80.;
        small && (self.v("grid_power").unwrap_or(0.)>20_f64.max(load*0.75) || bypass)
    }
    pub fn low_power_discharge(&self) -> bool {
        self.v("battery_average_power").is_some_and(|p|p < -20. && p.abs()<75.)
    }
    pub fn power_status(&self) -> &'static str {
        let power=self.v("battery_average_power").unwrap_or(0.);
        if self.grid_supporting_home(){if power>20.{"От сети · заряжается"}else{"Питание от сети"}}
        else if self.low_power_discharge(){"Небольшой расход батареи"}
        else if power < -20.{"Питает ваш дом"}else if power>20.{"Батарея заряжается"}else{"Батарея в ожидании"}
    }
}
pub type Shared = Arc<Mutex<State>>;
pub struct Monitor {
    pub state: Shared,
    pub stop: Arc<AtomicBool>,
    pub config: Config,
    pub directory: PathBuf,
}
impl Monitor {
    pub fn new(directory: PathBuf, demo: bool) -> io::Result<Self> {
        fs::create_dir_all(&directory)?;
        let path = directory.join("config.json");
        let mut config: Config = if path.exists() {
            serde_json::from_slice(&fs::read(&path)?).map_err(io::Error::other)?
        } else {
            Config::default()
        };
        if config.connection_history.is_empty() {
            if let Some(cloud) = config.cloud.clone() {
                crate::cloud::remember(&mut config.connection_history, &cloud, "Мой сервер");
            }
        }
        config.interval = config.interval.clamp(3, 60);
        config.scale = config.scale.clamp(0.85, 1.5);
        config.opacity = config.opacity.clamp(0.18, 0.85);
        config.ip.parse::<Ipv4Addr>().map_err(io::Error::other)?;
        fs::write(&path, serde_json::to_vec_pretty(&config)?)?;
        let mut s = State::new(demo);
        s.cloud_mode = config.server_mode;
        if let Ok(bytes) = fs::read(directory.join("calibration.json")) {
            s.marks = serde_json::from_slice(&bytes).unwrap_or_default();
        }
        if let Ok(file) = File::open(directory.join(if config.server_mode {
            "cloud-history.jsonl"
        } else {
            "history.jsonl"
        })) {
            s.history = BufReader::new(file)
                .lines()
                .map_while(Result::ok)
                .filter_map(|line| serde_json::from_str::<Sample>(&line).ok())
                .filter(|r| r.ts >= now() - 604800.0)
                .collect();
        }
        if demo {
            let words: [u16; 34] = [
                3, 0, 0, 0, 2300, 22, 5000, 385, 0, 2300, 17, 5000, 362, 391, 263, 65534, 65058,
                3706, 270, 0, 0, 0, 0, 0, 9, 24, 28, 23, 82, 0, 96, 65534, 0, 0,
            ];
            s.raw = words
                .into_iter()
                .enumerate()
                .map(|(i, w)| (201 + i as u16, w))
                .collect();
            s.values = decode(&s.raw, "live");
            s.status = "Демо-снимок".into();
            s.last_update = Some(now());
            s.protocol = Some(1);
        }
        Ok(Self {
            state: Arc::new(Mutex::new(s)),
            stop: Arc::new(AtomicBool::new(false)),
            config,
            directory,
        })
    }
    pub fn spawn(&self) {
        if self.state.lock().unwrap().demo {
            return;
        }
        let state = self.state.clone();
        let stop = self.stop.clone();
        let config = self.config.clone();
        let dir = self.directory.clone();
        if config.server_mode && config.cloud.is_none() {
            state.lock().unwrap().status = "Подключите сервер в настройках".into();
            return;
        }
        thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let result = if config.server_mode {
                    crate::cloud::run(config.cloud.as_ref().unwrap(), &state, &stop, &dir)
                } else {
                    session(&config, &state, &stop, &dir)
                };
                if let Err(error) = result {
                    let mut s = state.lock().unwrap();
                    s.status = "Нет связи".into();
                    s.error = error.to_string();
                    if config.server_mode {
                        s.cloud_connected = Some(false);
                    }
                }
                sleep_stop(&stop, Duration::from_secs(8));
            }
        });
    }
    pub fn reconfigure(&mut self, config: &Config) -> io::Result<()> {
        self.save_config(config)?;
        self.stop.store(true, Ordering::Relaxed);
        let new_monitor = Monitor::new(self.directory.clone(), false)?;
        *self = new_monitor;
        self.spawn();
        Ok(())
    }
    pub fn save_config(&self, config: &Config) -> io::Result<()> {
        fs::write(
            self.directory.join("config.json"),
            serde_json::to_vec_pretty(config)?,
        )
    }
    pub fn mark_terminal(&self, kind: &str) -> io::Result<()> {
        if self.config.server_mode {
            let config = self
                .config
                .cloud
                .clone()
                .ok_or_else(|| io::Error::other("Сначала подключите сервер"))?;
            // Network work runs outside the UI and the shared state lock.
            let state = self.state.clone();
            let kind = kind.to_owned();
            std::thread::spawn(move || {
                let result = crate::cloud::calibrate(&config, &kind.to_owned());
                let mut s = state.lock().unwrap();
                s.error = match result {
                    Ok(()) => {
                        "Отметка сохранена на VPS. Прогноз обновится со следующим измерением."
                            .into()
                    }
                    Err(e) => e.to_string(),
                };
            });
            return Ok(());
        }

        let mut s = self.state.lock().unwrap();
        if s.demo {
            return Err(io::Error::other(
                "Демо не используется для обучения прогноза",
            ));
        }
        let Some(last) = s.history.last() else {
            return Err(io::Error::other("Нет измерений"));
        };
        if now() - last.ts > if kind == "empty" { 120. } else { 18. } {
            return Err(io::Error::other("Последнее измерение слишком старое"));
        }
        if kind == "empty" && last.voltage > 24. {
            return Err(io::Error::other(
                "Напряжение выше 24 В. Эта отметка предназначена для реального отключения на низком напряжении.",
            ));
        }
        if kind != "full" && kind != "empty" {
            return Err(io::Error::other("Неизвестный тип отметки"));
        }
        let mark = crate::forecast::Terminal {
            ts: last.ts,
            kind: kind.into(),
            voltage: last.voltage,
        };
        let mut marks = s.marks.clone();
        marks.push(mark);
        marks.retain(|m| m.ts >= now() - 604800.);
        fs::write(
            self.directory.join("calibration.json"),
            serde_json::to_vec_pretty(&marks)?,
        )?;
        s.marks = marks;
        Ok(())
    }
}
pub(crate) fn sleep_stop(stop: &AtomicBool, duration: Duration) {
    let end = Instant::now() + duration;
    while Instant::now() < end && !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(100));
    }
}

pub fn crc(bytes: &[u8]) -> u16 {
    let mut c = 0xffff;
    for b in bytes {
        c ^= *b as u16;
        for _ in 0..8 {
            c = (c >> 1) ^ if c & 1 != 0 { 0xa001 } else { 0 };
        }
    }
    c
}
pub fn read_registers<S: Read + Write>(
    stream: &mut S,
    start: u16,
    count: u16,
) -> io::Result<BTreeMap<u16, u16>> {
    let mut request = vec![1, 3];
    request.extend(start.to_be_bytes());
    request.extend(count.to_be_bytes());
    request.extend(crc(&request).to_le_bytes());
    stream.write_all(&request)?;
    let mut head = [0u8; 3];
    stream.read_exact(&mut head)?;
    if head[..2] == [1, 0x83] {
        let mut tail = [0u8; 2];
        stream.read_exact(&mut tail)?;
        let fault = [head.as_slice(), tail.as_slice()].concat();
        if crc(&fault) != 0 {
            return Err(io::Error::other("CRC ответа ошибки не совпадает"));
        }
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("Modbus: исключение {}, регистр {}", head[2], start),
        ));
    }
    if head[0] != 1 || head[1] != 3 || head[2] as u16 != count * 2 {
        return Err(io::Error::other(format!("Неожиданный ответ: {head:02x?}")));
    }
    let mut tail = vec![0; count as usize * 2 + 2];
    stream.read_exact(&mut tail)?;
    if crc(&[head.as_slice(), tail.as_slice()].concat()) != 0 {
        return Err(io::Error::other("Контрольная сумма ответа не совпадает"));
    }
    Ok((0..count)
        .map(|i| {
            (
                start + i,
                u16::from_be_bytes([tail[2 * i as usize], tail[2 * i as usize + 1]]),
            )
        })
        .collect())
}
pub fn identify<S: Read + Write>(stream: &mut S, pn: &str) -> io::Result<()> {
    stream.write_all(b"AT+DTUPN?\r\n")?;
    let mut data = Vec::new();
    for _ in 0..256 {
        let mut b = [0];
        stream.read_exact(&mut b)?;
        data.push(b[0]);
        if data.ends_with(b"\r\n") {
            break;
        }
    }
    if data != format!("AT+DTUPN:{pn}\r\n").as_bytes() {
        return Err(io::Error::other("Номер Wi-Fi-модуля не совпадает"));
    }
    Ok(())
}
pub fn decode(raw: &BTreeMap<u16, u16>, section: &str) -> BTreeMap<String, f64> {
    let schema: serde_json::Value = serde_json::from_str(SCHEMA).unwrap();
    let mut result = BTreeMap::new();
    for spec in schema[section].as_array().unwrap() {
        let address = spec["register"].as_u64().unwrap() as u16;
        let Some(word) = raw.get(&address) else {
            continue;
        };
        let mut value = *word as f64;
        if spec["word_count"].as_u64() == Some(2) {
            let Some(second) = raw.get(&(address + 1)) else {
                continue;
            };
            value = (((*word as u32) << 16) | *second as u32) as f64;
        } else if spec["signed"].as_bool() == Some(true) && *word >= 32768 {
            value -= 65536.0;
        }
        value /= spec["divisor"].as_f64().unwrap_or(1.0);
        result.insert(spec["key"].as_str().unwrap().into(), value);
    }
    result
}
fn session(
    cfg: &Config,
    shared: &Shared,
    stop: &AtomicBool,
    dir: &std::path::Path,
) -> io::Result<()> {
    let ip = cfg.ip.parse::<Ipv4Addr>().map_err(io::Error::other)?;
    let udp = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    udp.connect((ip, 58899))?;
    let local = udp.local_addr()?.ip();
    let listener = TcpListener::bind((local, 8899))?;
    listener.set_nonblocking(true)?;
    {
        let mut s = shared.lock().unwrap();
        s.status = "Подключение".into();
        s.error.clear();
    }
    let deadline = Instant::now() + Duration::from_secs(25);
    let mut next = Instant::now();
    let mut accepted = None;
    while Instant::now() < deadline && !stop.load(Ordering::Relaxed) {
        if Instant::now() >= next {
            udp.send(format!("set>server={local}:8899;").as_bytes())?;
            next = Instant::now() + Duration::from_secs(6);
        }
        match listener.accept() {
            Ok((stream, peer)) if peer.ip() == ip => {
                accepted = Some(stream);
                break;
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e),
        }
        thread::sleep(Duration::from_millis(100));
    }
    let Some(mut stream) = accepted else {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "Модуль не подключился. Проверьте IP и доступ программы в частной сети Windows.",
        ));
    };
    prepare_stream(&stream)?;
    identify(&mut stream, &cfg.pn)?;
    thread::sleep(Duration::from_millis(500));
    let protocol = read_registers(&mut stream, 184, 1)?[&184];
    shared.lock().unwrap().protocol = Some(protocol);
    if protocol != 1 {
        return Err(io::Error::other(format!(
            "Протокол {protocol} не поддерживается: программа рассчитана на Protocol 1."
        )));
    }
    let mut extra = Instant::now() - Duration::from_secs(61);
    let mut prune = Instant::now() - Duration::from_secs(3601);
    while !stop.load(Ordering::Relaxed) {
        let began = Instant::now();
        let raw = read_registers(&mut stream, 201, 34)?;
        let values = decode(&raw, "live");
        let ts = now();
        let sample = Sample {
            ts,
            load: *values.get("output_power").unwrap_or(&0.),
            pv: *values.get("pv_power").unwrap_or(&0.),
            grid: *values.get("grid_power").unwrap_or(&0.),
            battery: *values.get("battery_average_power").unwrap_or(&0.),
            voltage: *values.get("battery_voltage").unwrap_or(&0.),
            soc: values.get("battery_percent").copied(),
        };
        {
            let mut s = shared.lock().unwrap();
            s.raw.extend(raw);
            s.values = values;
            s.last_update = Some(ts);
            s.status = "В реальном времени".into();
            s.error.clear();
            s.history.push(sample.clone());
            s.history.retain(|r| r.ts >= ts - 604800.);
        }
        let history_file = dir.join("history.jsonl");
        let history_result = (|| -> io::Result<()> {
            if prune.elapsed().as_secs() > 3600 {
                let s = shared.lock().unwrap();
                let mut file = File::create(dir.join("history.tmp"))?;
                for row in &s.history {
                    serde_json::to_writer(&mut file, row)?;
                    file.write_all(b"\n")?;
                }
                drop(file);
                if history_file.exists() {
                    fs::remove_file(&history_file)?;
                }
                fs::rename(dir.join("history.tmp"), &history_file)?;
                prune = Instant::now();
            } else {
                let mut file = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(history_file)?;
                serde_json::to_writer(&mut file, &sample)?;
                file.write_all(b"\n")?;
            }
            Ok(())
        })();
        if let Err(e) = history_result {
            shared.lock().unwrap().error = format!("Не удалось сохранить историю: {e}");
        }
        if extra.elapsed().as_secs() >= 60 {
            for (section, key, address, count) in
                [("status", "faults", 100, 10), ("config", "config", 300, 44)]
            {
                thread::sleep(Duration::from_millis(200));
                match read_registers(&mut stream, address, count) {
                    Ok(raw) => {
                        let decoded = decode(&raw, section);
                        let mut s = shared.lock().unwrap();
                        s.raw.extend(raw);
                        if key == "faults" {
                            s.faults = decoded;
                        } else {
                            s.config_values = decoded;
                        }
                        s.extras_updated = Some(now());
                    }
                    Err(e) if e.kind() == io::ErrorKind::Unsupported => {
                        shared.lock().unwrap().error = e.to_string();
                    }
                    Err(e) => return Err(e),
                }
            }
            extra = Instant::now();
        }
        sleep_stop(
            stop,
            Duration::from_secs(cfg.interval).saturating_sub(began.elapsed()),
        );
    }
    Ok(())
}

fn prepare_stream(stream: &std::net::TcpStream) -> io::Result<()> {
    // Winsock can propagate FIONBIO from the listening socket to accept().
    // read_exact requires a blocking stream even though accept is polled.
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(8)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    Ok(())
}
pub fn mode(value: Option<f64>) -> &'static str {
    match value.map(|v| v as u16) {
        Some(0) => "Включение",
        Some(1) => "Ожидание",
        Some(2) => "От сети",
        Some(3) => "От аккумулятора",
        Some(4) => "Байпас",
        Some(5) => "Зарядка",
        Some(6) => "Ошибка",
        _ => "Ожидание",
    }
}
pub fn data_directory() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".local/share")
        })
        .join("GlassEnergyRust")
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Duplex {
        input: std::io::Cursor<Vec<u8>>,
        output: Vec<u8>,
    }
    impl Read for Duplex {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.input.read(&mut b[..1])
        }
    }
    impl Write for Duplex {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.output.extend(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    #[test]
    fn actual_capture_and_fragmentation() {
        let mut d = Duplex {
            input: std::io::Cursor::new(vec![1, 3, 2, 0x35, 1, 0x6e, 0xd4]),
            output: Vec::new(),
        };
        assert_eq!(read_registers(&mut d, 171, 1).unwrap()[&171], 0x3501);
        assert_eq!(d.output, [1, 3, 0, 0xab, 0, 1, 0xf5, 0xea]);
    }
    #[test]
    fn rejects_bad_crc() {
        let mut d = Duplex {
            input: std::io::Cursor::new(vec![1, 3, 2, 0x35, 1, 0x6e, 0]),
            output: Vec::new(),
        };
        assert!(read_registers(&mut d, 171, 1).is_err());
    }
    #[test]
    fn signed_values() {
        let raw = BTreeMap::from([(215, 263), (216, 65534), (217, 65058), (229, 82)]);
        let v = decode(&raw, "live");
        assert_eq!(v["battery_voltage"], 26.3);
        assert_eq!(v["battery_average_current"], -0.2);
        assert_eq!(v["battery_average_power"], -478.);
    }
    #[test]
    fn refuses_wrong_identity() {
        let mut d = Duplex {
            input: std::io::Cursor::new(b"AT+DTUPN:OTHER\r\n".to_vec()),
            output: Vec::new(),
        };
        assert!(identify(&mut d, "EXPECTED").is_err());
    }
    #[test]
    fn offline_values_are_stale() {
        let mut s = State::new(false);
        assert!(s.stale());
        s.last_update = Some(now() - 40.);
        assert!(s.stale());
    }
    #[test]
    fn real_udp_callback_and_poll() {
        let dir = std::env::temp_dir().join(format!("glass-rust-test-{}", now()));
        fs::create_dir_all(&dir).unwrap();
        let mut cfg = Config::default();
        cfg.ip = "127.0.0.1".into();
        cfg.pn = "EMULATOR".into();
        let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 58899)).unwrap();
        udp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let emulator = thread::spawn(move || {
            let mut buffer = [0u8; 256];
            let (n, _) = udp.recv_from(&mut buffer).unwrap();
            let command = std::str::from_utf8(&buffer[..n]).unwrap();
            let route = command
                .strip_prefix("set>server=")
                .unwrap()
                .trim_end_matches(';');
            let mut stream = std::net::TcpStream::connect(route).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut identity = vec![0u8; b"AT+DTUPN?\r\n".len()];
            stream.read_exact(&mut identity).unwrap();
            assert_eq!(identity, b"AT+DTUPN?\r\n");
            stream.write_all(b"AT+DTUPN:EMULATOR\r\n").unwrap();
            for expected in [184u16, 201, 100, 300] {
                let mut request = [0u8; 8];
                stream.read_exact(&mut request).unwrap();
                assert_eq!(crc(&request), 0);
                assert_eq!(request[1], 3);
                let address = u16::from_be_bytes([request[2], request[3]]);
                let count = u16::from_be_bytes([request[4], request[5]]);
                assert_eq!(address, expected);
                let mut response = vec![1, 3, (count * 2) as u8];
                for register in address..address + count {
                    let value: u16 = match register {
                        184 => 1,
                        213 => 362,
                        215 => 263,
                        217 => 65058,
                        229 => 82,
                        _ => 0,
                    };
                    response.extend(value.to_be_bytes());
                }
                response.extend(crc(&response).to_le_bytes());
                stream.write_all(&response).unwrap();
            }
            stop2.store(true, Ordering::Relaxed);
        });
        let shared = Arc::new(Mutex::new(State::new(false)));
        session(&cfg, &shared, &stop, &dir).unwrap();
        emulator.join().unwrap();
        let s = shared.lock().unwrap();
        assert_eq!(s.v("battery_percent"), Some(82.));
        assert_eq!(s.history.len(), 1);
        assert!(dir.join("history.jsonl").exists());
        drop(s);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn accepted_nonblocking_stream_is_reset_before_reads() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let client = thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(address).unwrap();
            thread::sleep(Duration::from_millis(180));
            stream.write_all(b"OK").unwrap();
        });
        let (mut stream, _) = loop {
            match listener.accept() {
                Ok(s) => break s,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5))
                }
                Err(e) => panic!("{e}"),
            }
        };
        // Reproduce Winsock's inherited mode even on the Linux test host.
        stream.set_nonblocking(true).unwrap();
        prepare_stream(&stream).unwrap();
        let mut reply = [0u8; 2];
        stream.read_exact(&mut reply).unwrap();
        assert_eq!(&reply, b"OK");
        client.join().unwrap();
    }
}
