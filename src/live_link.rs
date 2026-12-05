//! Live Link: the draped garment streamed to another program as a USD layer, for Unreal
//! Engine's USD Stage and anything else that reads USD.
//!
//! Two transports carry the same frames (see `docs/live-link.md` for the protocol):
//!
//! - **A folder.** `<name>.usda` is the whole stage, replaced atomically on every frame (written
//!   beside itself and renamed over, so a reader never sees half a layer), with the fabric
//!   images under `textures/`, and `<name>.link.json`, a small manifest replaced after the
//!   layer, naming the frame: its sequence number, size and checksum.
//! - **A local TCP port**, when asked. Every receiver connected to `127.0.0.1:<port>` is sent
//!   each frame as one line of JSON (the manifest) followed by exactly `bytes` bytes of the
//!   layer. A receiver that connects later is sent the latest frame at once. A receiver that
//!   reads too slowly misses frames rather than delaying the others: only the latest is kept.
//!
//! Nothing here reads from a receiver, changes the document or is an undo step. The layer is
//! the one [`crate::usd_export`] writes: metres, Y up, a mesh per piece with its fabric's
//! material.
//!
//! The folder transport, its atomic replacement and the triggers the editor uses (on change,
//! at a bounded rate, and once more when the cloth comes to rest) follow FormFabric's Live Link
//! (`ffb-commands/src/link_cmds.rs`, Apache-2.0, Copyright 2026 NodeAgentc, Inc.); see
//! `THIRD_PARTY_NOTICES.md`. The manifest and the TCP transport are FashionCraft's own.
use crate::texture_maps::TextureFile;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::{BufRead, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

/// The protocol's name, in every manifest.
pub const PROTOCOL: &str = "fashioncraft-live-link";
/// The protocol's version: a receiver should refuse a larger one.
pub const VERSION: u32 = 1;
/// The port offered by default.
pub const DEFAULT_PORT: u16 = 47800;
/// How long a receiver may take to accept a frame before it is dropped.
const SEND_TIMEOUT: Duration = Duration::from_secs(2);
/// How often the sender looks for new receivers while no frame arrives.
const ACCEPT_PERIOD: Duration = Duration::from_millis(50);

/// Why a frame was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The link was turned on.
    Start,
    /// The simulation moved the cloth.
    Simulation,
    /// The cloth came to rest after frames that were skipped.
    Settled,
    /// The garment was edited: pieces, sewing, fabric or mesh changed.
    Edit,
}

/// What names a frame: the manifest file's content and the TCP frame's first line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// Always [`PROTOCOL`].
    pub protocol: String,
    /// The [`VERSION`] the sender speaks.
    pub version: u32,
    /// Counts frames from 1 since the link was turned on; never repeats or falls.
    pub sequence: u64,
    /// The layer's file name in the folder.
    pub layer: String,
    /// The layer's size in bytes: what follows the line on the TCP transport.
    pub bytes: usize,
    /// FNV-1a (64-bit) of the layer's bytes, as sixteen hexadecimal digits.
    pub fnv1a64: String,
    /// The simulation's time, seconds.
    pub time: f64,
    /// Garment pieces (meshes) in the layer.
    pub pieces: usize,
    /// Points of all the garment's meshes.
    pub points: usize,
    pub reason: Reason,
    /// Metres per unit and the up axis of the layer, as its own header says.
    pub meters_per_unit: f64,
    pub up_axis: String,
}

/// A frame to publish.
pub struct Frame {
    /// The layer's text.
    pub usda: String,
    /// The images it refers to, by their path inside the folder.
    pub textures: Vec<(String, TextureFile)>,
    pub time: f64,
    pub pieces: usize,
    pub points: usize,
    pub reason: Reason,
}

/// Where the link writes and listens.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkConfig {
    /// The folder, made when missing.
    pub folder: PathBuf,
    /// The layer's name without extension.
    pub name: String,
    /// The local port receivers connect to; none for the folder alone, 0 for any free port.
    pub port: Option<u16>,
}

/// How the link is doing.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Status {
    pub folder: PathBuf,
    pub layer: PathBuf,
    /// The port receivers connect to, when one is open.
    pub port: Option<u16>,
    /// Frames published so far.
    pub sequence: u64,
    /// Receivers connected now.
    pub receivers: usize,
    pub last_bytes: usize,
    pub last_error: Option<String>,
}

/// FNV-1a, 64 bits.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for b in bytes {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Write `bytes` beside `target` and rename the file over it, so a reader sees the old file
/// or the new one, never part of one. A reader holding the old file open can make the rename
/// fail for a moment on Windows: it is tried a few times.
fn replace_file(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("layer");
    let temp = target.with_file_name(format!(".{name}.link.tmp"));
    let mut result = std::fs::File::create(&temp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.flush()
    });
    if result.is_ok() {
        for attempt in 0..5u64 {
            result = std::fs::rename(&temp, target);
            if result.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10 * (attempt + 1)));
        }
    }
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// A frame as it is sent: its sequence number, its manifest line and the layer's bytes.
type Sent = Arc<(u64, Vec<u8>, Vec<u8>)>;

/// What the sender thread shares with the link.
struct Shared {
    /// The latest frame.
    latest: Mutex<Option<Sent>>,
    arrived: Condvar,
    stop: AtomicBool,
    receivers: AtomicUsize,
}

/// A link that is on. Dropping it turns it off; the last layer stays in the folder.
pub struct LiveLink {
    config: LinkConfig,
    shared: Arc<Shared>,
    sender: Option<std::thread::JoinHandle<()>>,
    port: Option<u16>,
    sequence: u64,
    last_bytes: usize,
    last_error: Option<String>,
    /// Images already in the folder, by path and size.
    written: HashSet<String>,
}

impl LiveLink {
    /// Turn the link on: make the folder and, when a port is asked for, listen on it.
    pub fn start(config: LinkConfig) -> Result<Self, String> {
        if config.name.is_empty()
            || !config
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err("The layer's name takes letters, digits, - and _ only".into());
        }
        if !config.folder.is_absolute() {
            return Err("The Live Link folder must be an absolute path".into());
        }
        std::fs::create_dir_all(&config.folder)
            .map_err(|e| format!("Could not make {}: {e}", config.folder.display()))?;
        let shared = Arc::new(Shared {
            latest: Mutex::new(None),
            arrived: Condvar::new(),
            stop: AtomicBool::new(false),
            receivers: AtomicUsize::new(0),
        });
        let (mut port, mut sender) = (None, None);
        if let Some(asked) = config.port {
            // Local only: the layer is not offered to the network.
            let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, asked)))
                .map_err(|e| format!("Could not listen on port {asked}: {e}"))?;
            listener
                .set_nonblocking(true)
                .map_err(|e| format!("Could not listen on port {asked}: {e}"))?;
            port = Some(listener.local_addr().map_err(|e| e.to_string())?.port());
            let shared = shared.clone();
            sender = Some(std::thread::spawn(move || send(listener, shared)));
        }
        Ok(Self {
            config,
            shared,
            sender,
            port,
            sequence: 0,
            last_bytes: 0,
            last_error: None,
            written: HashSet::new(),
        })
    }

    pub fn config(&self) -> &LinkConfig {
        &self.config
    }

    /// The layer's path in the folder.
    pub fn layer_path(&self) -> PathBuf {
        self.config
            .folder
            .join(format!("{}.usda", self.config.name))
    }

    /// The manifest's path in the folder.
    pub fn manifest_path(&self) -> PathBuf {
        self.config
            .folder
            .join(format!("{}.link.json", self.config.name))
    }

    /// Publish a frame: its images (those not yet there), the layer, the manifest, and the
    /// same frame to every receiver. An error is also kept for [`Self::status`].
    pub fn publish(&mut self, frame: &Frame) -> Result<Manifest, String> {
        let result = self.publish_inner(frame);
        self.last_error = result.as_ref().err().cloned();
        result
    }

    fn publish_inner(&mut self, frame: &Frame) -> Result<Manifest, String> {
        for (name, file) in &frame.textures {
            if self.written.contains(name) {
                continue;
            }
            let target = self.config.folder.join(name);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            file.write(&target)?;
            self.written.insert(name.clone());
        }
        let bytes = frame.usda.as_bytes();
        let layer = self.layer_path();
        replace_file(&layer, bytes)
            .map_err(|e| format!("Could not write {}: {e}", layer.display()))?;
        let manifest = Manifest {
            protocol: PROTOCOL.into(),
            version: VERSION,
            sequence: self.sequence + 1,
            layer: format!("{}.usda", self.config.name),
            bytes: bytes.len(),
            fnv1a64: format!("{:016x}", fnv1a64(bytes)),
            time: frame.time,
            pieces: frame.pieces,
            points: frame.points,
            reason: frame.reason,
            meters_per_unit: 1.,
            up_axis: "Y".into(),
        };
        let mut line = serde_json::to_vec(&manifest).map_err(|e| e.to_string())?;
        let path = self.manifest_path();
        replace_file(&path, &line)
            .map_err(|e| format!("Could not write {}: {e}", path.display()))?;
        self.sequence = manifest.sequence;
        self.last_bytes = bytes.len();
        if self.sender.is_some() {
            line.push(b'\n');
            *lock(&self.shared.latest) = Some(Arc::new((manifest.sequence, line, bytes.to_vec())));
            self.shared.arrived.notify_all();
        }
        Ok(manifest)
    }

    pub fn status(&self) -> Status {
        Status {
            folder: self.config.folder.clone(),
            layer: self.layer_path(),
            port: self.port,
            sequence: self.sequence,
            receivers: self.shared.receivers.load(Ordering::Acquire),
            last_bytes: self.last_bytes,
            last_error: self.last_error.clone(),
        }
    }
}

impl Drop for LiveLink {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.shared.arrived.notify_all();
        if let Some(sender) = self.sender.take() {
            let _ = sender.join();
        }
    }
}

/// The sender thread: takes new receivers, and sends each the frames it has not had, the
/// latest only.
fn send(listener: TcpListener, shared: Arc<Shared>) {
    // Each receiver with the sequence number it was last sent.
    let mut receivers: Vec<(TcpStream, u64)> = vec![];
    loop {
        // Turned off: the receivers are still sent the latest frame, then the port closes.
        let stopping = shared.stop.load(Ordering::Acquire);
        while let Ok((stream, _)) = listener.accept() {
            let ready = stream.set_nonblocking(false).is_ok()
                && stream.set_write_timeout(Some(SEND_TIMEOUT)).is_ok()
                && stream.set_nodelay(true).is_ok();
            if ready {
                receivers.push((stream, 0));
            }
        }
        let latest = {
            let guard = lock(&shared.latest);
            let newest = guard.as_ref().map_or(0, |f| f.0);
            if !stopping && receivers.iter().all(|(_, had)| *had >= newest) {
                // Nothing to send: wait for a frame, or a while for new receivers.
                let (guard, _) = shared
                    .arrived
                    .wait_timeout(guard, ACCEPT_PERIOD)
                    .unwrap_or_else(|e| e.into_inner());
                guard.clone()
            } else {
                guard.clone()
            }
        };
        if let Some(frame) = latest {
            receivers.retain_mut(|(stream, had)| {
                if *had >= frame.0 {
                    return true;
                }
                *had = frame.0;
                stream
                    .write_all(&frame.1)
                    .and_then(|()| stream.write_all(&frame.2))
                    .and_then(|()| stream.flush())
                    .is_ok()
            });
        }
        shared.receivers.store(receivers.len(), Ordering::Release);
        if stopping {
            break;
        }
    }
    shared.receivers.store(0, Ordering::Release);
}

/// Read one frame from a receiver's connection: the manifest and the layer's bytes, checked
/// against the manifest's size and checksum. This is the whole of a receiver.
pub fn read_frame(from: &mut impl BufRead) -> Result<(Manifest, Vec<u8>), String> {
    let mut line = String::new();
    let read = from.read_line(&mut line).map_err(|e| e.to_string())?;
    if read == 0 {
        return Err("The link closed".into());
    }
    let manifest: Manifest =
        serde_json::from_str(line.trim_end()).map_err(|e| format!("Not a Live Link frame: {e}"))?;
    if manifest.protocol != PROTOCOL {
        return Err(format!(
            "Not a Live Link frame: protocol {}",
            manifest.protocol
        ));
    }
    if manifest.version > VERSION {
        return Err(format!(
            "Live Link version {} is newer than this receiver's {VERSION}",
            manifest.version
        ));
    }
    let mut layer = vec![0; manifest.bytes];
    from.read_exact(&mut layer).map_err(|e| e.to_string())?;
    if format!("{:016x}", fnv1a64(&layer)) != manifest.fnv1a64 {
        return Err("The layer does not match its checksum".into());
    }
    Ok((manifest, layer))
}

/// A frame of the garment as `scene` has it.
pub fn frame(scene: &crate::usd_export::UsdScene, reason: Reason) -> Result<Frame, String> {
    let (usda, textures) = crate::usd_export::usda(scene)?;
    Ok(Frame {
        usda,
        textures,
        time: scene.state.time,
        pieces: scene.garment.panels.len(),
        points: scene.garment.mesh.uv.len(),
        reason,
    })
}

/// When the editor publishes: on a change, but not more often than `period`; a change that
/// came too soon is published once the cloth has been still for `period`.
#[derive(Clone, Debug)]
pub struct Pacer {
    period: Duration,
    /// What was last published, and when.
    published: Option<(u64, std::time::Instant)>,
    /// What was last seen, and when it was first seen.
    seen: Option<(u64, std::time::Instant)>,
}

impl Pacer {
    pub fn new(period: Duration) -> Self {
        Self {
            period,
            published: None,
            seen: None,
        }
    }

    /// Whether to publish now, the drape having `signature` (any number that changes when it
    /// does) at `now`: the reason to give, or none. `edited` says the garment itself changed,
    /// which is published at once.
    pub fn due(&mut self, signature: u64, edited: bool, now: std::time::Instant) -> Option<Reason> {
        let Some((published, at)) = self.published else {
            self.published = Some((signature, now));
            self.seen = Some((signature, now));
            return Some(Reason::Start);
        };
        if self.seen.is_none_or(|(seen, _)| seen != signature) {
            self.seen = Some((signature, now));
        }
        if signature == published {
            return None;
        }
        let reason = if edited {
            Reason::Edit
        } else if self
            .seen
            .is_some_and(|(_, since)| now.duration_since(since) >= self.period)
        {
            // Unpublished and still for a whole period: the cloth has come to rest.
            Reason::Settled
        } else if now.duration_since(at) >= self.period {
            Reason::Simulation
        } else {
            return None;
        };
        self.published = Some((signature, now));
        Some(reason)
    }

    /// Whether `signature` is a drape not published yet: the editor should look again within
    /// a period even when nothing else redraws it.
    pub fn waiting(&self, signature: u64) -> bool {
        self.published
            .is_some_and(|(published, _)| published != signature)
    }
}

/// A number that changes when the drape does: the garment's size, the time and every position.
pub fn signature(state: &crate::model::State, garment: usize) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64 ^ garment as u64;
    let mut mix = |v: u64| {
        hash ^= v;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    };
    mix(state.x.len() as u64);
    mix(state.time.to_bits());
    for p in &state.x {
        mix(p.x.to_bits());
        mix(p.y.to_bits());
        mix(p.z.to_bits());
    }
    hash
}
