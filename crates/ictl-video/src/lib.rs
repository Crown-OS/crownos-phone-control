//! H.264 for the viewer's live picture (`GET /video`). WDA's MJPEG stream is 4 to 10 MB/s, too much for a tunnel
//! over the internet; H.264 of the same frames is about 1/15 of that at the same frame rate and, to the eye, the
//! same picture.
//!
//! Per connection: WDA's MJPEG over usbmuxd, one stream per phone shared by its pages ([`hub`]), with frames equal to
//! the previous one dropped (WDA repeats a still screen about 25 times a second) → the encoder (on macOS VideoToolbox inside this program, `vt.rs`; else ffmpeg
//! (`ffmpeg`: hardware encoder first, `mpjpeg` in, FLV out)) → the page as
//! messages of one type byte, a 4-byte big-endian length and the payload:
//!
//! - `0` JSON: `codec` (WebCodecs string), `description` (the `avcC`, hex), `width`/`height` (the frames' size),
//!   `encoder` (its short name) and `stream` (the id for `POST /api/video/ack`). Before the first frame, and again whenever the encoder restarts (rotation, falling
//!   behind)
//! - `1` a keyframe, `2` any other frame, in the `avcC` format
//!
//! Falling behind: buffers between here and the page (the kernel's, an SSH tunnel's window of a few MB) take in
//! frames far faster than a slow link delivers them, so how full the queue here is says nothing; with a 30 KB/s
//! reader the picture was 40 s late. The page therefore reports how many bytes it has read (`POST /api/video/ack`,
//! every 100 ms while frames arrive, [`Acks`]). While the page is behind (`Flow::behind`: the oldest frame it
//! hasn't confirmed is older than the usual round trip plus `SLACK` and the link's usual variation, or more is on
//! the way than the link delivers in that time), no new picture goes to the encoder; once the page has caught up, only the newest one does. Every encoded frame is still sent, so the chain of frames stays whole and no keyframe is needed (one would
//! take seconds on such a link): the frame rate drops to what the link carries and the picture stays about that
//! close to live. A page that never reports (an older one) only gets the queue check below.
//!
//! The queue to the page full (a page that doesn't report): frames are dropped until a keyframe, and a new encoder
//! session starts for one.

pub mod device;
mod ffmpeg;
mod flv;
pub mod hevc;
mod mjpeg;
pub mod process;
mod sps;
pub mod transcode;
#[cfg(target_os = "macos")]
mod vt;

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, watch};

pub use ffmpeg::{Encoders, LOW_BANDWIDTH_QP};

/// `IPHONE_CONTROL_VIEWER_CODEC` allows the phone's own screen video ([`device`]): `auto` (the default) or `device`
pub fn device_allowed() -> bool {
    ictl_protocol::env::get(ictl_protocol::env::VIEWER_CODEC)
        .is_none_or(|v| v.eq_ignore_ascii_case("auto") || v.eq_ignore_ascii_case("device"))
}

/// Maximum time to read a WDA frame or wait for progress writing to the page. WDA repeats even still frames.
pub const STREAM_IDLE: Duration = Duration::from_secs(8);
/// Messages waiting for the page; more means it is falling behind
const QUEUE: usize = 8;
/// How much later than usual the page may confirm a frame before frames are skipped
const SLACK: Duration = Duration::from_millis(300);
/// On top of [`SLACK`], how much the round trip is seen to vary (its 90th percentile over [`BASE_WINDOW`] less its
/// shortest), at most this much. Over Wi-Fi each report is a new connection and TLS handshake, about three round
/// trips, and a round trip that is 2 ms at best was 30 to 80 ms at times: reports 400 ms late now and then, which
/// made the picture skip to the next keyframe again and again although the link kept up
const MAX_JITTER: Duration = Duration::from_millis(700);
/// The usual round trip is the shortest seen over this long
const BASE_WINDOW: Duration = Duration::from_secs(10);
/// The link's speed is the fastest delivery seen over this long
const RATE_WINDOW: Duration = Duration::from_secs(5);
/// Minimum span across which delivery rate is measured once enough reports exist, smoothing single-ACK arrival jitter
/// and partial-chunk boundaries without delaying startup or new-burst measurement
const RATE_SPAN: Duration = Duration::from_millis(400);
/// No report for this long (one got lost, the page is gone or its timers are throttled): stop waiting for them
const REPORTS_STALE: Duration = Duration::from_secs(3);
/// Hard cap on unacknowledged message timestamps kept in [`Flow::in_flight`], bounding memory on non-acking clients
/// while preserving initial RTT measurement before the first report arrives.
const MAX_IN_FLIGHT: usize = 512;

/// Pages' reports of how much of each picture stream they have read, by stream id
#[derive(Default)]
pub struct Acks(std::sync::Mutex<std::collections::HashMap<String, watch::Sender<u64>>>);

impl Acks {
    /// The page read `bytes` of stream `id` so far. False for a stream that has ended
    pub fn report(&self, id: &str, bytes: u64) -> bool {
        let map = self.0.lock().unwrap_or_else(|p| p.into_inner());
        map.get(id).is_some_and(|tx| {
            tx.send_replace(bytes);
            true
        })
    }

    fn register(self: &Arc<Self>) -> (AckGuard, watch::Receiver<u64>) {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let (tx, rx) = watch::channel(0);
        self.0.lock().unwrap_or_else(|p| p.into_inner()).insert(id.clone(), tx);
        (AckGuard { acks: self.clone(), id }, rx)
    }
}

struct AckGuard {
    acks: Arc<Acks>,
    id: String,
}

impl Drop for AckGuard {
    fn drop(&mut self) {
        self.acks.0.lock().unwrap_or_else(|p| p.into_inner()).remove(&self.id);
    }
}

/// One unconfirmed message tracked by [`Flow`].
struct InFlight {
    start: u64,
    end: u64,
    at: Instant,
    /// True once this message (or an earlier one ahead of it in the queue) was observed partially confirmed across
    /// multiple ACK intervals, meaning its completion time reflects bandwidth serialization / queueing rather than
    /// pure link round-trip jitter.
    serialized: bool,
}

/// What was sent to the page and what it confirmed
#[derive(Default)]
struct Flow {
    sent: u64,
    /// Messages sent to the page and not yet confirmed in full
    in_flight: VecDeque<InFlight>,
    /// Bytes confirmed so far
    acked: u64,
    /// Recent `(time, cumulative_bytes)` checkpoints over [`RATE_WINDOW`] for multi-report delivery rate estimation
    ack_points: VecDeque<(Instant, u64)>,
    /// When the last report of any kind came
    heard: Option<Instant>,
    /// Un-serialized round trips measured over [`BASE_WINDOW`]
    trips: VecDeque<(Instant, Duration)>,
    /// Delivery rates (bytes per second) over [`RATE_WINDOW`]
    rates: VecDeque<(Instant, f64)>,
    /// The page reports at all
    reports: bool,
}

impl Flow {
    fn sent(&mut self, len: usize, now: Instant) {
        let start = self.sent;
        self.sent += len as u64;
        if self.heard.is_some_and(|t| now.saturating_duration_since(t) > REPORTS_STALE) {
            self.in_flight.clear();
        }
        if self.in_flight.is_empty() && self.heard.is_some_and(|t| now.saturating_duration_since(t) > RATE_SPAN) {
            // Resuming after an idle period: start a fresh delivery-rate anchor so silence does not dilute the burst.
            self.ack_points.clear();
        }
        while self.in_flight.len() >= MAX_IN_FLIGHT {
            self.in_flight.pop_front();
        }
        let serialized = self.in_flight.front().is_some_and(|f| f.serialized);
        self.in_flight.push_back(InFlight { start, end: self.sent, at: now, serialized });
    }

    fn ack(&mut self, bytes: u64, now: Instant) {
        // the page can't have read what wasn't sent; anything past it is a broken or hostile report
        let bytes = bytes.min(self.sent);
        self.reports = true;
        self.heard = Some(now);
        while self.ack_points.front().is_some_and(|(t, _)| now.saturating_duration_since(*t) > RATE_WINDOW) {
            self.ack_points.pop_front();
        }
        while self.rates.front().is_some_and(|(t, _)| now.saturating_duration_since(*t) > RATE_WINDOW) {
            self.rates.pop_front();
        }
        if bytes > self.acked {
            // Prefer a checkpoint at least `RATE_SPAN` earlier so single-ACK arrival jitter or partial-chunk
            // boundaries cannot spike the estimated rate; fall back to the earliest checkpoint during startup or a
            // fresh burst so rate estimates stay responsive before `RATE_SPAN` has elapsed.
            let anchor = self
                .ack_points
                .iter()
                .rev()
                .find(|&&(t, _)| now.saturating_duration_since(t) >= RATE_SPAN)
                .or_else(|| self.ack_points.front());
            if let Some(&(t, b)) = anchor {
                let dt = now.saturating_duration_since(t).as_secs_f64();
                if dt > 0.01 && bytes > b {
                    self.rates.push_back((now, (bytes - b) as f64 / dt));
                }
            }
            self.acked = bytes;
            while self.ack_points.len() >= MAX_IN_FLIGHT {
                self.ack_points.pop_front();
            }
            self.ack_points.push_back((now, bytes));
        }
        let mut last = None;
        while let Some(front) = self.in_flight.front()
            && front.end <= bytes
        {
            let entry = self.in_flight.pop_front().expect("checked front");
            if !entry.serialized {
                last = Some(entry.at);
            }
        }
        if self.in_flight.front().is_some_and(|f| f.start < bytes) {
            for f in &mut self.in_flight {
                f.serialized = true;
            }
        }
        if let Some(at) = last {
            self.trips.push_back((now, now.saturating_duration_since(at)));
        }
        while self.trips.front().is_some_and(|(t, _)| now.saturating_duration_since(*t) > BASE_WINDOW) {
            self.trips.pop_front();
        }
    }

    /// How late a confirmation may be: the usual round trip (the shortest seen) plus [`SLACK`], plus how much the
    /// round trip varies on this link (up to [`MAX_JITTER`])
    fn allowance(&self) -> Duration {
        let mut d: Vec<Duration> = self.trips.iter().map(|(_, d)| *d).collect();
        d.sort();
        let Some(&min) = d.first() else { return SLACK };
        let p90 = d[(d.len() * 9 / 10).min(d.len() - 1)];
        min + SLACK + p90.saturating_sub(min).min(MAX_JITTER)
    }

    /// The page is behind: its oldest unconfirmed message is older than a usual round trip plus [`SLACK`], or more
    /// is on the way than the link delivers in that time (without this, the pictures arriving in the first [`SLACK`]
    /// after catching up would all go out at once). The rate is what was delivered, which on a fast link is only
    /// what was sent; with the round trip in the allowance the normal amount on the way (rate × round trip) stays
    /// under it, so the limit doesn't feed on itself. Nothing on the way is never behind: one frame always goes
    fn behind(&self, now: Instant) -> bool {
        let Some(oldest) = self.in_flight.front() else { return false };
        if !self.reports || self.heard.is_some_and(|t| now.saturating_duration_since(t) > REPORTS_STALE) {
            return false;
        }
        let allowed = self.allowance();
        if now.saturating_duration_since(oldest.at) > allowed {
            return true;
        }
        let rate = self.rates.iter().map(|(_, r)| *r).fold(0.0, f64::max);
        rate > 0.0 && self.sent.saturating_sub(self.acked) as f64 > rate * allowed.as_secs_f64()
    }
}

fn message(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(5 + payload.len());
    m.push(kind);
    m.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    m.extend_from_slice(payload);
    m
}

fn config_message(avcc: &[u8], size: (u32, u32), encoder: &str, stream: &str) -> Option<Vec<u8>> {
    // so the browser's decoder shows each frame at once instead of keeping a few (see `sps.rs`)
    let avcc = sps::low_delay(avcc).unwrap_or_else(|| avcc.to_vec());
    let avcc = avcc.as_slice();
    let hex: String = avcc.iter().map(|b| format!("{b:02x}")).collect();
    let v = json!({
        "stream": stream,
        "codec": flv::codec_string(avcc)?,
        "description": hex,
        "width": size.0,
        "height": size.1,
        "encoder": encoder,
    });
    Some(message(0, v.to_string().as_bytes()))
}

// A still picture may never need another write. Watch the request socket for EOF as well.
// Under hyper (`ictl-viewer`'s `Pipe`), `AsyncRead::poll_read` unconditionally returns `Poll::Pending`,
// so still-stream disconnect detection relies on hyper observing client FIN and dropping the response body
// (with OS TCP keepalive reaping silent half-open drops).
async fn client_disconnected(mut reader: impl AsyncRead + Unpin) {
    let mut buf = [0; 256];
    while matches!(reader.read(&mut buf).await, Ok(n) if n > 0) {}
}

// A large keyframe can take time over a tunnel. Apply the idle limit between successful writes.
async fn write_with_progress(writer: &mut (impl AsyncWrite + Unpin), mut data: &[u8], idle: Duration) -> bool {
    while !data.is_empty() {
        match tokio::time::timeout(idle, writer.write(data)).await {
            Ok(Ok(n)) if n > 0 => data = &data[n..],
            _ => return false,
        }
    }
    // over TLS the last record may still be buffered: each message (a frame) goes out now
    matches!(tokio::time::timeout(idle, writer.flush()).await, Ok(Ok(())))
}

async fn send_video(
    client: impl AsyncRead + AsyncWrite + Unpin,
    mut messages: mpsc::Receiver<Vec<u8>>,
    idle: Duration,
) {
    let (rd, mut wr) = tokio::io::split(client);
    tokio::select! {
        _ = client_disconnected(rd) => {}
        _ = async {
            while let Some(msg) = messages.recv().await {
                if !write_with_progress(&mut wr, &msg, idle).await {
                    return;
                }
            }
        } => {}
    }
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn video_writer_closes_the_encoder_queue_if_output_stops_making_progress() {
        let (client, mut browser) = tokio::io::duplex(2);
        let (tx, rx) = mpsc::channel(1);
        let writer = tokio::spawn(send_video(client, rx, Duration::from_millis(40)));
        tx.send(vec![1, 2, 3, 4, 5]).await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            assert_eq!(browser.read_u8().await.unwrap(), 1);
            tx.closed().await;
            writer.await.unwrap();
        })
        .await
        .expect("the encoder is notified when its writer gives up");
    }

    /// A page that confirms in time is never behind; one whose confirmations stop coming is, once the oldest
    /// unconfirmed message is older than the usual round trip plus the slack
    /// A report of more than was sent (a broken or hostile page) counts as all of it, instead of wrapping the
    /// bytes on the way around (a panic in a debug build, a frozen picture in a release one)
    #[test]
    fn a_report_beyond_what_was_sent_is_taken_as_all_of_it() {
        let t0 = Instant::now();
        let mut f = Flow::default();
        f.sent(100, t0);
        f.ack(u64::MAX, t0 + Duration::from_millis(10));
        assert_eq!(f.acked, 100);
        f.sent(100, t0 + Duration::from_millis(20));
        assert!(!f.behind(t0 + Duration::from_millis(30)));
    }

    #[test]
    fn behind_means_late_beyond_the_usual_round_trip() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut f = Flow::default();
        f.sent(100, ms(0));
        assert!(!f.behind(ms(5000)), "no reports yet: an older page, never throttled");
        f.ack(100, ms(50));
        f.sent(100, ms(100));
        f.sent(100, ms(140));
        f.ack(300, ms(190));
        assert!(!f.behind(ms(1000)), "everything confirmed");
        f.sent(100, ms(1000));
        assert!(!f.behind(ms(1340)), "within 50 ms round trip + 300 ms");
        assert!(f.behind(ms(1360)));
        f.ack(400, ms(1400));
        assert!(!f.behind(ms(1400)));
        // reports stop coming (one got lost): no waiting for them forever. That one took 400 ms, so this link's round
        // trip varies by 350 ms, on top of the 50 + 300
        f.sent(100, ms(1500));
        assert!(!f.behind(ms(2150)));
        assert!(f.behind(ms(2250)));
        assert!(!f.behind(ms(4500)), "nothing heard for over 3 s");
    }

    /// Over Wi-Fi the reports come 100 ms after the frames as a rule and now and then 450 ms: such a late one isn't
    /// falling behind. One that stops coming still is, a little later (at most [`MAX_JITTER`] later)
    #[test]
    fn a_link_that_varies_gets_its_variation_on_top() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut f = Flow::default();
        // 50 frames, each confirmed 100 ms later, every 10th 450 ms later
        let mut t = 0;
        for i in 0..50u64 {
            f.sent(1000, ms(t));
            f.ack((i + 1) * 1000, ms(t + if i % 10 == 9 { 450 } else { 100 }));
            t += 500;
        }
        f.sent(1000, ms(t));
        assert!(!f.behind(ms(t + 450)), "as late as this link's slow reports");
        assert!(f.behind(ms(t + 800)), "later than that: behind");
        // a link that varied wildly: the allowance stops growing
        let mut g = Flow::default();
        for i in 0..20u64 {
            g.sent(1000, ms(i * 3000));
            g.ack((i + 1) * 1000, ms(i * 3000 + if i % 2 == 0 { 50 } else { 2500 }));
        }
        assert_eq!(g.allowance(), Duration::from_millis(50) + SLACK + MAX_JITTER);
    }

    /// On a link that delivers 20 KB/s, a second 20 KB frame waits for the first: 300 ms of that link is 6 KB. On a
    /// link with a 200 ms round trip that keeps up, frames keep flowing
    #[test]
    fn no_more_on_the_way_than_the_link_carries_in_the_slack() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut f = Flow::default();
        f.sent(20_000, ms(0));
        f.ack(2_000, ms(100));
        f.ack(4_000, ms(200));
        assert!(f.behind(ms(250)), "16 KB still on the way, the link does 20 KB/s");
        f.ack(20_000, ms(1000));
        assert!(!f.behind(ms(1000)), "all delivered: the next frame goes");
        // 20 KB every 40 ms (500 KB/s) over a 200 ms round trip, reported every 100 ms as the page does: about
        // 120 KB is always on the way, and that is no reason to wait
        let mut g = Flow::default();
        for i in 0..100u64 {
            let t = i * 40;
            if t >= 200 && t % 100 == 0 {
                // what was sent up to 200 ms ago has arrived
                g.ack(((t - 200) / 40 + 1) * 20_000, ms(t));
            }
            assert!(!g.behind(ms(t)), "at {t} ms");
            g.sent(20_000, ms(t));
        }
    }

    #[test]
    fn messages_have_type_and_length() {
        assert_eq!(message(2, b"abc"), [2, 0, 0, 0, 3, b'a', b'b', b'c']);
        let m = config_message(&[1, 0x64, 0, 0x28, 0xFF], (968, 2097), "VAAPI", "s1").unwrap();
        let v: serde_json::Value = serde_json::from_slice(&m[5..]).unwrap();
        assert_eq!(v["codec"], "avc1.640028");
        assert_eq!(v["description"], "01640028ff");
        assert_eq!((v["width"].as_u64(), v["height"].as_u64()), (Some(968), Some(2097)));
        assert_eq!(v["stream"], "s1");
    }

    #[tokio::test]
    async fn reports_reach_their_stream_only() {
        let acks = Arc::new(Acks::default());
        let (g, mut rx) = acks.register();
        assert!(acks.report(&g.id, 42));
        rx.changed().await.unwrap();
        assert_eq!(*rx.borrow(), 42);
        assert!(!acks.report("other", 1));
        let id = g.id.clone();
        drop(g);
        assert!(!acks.report(&id, 43), "gone with the stream");
    }

    #[test]
    fn flow_in_flight_stays_bounded_without_acks_and_clears_when_stale() {
        let mut f = Flow::default();
        let t0 = Instant::now();
        for i in 0..(MAX_IN_FLIGHT * 3) {
            f.sent(100, t0 + Duration::from_millis(i as u64));
        }
        assert_eq!(f.in_flight.len(), MAX_IN_FLIGHT);
        assert_eq!(f.in_flight.back().unwrap().end, (MAX_IN_FLIGHT * 3 * 100) as u64);
        // Once a report arrives and later goes stale past REPORTS_STALE, subsequent sends drop stale entries.
        let t1 = t0 + Duration::from_secs(10);
        f.ack(100, t1);
        f.sent(100, t1 + Duration::from_millis(10));
        assert!(f.in_flight.len() > 1);
        f.sent(100, t1 + REPORTS_STALE + Duration::from_secs(1));
        assert_eq!(f.in_flight.len(), 1);
    }

    #[test]
    fn flow_serialized_frames_do_not_inflate_jitter_and_span_smooths_rate_spikes() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut f = Flow::default();

        // 1. Small config message completes in one ACK interval: baseline RTT = 50 ms, allowance = 350 ms.
        f.sent(200, ms(0));
        f.ack(200, ms(50));
        assert_eq!(f.allowance(), Duration::from_millis(50) + SLACK);

        // 2. Large 22 KB frames over a steady 20 KB/s link take 1100 ms each and are observed partially confirmed
        //    across multiple 100 ms ACK intervals; their serialization times must not inflate `allowance()` into
        //    `MAX_JITTER`. A frame queued behind a partially-confirmed frame also inherits `serialized = true`.
        let mut now_ms = 100u64;
        let mut acked = 200u64;
        for _ in 0..4 {
            f.sent(22_000, ms(now_ms));
            for _ in 0..11 {
                now_ms += 100;
                acked += 2_000;
                f.ack(acked, ms(now_ms));
            }
        }
        // Queue a second frame both AFTER and BEFORE a partial ACK: both must be marked `serialized` so neither's
        // queueing delay pollutes `trips` when a later ACK completes multiple frames at once.
        f.sent(22_000, ms(now_ms));
        now_ms += 100;
        acked += 2_000;
        f.ack(acked, ms(now_ms));
        f.sent(4_000, ms(now_ms + 50));
        now_ms += 1_200;
        acked += 24_000;
        f.ack(acked, ms(now_ms));

        f.sent(22_000, ms(now_ms));
        f.sent(4_000, ms(now_ms + 10));
        now_ms += 100;
        acked += 2_000;
        f.ack(acked, ms(now_ms));
        now_ms += 1_200;
        acked += 24_000;
        f.ack(acked, ms(now_ms));
        assert_eq!(
            f.allowance(),
            Duration::from_millis(50) + SLACK,
            "bandwidth-serialized frames must not inflate RTT jitter allowance"
        );

        // 3. Steady 20 KB/s ACKs with one jittery chunk-boundary report (4096 B over 133 ms = 30.8 KB/s): measuring
        //    rate across `RATE_SPAN` prevents a single-ACK spike from letting `behind()` false-negative on 10 KB.
        now_ms += 100;
        f.sent(16_096, ms(now_ms));
        for _ in 0..6 {
            now_ms += 100;
            acked += 2_000;
            f.ack(acked, ms(now_ms));
        }
        now_ms += 133;
        acked += 4_096;
        f.ack(acked, ms(now_ms));
        assert_eq!(acked, f.sent);
        let max_rate = f.rates.iter().map(|(_, r)| *r).fold(0.0, f64::max);
        assert!(
            max_rate < 25_000.0,
            "single jittery ACK must not spike estimated rate above ~24 KB/s (got {max_rate:.0} B/s)"
        );
        now_ms += 10;
        f.sent(10_000, ms(now_ms));
        assert!(f.behind(ms(now_ms)), "10 KB in flight must trigger pacing on a 20 KB/s link");

        // 4. Drain and sit idle past `RATE_SPAN` (but well inside `RATE_WINDOW`): `Flow::sent` clears `ack_points`
        //    when resuming from empty `in_flight` so the idle silence does not dilute the next 100 KB/s burst.
        now_ms += 500;
        acked = f.sent;
        f.ack(acked, ms(now_ms));
        now_ms += RATE_SPAN.as_millis() as u64 + 1_000;
        f.sent(40_000, ms(now_ms));
        f.ack(acked + 10_000, ms(now_ms + 100));
        f.ack(acked + 20_000, ms(now_ms + 200));
        let resumed_rate = f.rates.iter().map(|(_, r)| *r).fold(0.0, f64::max);
        assert!(
            resumed_rate > 90_000.0,
            "resuming after idle > RATE_SPAN must not dilute rate with silence (got {resumed_rate:.0} B/s)"
        );
        // While `in_flight` is non-empty, a gap > RATE_SPAN before sending another frame must NOT clear `ack_points`.
        let points_before = f.ack_points.len();
        f.sent(2_000, ms(now_ms + 200 + RATE_SPAN.as_millis() as u64 + 100));
        assert_eq!(f.ack_points.len(), points_before, "non-empty in_flight must preserve ack_points");

        // 5. Genuine un-serialized Wi-Fi RTT jitter still expands `allowance()`, including when two frames are in
        //    flight and the first is confirmed exactly at `next.start == bytes` (must NOT mark the second serialized).
        let mut wifi = Flow::default();
        let mut wacked = 0u64;
        for i in 0..8u64 {
            let wt = i * 500;
            wifi.sent(5_000, ms(wt));
            wacked += 5_000;
            wifi.ack(wacked, ms(wt + 20));
        }
        let wt = 8 * 500;
        wifi.sent(5_000, ms(wt));
        wifi.sent(5_000, ms(wt + 10));
        wacked += 5_000;
        wifi.ack(wacked, ms(wt + 20)); // lands exactly on second frame's `start`
        wacked += 5_000;
        wifi.ack(wacked, ms(wt + 410)); // 400 ms RTT on second frame
        assert_eq!(wifi.allowance(), Duration::from_millis(400) + SLACK);
    }
}
