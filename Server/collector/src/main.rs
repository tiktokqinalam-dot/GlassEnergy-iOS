//! Persistent read-only Protocol 1 collector. No inverter setting writes.
use glass_energy::{
    battery,
    monitor::{Sample, decode, identify, now, read_registers},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
struct DeadlineStream {
    stream: TcpStream,
    deadline: Instant,
}
impl DeadlineStream {
    fn begin(&mut self) {
        self.deadline = Instant::now() + Duration::from_secs(8);
    }
    fn remaining(&self) -> io::Result<Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "operation deadline"))
    }
}
impl Read for DeadlineStream {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.remaining()?))?;
        self.stream.read(b)
    }
}
impl Write for DeadlineStream {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.remaining()?))?;
        self.stream.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
fn atomic(dir: &Path, row: &Value) -> io::Result<()> {
    let temp = dir.join("snapshot.json.tmp");
    fs::write(&temp, serde_json::to_vec(row)?)?;
    fs::rename(temp, dir.join("snapshot.json"))
}
fn load_history(dir: &Path) -> Vec<Sample> {
    let mut history = Vec::new();
    let day = (now() / 86400.) as u64;
    for d in day.saturating_sub(2)..=day {
        if let Ok(file) = fs::File::open(dir.join(format!("telemetry-{d}.jsonl"))) {
            for line in BufReader::new(file).lines().map_while(Result::ok) {
                if let Ok(s) = serde_json::from_str::<Sample>(&line) {
                    if now() - s.ts < 172800. && s.ts <= now() + 5. {
                        history.push(s);
                    }
                }
            }
        }
    }
    history.sort_by(|a, b| a.ts.total_cmp(&b.ts));
    history.dedup_by(|a, b| a.ts == b.ts);
    history
}
fn clean(dir: &Path, day: u64) {
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            if let Some(name) = e.file_name().to_str() {
                if let Some(n) = name
                    .strip_prefix("telemetry-")
                    .and_then(|n| n.strip_suffix(".jsonl"))
                    .and_then(|n| n.parse::<u64>().ok())
                {
                    if n + 7 < day {
                        let _ = fs::remove_file(e.path());
                    }
                }
            }
        }
    }
}
fn make_snapshot(values: &BTreeMap<String, f64>, history: &[Sample]) -> Value {
    let projection = battery::project(history, &[], &battery::Profile::default(), 23.4);
    let forecast=projection.map(|p|json!({"runtime_minutes":(p.discharge.low+p.discharge.high)/120.,"charge_minutes":(p.charge.low+p.charge.high)/120.,"runtime_low_minutes":p.discharge.low/60.,"runtime_high_minutes":p.discharge.high/60.,"runtime_scenario":p.discharge_scenario,"charge_scenario":p.charge_scenario,"low_confidence":true,"method":p.label}));
    json!({"schema_version":1,"timestamp":history.last().map(|s|s.ts),"connected":true,"values":values,"forecast":forecast})
}
fn session(stream: TcpStream, pn: &str, dir: &Path, history: &mut Vec<Sample>) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    let mut socket = DeadlineStream {
        stream,
        deadline: Instant::now() + Duration::from_secs(8),
    };
    identify(&mut socket, pn)?;
    println!("IDENTITY_OK");
    socket.begin();
    if read_registers(&mut socket, 184, 1)?[&184] != 1 {
        return Err(io::Error::other("unsupported protocol"));
    }
    println!("PROTOCOL_OK 1");
    let mut previous_day = 0;
    loop {
        socket.begin();
        let values = decode(&read_registers(&mut socket, 201, 34)?, "live");
        let ts = now();
        let v = |key: &str| values.get(key).copied().unwrap_or(0.);
        let sample = Sample {
            ts,
            load: v("output_power"),
            pv: v("pv_power"),
            grid: v("grid_power"),
            battery: v("battery_average_power"),
            voltage: v("battery_voltage"),
            soc: values.get("battery_percent").copied(),
        };
        history.push(sample.clone());
        let before = history.partition_point(|s| s.ts < ts - 172800.);
        if before > 0 {
            history.drain(..before);
        }
        let day = (ts / 86400.) as u64;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(format!("telemetry-{day}.jsonl")))?;
        writeln!(file, "{}", serde_json::to_string(&sample)?)?;
        atomic(dir, &make_snapshot(&values, history))?;
        if day != previous_day {
            clean(dir, day);
            previous_day = day;
        }
        println!("DATA_OK timestamp={:.0}", ts);
        thread::sleep(Duration::from_secs(5));
    }
}
fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let arg = |k: &str, d: &str| {
        args.windows(2)
            .find(|v| v[0] == k)
            .map(|v| v[1].clone())
            .unwrap_or_else(|| d.into())
    };
    let dir = PathBuf::from(arg("--data-dir", "/var/lib/glass-energy"));
    fs::create_dir_all(&dir)?;
    let bind = arg("--bind", "0.0.0.0:8899");
    let pn = arg("--pn", "E50000253990808091");
    let listener = TcpListener::bind(&bind)?;
    let mut history = load_history(&dir);
    // Keep historical measurement timestamp on restart; do not fabricate fresh data.
    if let Ok(b) = fs::read(dir.join("snapshot.json")) {
        if let Ok(mut old) = serde_json::from_slice::<Value>(&b) {
            old["connected"] = json!(false);
            atomic(&dir, &old)?;
        }
    }
    println!("LISTENING {} persistent collector", listener.local_addr()?);
    for accepted in listener.incoming() {
        match accepted {
            Ok(stream) => {
                match session(stream, &pn, &dir, &mut history) {
                    Ok(()) => {}
                    Err(e) => eprintln!("SESSION_ENDED {e}"),
                };
                if let Ok(b) = fs::read(dir.join("snapshot.json")) {
                    if let Ok(mut old) = serde_json::from_slice::<Value>(&b) {
                        old["connected"] = json!(false);
                        let _ = atomic(&dir, &old);
                    }
                }
                thread::sleep(Duration::from_secs(1));
            }
            Err(e) => {
                eprintln!("ACCEPT_ERROR {e}");
                thread::sleep(Duration::from_secs(1));
            }
        }
    }
    Ok(())
}
