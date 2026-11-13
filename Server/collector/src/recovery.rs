//! Bounded, interruptible transport. A timed-out socket read does not discard
//! the partial Modbus frame; read_exact keeps its place until the whole deadline.
use std::{
    io::{self, Read, Write},
    net::TcpStream,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
pub type Pending = Arc<Mutex<Option<TcpStream>>>;
pub struct RecoverySocket {
    pub stream: TcpStream,
    deadline: Instant,
    started: Instant,
    pending: Option<Pending>,
    warned: bool,
}
impl RecoverySocket {
    pub fn new(stream: TcpStream, pending: Option<Pending>) -> io::Result<Self> {
        stream.set_nonblocking(false)?;
        stream.set_nodelay(true)?;
        let now = Instant::now();
        Ok(Self {
            stream,
            deadline: now + Duration::from_secs(8),
            started: now,
            pending,
            warned: false,
        })
    }
    pub fn begin(&mut self, duration: Duration) {
        self.started = Instant::now();
        self.deadline = self.started + duration;
        self.warned = false;
    }
    fn wait_slice(&mut self) -> io::Result<Duration> {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.lock().unwrap().is_some())
        {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "verified logger reconnected",
            ));
        }
        if !self.warned && self.started.elapsed() >= Duration::from_secs(8) {
            eprintln!("REPLY_DELAYED waiting_for_same_response");
            self.warned = true;
        }
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .map(|d| d.min(Duration::from_millis(250)))
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::TimedOut, "logger response deadline expired")
            })
    }
}
fn transient(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}
impl Read for RecoverySocket {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let timeout = self.wait_slice()?;
            self.stream.set_read_timeout(Some(timeout))?;
            match self.stream.read(buf) {
                Err(e) if transient(&e) => continue,
                result => return result,
            }
        }
    }
}
impl Write for RecoverySocket {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        loop {
            let timeout = self.wait_slice()?;
            self.stream.set_write_timeout(Some(timeout))?;
            match self.stream.write(buf) {
                Err(e) if transient(&e) => continue,
                result => return result,
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
pub fn identify_logger<S: Read + Write>(socket: &mut S, pn: &str) -> io::Result<()> {
    socket.write_all(b"AT+DTUPN?\r\n")?;
    let mut line = Vec::new();
    for _ in 0..512 {
        let mut b = [0];
        socket.read_exact(&mut b)?;
        line.push(b[0]);
        if line.ends_with(b"\r\n") {
            if line == b"\r\n" || line == b"AT+DTUPN?\r\n" {
                line.clear();
                continue;
            }
            if line == format!("AT+DTUPN:{pn}\r\n").as_bytes() {
                return Ok(());
            }
            return Err(if line.starts_with(b"AT+DTUPN:") {
                io::Error::new(io::ErrorKind::PermissionDenied, "different module identity")
            } else {
                io::Error::new(io::ErrorKind::InvalidData, "invalid identity response")
            });
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "identity response exceeds limit",
    ))
}
/// Consume the complete AT response before another binary inverter request.
/// Both forms are documented / observed, including the colon-only reply captured
/// from this user's Wi-Fi.DTU firmware 8.50.12.3. Never accept a query echo as ACK.
pub fn heartbeat<S: Read + Write>(socket: &mut S) -> io::Result<()> {
    socket.write_all(b"AT+HTBT?\r\n")?;
    let mut line = Vec::new();
    for _ in 0..512 {
        let mut byte = [0];
        socket.read_exact(&mut byte)?;
        line.push(byte[0]);
        if line.ends_with(b"\r\n") {
            if line == b"\r\n" || line == b"AT+HTBT?\r\n" {
                line.clear();
                continue;
            }
            if line == b"AT+HTBT:\r\n" || line == b"AT+HTBT\r\n" {
                return Ok(());
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unrecognized heartbeat response",
            ));
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "heartbeat response exceeds limit",
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, thread};
    fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        (client, listener.accept().unwrap().0)
    }
    #[test]
    fn heartbeat_accepts_observed_colon_reply_and_leaves_next_frame_intact() {
        let mut d = Duplex {
            read: io::Cursor::new(b"AT+HTBT:\r\nNEXT".as_slice()),
            written: Vec::new(),
        };
        heartbeat(&mut d).unwrap();
        assert_eq!(d.written, b"AT+HTBT?\r\n");
        let mut tail = [0; 4];
        d.read_exact(&mut tail).unwrap();
        assert_eq!(&tail, b"NEXT");
    }
    #[test]
    fn heartbeat_allows_echo_but_requires_real_acknowledgment() {
        let mut d = Duplex {
            read: io::Cursor::new(b"\r\nAT+HTBT?\r\nAT+HTBT\r\n".as_slice()),
            written: Vec::new(),
        };
        heartbeat(&mut d).unwrap();
        for response in [
            b"AT+HTBT?\r\n".as_slice(),
            b":R001\r\n",
            b"AT+HTBT:ERROR\r\n",
        ] {
            let mut d = Duplex {
                read: io::Cursor::new(response),
                written: Vec::new(),
            };
            assert!(heartbeat(&mut d).is_err());
        }
    }
    #[test]
    fn fragmented_response_survives_socket_timeouts() {
        let (mut writer, reader) = pair();
        let t = thread::spawn(move || {
            writer.write_all(b"AB").unwrap();
            thread::sleep(Duration::from_millis(650));
            writer.write_all(b"CD").unwrap();
        });
        let mut reader = RecoverySocket::new(reader, None).unwrap();
        reader.begin(Duration::from_secs(2));
        let mut buffer = [0; 4];
        reader.read_exact(&mut buffer).unwrap();
        assert_eq!(&buffer, b"ABCD");
        t.join().unwrap();
    }
    #[test]
    fn silent_peer_is_bounded() {
        let (_writer, reader) = pair();
        let mut reader = RecoverySocket::new(reader, None).unwrap();
        reader.begin(Duration::from_millis(180));
        let now = Instant::now();
        assert_eq!(
            reader.read(&mut [0]).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        assert!(now.elapsed() < Duration::from_secs(2));
    }
    #[test]
    fn verified_replacement_interrupts_blocked_old_connection() {
        let (_writer, reader) = pair();
        let slot = Arc::new(Mutex::new(None));
        let mut reader = RecoverySocket::new(reader, Some(slot.clone())).unwrap();
        let (new, _) = pair();
        *slot.lock().unwrap() = Some(new);
        assert_eq!(
            reader.read(&mut [0]).unwrap_err().kind(),
            io::ErrorKind::ConnectionAborted
        );
    }
    #[test]
    fn blank_and_command_echo_do_not_skip_identity_check() {
        for bytes in [
            b"\r\nAT+DTUPN?\r\nAT+DTUPN:EXPECTED\r\n".as_slice(),
            b"AT+DTUPN:EXPECTED\r\n",
        ] {
            let mut duplex = Duplex {
                read: io::Cursor::new(bytes),
                written: Vec::new(),
            };
            identify_logger(&mut duplex, "EXPECTED").unwrap();
            assert_eq!(duplex.written, b"AT+DTUPN?\r\n");
        }
        let mut duplex = Duplex {
            read: io::Cursor::new(b"\r\nAT+DTUPN:OTHER\r\n".as_slice()),
            written: Vec::new(),
        };
        assert_eq!(
            identify_logger(&mut duplex, "EXPECTED").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }
    struct Duplex<'a> {
        read: io::Cursor<&'a [u8]>,
        written: Vec<u8>,
    }
    impl Read for Duplex<'_> {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.read.read(b)
        }
    }
    impl Write for Duplex<'_> {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.written.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
}
