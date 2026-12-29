//! Playback through Spotify Soloist, Spotify's own headless player.
//!
//! Volna downloads it from Spotify, runs it as a child process and controls it over its local
//! WebSocket API. Each user brings a personal API key and pairs the player once.
use crate::backend::BackendCommand;
use crate::config::{cache_dir, config_dir};
use crate::spotify_api::{Album, Artist, PlaybackState, SpotifyImage, Track};
use anyhow::{Context, Result, bail, ensure};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio_tungstenite::{connect_async, tungstenite::Message};

pub const KEY_PAGE: &str = "https://developer.spotify.com/dashboard/soloist";

const ARCHIVE: Option<&str> = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some("soloist_release_osx_arm64.tar.gz")
} else if cfg!(all(windows, target_arch = "x86_64")) {
    Some("soloist_release_windows_x86_64.zip")
} else {
    None
};
const EXECUTABLE: &str = if cfg!(windows) {
    "soloist.exe"
} else {
    "soloist"
};
/// Builds stop working 90 days after they are made.
const REFRESH_AFTER: Duration = Duration::from_secs(60 * 24 * 60 * 60);
const EXIT_EXPIRED: i32 = 10;
/// The running player, or 0. Quitting the app may skip destructors, so it is kept here.
static PID: AtomicU32 = AtomicU32::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    NeedsKey,
    Installing,
    Starting,
    NeedsPairing,
    Ready,
    Error(String),
}

/// Whether Spotify publishes Soloist for this computer.
pub fn supported() -> bool {
    ARCHIVE.is_some()
}

fn root() -> PathBuf {
    config_dir().join("soloist")
}

fn data_dir() -> PathBuf {
    root().join("data")
}

fn executable() -> PathBuf {
    root().join("bin").join(EXECUTABLE)
}

pub fn has_key() -> bool {
    data_dir().join("credentials").join("api_key").exists()
}

/// Stops the player and waits until it is gone.
pub fn stop() {
    let pid = PID.swap(0, Ordering::SeqCst).to_string();
    if pid == "0" {
        return;
    }
    // SIGTERM lets Soloist save its session and leave Spotify Connect.
    #[cfg(unix)]
    let mut kill = std::process::Command::new("/bin/kill");
    #[cfg(unix)]
    kill.arg(&pid);
    #[cfg(windows)]
    let mut kill = std::process::Command::new("taskkill");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        kill.args(["/F", "/T", "/PID", &pid]),
        0x0800_0000,
    );
    let _ = kill.stdout(Stdio::null()).stderr(Stdio::null()).status();
    let Ok(port) = port() else { return };
    for _ in 0..30 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn port() -> Result<u16> {
    Ok(std::fs::read_to_string(data_dir().join("ws.port"))?
        .trim()
        .parse()?)
}

/// Removes the API key and the paired session.
pub fn forget() {
    let _ = std::fs::remove_dir_all(data_dir());
}

fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    command
}

/// Lets Soloist store the key, so it never appears in process arguments.
pub async fn save_key(key: &str) -> Result<()> {
    let key = key.trim();
    ensure!(
        !key.is_empty() && key.len() <= 4096 && key.bytes().all(|b| b.is_ascii_graphic()),
        "Ключ должен быть одной строкой без пробелов"
    );
    if !executable().exists() {
        install().await.context("Не удалось скачать Soloist")?;
    }
    std::fs::create_dir_all(data_dir())?;
    let mut child = command(executable())
        .arg("setup-api-key")
        .arg("--data-dir")
        .arg(data_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdin = child.stdin.take().context("Soloist не принял ключ")?;
    stdin.write_all(format!("{key}\n").as_bytes()).await?;
    drop(stdin);
    ensure!(child.wait().await?.success(), "Soloist не сохранил ключ");
    Ok(())
}

fn needs_install() -> bool {
    std::fs::metadata(executable())
        .and_then(|m| m.modified())
        .map(|built| built.elapsed().unwrap_or_default() > REFRESH_AFTER)
        .unwrap_or(true)
}

pub async fn install() -> Result<()> {
    let archive = ARCHIVE.context("Soloist недоступен для этого компьютера")?;
    let bytes = reqwest::Client::builder()
        .timeout(Duration::from_secs(300))
        .build()?
        .get(format!("https://soloist-builds.spotifycdn.com/{archive}"))
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let staging = root().join("download");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;
    let file = staging.join(archive);
    std::fs::write(&file, &bytes)?;
    // macOS and Windows 10+ both ship bsdtar, which reads tar.gz and zip.
    let tar = if cfg!(windows) {
        PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into()))
            .join("System32")
            .join("tar.exe")
    } else {
        "/usr/bin/tar".into()
    };
    let unpacked = command(tar)
        // -m dates the file now. Its own date is a placeholder and would look expired.
        .arg("-xmf")
        .arg(&file)
        .arg("-C")
        .arg(&staging)
        .status()
        .await?;
    let fresh = staging.join(EXECUTABLE);
    ensure!(
        unpacked.success() && fresh.exists(),
        "Не удалось распаковать Soloist"
    );
    verify(&fresh).await?;
    let target = executable();
    std::fs::create_dir_all(target.parent().unwrap())?;
    let _ = std::fs::remove_file(&target);
    std::fs::rename(&fresh, &target)?;
    let _ = std::fs::remove_dir_all(&staging);
    Ok(())
}

/// Accepts only a binary signed by Spotify.
#[cfg(target_os = "macos")]
async fn verify(file: &Path) -> Result<()> {
    let status = command("/usr/bin/codesign")
        .args(["--verify", "--strict", "-R"])
        .arg("=anchor apple generic and certificate leaf[subject.OU] = \"2FNC3A47ZF\"")
        .arg(file)
        .stderr(Stdio::null())
        .status()
        .await?;
    ensure!(status.success(), "Подпись Soloist не прошла проверку");
    Ok(())
}

#[cfg(not(target_os = "macos"))]
async fn verify(_file: &Path) -> Result<()> {
    Ok(())
}

pub struct Soloist {
    tx: mpsc::UnboundedSender<Value>,
    rx: mpsc::UnboundedReceiver<Value>,
    pub logged_in: bool,
    /// Whether Spotify Connect currently plays on this computer.
    pub active: bool,
    pub state: PlaybackState,
    position_at: Instant,
    last_uri: String,
    list: Option<List>,
    skipping: bool,
}

/// Installs Soloist when needed and connects to it.
pub async fn start(device_name: &str, report: impl Fn(Status)) -> Result<Option<Soloist>> {
    if needs_install() {
        report(Status::Installing);
        let result = install().await;
        if !executable().exists() {
            result.context("Не удалось скачать Soloist")?;
        }
    }
    if !has_key() {
        return Ok(None);
    }
    report(Status::Starting);
    // A player left over from a crash keeps the data directory locked, so reuse it.
    if let Ok(running) = connect().await {
        if let Ok(pid) = std::fs::read_to_string(data_dir().join("soloist.pid")) {
            PID.store(pid.trim().parse().unwrap_or(0), Ordering::SeqCst);
        }
        return Ok(Some(running));
    }
    match launch(device_name).await? {
        Launch::Running(player) => Ok(Some(*player)),
        Launch::Expired => {
            report(Status::Installing);
            install().await.context("Не удалось обновить Soloist")?;
            match launch(device_name).await? {
                Launch::Running(player) => Ok(Some(*player)),
                Launch::Expired => bail!("Срок действия Soloist истёк, новой версии пока нет"),
            }
        }
    }
}

enum Launch {
    Running(Box<Soloist>),
    Expired,
}

async fn launch(device_name: &str) -> Result<Launch> {
    let _ = std::fs::remove_file(data_dir().join("ws.port"));
    let log = std::fs::File::create(root().join("soloist.log"))?;
    let mut child = command(executable())
        .args(["--device-name", device_name])
        .args(["--integrator-name", "volna"])
        .args(["--ws", "127.0.0.1:0"])
        .args(["--initial-volume", "60"])
        .args(["--cache-size", "1024"])
        .arg("--data-dir")
        .arg(data_dir())
        .arg("--cache-dir")
        .arg(cache_dir().join("soloist"))
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()
        .context("Не удалось запустить Soloist")?;
    PID.store(child.id().unwrap_or(0), Ordering::SeqCst);
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(150)).await;
        if let Some(status) = child.try_wait()? {
            PID.store(0, Ordering::SeqCst);
            if status.code() == Some(EXIT_EXPIRED) {
                return Ok(Launch::Expired);
            }
            bail!("Soloist завершился при запуске ({status})");
        }
        if data_dir().join("ws.port").exists()
            && let Ok(player) = connect().await
        {
            return Ok(Launch::Running(Box::new(player)));
        }
    }
    stop();
    bail!("Soloist не ответил за 15 секунд")
}

async fn connect() -> Result<Soloist> {
    let port = port()?;
    let (socket, _) = tokio::time::timeout(
        Duration::from_secs(3),
        connect_async(format!("ws://127.0.0.1:{port}")),
    )
    .await??;
    let (mut sink, mut stream) = socket.split();
    let (tx, mut outgoing) = mpsc::unbounded_channel::<Value>();
    let (events, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Some(message) = outgoing.recv().await {
            if sink.send(Message::text(message.to_string())).await.is_err() {
                break;
            }
        }
    });
    tokio::spawn(async move {
        while let Some(Ok(message)) = stream.next().await {
            if let Message::Text(text) = message
                && let Ok(event) = serde_json::from_str(&text)
                && events.send(event).is_err()
            {
                break;
            }
        }
    });
    Ok(Soloist {
        tx,
        rx,
        logged_in: false,
        active: false,
        state: PlaybackState::default(),
        position_at: Instant::now(),
        last_uri: String::new(),
        list: None,
        skipping: false,
    })
}

impl Drop for Soloist {
    fn drop(&mut self) {
        stop();
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Update {
    Nothing,
    Playback,
    Login,
    Error(String),
}

impl Soloist {
    /// The next event, or `None` once the player has stopped.
    pub async fn next_event(&mut self) -> Option<Value> {
        self.rx.recv().await
    }

    fn send(&self, command: &str, fields: Value) {
        let mut message = json!({ "type": "command", "command": command });
        if let (Some(message), Value::Object(fields)) = (message.as_object_mut(), fields) {
            message.extend(fields);
        }
        let _ = self.tx.send(message);
    }

    pub fn activate(&self) {
        self.send("activate", json!({}));
    }

    fn play(&self, uri: &str) {
        if !self.active {
            self.activate();
        }
        self.send("play", json!({ "uri": uri }));
    }

    fn progress(&self) -> u64 {
        let base = self.state.progress_ms.unwrap_or(0);
        if self.state.is_playing {
            base + self.position_at.elapsed().as_millis() as u64
        } else {
            base
        }
    }

    /// The state with the position moved forward to now.
    pub fn snapshot(&self) -> PlaybackState {
        PlaybackState {
            progress_ms: Some(self.progress()),
            ..self.state.clone()
        }
    }

    /// Runs a playback command. Returns false when Soloist has nothing to apply it to.
    pub fn handle(&mut self, command: &BackendCommand) -> bool {
        use BackendCommand::*;
        match command {
            PlayTrackInContext {
                context_uri,
                tracks,
                index,
            } => {
                let Some(uri) = tracks.get(*index) else {
                    return true;
                };
                if let (Some(context), 0, false) = (context_uri, *index, self.state.shuffle_state) {
                    self.list = None;
                    self.play(context);
                } else {
                    let mut list = List::new(tracks.clone(), *index);
                    if let Some(old) = self.list.take() {
                        list.queued = old.queued;
                    }
                    list.repeat = self.state.repeat_state == "context";
                    if self.state.shuffle_state {
                        list.shuffle(true);
                    }
                    self.list = Some(list);
                    self.play(uri);
                }
                return true;
            }
            PlayContext { context_uri } => {
                self.list = None;
                self.play(context_uri);
                return true;
            }
            _ if self.state.item.is_none() => return false,
            TogglePlayPause { currently_playing } => {
                self.send(if *currently_playing { "pause" } else { "play" }, json!({}))
            }
            NextTrack => match self.list.as_mut().map(List::skip) {
                Some(Step::Play(uri)) => self.play(&uri),
                _ => {
                    self.skipping = true;
                    self.send("skip_next", json!({}));
                }
            },
            PrevTrack => {
                let restart = self.progress() > 3000;
                match self.list.as_mut().filter(|_| !restart).map(List::back) {
                    Some(Some(uri)) => self.play(&uri),
                    Some(None) => self.send("seek", json!({ "position_ms": 0 })),
                    None if restart => self.send("seek", json!({ "position_ms": 0 })),
                    None => self.send("skip_prev", json!({})),
                }
            }
            SeekMs(ms) => self.send("seek", json!({ "position_ms": ms })),
            SetVolume(volume) => self.send("set_volume", json!({ "volume": volume })),
            ToggleShuffle(enabled) => {
                if let Some(list) = &mut self.list {
                    list.shuffle(*enabled);
                }
                self.send("set_shuffle", json!({ "enabled": enabled }));
            }
            CycleRepeat(current) => {
                let (context, track) = match current.as_str() {
                    "context" => (false, true),
                    "track" => (false, false),
                    _ => (true, false),
                };
                if let Some(list) = &mut self.list {
                    list.repeat = context;
                }
                self.send("set_repeat_track", json!({ "enabled": track }));
                self.send("set_repeat_context", json!({ "enabled": context }));
            }
            _ => return false,
        }
        true
    }

    pub fn apply(&mut self, event: &Value) -> Update {
        let kind = event["type"].as_str().unwrap_or_default();
        match kind {
            "auth_state" => {
                self.logged_in = event["logged_in"].as_bool().unwrap_or(false);
                self.active = event["is_active"].as_bool().unwrap_or(false);
                return Update::Login;
            }
            "device_changed" => {
                self.active = event["is_active"].as_bool().unwrap_or(false);
                return Update::Login;
            }
            "error" => {
                return Update::Error(event["message"].as_str().unwrap_or("ошибка").into());
            }
            "playback_state" | "track_changed" | "playback_changed" | "position_sync"
            | "volume_changed" | "options_changed" => {}
            _ => return Update::Nothing,
        }
        // The previous track's position decides whether it ended by itself.
        let progress = self.progress();
        let duration = self.state.item.as_ref().map_or(0, |t| t.duration_ms);
        let ended = self.skipping || progress < 2000 || progress + 4000 >= duration;

        if let Some(active) = event["is_active"].as_bool() {
            self.active = active;
        }
        if let Some(status) = event["status"].as_str() {
            self.state.progress_ms = Some(progress);
            self.position_at = Instant::now();
            self.state.is_playing = matches!(status, "playing" | "buffering");
        }
        if let Some(volume) = event["volume"].as_u64() {
            self.set_volume(volume as u32);
        }
        if let Some(options) = event["options"].as_object() {
            self.state.shuffle_state = options.get("shuffle").is_some_and(|v| v == true);
            self.state.repeat_state = options
                .get("repeat")
                .and_then(Value::as_str)
                .unwrap_or("off")
                .into();
        }
        if let Some(position) = event["position"]["position_ms"].as_u64() {
            let at = event["position"]["timestamp_ms"].as_u64().unwrap_or(0);
            let speed = event["position"]["speed"].as_f64().unwrap_or(0.);
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64);
            let late = if speed > 0. && at > 0 {
                now.saturating_sub(at).min(10_000)
            } else {
                0
            };
            self.state.progress_ms = Some(position + late);
            self.position_at = Instant::now();
        }
        if let Some(track) = parse_track(&event["item"]) {
            let uri = track.uri.clone();
            if kind == "track_changed" && uri != self.last_uri {
                self.state.progress_ms = Some(0);
                self.position_at = Instant::now();
            }
            self.state.item = Some(track);
            self.follow(&uri, ended);
            self.last_uri = uri;
        }
        Update::Playback
    }

    fn set_volume(&mut self, volume: u32) {
        let device = self
            .state
            .device
            .get_or_insert_with(|| crate::spotify_api::Device {
                id: None,
                name: crate::APP_NAME.into(),
                device_type: "Computer".into(),
                is_active: true,
                volume_percent: None,
            });
        device.volume_percent = Some(volume);
    }

    fn follow(&mut self, uri: &str, ended: bool) {
        let changed = uri != self.last_uri;
        let Some(list) = &mut self.list else {
            self.skipping &= !changed;
            return;
        };
        let step = list.observe(uri, changed, ended);
        if changed {
            self.skipping = false;
        }
        match step {
            Step::Stay => {}
            Step::Queue(next) => self.send("add_to_queue", json!({ "uri": next })),
            Step::Play(next) => self.play(&next),
            Step::Release => self.list = None,
        }
    }
}

fn parse_track(item: &Value) -> Option<Track> {
    let uri = item["uri"].as_str().filter(|uri| !uri.is_empty())?;
    let info = &item["decorations"];
    let name = |entity: &Value| {
        entity["decorations"]["identity"]["name"]
            .as_str()
            .map(str::to_owned)
    };
    let cover = |entity: &Value| {
        let images = entity["decorations"]["visual_identity"]["cover"].as_array()?;
        ["default", "large", "xlarge", "small"]
            .iter()
            .find_map(|size| images.iter().find(|image| image["size"] == *size))
            .or(images.first())?["url"]
            .as_str()
            .map(|url| SpotifyImage { url: url.into() })
    };
    let parent = &info["parent"]["entity"];
    let album = parent["uri"].as_str().map(str::to_owned);
    Some(Track {
        id: uri.strip_prefix("spotify:track:").map(str::to_owned),
        uri: uri.into(),
        name: name(item).unwrap_or_default(),
        duration_ms: info["playback"]["duration_ms"].as_u64().unwrap_or(0),
        artists: info["creators"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|creator| name(&creator["entity"]))
            .map(|name| Artist { name })
            .collect(),
        album: Some(Album {
            id: album
                .as_deref()
                .and_then(|uri| uri.strip_prefix("spotify:album:"))
                .map(str::to_owned),
            uri: album,
            name: name(parent).unwrap_or_default(),
            images: cover(item).or_else(|| cover(parent)).into_iter().collect(),
            artists: vec![],
            release_date: None,
        }),
        is_local: false,
    })
}

/// A track list that Volna plays in order. Soloist can start one item and queue single tracks,
/// so Volna keeps exactly one upcoming track queued to avoid gaps.
struct List {
    tracks: Vec<String>,
    order: Vec<usize>,
    at: usize,
    repeat: bool,
    /// Sent to Soloist's queue and not played yet. Entries can be left over from another list.
    queued: Vec<String>,
    /// A play command was sent and its track has not been reported yet.
    pending: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Stay,
    Queue(String),
    Play(String),
    Release,
}

impl List {
    fn new(tracks: Vec<String>, index: usize) -> Self {
        Self {
            order: (0..tracks.len()).collect(),
            tracks,
            at: index,
            repeat: false,
            queued: vec![],
            pending: true,
        }
    }

    fn uri(&self, at: usize) -> &str {
        &self.tracks[self.order[at]]
    }

    fn next(&self) -> Option<usize> {
        if self.at + 1 < self.order.len() {
            Some(self.at + 1)
        } else {
            self.repeat.then_some(0)
        }
    }

    fn shuffle(&mut self, enabled: bool) {
        let current = self.order[self.at];
        self.order = (0..self.tracks.len()).collect();
        self.at = current;
        if enabled {
            let random = std::collections::hash_map::RandomState::new();
            self.order.sort_by_cached_key(|&i| random.hash_one(i));
            let at = self.order.iter().position(|&i| i == current).unwrap();
            self.order.swap(0, at);
            self.at = 0;
        }
    }

    fn queue_next(&mut self) -> Step {
        match self.next().map(|at| self.uri(at).to_owned()) {
            Some(uri) if !self.queued.contains(&uri) => {
                self.queued.push(uri.clone());
                Step::Queue(uri)
            }
            _ => Step::Stay,
        }
    }

    fn play_next(&mut self) -> Step {
        let Some(at) = self.next() else {
            return Step::Release;
        };
        self.at = at;
        self.pending = true;
        Step::Play(self.uri(at).to_owned())
    }

    /// `Stay` means Soloist's own queue already holds the right next track.
    fn skip(&mut self) -> Step {
        match self.next() {
            Some(at) if self.queued != [self.uri(at)] => self.play_next(),
            _ => Step::Stay,
        }
    }

    fn back(&mut self) -> Option<String> {
        self.at = self.at.checked_sub(1)?;
        self.pending = true;
        Some(self.uri(self.at).to_owned())
    }

    fn observe(&mut self, uri: &str, changed: bool, ended: bool) -> Step {
        if self.pending {
            // Spotify may report a relinked URI for the requested track.
            if changed || uri == self.uri(self.at) {
                self.pending = false;
                return self.queue_next();
            }
            return Step::Stay;
        }
        if !changed {
            return Step::Stay;
        }
        let queued = self.queued.iter().position(|q| q == uri);
        if let Some(i) = queued {
            self.queued.remove(i);
        }
        let next = self.next();
        if next.is_some_and(|at| self.uri(at) == uri) {
            self.at = next.unwrap();
            return self.queue_next();
        }
        if queued.is_some() {
            return self.play_next();
        }
        if !ended {
            return Step::Release; // Someone picked another track in a Spotify app.
        }
        if let Some(at) = next
            && let [only] = self.queued.as_slice()
            && only == self.uri(at)
        {
            self.queued.clear();
            self.at = at;
            return self.queue_next();
        }
        self.play_next()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(index: usize) -> List {
        List::new(["a", "b", "c", "d"].map(String::from).to_vec(), index)
    }
    fn queue(uri: &str) -> Step {
        Step::Queue(uri.into())
    }
    fn play(uri: &str) -> Step {
        Step::Play(uri.into())
    }

    #[test]
    fn list_plays_in_order_with_one_track_queued() {
        let mut l = list(1);
        assert_eq!(l.observe("b", true, true), queue("c"));
        assert_eq!(l.observe("b", false, false), Step::Stay);
        assert_eq!(l.observe("c", true, true), queue("d"));
        assert_eq!(l.observe("d", true, true), Step::Stay);
        assert_eq!(l.observe("radio", true, true), Step::Release);
    }

    #[test]
    fn repeat_wraps_and_relinked_tracks_keep_the_order() {
        let mut l = list(3);
        l.repeat = true;
        assert_eq!(l.observe("d-relinked", true, true), queue("a"));
        assert_eq!(l.observe("a-relinked", true, true), queue("b"));
    }

    #[test]
    fn leftover_queue_entries_are_skipped() {
        let mut l = list(0);
        l.queued = vec!["old".into()];
        assert_eq!(l.observe("a", true, true), queue("b"));
        assert_eq!(l.observe("old", true, true), play("b"));
        assert_eq!(l.observe("b", true, true), queue("c"));
    }

    #[test]
    fn skipping_uses_the_queue_only_when_it_is_clean() {
        let mut l = list(0);
        l.observe("a", true, true);
        assert_eq!(l.skip(), Step::Stay);
        l.queued.insert(0, "old".into());
        assert_eq!(l.skip(), play("b"));
        assert_eq!(l.back().as_deref(), Some("a"));
        assert_eq!(l.back(), None);
    }

    #[test]
    fn picking_a_track_in_another_app_releases_the_list() {
        let mut l = list(0);
        l.observe("a", true, true);
        assert_eq!(l.observe("other", true, false), Step::Release);
    }

    #[test]
    fn shuffle_keeps_the_current_track_and_every_other_once() {
        let mut l = list(2);
        l.shuffle(true);
        assert_eq!(l.uri(l.at), "c");
        let mut order = l.order.clone();
        order.sort();
        assert_eq!(order, [0, 1, 2, 3]);
        l.shuffle(false);
        assert_eq!((l.uri(l.at), l.at), ("c", 2));
    }

    #[test]
    fn track_event_is_parsed_with_album_and_cover() {
        let item = json!({
            "uri": "spotify:track:t", "entity_type": "track",
            "decorations": {
                "identity": { "name": "Song" },
                "visual_identity": { "cover": [{ "url": "https://i/s", "size": "small" }, { "url": "https://i/l", "size": "large" }] },
                "parent": { "entity": { "uri": "spotify:album:x", "decorations": { "identity": { "name": "Record" } } } },
                "creators": [{ "entity": { "decorations": { "identity": { "name": "Band" } } } }],
                "playback": { "duration_ms": 210000 }
            }
        });
        let track = parse_track(&item).unwrap();
        assert_eq!(track.id.as_deref(), Some("t"));
        assert_eq!(
            (track.name.as_str(), track.album_name()),
            ("Song", "Record")
        );
        assert_eq!(track.artists_line(), "Band");
        assert_eq!(track.cover_url(), Some("https://i/l"));
        assert!(parse_track(&json!({ "uri": "" })).is_none());
    }
}
