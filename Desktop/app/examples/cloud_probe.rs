//! Bounded read-only cloud callback experiment. No discovery or inverter setting writes.
use glass_energy::monitor::{decode, identify, read_registers};
use std::{
    env,
    fs::OpenOptions,
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
struct TimedStream {
    stream: TcpStream,
    deadline: Instant,
}
impl TimedStream {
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
impl Read for TimedStream {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.remaining()?))?;
        self.stream.read(b)
    }
}
impl Write for TimedStream {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.remaining()?))?;
        self.stream.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn session(stream: TcpStream, pn: &str, deadline: Instant, once: bool) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    let mut socket = TimedStream {
        stream,
        deadline: Instant::now() + Duration::from_secs(8),
    };
    identify(&mut socket, pn)?;
    println!("IDENTITY_OK: expected module confirmed");
    socket.begin();
    let protocol = read_registers(&mut socket, 184, 1)?[&184];
    if protocol != 1 {
        return Err(io::Error::other(format!("unsupported protocol {protocol}")));
    }
    println!("PROTOCOL_OK: 1");
    while Instant::now() < deadline {
        socket.begin();
        let registers = read_registers(&mut socket, 201, 34)?;
        let values = decode(&registers, "live");
        let row = serde_json::json!({"timestamp":timestamp(),"values":values});
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open("cloud-probe.jsonl")?;
        writeln!(file, "{row}")?;
        println!(
            "DATA_OK t={} battery={}V home={}W battery_power={}W pv={}W grid={}W",
            timestamp(),
            values.get("battery_voltage").unwrap_or(&0.),
            values.get("output_power").unwrap_or(&0.),
            values.get("battery_average_power").unwrap_or(&0.),
            values.get("pv_power").unwrap_or(&0.),
            values.get("grid_power").unwrap_or(&0.)
        );
        if once {
            return Ok(());
        }
        thread::sleep(
            Duration::from_secs(5).min(deadline.saturating_duration_since(Instant::now())),
        );
    }
    Ok(())
}
fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().collect();
    let option = |key: &str, default: &str| {
        args.windows(2)
            .find(|v| v[0] == key)
            .map(|v| v[1].clone())
            .unwrap_or_else(|| default.into())
    };
    let port: u16 = option("--port", "42720")
        .parse()
        .map_err(io::Error::other)?;
    let seconds: u64 = option("--seconds", "900")
        .parse()
        .map_err(io::Error::other)?;
    let pn = option("--pn", "");
    let bind = option("--bind", "0.0.0.0");
    let once = args.iter().any(|v| v == "--once");
    let listener = TcpListener::bind((bind.as_str(), port))?;
    listener.set_nonblocking(true)?;
    let end = Instant::now() + Duration::from_secs(seconds.min(3600));
    println!(
        "LISTENING {} — read-only test, expires in {} seconds",
        listener.local_addr()?,
        seconds.min(3600)
    );
    println!("Waiting for module. An open port alone does not prove inverter telemetry.");
    let mut heartbeat = Instant::now();
    let mut attempts = 0;
    while Instant::now() < end && attempts < 60 {
        match listener.accept() {
            Ok((stream, peer)) => {
                attempts += 1;
                println!("TCP_CONNECTED {peer}");
                match session(stream, &pn, end, once) {
                    Ok(()) if once => return Ok(()),
                    Ok(()) => {}
                    Err(e) => eprintln!("SESSION_ENDED {e}"),
                };
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(100))
            }
            Err(e) => return Err(e),
        }
        if heartbeat.elapsed() >= Duration::from_secs(30) {
            println!("WAITING t={}", timestamp());
            heartbeat = Instant::now();
        }
    }
    println!(
        "TEST_FINISHED. Run again to continue. Restore local use by starting Glass Energy at home."
    );
    Ok(())
}
