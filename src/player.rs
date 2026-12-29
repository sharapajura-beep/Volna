use crate::backend::BackendCommand;
use crate::spotify_api::{Album, Artist, Device, PlaybackState, SpotifyImage, Track};
use anyhow::{Result, anyhow};
use librespot_connect::{ConnectConfig, LoadRequest, LoadRequestOptions, PlayingTrack, Spirc};
use librespot_core::{Session, SessionConfig, authentication::Credentials, cache::Cache};
use librespot_metadata::audio::UniqueFields;
use librespot_playback::player::{PlayerEvent, PlayerEventChannel};
use librespot_playback::{
    audio_backend,
    config::{AudioFormat, PlayerConfig},
    mixer::{self, MixerConfig},
    player::Player,
};
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::config::cache_dir;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmbeddedPlayerStatus {
    Disconnected,
    Connecting,
    Ready {
        device_id: String,
        device_name: String,
    },
    Error(String),
}

pub struct EmbeddedPlayer {
    session: Mutex<Option<Session>>,
    events: Mutex<Option<PlayerEventChannel>>,
    spirc: Arc<Mutex<Option<Spirc>>>,
    task: Arc<Mutex<Option<tokio::task::JoinHandle<()>>>>,
}

impl EmbeddedPlayer {
    pub fn new() -> Self {
        Self {
            session: Mutex::new(None),
            events: Mutex::new(None),
            spirc: Arc::new(Mutex::new(None)),
            task: Arc::new(Mutex::new(None)),
        }
    }

    pub async fn start(
        &self,
        access_token: &str,
        device_name: &str,
        playback: bool,
    ) -> Result<EmbeddedPlayerStatus> {
        self.stop().await;

        let session_config = SessionConfig::default();
        let device_id = session_config.device_id.clone();

        let audio_cache = cache_dir().join("librespot");
        let cache = Cache::new(Some(audio_cache.clone()), None, Some(audio_cache), None).ok();

        let session = Session::new(session_config, cache);
        let credentials = Credentials::with_access_token(access_token);
        if !playback {
            // Soloist plays the music, this session only reads the library.
            session.connect(credentials, false).await?;
            *self.session.lock().await = Some(session);
            return Ok(EmbeddedPlayerStatus::Disconnected);
        }

        let backend = audio_backend::find(None)
            .ok_or_else(|| anyhow!("No audio backend available (expected rodio)"))?;

        let mixer_builder = mixer::find(Some("softvol"))
            .or_else(|| mixer::find(None))
            .ok_or_else(|| anyhow!("No audio mixer available"))?;
        let mixer = mixer_builder(MixerConfig::default())
            .map_err(|e| anyhow!("Failed to initialize audio mixer: {e}"))?;
        let volume_getter = mixer.get_soft_volume();

        let player = Player::new(
            PlayerConfig::default(),
            session.clone(),
            volume_getter,
            move || backend(None, AudioFormat::default()),
        );

        let events = player.get_player_event_channel();
        let connect_config = ConnectConfig {
            name: device_name.to_string(),
            ..Default::default()
        };

        let (spirc, spirc_task) =
            Spirc::new(connect_config, session.clone(), credentials, player, mixer)
                .await
                .map_err(|e| anyhow!("Embedded Spotify Connect failed: {e}"))?;

        let handle = tokio::spawn(async move {
            spirc_task.await;
        });

        *self.events.lock().await = Some(events);
        *self.session.lock().await = Some(session);
        *self.spirc.lock().await = Some(spirc);
        *self.task.lock().await = Some(handle);

        Ok(EmbeddedPlayerStatus::Ready {
            device_id,
            device_name: device_name.to_string(),
        })
    }

    pub async fn session(&self) -> Option<Session> {
        self.session.lock().await.clone()
    }

    pub async fn stop(&self) {
        self.events.lock().await.take();
        self.session.lock().await.take();
        if let Some(spirc) = self.spirc.lock().await.take() {
            let _ = spirc.shutdown();
        }
        if let Some(handle) = self.task.lock().await.take() {
            handle.abort();
        }
    }
}

impl EmbeddedPlayer {
    pub async fn next_event(&self) -> Option<PlayerEvent> {
        let mut events = self.events.lock().await;
        match events.as_mut() {
            Some(receiver) => receiver.recv().await,
            None => std::future::pending().await,
        }
    }

    pub async fn handle_local(&self, command: &BackendCommand) -> Result<bool> {
        use BackendCommand::*;
        let guard = self.spirc.lock().await;
        let Some(spirc) = guard.as_ref() else {
            return Ok(false);
        };
        match command {
            PlayTrackInContext {
                context_uri,
                tracks,
                index,
            } => {
                let options = LoadRequestOptions {
                    start_playing: true,
                    playing_track: tracks.get(*index).cloned().map(PlayingTrack::Uri),
                    ..Default::default()
                };
                let request = if let Some(uri) = context_uri {
                    LoadRequest::from_context_uri(uri.clone(), options)
                } else {
                    LoadRequest::from_tracks(tracks.clone(), options)
                };
                spirc.activate()?;
                spirc.load(request)?;
            }
            PlayContext { context_uri } => {
                spirc.activate()?;
                spirc.load(LoadRequest::from_context_uri(
                    context_uri.clone(),
                    LoadRequestOptions {
                        start_playing: true,
                        ..Default::default()
                    },
                ))?;
            }
            TogglePlayPause {
                currently_playing: true,
            } => spirc.pause()?,
            TogglePlayPause {
                currently_playing: false,
            } => spirc.play()?,
            NextTrack => spirc.next()?,
            PrevTrack => spirc.prev()?,
            ToggleShuffle(shuffle) => spirc.shuffle(*shuffle)?,
            SetVolume(v) => spirc.set_volume((u32::from(*v) * 65535 / 100) as u16)?,
            SeekMs(ms) => spirc.set_position_ms(*ms as u32)?,
            CycleRepeat(mode) => {
                spirc.repeat(mode == "off" || mode.is_empty())?;
                spirc.repeat_track(mode == "context")?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

pub fn update_local(
    state: &mut PlaybackState,
    event: PlayerEvent,
    device_id: &str,
    device_name: &str,
) -> Result<bool> {
    use PlayerEvent::*;
    match event {
        TrackChanged { audio_item } => {
            let UniqueFields::Track { artists, album, .. } = &audio_item.unique_fields else {
                return Ok(false);
            };
            state.item = Some(Track {
                id: audio_item
                    .uri
                    .strip_prefix("spotify:track:")
                    .map(str::to_owned),
                uri: audio_item.uri,
                name: audio_item.name,
                duration_ms: audio_item.duration_ms.into(),
                is_local: false,
                artists: artists
                    .iter()
                    .map(|a| Artist {
                        name: a.name.clone(),
                    })
                    .collect(),
                album: Some(Album {
                    name: album.clone(),
                    images: audio_item
                        .covers
                        .into_iter()
                        .map(|c| SpotifyImage { url: c.url })
                        .collect(),
                    artists: vec![],
                    release_date: None,
                    id: None,
                    uri: None,
                }),
            });
            state.progress_ms = Some(0);
        }
        Playing { position_ms, .. }
        | Paused { position_ms, .. }
        | Seeked { position_ms, .. }
        | PositionCorrection { position_ms, .. } => {
            if matches!(event, Playing { .. } | Paused { .. }) {
                state.is_playing = matches!(event, Playing { .. });
            }
            state.progress_ms = Some(position_ms.into());
        }
        Stopped { .. } | SessionDisconnected { .. } => {
            state.is_playing = false;
            state.item = None;
        }
        Unavailable { .. } => {
            state.is_playing = false;
            return Err(anyhow!("Этот трек недоступен для воспроизведения"));
        }
        ShuffleChanged { shuffle } => state.shuffle_state = shuffle,
        RepeatChanged { context, track } => {
            state.repeat_state = if track {
                "track"
            } else if context {
                "context"
            } else {
                "off"
            }
            .into()
        }
        VolumeChanged { volume } => {
            let device = state.device.get_or_insert_with(|| Device {
                id: Some(device_id.into()),
                name: device_name.into(),
                device_type: "Computer".into(),
                is_active: true,
                volume_percent: None,
            });
            device.volume_percent = Some((u32::from(volume) * 100 + 32767) / 65535);
        }
        _ => return Ok(false),
    }
    Ok(true)
}
