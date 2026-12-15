//! Loading a plan's chunks into staging – controllable chunk by chunk:
//!
//! - Chunks of a file are loaded in parallel (limit per host, spec §4 `delivery`)
//!   and written in order.
//! - Between two chunks the job's signal is checked (pause,
//!   cancel, preemption by a user job).
//! - Resuming after a cancellation or restart: the partial file
//!   (`<target>.fsip-part`) contains only complete chunks; on resume its
//!   start is checked chunk by chunk against `plain_hash` and truncated at the first
//!   mismatch. Verified chunks are never loaded again (spec §7 "Chunks").
//! - Mirrors per spec §7, 429/503 and `Retry-After` per spec §9, bandwidth as a token bucket.
//! - Pause and cancel take effect immediately: running requests and wait times are
//!   aborted (not only at the end of the chunk).
//! - With a bandwidth limit (or large chunks) a chunk arrives in pieces via
//!   HTTP `Range` (`<target>.fsip-part.pieces/<hash>`); the display runs smoothly,
//!   and resuming (also after a restart) starts in the middle of the chunk. The whole
//!   chunk is verified at the end via its hash; if it does not match, it is loaded again.

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use fsip_delivery::chunk::{decode_chunk, max_stored_size};
use fsip_delivery::parts::FilePlan;
use fsip_delivery::repair::{FileCheck, check_file};
use fsip_delivery::{
    ContentKeyring, DeliveryError, FetchError, Fetcher, LocalChunks, ServerLocations,
};
use fsip_protocol::{Chunk, ItemId, Sha256Hash};
use futures_util::StreamExt as _;

use super::limits::{HostLimiter, MirrorBook, SpeedMeter, TokenBucket};
use crate::error::{ClientError, Result};

/// Signal to a running job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Signal {
    /// Continue.
    Run = 0,
    /// Paused by the user.
    Pause = 1,
    /// Cancel (discard staging).
    Cancel = 2,
    /// Make room for a more important job (resumes later).
    Yield = 3,
}

impl Signal {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Pause,
            2 => Self::Cancel,
            3 => Self::Yield,
            _ => Self::Run,
        }
    }
}

/// Control and progress of a running job (memory only).
#[derive(Debug, Default)]
pub struct Control {
    signal: AtomicU8,
    /// Bytes done (loaded, reused or already staged).
    pub done: AtomicU64,
    /// Reused from existing files.
    pub reused: AtomicU64,
    /// All bytes.
    pub total: AtomicU64,
    /// Speed of this job.
    pub meter: SpeedMeter,
    /// Start of execution and bytes at the start (for the average speed).
    pub started: std::sync::Mutex<Option<(std::time::Instant, u64)>>,
    /// Wakes running fetches on pause and cancel.
    stop: tokio::sync::Notify,
}

impl Control {
    /// Execution starts now at `done` bytes.
    pub fn start(&self, done: u64) {
        if let Ok(mut g) = self.started.lock() {
            *g = Some((std::time::Instant::now(), done));
        }
        self.done.store(done, Ordering::Relaxed);
        self.meter.reset();
    }

    /// Speed (smoothed, with a "calculating" warm-up).
    pub fn speed(&self) -> super::limits::SpeedReading {
        self.meter.reading()
    }

    /// Set the signal; pause and cancel wake running fetches immediately.
    pub fn signal(&self, s: Signal) {
        self.signal.store(s as u8, Ordering::SeqCst);
        if matches!(s, Signal::Pause | Signal::Cancel) {
            self.stop.notify_waiters();
        }
    }

    /// Completes as soon as the job is paused or cancelled.
    pub async fn stopped(&self) {
        loop {
            let n = self.stop.notified();
            tokio::pin!(n);
            n.as_mut().enable();
            if matches!(self.current(), Signal::Pause | Signal::Cancel) {
                return;
            }
            n.await;
        }
    }

    /// Runs `fut`, but aborts immediately (the future is dropped, the
    /// HTTP request closed) when paused or cancelled.
    pub async fn interruptible<T>(&self, fut: impl std::future::Future<Output = T>) -> Result<T> {
        tokio::select! {
            v = fut => Ok(v),
            () = self.stopped() => Err(ClientError::Interrupted(self.current().into())),
        }
    }

    /// Current signal.
    pub fn current(&self) -> Signal {
        Signal::from_u8(self.signal.load(Ordering::SeqCst))
    }

    fn check(&self) -> Result<()> {
        match self.current() {
            Signal::Run => Ok(()),
            s => Err(ClientError::Interrupted(s.into())),
        }
    }
}

/// Reason for an interruption (for [`ClientError::Interrupted`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StopKind {
    /// Paused.
    Pause,
    /// Cancelled.
    Cancel,
    /// Preempted by another job.
    Yield,
}

impl From<Signal> for StopKind {
    fn from(s: Signal) -> Self {
        match s {
            Signal::Cancel => Self::Cancel,
            Signal::Yield => Self::Yield,
            _ => Self::Pause,
        }
    }
}

/// Limits shared by all jobs.
#[derive(Debug, Default)]
pub struct Shared {
    /// Parallelism per host.
    pub hosts: HostLimiter,
    /// Bandwidth.
    pub bucket: TokenBucket,
    /// Mirrors.
    pub mirrors: MirrorBook,
    /// Overall speed.
    pub meter: SpeedMeter,
}

/// Transfer of a plan.
pub struct Transfer<'a, F: Fetcher> {
    /// Fetcher (policy-checked).
    pub fetcher: &'a F,
    /// Server addresses.
    pub loc: &'a ServerLocations,
    /// Keys (loaded before the first chunk).
    pub keys: &'a ContentKeyring,
    /// Content (AAD of the encryption).
    pub item: &'a ItemId,
    /// Existing chunks.
    pub local: &'a LocalChunks,
    /// Control.
    pub control: &'a Control,
    /// Shared limits.
    pub shared: &'a Shared,
    /// Maximum concurrent fetches per host (`delivery.max_parallel`).
    pub max_parallel: usize,
    /// Bandwidth limit in bytes/s (queried again per chunk).
    pub rate: &'a (dyn Fn() -> Option<u64> + Send + Sync),
    /// Chunk access token (never log it).
    pub grant: Option<&'a str>,
    /// Core clock (Unix seconds) for blocks after `Retry-After` and mirrors.
    pub now: &'a (dyn Fn() -> i64 + Send + Sync),
    /// Loaded chunks (statistics).
    pub fetched_chunks: AtomicU64,
    /// Loaded bytes (decompressed).
    pub fetched_bytes: AtomicU64,
    /// Reused chunks.
    pub reused_chunks: AtomicU64,
}

impl<F: Fetcher> std::fmt::Debug for Transfer<'_, F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transfer")
            .field("item", &self.item)
            .field("max_parallel", &self.max_parallel)
            .finish_non_exhaustive()
    }
}

fn host_of(base: &str) -> String {
    url::Url::parse(base)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| format!("{h}:{}", u.port_or_known_default().unwrap_or(0)))
        })
        .unwrap_or_else(|| base.to_owned())
}

/// Extension of the partial file (as in `fsip-delivery`).
pub fn part_path(dest: &Path) -> PathBuf {
    let ext = match dest.extension() {
        Some(e) => format!("{}.fsip-part", e.to_string_lossy()),
        None => "fsip-part".into(),
    };
    dest.with_extension(ext)
}

/// Checks the start of a partial file chunk by chunk and truncates it at the
/// first mismatch. Returns (number of valid chunks, bytes).
pub fn resume_point(part: &Path, chunks: &[Chunk]) -> std::io::Result<(usize, u64)> {
    let Ok(mut f) = fs::File::open(part) else {
        return Ok((0, 0));
    };
    let mut ok = 0usize;
    let mut offset = 0u64;
    for c in chunks {
        let Ok(size) = usize::try_from(c.size) else {
            break;
        };
        let mut buf = vec![0u8; size];
        if f.read_exact(&mut buf).is_err() || Sha256Hash::of(&buf) != c.plain_hash {
            break;
        }
        ok += 1;
        offset += c.size;
    }
    drop(f);
    let f = fs::OpenOptions::new().write(true).open(part)?;
    f.set_len(offset)?;
    Ok((ok, offset))
}

/// Folder for the pieces of a file's partial chunks.
pub fn pieces_dir(part: &Path) -> PathBuf {
    let mut s = part.as_os_str().to_owned();
    s.push(".pieces");
    PathBuf::from(s)
}

/// Size of a piece: with a limit about half a second (16 KiB to 1 MiB), otherwise
/// 4 MiB (large chunks then progress visibly and can be resumed mid-chunk).
pub fn piece_size(rate: Option<u64>) -> u64 {
    match rate.filter(|r| *r > 0) {
        Some(r) => (r / 2).clamp(16 * 1024, 1024 * 1024),
        None => 4 * 1024 * 1024,
    }
}

/// Result of a chunk: content, reused from existing data, bytes already
/// counted as progress (pieces).
type ChunkResult = (Vec<u8>, bool, u64);

impl<F: Fetcher> Transfer<'_, F> {
    async fn chunk_owned(&self, c: Chunk, pieces: PathBuf) -> Result<ChunkResult> {
        self.chunk(&c, &pieces).await
    }

    /// Plain progress for `stored` loaded bytes of a chunk (proportional).
    fn plain_share(c: &Chunk, total: u64, stored: u64) -> u64 {
        if total == 0 {
            return 0;
        }
        let v = u128::from(stored) * u128::from(c.size) / u128::from(total);
        u64::try_from(v).unwrap_or(c.size).min(c.size)
    }

    /// Loads a chunk in pieces (HTTP `Range`) into `pieces/<hash>`, with
    /// bandwidth per piece and immediate pausing. Returns the loaded bytes and the
    /// progress already counted.
    async fn fetch_pieces(
        &self,
        c: &Chunk,
        total: u64,
        url: &str,
        file: &Path,
        limit: usize,
    ) -> Result<(Vec<u8>, u64)> {
        let io = |e: std::io::Error| ClientError::io(file.display(), e);
        let mut have = fs::read(file).unwrap_or_default();
        if have.len() as u64 > total {
            have.clear();
            let _ = fs::remove_file(file);
        }
        let mut counted = Self::plain_share(c, total, have.len() as u64);
        self.control.done.fetch_add(counted, Ordering::Relaxed);
        if let Some(d) = file.parent() {
            fs::create_dir_all(d).map_err(io)?;
        }
        while (have.len() as u64) < total {
            self.control.check()?;
            let start = have.len() as u64;
            let len = piece_size((self.rate)()).min(total - start);
            let wait = self.shared.bucket.take(len, (self.rate)());
            if !wait.is_zero() {
                self.control.interruptible(tokio::time::sleep(wait)).await?;
            }
            let piece = self
                .control
                .interruptible(self.fetcher.fetch_range(url, limit, start, len))
                .await??;
            if piece.is_empty() {
                return Err(FetchError::Network("empty range response".into()).into());
            }
            have.extend_from_slice(&piece);
            let mut f = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(file)
                .map_err(io)?;
            f.write_all(&piece).map_err(io)?;
            let n = piece.len() as u64;
            self.control.meter.add(n);
            self.shared.meter.add(n);
            let now = Self::plain_share(c, total, have.len() as u64);
            self.control
                .done
                .fetch_add(now.saturating_sub(counted), Ordering::Relaxed);
            counted = counted.max(now);
        }
        Ok((have, counted))
    }

    /// Delivers a chunk: existing (verified) or from the network per the mirror rules.
    async fn chunk(&self, c: &Chunk, pieces: &Path) -> Result<ChunkResult> {
        if let Some(plain) = self.local.read(c) {
            return Ok((plain, true, 0));
        }
        let piece_file = pieces.join(c.hash.to_hex());
        // Pieces only with a known transferred size.
        let stored = c.stored_size.or_else(|| {
            matches!(c.encoding, fsip_protocol::ChunkEncoding::Identity).then_some(c.size)
        });
        let in_pieces =
            stored.is_some_and(|t| piece_file.exists() || t > piece_size((self.rate)()));
        if !in_pieces {
            // Bandwidth: take credit before the fetch so fetches are spread evenly
            // (instead of waiting long after a burst).
            let wait = self
                .shared
                .bucket
                .take(stored.unwrap_or(c.size), (self.rate)());
            if !wait.is_zero() {
                self.control.interruptible(tokio::time::sleep(wait)).await?;
            }
        }
        let mut counted = 0u64;
        let mirrors = self.loc.chunk_mirrors(&c.hash, self.grant);
        let limit = max_stored_size(c);
        let mut last: Option<ClientError> = None;
        let single = mirrors.len() == 1;
        for attempt in 0..2 {
            let mut hash_failures = 0usize;
            for (base, url) in self.shared.mirrors.order(&mirrors, (self.now)()) {
                let host = host_of(base);
                if let Some(wait) = self.shared.hosts.blocked_for(&host, (self.now)()) {
                    // Host blocked after `Retry-After`: do not request this host.
                    last = Some(ClientError::Fetch(FetchError::Busy {
                        status: 429,
                        url: base.clone(),
                        retry_after: Some(wait.max(1)),
                    }));
                    continue;
                }
                let got = if let Some(total) = stored.filter(|_| in_pieces) {
                    match self.fetch_pieces(c, total, url, &piece_file, limit).await {
                        Ok((b, n)) => {
                            counted = n;
                            Ok(b)
                        }
                        Err(ClientError::Fetch(e)) => Err(e),
                        Err(e) => return Err(e),
                    }
                } else {
                    let r = self
                        .control
                        .interruptible(self.fetcher.fetch(url, limit))
                        .await?;
                    if let Ok(b) = &r {
                        self.control.meter.add(b.len() as u64);
                        self.shared.meter.add(b.len() as u64);
                    }
                    r
                };
                match got {
                    Ok(bytes) => match decode_chunk(c, &bytes, self.keys, self.item) {
                        Ok(plain) => {
                            self.shared.hosts.succeeded(&host);
                            let _ = fs::remove_file(&piece_file);
                            return Ok((plain, false, counted));
                        }
                        Err(e @ DeliveryError::HashMismatch { .. }) => {
                            // Spec §7 rule 3: discard, use another mirror, avoid this one.
                            let _ = fs::remove_file(&piece_file);
                            self.control.done.fetch_sub(
                                counted.min(self.control.done.load(Ordering::Relaxed)),
                                Ordering::Relaxed,
                            );
                            counted = 0;
                            self.shared.mirrors.bad_hash(base, (self.now)());
                            hash_failures += 1;
                            last = Some(ClientError::Delivery(e));
                        }
                        Err(e) => return Err(e.into()),
                    },
                    Err(FetchError::Busy {
                        status,
                        url: _,
                        retry_after,
                    }) => {
                        self.shared
                            .hosts
                            .throttled(&host, retry_after, (self.now)());
                        if retry_after.is_none() {
                            self.shared.mirrors.failed(base, (self.now)());
                        }
                        last = Some(ClientError::Fetch(FetchError::Busy {
                            status,
                            url: base.clone(),
                            retry_after,
                        }));
                    }
                    Err(e) if e.is_transient() => {
                        self.shared.mirrors.failed(base, (self.now)());
                        last = Some(ClientError::Fetch(e));
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            // Only mirror with a wrong hash: exactly one more attempt (spec §7 rule 3).
            if !(single && hash_failures == 1 && attempt == 0) {
                break;
            }
        }
        Err(last.unwrap_or_else(|| FetchError::NotFound(c.hash.to_string()).into()))
    }

    /// Builds a file in staging (resuming via the partial file).
    pub async fn file(&self, dest: &Path, f: &FilePlan) -> Result<()> {
        let io = |e: std::io::Error| ClientError::io(dest.display(), e);
        if dest.exists() && check_file(dest, f.size, &f.chunks)? == FileCheck::Ok {
            self.control.done.fetch_add(f.size, Ordering::Relaxed);
            return Ok(());
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(io)?;
        }
        if fs::symlink_metadata(dest).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(
                fsip_delivery::PathError::ThroughSymlink(dest.display().to_string()).into(),
            );
        }
        let part = part_path(dest);
        let (start, offset) = resume_point(&part, &f.chunks).map_err(io)?;
        self.control.done.fetch_add(offset, Ordering::Relaxed);
        let mut out = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part)
            .map_err(io)?;
        let host_max = self.max_parallel.max(1);
        let parallel = self
            .loc
            .chunks
            .first()
            .map(|b| self.shared.hosts.limit(&host_of(b), host_max))
            .unwrap_or(host_max)
            .clamp(1, super::limits::GLOBAL_MAX_PARALLEL);
        let rest = f.chunks.get(start..).unwrap_or_default();
        let pieces = pieces_dir(&part);
        // With a limit one after another (smooth display, resume mid-chunk).
        let parallel = if (self.rate)().is_some_and(|r| r > 0) {
            1
        } else {
            parallel
        };
        // Pass chunks as values (not references) into the stream: otherwise the
        // compiler demands a higher-ranked closure that cannot be proven `Send`.
        let mut stream = futures_util::stream::iter(rest.to_vec())
            .map(|c| self.chunk_owned(c, pieces.clone()))
            .buffered(parallel);
        let mut written = offset;
        while let Some(r) = stream.next().await {
            let (plain, reused, counted) = match r {
                Ok(x) => x,
                Err(e) => {
                    out.sync_all().map_err(io)?;
                    return Err(e);
                }
            };
            out.write_all(&plain).map_err(io)?;
            let n = plain.len() as u64;
            written += n;
            self.control
                .done
                .fetch_add(n.saturating_sub(counted), Ordering::Relaxed);
            if reused {
                self.control.reused.fetch_add(n, Ordering::Relaxed);
                self.reused_chunks.fetch_add(1, Ordering::Relaxed);
            } else {
                self.fetched_chunks.fetch_add(1, Ordering::Relaxed);
                self.fetched_bytes.fetch_add(n, Ordering::Relaxed);
            }
            // Chunk boundary: pausing or making room is allowed here.
            if let Err(e) = self.control.check() {
                out.sync_all().map_err(io)?;
                return Err(e);
            }
        }
        if written != f.size {
            let _ = fs::remove_file(&part);
            return Err(DeliveryError::Size {
                what: "file",
                detail: format!("{}: {written} ≠ {}", f.path, f.size),
            }
            .into());
        }
        out.sync_all().map_err(io)?;
        drop(out);
        let _ = fs::remove_dir_all(&pieces);
        crate::process::set_mode(&part, f.exec);
        fs::rename(&part, dest).map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(data: &[u8]) -> Chunk {
        Chunk {
            hash: Sha256Hash::of(data),
            plain_hash: Sha256Hash::of(data),
            size: data.len() as u64,
            stored_size: None,
            encoding: fsip_protocol::ChunkEncoding::Identity,
            key_id: None,
        }
    }

    #[test]
    fn resume_truncates_at_first_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("f.fsip-part");
        let chunks = [chunk(b"aaaa"), chunk(b"bbbb"), chunk(b"cccc")];
        // Two good chunks, then a half, broken one.
        fs::write(&part, b"aaaabbbbcc").unwrap();
        assert_eq!(resume_point(&part, &chunks).unwrap(), (2, 8));
        assert_eq!(fs::read(&part).unwrap(), b"aaaabbbb");
        fs::write(&part, b"aaaaXbbb").unwrap();
        assert_eq!(resume_point(&part, &chunks).unwrap(), (1, 4));
        assert_eq!(
            resume_point(&dir.path().join("missing"), &chunks).unwrap(),
            (0, 0)
        );
    }

    /// Fetcher with range requests and an artificial duration per request.
    #[derive(Default)]
    struct SlowRanges {
        inner: fsip_delivery::fetch::MemoryFetcher,
        ranges: std::sync::Mutex<Vec<(u64, u64)>>,
        delay_ms: u64,
    }

    impl Fetcher for SlowRanges {
        fn fetch(
            &self,
            url: &str,
            max_bytes: usize,
        ) -> impl std::future::Future<Output = std::result::Result<Vec<u8>, FetchError>> + Send
        {
            self.inner.fetch(url, max_bytes)
        }

        fn fetch_range(
            &self,
            url: &str,
            max_bytes: usize,
            start: u64,
            len: u64,
        ) -> impl std::future::Future<Output = std::result::Result<Vec<u8>, FetchError>> + Send
        {
            if let Ok(mut r) = self.ranges.lock() {
                r.push((start, len));
            }
            let fut = self.inner.fetch(url, max_bytes);
            let d = self.delay_ms;
            async move {
                tokio::time::sleep(std::time::Duration::from_millis(d)).await;
                Ok(fsip_delivery::fetch::slice_range(fut.await?, start, len))
            }
        }
    }

    #[tokio::test]
    async fn pieces_with_limit_pause_immediately_and_resume_via_range() {
        let dir = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        let c = chunk(&data);
        let loc = ServerLocations::new("https://store.example", &Default::default());
        let mut fetcher = SlowRanges {
            delay_ms: 30,
            ..SlowRanges::default()
        };
        let url = loc.chunk_mirrors(&c.hash, None)[0].1.clone();
        fetcher.inner.insert(url, data.clone());
        let keys = ContentKeyring::new();
        let local = LocalChunks::new();
        let control = Control::default();
        let shared = Shared::default();
        let item = ItemId::new("de.x.app");
        let rate = || Some(64 * 1024u64);
        let now = || 0i64;
        let t = Transfer {
            fetcher: &fetcher,
            loc: &loc,
            keys: &keys,
            item: &item,
            local: &local,
            control: &control,
            shared: &shared,
            max_parallel: 4,
            rate: &rate,
            grant: None,
            now: &now,
            fetched_chunks: AtomicU64::new(0),
            fetched_bytes: AtomicU64::new(0),
            reused_chunks: AtomicU64::new(0),
        };
        let plan = FilePlan {
            path: fsip_delivery::SafeRelPath::parse("data/blob").unwrap(),
            size: data.len() as u64,
            exec: false,
            chunks: vec![c.clone()],
            component: None,
        };
        let dest = dir.path().join("blob");
        // Pause mid-chunk: takes effect immediately, progress is already counted.
        let started = std::time::Instant::now();
        let run = t.file(&dest, &plan);
        let stop = async {
            tokio::time::sleep(std::time::Duration::from_millis(900)).await;
            let mid = control.done.load(Ordering::Relaxed);
            control.signal(Signal::Pause);
            mid
        };
        let (r, mid) = tokio::join!(run, stop);
        assert!(
            matches!(r, Err(ClientError::Interrupted(StopKind::Pause))),
            "{r:?}"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_millis(1300),
            "immediately"
        );
        assert!(
            mid > 0 && mid < data.len() as u64,
            "progress within the chunk: {mid}"
        );
        let piece = pieces_dir(&part_path(&dest)).join(c.hash.to_hex());
        let have = fs::metadata(&piece).unwrap().len();
        assert!(have > 0 && have < data.len() as u64);

        // Resume (as after a restart): from the state of the partial file.
        control.signal(Signal::Run);
        control.start(0);
        fetcher.ranges.lock().unwrap().clear();
        t.file(&dest, &plan).await.unwrap();
        assert_eq!(fs::read(&dest).unwrap(), data);
        assert_eq!(
            fetcher.ranges.lock().unwrap()[0].0,
            have,
            "Range from the partial state"
        );
        assert!(!pieces_dir(&part_path(&dest)).exists());
        assert_eq!(control.done.load(Ordering::Relaxed), data.len() as u64);
    }

    #[test]
    fn signal_interrupts() {
        let c = Control::default();
        assert!(c.check().is_ok());
        c.signal(Signal::Yield);
        assert!(matches!(
            c.check(),
            Err(ClientError::Interrupted(StopKind::Yield))
        ));
    }
}
