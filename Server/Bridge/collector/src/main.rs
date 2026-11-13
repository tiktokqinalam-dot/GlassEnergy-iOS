//! Persistent read-only Protocol 1 collector. No inverter setting writes.
mod learning;
mod recovery;
use glass_energy::monitor::{Sample, decode, now, read_registers};
use recovery::{Pending, RecoverySocket, heartbeat, identify_logger};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{self, BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
fn atomic(dir: &Path, row: &Value) -> io::Result<()> {
    let temp = dir.join("snapshot.json.tmp");
    fs::write(&temp, serde_json::to_vec(row)?)?;
    fs::rename(temp, dir.join("snapshot.json"))
}
fn load_history(dir: &Path) -> Vec<Sample> {
    let mut history = Vec::new();
    let day = (now() / 86400.) as u64;
    for d in day.saturating_sub(14)..=day {
        if let Ok(file) = fs::File::open(dir.join(format!("telemetry-{d}.jsonl"))) {
            for line in BufReader::new(file).lines().map_while(Result::ok) {
                if let Ok(s) = serde_json::from_str::<Sample>(&line) {
                    if now() - s.ts < 1209600. && s.ts <= now() + 5. {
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
                    if n + 30 < day {
                        let _ = fs::remove_file(e.path());
                    }
                }
            }
        }
    }
}
fn make_snapshot(values: &BTreeMap<String, f64>, history: &[Sample], dir: &Path) -> Value {
    let marks: Vec<glass_energy::forecast::Terminal> = fs::read(dir.join("calibration.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let forecast = learning::predict(history, &marks);
    json!({"schema_version":1,"timestamp":history.last().map(|s|s.ts),"connected":true,"values":values,"forecast":forecast})
}

fn session(
    stream: TcpStream,
    pending: Pending,
    dir: &Path,
    history: &mut Vec<Sample>,
    heartbeat_interval: Option<Duration>,
) -> io::Result<()> {
    let mut socket = RecoverySocket::new(stream, Some(pending.clone()))?;
    let mut previous_day = 0;
    let mut next_heartbeat = Instant::now();
    loop {
        if let Some(interval) = heartbeat_interval {
            if Instant::now() >= next_heartbeat {
                socket.begin(Duration::from_secs(45));
                if let Err(error) = heartbeat(&mut socket) {
                    eprintln!("HEARTBEAT_FAILED kind={:?} reason={error}", error.kind());
                    return Err(error);
                }
                println!("HEARTBEAT_OK");
                next_heartbeat = Instant::now() + interval;
            }
        }
        socket.begin(Duration::from_secs(45));
        let requested_at = now();
        let started = Instant::now();
        let values = decode(&read_registers(&mut socket, 201, 34)?, "live");
        let ts = requested_at;
        if started.elapsed() >= Duration::from_secs(8) {
            println!(
                "DATA_RESUMED reply_delay_seconds={}",
                started.elapsed().as_secs()
            );
        }
        record(&values, ts, history, dir, &mut previous_day)?;
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if pending.lock().unwrap().is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "verified logger reconnected",
                ));
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}
fn record(values: &BTreeMap<String, f64>, ts: f64, history: &mut Vec<Sample>, dir: &Path, previous_day: &mut u64) -> io::Result<()> {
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
        let before = history.partition_point(|s| s.ts < ts - 1209600.);
        if before > 0 {
            history.drain(..before);
        }
        let day = (ts / 86400.) as u64;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(format!("telemetry-{day}.jsonl")))?;
        writeln!(file, "{}", serde_json::to_string(&sample)?)?;
        atomic(dir, &make_snapshot(values, history, dir))?;
        if day != *previous_day {
            clean(dir, day);
            *previous_day = day;
        }
        println!("DATA_OK timestamp={:.0}", ts);
        Ok(())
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
    let pn = arg("--pn", "");
    let heartbeat_interval = if args.iter().any(|a| a == "--no-heartbeat") {
        None
    } else {
        let seconds: u64 = arg("--heartbeat-seconds", "60")
            .parse()
            .map_err(|_| io::Error::other("invalid heartbeat interval"))?;
        if !(1..=3600).contains(&seconds) {
            return Err(io::Error::other(
                "heartbeat interval must be 1..3600 seconds",
            ));
        }
        Some(Duration::from_secs(seconds))
    };
    if args.iter().any(|a| a == "--observation-file") {
        return observations(&dir, &PathBuf::from(arg("--observation-file", "")));
    }
    if pn.is_empty() { return Err(io::Error::other("--pn is required in direct collector mode")); }
    let listener = TcpListener::bind(&bind)?;
    let mut history = load_history(&dir);
    // Keep historical measurement timestamp on restart; do not fabricate fresh data.
    if let Ok(b) = fs::read(dir.join("snapshot.json")) {
        if let Ok(mut old) = serde_json::from_slice::<Value>(&b) {
            old["connected"] = json!(false);
            atomic(&dir, &old)?;
        }
    }
    println!(
        "LISTENING {} persistent collector version={}",
        listener.local_addr()?,
        env!("CARGO_PKG_VERSION")
    );
    println!(
        "HEARTBEAT_CONFIG interval_seconds={:?}",
        heartbeat_interval.map(|d| d.as_secs())
    );
    let pending: Pending = Arc::new(Mutex::new(None));
    let accepting = pending.clone();
    thread::Builder::new()
        .name("logger-accept".into())
        .spawn(move || accept_verified(listener, pn, accepting))?;
    let mut waiting_since = Instant::now();
    loop {
        let candidate = pending.lock().unwrap().take();
        if let Some(stream) = candidate {
            println!("SESSION_STARTED verified_logger");
            if let Err(error) = session(
                stream,
                pending.clone(),
                &dir,
                &mut history,
                heartbeat_interval,
            ) {
                eprintln!("SESSION_ENDED kind={:?} reason={error}", error.kind());
                mark_offline(&dir, &error.to_string());
            }
            waiting_since = Instant::now();
        } else {
            if waiting_since.elapsed() >= Duration::from_secs(60) {
                let age = history.last().map(|s| (now() - s.ts).max(0.) as u64);
                eprintln!("WAITING_LOGGER last_measurement_age_seconds={age:?}");
                waiting_since = Instant::now();
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}
fn mark_offline(dir: &Path, reason: &str) {
    if let Ok(bytes) = fs::read(dir.join("snapshot.json")) {
        if let Ok(mut old) = serde_json::from_slice::<Value>(&bytes) {
            old["connected"] = json!(false);
            old["connection_status"] = json!("waiting_for_logger");
            old["last_error"] = json!(reason);
            let _ = atomic(dir, &old);
        }
    }
}
fn accept_verified(listener: TcpListener, pn: String, pending: Pending) {
    // A scanner, wrong module or incomplete handshake must never occupy the
    // active polling session or alter its snapshot. Bound unauthenticated work.
    let workers = Arc::new(AtomicUsize::new(0));
    for accepted in listener.incoming() {
        let stream = match accepted {
            Ok(s) => s,
            Err(error) => {
                eprintln!("ACCEPT_ERROR {error}");
                thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        if workers.fetch_add(1, Ordering::SeqCst) >= 4 {
            workers.fetch_sub(1, Ordering::SeqCst);
            drop(stream);
            continue;
        }
        let count = workers.clone();
        let expected = pn.clone();
        let slot = pending.clone();
        let spawn = thread::Builder::new()
            .name("logger-identify".into())
            .spawn(move || {
                struct Release(Arc<AtomicUsize>);
                impl Drop for Release {
                    fn drop(&mut self) {
                        self.0.fetch_sub(1, Ordering::SeqCst);
                    }
                }
                let _release = Release(count);
                let result = (|| -> io::Result<TcpStream> {
                    let mut socket = RecoverySocket::new(stream, None)?;
                    identify_logger(&mut socket, &expected)?;
                    socket.begin(Duration::from_secs(8));
                    if read_registers(&mut socket, 184, 1)?[&184] != 1 {
                        return Err(io::Error::new(
                            io::ErrorKind::Unsupported,
                            "unsupported protocol",
                        ));
                    }
                    Ok(socket.stream)
                })();
                match result {
                    Ok(stream) => {
                        println!("IDENTITY_OK PROTOCOL_OK 1");
                        *slot.lock().unwrap() = Some(stream);
                    }
                    Err(error) => {
                        eprintln!("CANDIDATE_REJECTED kind={:?} reason={error}", error.kind())
                    }
                }
            });
        if spawn.is_err() {
            workers.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

fn observations(dir: &Path, path: &Path) -> io::Result<()> {
    let mut history = load_history(dir);
    let mut last = history.last().map(|v| v.ts).unwrap_or(0.);
    let mut previous_day = 0;
    mark_offline(dir, "bridge starting; waiting for new verified measurement");
    let mut offline = true;
    println!("OBSERVATION_LISTENER version={}", env!("CARGO_PKG_VERSION"));
    loop {
        let parsed = fs::read(path).ok().and_then(|b| serde_json::from_slice::<Observation>(&b).ok());
        let fresh = parsed.as_ref().is_some_and(|row| row.valid(now()));
        if let Some(row) = parsed.filter(|r| r.valid(now()) && r.timestamp > last) {
            record(&decode(&row.registers, "live"), row.timestamp, &mut history, dir, &mut previous_day)?;
            last = row.timestamp;
            offline = false;
        } else if !fresh && !offline {
            mark_offline(dir, "bridge waiting for verified logger measurement");
            offline = true;
        }
        thread::sleep(Duration::from_millis(250));
    }
}
#[derive(serde::Deserialize)]
struct Observation { schema_version: u32, timestamp: f64, registers: BTreeMap<u16,u16> }
impl Observation {
    fn valid(&self, at: f64) -> bool {
        self.schema_version == 1 && self.timestamp.is_finite() && self.timestamp <= at + 5.
            && at - self.timestamp < 18. && self.registers.len() == 34
            && (201..=234).all(|i| self.registers.contains_key(&i))
    }
}
#[cfg(test)]
mod observation_tests {
    use super::*;
    #[test]
    fn stale_future_and_incomplete_observations_never_become_fresh() {
        let mut r=Observation{schema_version:1,timestamp:100.,registers:(201..=234).map(|i|(i,0)).collect()};
        assert!(r.valid(105.));assert!(!r.valid(119.));assert!(!r.valid(90.));
        r.registers.remove(&234);assert!(!r.valid(105.));
    }
}
