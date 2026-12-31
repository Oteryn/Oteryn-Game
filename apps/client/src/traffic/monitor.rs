//! Payload-free counters for a single TLS game stream. Traffic at the HTTP
//! gateway, world-info probes and other connections is deliberately excluded.
use oteryn_session_tcp::TcpTlsStream;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

static CURRENT: Mutex<Option<Arc<Stats>>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Default, Debug)]
pub(crate) struct Direction {
    pub bytes: AtomicU64,
    pub frames: AtomicU64,
    pub largest_body: AtomicU64,
    pub last_io_us: AtomicU64,
    pub errors: AtomicU64,
}

#[derive(Default, Debug)]
struct Framing {
    prefix: [u8; 4],
    filled: usize,
    remaining: usize,
    size: usize,
    invalid: bool,
}
impl Framing {
    // TLS reads and writes can split a prefix, a body, or contain several frames.
    // Copy only the length prefix. No body bytes go into the counters.
    fn consume(&mut self, mut input: &[u8], dir: &Direction) {
        while !input.is_empty() && !self.invalid {
            if self.remaining == 0 {
                let n = input.len().min(4 - self.filled);
                self.prefix[self.filled..self.filled + n].copy_from_slice(&input[..n]);
                self.filled += n;
                input = &input[n..];
                if self.filled < 4 {
                    return;
                }
                self.filled = 0;
                let length = u32::from_be_bytes(self.prefix);
                if length == 0 {
                    self.invalid = true;
                    dir.errors.fetch_add(1, Relaxed);
                    return;
                };
                self.size = length as usize;
                self.remaining = self.size;
            }
            let n = input.len().min(self.remaining);
            input = &input[n..];
            self.remaining -= n;
            if self.remaining == 0 {
                dir.frames.fetch_add(1, Relaxed);
                dir.largest_body.fetch_max(self.size as u64, Relaxed);
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct Stats {
    pub id: u64,
    pub start: Instant,
    pub active: AtomicBool,
    pub rx: Direction,
    pub tx: Direction,
    pub tcp: Mutex<TcpHistory>,
}
#[derive(Debug, Default)]
pub(crate) struct TcpHistory {
    pub last: Option<(Instant, Tcp)>,
    pub differences: VecDeque<u32>,
}
impl Stats {
    /// The measured round trip of the live connection.
    pub(crate) fn round_trip(&self) -> Option<(Instant, Duration)> {
        let tcp = self
            .tcp
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        tcp.last
            .filter(|_| self.active.load(Relaxed))
            .map(|(at, tcp)| (at, Duration::from_micros(u64::from(tcp.rtt_us))))
    }
}
impl TcpHistory {
    fn push(&mut self, now: Instant, tcp: Tcp) {
        if let Some((_, previous)) = self.last {
            if self.differences.len() >= 10 {
                let _ = self.differences.pop_front();
            }
            self.differences
                .push_back(tcp.rtt_us.abs_diff(previous.rtt_us));
        }
        self.last = Some((now, tcp));
    }
}
pub(crate) fn latest() -> Option<Arc<Stats>> {
    CURRENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

#[derive(Debug)]
pub(super) struct Observer<S> {
    stats: Arc<Stats>,
    rx: Framing,
    tx: Framing,
    probe: fn(&S) -> Option<Tcp>,
    next: Instant,
}
impl Observer<TcpTlsStream> {
    pub(super) fn game() -> Self {
        let start = Instant::now();
        let stats = Arc::new(Stats {
            id: NEXT.fetch_add(1, Relaxed),
            start,
            active: AtomicBool::new(true),
            rx: Direction::default(),
            tx: Direction::default(),
            tcp: Mutex::default(),
        });
        *CURRENT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(stats.clone());
        Self {
            stats,
            rx: Framing::default(),
            tx: Framing::default(),
            probe: tcp_probe,
            next: start,
        }
    }
}
impl<S> Observer<S> {
    pub(super) fn error(&self, rx: bool) {
        let dir = if rx { &self.stats.rx } else { &self.stats.tx };
        dir.errors.fetch_add(1, Relaxed);
    }
    pub(super) fn record(&mut self, stream: &S, rx: bool, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let (counter, framing) = if rx {
            (&self.stats.rx, &mut self.rx)
        } else {
            (&self.stats.tx, &mut self.tx)
        };
        let now = Instant::now();
        counter.bytes.fetch_add(bytes.len() as u64, Relaxed);
        counter.last_io_us.store(
            now.duration_since(self.stats.start).as_micros() as u64,
            Relaxed,
        );
        framing.consume(bytes, counter);
        if now >= self.next {
            self.next = now + Duration::from_millis(250);
            if let Some(tcp) = (self.probe)(stream) {
                self.stats
                    .tcp
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(now, tcp);
            }
        }
    }
}
impl<S> Drop for Observer<S> {
    fn drop(&mut self) {
        self.stats.active.store(false, Relaxed);
    }
}

#[derive(Debug, Default, Clone, Copy)]
#[repr(C)]
pub(crate) struct Tcp {
    pub state: u32,
    pub mss: u32,
    pub connection_ms: u64,
    pub timestamps: u8,
    pub rtt_us: u32,
    pub min_rtt_us: u32,
    pub inflight: u32,
    pub cwnd: u32,
    pub send_window: u32,
    pub recv_window: u32,
    pub recv_buffer: u32,
    pub out_bytes: u64,
    pub in_bytes: u64,
    pub reordered: u32,
    pub retrans_bytes: u32,
    pub fast_retrans: u32,
    pub dup_ack: u32,
    pub timeouts: u32,
    pub syn_retrans: u8,
}
#[cfg(not(windows))]
fn tcp_probe(_: &TcpTlsStream) -> Option<Tcp> {
    None
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn tcp_probe(stream: &TcpTlsStream) -> Option<Tcp> {
    use std::{ffi::c_void, os::windows::io::AsRawSocket, ptr::null_mut};
    // mstcpip.h TCP_INFO_v0, BOOLEAN followed by 3 bytes of alignment.
    const SIO_TCP_INFO: u32 = 0xd8000027;
    const _: () = assert!(std::mem::size_of::<Tcp>() == 88);
    #[link(name = "Ws2_32")]
    unsafe extern "system" {
        fn WSAIoctl(
            socket: usize,
            control: u32,
            input: *const c_void,
            input_size: u32,
            output: *mut c_void,
            output_size: u32,
            returned: *mut u32,
            overlapped: *mut c_void,
            completion: *mut c_void,
        ) -> i32;
    }
    let version = 0u32;
    let mut out = Tcp::default();
    let mut returned = 0u32;
    let size = std::mem::size_of::<Tcp>() as u32;
    // SAFETY: the live TLS stream owns this socket for the synchronous call.
    // No callbacks, outstanding buffers or raw handles escape the call.
    let result = unsafe {
        WSAIoctl(
            stream.get_ref().0.as_raw_socket() as usize,
            SIO_TCP_INFO,
            (&raw const version).cast(),
            4,
            (&raw mut out).cast(),
            size,
            &mut returned,
            null_mut(),
            null_mut(),
        )
    };
    (result == 0 && returned >= size && out.rtt_us > 0).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn framing_counts_completed_bodies_independent_of_chunk_boundaries() {
        let bytes = [0, 0, 0, 3, 7, 8, 9, 0, 0, 0, 1, 6, 0, 0, 0, 4, 0];
        for chunk in 1..=bytes.len() {
            let mut parser = Framing::default();
            let counts = Direction::default();
            for part in bytes.chunks(chunk) {
                parser.consume(part, &counts);
            }
            assert_eq!(counts.frames.load(Relaxed), 2);
            assert_eq!(counts.largest_body.load(Relaxed), 3);
            assert_eq!(counts.errors.load(Relaxed), 0);
        }
    }
    #[test]
    fn jitter_window_keeps_ten_most_recent_differences() {
        let mut h = TcpHistory::default();
        for rtt_us in 1..=13 {
            h.push(
                Instant::now(),
                Tcp {
                    rtt_us: rtt_us * 1000,
                    ..Default::default()
                },
            );
        }
        assert_eq!(h.differences.len(), 10);
        assert!(h.differences.iter().all(|d| *d == 1000));
    }
    #[test]
    fn the_round_trip_is_the_last_one_of_the_live_connection() {
        let stats = Stats {
            id: 1,
            start: Instant::now(),
            active: AtomicBool::new(true),
            rx: Direction::default(),
            tx: Direction::default(),
            tcp: Mutex::default(),
        };
        assert!(stats.round_trip().is_none());
        for rtt_us in [90_000, 45_000] {
            let tcp = Tcp {
                rtt_us,
                ..Default::default()
            };
            stats
                .tcp
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(Instant::now(), tcp);
        }
        let ping = stats.round_trip().map(|(_, time)| time);
        assert_eq!(ping, Some(Duration::from_millis(45)));
        stats.active.store(false, Relaxed);
        assert!(stats.round_trip().is_none());
    }
}
