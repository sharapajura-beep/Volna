use std::collections::HashSet;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use tokio::sync::mpsc as tokio_mpsc;

use crate::auth::{login_with_browser_blocking, needs_refresh, refresh_access_token};
use crate::config::{AppSettings, StoredAuth, clear_auth, load_auth, load_settings, save_settings};
use crate::library;
use crate::player::{EmbeddedPlayer, EmbeddedPlayerStatus};
use crate::soloist::{self, Soloist};
use crate::spotify_api::{
    Album, Device, PlaybackState, Playlist, SearchResults, SpotifyApi, Track, UserProfile,
};

#[derive(Debug, Clone)]
pub enum BackendCommand {
    Initialize,
    LoginWithBrowser(AppSettings),
    Logout,
    SaveSettings(AppSettings),
    LoadHome,
    LoadLikedSongs,
    SelectPlaylist(Playlist),
    SelectAlbum(Album),
    Search(String),
    PlayTrackInContext {
        context_uri: Option<String>,
        tracks: Vec<String>,
        index: usize,
    },
    PlayContext {
        context_uri: String,
    },
    TogglePlayPause {
        currently_playing: bool,
    },
    NextTrack,
    PrevTrack,
    SeekMs(u64),
    SetVolume(u8),
    ToggleShuffle(bool),
    CycleRepeat(String),
    RefreshDevices,
    TransferDevice(String),
    ToggleLikeTrack {
        track_id: String,
        currently_liked: bool,
    },
    RestartEmbeddedPlayer,
    SaveSoloistKey(String),
    StartSoloist,
    /// Moves playback to this computer.
    PlayHere,
}

#[derive(Debug, Clone)]
pub enum ViewContent {
    Home {
        tracks: Vec<Track>,
    },
    LikedSongs {
        tracks: Vec<Track>,
    },
    Playlist {
        playlist: Playlist,
        tracks: Vec<Track>,
    },
    Album {
        album: Album,
        tracks: Vec<Track>,
    },
    Search {
        query: String,
        results: SearchResults,
    },
}

#[derive(Debug, Clone)]
pub enum BackendEvent {
    NeedsLogin(AppSettings),
    Authenticating,
    Authenticated(AppSettings),
    ProfileLoaded(UserProfile),
    PlaylistsLoaded(Vec<Playlist>),
    AlbumsLoaded(Vec<Album>),
    LibraryError(String),
    RateLimited(Instant),
    ViewUpdated {
        content: ViewContent,
        liked_ids: HashSet<String>,
    },
    PlaybackUpdated(Option<PlaybackState>),
    DevicesUpdated(Vec<Device>),
    EmbeddedPlayerStatus(EmbeddedPlayerStatus),
    Soloist(soloist::Status),
    /// A track was chosen before the player was set up.
    SoloistSetup,
    LikeUpdated {
        track_id: String,
        liked: bool,
    },
    Toast {
        message: String,
        is_error: bool,
    },
    LoggedOut,
}

pub struct BackendHandle {
    _runtime: tokio::runtime::Runtime,
    cmd_tx: tokio_mpsc::UnboundedSender<BackendCommand>,
    pub event_rx: mpsc::Receiver<BackendEvent>,
}

impl BackendHandle {
    pub fn send(&self, cmd: BackendCommand) {
        if let Err(e) = self.cmd_tx.send(cmd) {
            eprintln!("Backend command channel closed: {e}");
        }
    }
}

pub fn spawn_backend(rt: tokio::runtime::Runtime, ctx: egui::Context) -> BackendHandle {
    let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<BackendCommand>();
    let (event_tx, event_rx) = mpsc::channel::<BackendEvent>();
    let (login_tx, mut login_rx) = tokio_mpsc::unbounded_channel::<Result<StoredAuth, String>>();

    rt.spawn(async move {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_default();
        let api = Arc::new(SpotifyApi::new(http.clone()));
        let embedded = Arc::new(EmbeddedPlayer::new());

        let mut settings = load_settings();
        let mut auth: Option<StoredAuth> = None;
        let mut embedded_device_id: Option<String> = None;
        let mut active_device_id: Option<String> = None;

        let emit = |ev: BackendEvent| {
            let _ = event_tx.send(ev);
            ctx.request_repaint();
        };

        // Spotify refuses audio keys to librespot, so Soloist plays wherever it is available.
        let mut player: Option<Soloist> = None;
        let (player_tx, mut player_rx) =
            tokio_mpsc::unbounded_channel::<anyhow::Result<Option<Soloist>>>();
        let mut player_starting = false;
        let start_soloist = |name: String, key: Option<String>| {
            let done = player_tx.clone();
            let events = event_tx.clone();
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let report = |status| {
                    let _ = events.send(BackendEvent::Soloist(status));
                    ctx.request_repaint();
                };
                let result = async {
                    if let Some(key) = key {
                        soloist::save_key(&key).await?;
                    }
                    soloist::start(&name, report).await
                }
                .await;
                let _ = done.send(result);
            });
        };

        // Connecting can take many seconds, and playback must keep responding meanwhile.
        let (device_tx, mut device_rx) = tokio_mpsc::unbounded_channel::<Option<String>>();
        let connect_library = |token: String, name: String| {
            let api = api.clone();
            let embedded = embedded.clone();
            let device = device_tx.clone();
            let events = event_tx.clone();
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let emit = |event| {
                    let _ = events.send(event);
                    ctx.request_repaint();
                };
                let _ = device.send(start_embedded_player(&embedded, &token, &name, &emit).await);
                load_library(&api, &embedded, &token, &emit).await;
            })
        };
        let mut connecting: Option<tokio::task::JoinHandle<()>> = None;

        let mut startup = Startup::Ready;
        let mut local=PlaybackState::default();
        let mut last_limit = None;
        let mut poll_interval = tokio::time::interval(Duration::from_secs(5));
        poll_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                Some(cmd) = cmd_rx.recv() => {
                    if let Some(player) = &mut player
                        && player.logged_in
                        && (player.active || active_device_id.is_none())
                        && player.handle(&cmd)
                    {
                        continue;
                    }
                    if soloist::supported()
                        && active_device_id.is_none()
                        && matches!(
                            cmd,
                            BackendCommand::PlayTrackInContext { .. }
                                | BackendCommand::PlayContext { .. }
                        )
                    {
                        emit(BackendEvent::SoloistSetup);
                        continue;
                    }
                    // Leave remote devices under Web API control. The local player can
                    // handle transport commands while Spotify throttles the Web API.
                    if embedded_device_id.is_some()
                        && (active_device_id == embedded_device_id
                            || (active_device_id.is_none() && api.retry_at().is_some()))
                    {
                        match embedded.handle_local(&cmd).await {
                            Ok(true)=>continue,
                            Err(e)=>{emit_err(&emit,"Ошибка плеера",e);continue;}
                            Ok(false)=>{}
                        }
                    }
                    match cmd {
                        BackendCommand::Initialize => {
                            if let Some(mut stored) = load_auth() {
                                if needs_refresh(&stored) {
                                    match refresh_access_token(&http, &stored).await {
                                        Ok(refreshed) => stored = refreshed,
                                        Err(e) => {
                                            emit(BackendEvent::Toast {
                                                message: format!("Сессия истекла: {e}"),
                                                is_error: true,
                                            });
                                            emit(BackendEvent::NeedsLogin(settings.clone()));
                                            continue;
                                        }
                                    }
                                }
                                let _ = login_tx.send(Ok(stored));
                            } else {
                                emit(BackendEvent::NeedsLogin(settings.clone()));
                            }
                        }
                        BackendCommand::SaveSettings(new_settings) => {
                            settings = new_settings;
                            if let Err(e) = save_settings(&settings) {
                                emit(BackendEvent::Toast {
                                    message: format!("Не удалось сохранить настройки: {e}"),
                                    is_error: true,
                                });
                            } else {
                                emit(BackendEvent::Toast {
                                    message: "Настройки сохранены".to_string(),
                                    is_error: false,
                                });
                            }
                        }
                        BackendCommand::LoginWithBrowser(new_settings) => {
                            settings = new_settings.clone();
                            let _ = save_settings(&settings);
                            emit(BackendEvent::Authenticating);
                            let tx = login_tx.clone();
                            tokio::task::spawn_blocking(move || {
                                let res = login_with_browser_blocking(&new_settings)
                                    .map_err(|e| e.to_string());
                                let _ = tx.send(res);
                            });
                        }
                        BackendCommand::SaveSoloistKey(key) => {
                            if !player_starting {
                                player = None;
                                player_starting = true;
                                emit(BackendEvent::Soloist(soloist::Status::Starting));
                                start_soloist(settings.device_name.clone(), Some(key));
                            }
                        }
                        BackendCommand::StartSoloist => {
                            if !player_starting && player.is_none() {
                                player_starting = true;
                                start_soloist(settings.device_name.clone(), None);
                            }
                        }
                        BackendCommand::PlayHere => {
                            if let Some(player) = &player {
                                player.activate();
                            }
                        }
                        BackendCommand::Logout => {
                            if let Some(old) = connecting.take() {
                                old.abort();
                            }
                            embedded.stop().await;
                            player = None;
                            soloist::forget();
                            embedded_device_id = None;
                            active_device_id = None;
                            auth = None;
                            let _ = clear_auth();
                            emit(BackendEvent::EmbeddedPlayerStatus(EmbeddedPlayerStatus::Disconnected));
                            emit(BackendEvent::LoggedOut);
                            emit(BackendEvent::NeedsLogin(settings.clone()));
                        }
                        BackendCommand::RestartEmbeddedPlayer => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                if let Some(old) = connecting.take() {
                                    old.abort();
                                }
                                connecting =
                                    Some(connect_library(token, settings.device_name.clone()));
                            }
                        }
                        BackendCommand::LoadHome => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                match api.get_recently_played(&token).await {
                                    Ok(tracks) => {
                                        let liked = fetch_liked_set(&api, &token, &tracks).await;
                                        emit(BackendEvent::ViewUpdated {
                                            content: ViewContent::Home { tracks },
                                            liked_ids: liked,
                                        });
                                    }
                                    Err(e) => emit_err(&emit, "Не удалось загрузить недавние треки", e),
                                }
                            }
                        }
                        BackendCommand::LoadLikedSongs => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                load_library(&api, &embedded, &token, &emit).await;
                            }
                        }
                        BackendCommand::SelectPlaylist(playlist) => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                let tracks=api.get_playlist_tracks(&token, &playlist.id).await;
                                match with_context_fallback(tracks,&embedded,&playlist.uri).await {
                                    Ok(tracks) => {
                                        let liked = fetch_liked_set(&api, &token, &tracks).await;
                                        emit(BackendEvent::ViewUpdated {
                                            content: ViewContent::Playlist { playlist, tracks },
                                            liked_ids: liked,
                                        });
                                    }
                                    Err(e) => emit_err(&emit, "Не удалось загрузить плейлист", e),
                                }
                            }
                        }
                        BackendCommand::SelectAlbum(album) => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                let tracks=api.get_album_tracks(&token, &album).await;
                                match with_context_fallback(tracks,&embedded,album.uri.as_deref().unwrap_or_default()).await {
                                    Ok(tracks) => {
                                        let liked = fetch_liked_set(&api, &token, &tracks).await;
                                        emit(BackendEvent::ViewUpdated {
                                            content: ViewContent::Album { album, tracks },
                                            liked_ids: liked,
                                        });
                                    }
                                    Err(e) => emit_err(&emit, "Не удалось загрузить альбом", e),
                                }
                            }
                        }
                        BackendCommand::Search(query) => {
                            let trimmed = query.trim().to_string();
                            if trimmed.is_empty() {
                                continue;
                            }
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                let mut results=api.search(&token,&trimmed).await;
                                if results.is_err() && let Some(session)=embedded.session().await {
                                    results=library::search(&session,&trimmed).await;
                                }
                                match results {
                                    Ok(results) => {
                                        let liked = fetch_liked_set(&api, &token, &results.tracks).await;
                                        emit(BackendEvent::ViewUpdated {
                                            content: ViewContent::Search {
                                                query: trimmed,
                                                results,
                                            },
                                            liked_ids: liked,
                                        });
                                    }
                                    Err(e) => emit_err(&emit, "Ошибка поиска", e),
                                }
                            }
                        }
                        BackendCommand::PlayTrackInContext { context_uri, tracks, index } => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                let target = resolve_target_device(&api, &token, &active_device_id, &embedded_device_id).await;
                                let uri_refs: Option<Vec<&str>> = context_uri.is_none().then(|| {
                                    tracks.iter().skip(index).take(100).map(String::as_str).collect()
                                });
                                let offset_uri = context_uri.as_ref().and(tracks.get(index));
                                if let Err(e) = api.play_context(
                                    &token,
                                    target.as_deref(),
                                    context_uri.as_deref(),
                                    uri_refs,
                                    offset_uri.map(String::as_str),
                                ).await {
                                    emit_err(&emit, "Не удалось запустить воспроизведение", e);
                                } else {
                                    poll_playback_once(&api, &token, &mut active_device_id, &emit).await;
                                }
                            }
                        }
                        BackendCommand::PlayContext { context_uri } => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                let target = resolve_target_device(&api, &token, &active_device_id, &embedded_device_id).await;
                                if let Err(e) = api.play_context(
                                    &token,
                                    target.as_deref(),
                                    Some(context_uri.as_str()),
                                    None,
                                    None,
                                ).await {
                                    emit_err(&emit, "Не удалось запустить плейлист/альбом", e);
                                } else {
                                    poll_playback_once(&api, &token, &mut active_device_id, &emit).await;
                                }
                            }
                        }
                        BackendCommand::TogglePlayPause { currently_playing } => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                let target = active_device_id.as_deref().or(embedded_device_id.as_deref());
                                let res = if currently_playing {
                                    api.pause(&token, target).await
                                } else {
                                    api.resume(&token, target).await
                                };
                                if let Err(e) = res {
                                    emit_err(&emit, "Ошибка управления паузой", e);
                                } else {
                                    poll_playback_once(&api, &token, &mut active_device_id, &emit).await;
                                }
                            }
                        }
                        BackendCommand::NextTrack => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                let target = active_device_id.as_deref().or(embedded_device_id.as_deref());
                                if let Err(e) = api.next_track(&token, target).await {
                                    emit_err(&emit, "Ошибка переключения", e);
                                } else {
                                    tokio::time::sleep(Duration::from_millis(250)).await;
                                    poll_playback_once(&api, &token, &mut active_device_id, &emit).await;
                                }
                            }
                        }
                        BackendCommand::PrevTrack => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                let target = active_device_id.as_deref().or(embedded_device_id.as_deref());
                                if let Err(e) = api.previous_track(&token, target).await {
                                    emit_err(&emit, "Ошибка переключения", e);
                                } else {
                                    tokio::time::sleep(Duration::from_millis(250)).await;
                                    poll_playback_once(&api, &token, &mut active_device_id, &emit).await;
                                }
                            }
                        }
                        BackendCommand::SeekMs(ms) => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                let target = active_device_id.as_deref().or(embedded_device_id.as_deref());
                                if let Err(e) = api.seek(&token, ms, target).await {
                                    emit_err(&emit, "Ошибка перемотки", e);
                                } else {
                                    poll_playback_once(&api, &token, &mut active_device_id, &emit).await;
                                }
                            }
                        }
                        BackendCommand::SetVolume(vol) => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                let target = active_device_id.as_deref().or(embedded_device_id.as_deref());
                                if let Err(e) = api.set_volume(&token, vol, target).await {
                                    emit_err(&emit, "Не удалось изменить громкость", e);
                                }
                            }
                        }
                        BackendCommand::ToggleShuffle(new_state) => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                let target = active_device_id.as_deref().or(embedded_device_id.as_deref());
                                if let Err(e) = api.set_shuffle(&token, new_state, target).await {
                                    emit_err(&emit, "Не удалось переключить shuffle", e);
                                } else {
                                    poll_playback_once(&api, &token, &mut active_device_id, &emit).await;
                                }
                            }
                        }
                        BackendCommand::CycleRepeat(current_state) => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                let next = match current_state.as_str() {
                                    "off" => "context",
                                    "context" => "track",
                                    _ => "off",
                                };
                                let target = active_device_id.as_deref().or(embedded_device_id.as_deref());
                                if let Err(e) = api.set_repeat(&token, next, target).await {
                                    emit_err(&emit, "Не удалось переключить повтор", e);
                                } else {
                                    poll_playback_once(&api, &token, &mut active_device_id, &emit).await;
                                }
                            }
                        }
                        BackendCommand::RefreshDevices => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                match api.get_devices(&token).await {
                                    Ok(devices) => emit(BackendEvent::DevicesUpdated(devices)),
                                    Err(e) => emit_err(&emit, "Не удалось получить устройства", e),
                                }
                            }
                        }
                        BackendCommand::TransferDevice(device_id) => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                match api.transfer_playback(&token, &device_id, true).await {
                                    Ok(()) => {
                                        active_device_id = Some(device_id);
                                        tokio::time::sleep(Duration::from_millis(300)).await;
                                        if let Ok(devices) = api.get_devices(&token).await {
                                            emit(BackendEvent::DevicesUpdated(devices));
                                        }
                                        poll_playback_once(&api, &token, &mut active_device_id, &emit).await;
                                    }
                                    Err(e) => emit_err(&emit, "Не удалось переключить устройство", e),
                                }
                            }
                        }
                        BackendCommand::ToggleLikeTrack { track_id, currently_liked } => {
                            if let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await {
                                let res = if currently_liked {
                                    api.remove_saved_track(&token, &track_id).await
                                } else {
                                    api.save_track(&token, &track_id).await
                                };
                                match res {
                                    Ok(()) => emit(BackendEvent::LikeUpdated {
                                        track_id,
                                        liked: !currently_liked,
                                    }),
                                    Err(e) => emit_err(&emit, "Не удалось обновить лайк", e),
                                }
                            }
                        }
                    }
                }
                Some(event)=embedded.next_event(), if embedded_device_id.is_some()=>{
                    let id=embedded_device_id.as_deref().unwrap_or_default();
                    match crate::player::update_local(&mut local,event,id,&settings.device_name){
                        Ok(true) if active_device_id.is_none() || active_device_id==embedded_device_id=>{
                            emit(BackendEvent::PlaybackUpdated(Some(local.clone())));
                        }
                        Err(err)=>emit_err(&emit,"Плеер",err),
                        _=>{}
                    }
                }
                Some(id) = device_rx.recv() => embedded_device_id = id,
                Some(result) = player_rx.recv() => {
                    player_starting = false;
                    match result {
                        // Signed out while the player was starting.
                        Ok(_) if auth.is_none() => {}
                        Ok(Some(started)) => player = Some(started),
                        Ok(None) => emit(BackendEvent::Soloist(soloist::Status::NeedsKey)),
                        Err(err) => emit(BackendEvent::Soloist(soloist::Status::Error(
                            err.to_string(),
                        ))),
                    }
                }
                event = next_player_event(&mut player) => {
                    match (event, &mut player) {
                        (Some(event), Some(current)) => match current.apply(&event) {
                            soloist::Update::Nothing => {}
                            soloist::Update::Playback => {
                                if current.active {
                                    active_device_id = None;
                                    emit(BackendEvent::PlaybackUpdated(Some(current.snapshot())));
                                }
                            }
                            soloist::Update::Login => {
                                if current.active {
                                    active_device_id = None;
                                }
                                emit(BackendEvent::Soloist(if current.logged_in {
                                    soloist::Status::Ready
                                } else {
                                    soloist::Status::NeedsPairing
                                }));
                            }
                            soloist::Update::Error(err) => {
                                emit_err(&emit, "Плеер", anyhow::anyhow!(err));
                            }
                        },
                        _ => {
                            player = None;
                            emit(BackendEvent::Soloist(soloist::Status::Error(
                                "Плеер остановился".into(),
                            )));
                        }
                    }
                }
                Some(login_res) = login_rx.recv() => {
                    match login_res {
                        Ok(stored) => {
                            if soloist::supported() && player.is_none() && !player_starting {
                                player_starting = true;
                                start_soloist(settings.device_name.clone(), None);
                            }
                            local=PlaybackState::default();
                            last_limit = None;
                            emit(BackendEvent::Authenticated(settings.clone()));
                            startup = Startup::Profile;
                            let token = &auth.insert(stored).access_token;
                            if let Some(old) = connecting.take() {
                                old.abort();
                            }
                            connecting =
                                Some(connect_library(token.clone(), settings.device_name.clone()));
                            startup.load(&api, token, &emit).await;
                            poll_interval.reset_immediately();
                        }
                        Err(e) => {
                            emit(BackendEvent::Toast {
                                message: format!("Ошибка входа: {e}"),
                                is_error: true,
                            });
                            emit(BackendEvent::NeedsLogin(settings.clone()));
                        }
                    }
                }
                _ = poll_interval.tick(), if auth.is_some() => {
                    if api.retry_at().is_none()
                        && let Some(token) = ensure_valid_token(&http, &mut auth, &emit).await
                    {
                        startup.load(&api, &token, &emit).await;
                        // Soloist reports its own state, so spare the Web API limit.
                        if startup == Startup::Ready
                            && !player.as_ref().is_some_and(|p| p.active)
                        {
                            poll_playback_once(&api, &token, &mut active_device_id, &emit).await;
                        }
                    }
                }
            }
            if startup == Startup::Unauthorized {
                if let Some(old) = connecting.take() {
                    old.abort();
                }
                embedded.stop().await;
                player = None;
                auth = None;
                active_device_id = None;
                embedded_device_id = None;
                startup = Startup::Ready;
                emit(BackendEvent::LoggedOut);
                emit(BackendEvent::NeedsLogin(settings.clone()));
                emit(BackendEvent::Toast {
                    message: "Spotify отклонил сессию. Войдите снова.".into(),
                    is_error: true,
                });
            }
            if let Some(until) = api.retry_at() {
                if last_limit != Some(until) {
                    emit(BackendEvent::RateLimited(until));
                    last_limit = Some(until);
                }
                poll_interval.reset_at(until.into());
            }
        }
    });

    BackendHandle {
        _runtime: rt,
        cmd_tx,
        event_rx,
    }
}

// Resume only the interrupted read after a 429. Never replay a playback or library command.
#[derive(Debug, PartialEq, Eq)]
enum Startup {
    Unauthorized,
    Profile,
    Playlists,
    Albums,
    Home,
    Devices,
    Ready,
}

impl Startup {
    async fn load(&mut self, api: &SpotifyApi, token: &str, emit: &impl Fn(BackendEvent)) {
        while api.retry_at().is_none() {
            let (result, next, message) = match self {
                Self::Profile => (
                    api.get_me(token).await.map(BackendEvent::ProfileLoaded),
                    Self::Playlists,
                    "Не удалось загрузить профиль Spotify",
                ),
                Self::Playlists => (
                    api.get_playlists(token)
                        .await
                        .map(BackendEvent::PlaylistsLoaded),
                    Self::Albums,
                    "Не удалось загрузить плейлисты",
                ),
                Self::Albums => (
                    api.get_saved_albums(token)
                        .await
                        .map(BackendEvent::AlbumsLoaded),
                    Self::Home,
                    "Не удалось загрузить альбомы",
                ),
                Self::Home => {
                    let result = match api.get_recently_played(token).await {
                        Ok(tracks) => Ok(BackendEvent::ViewUpdated {
                            liked_ids: fetch_liked_set(api, token, &tracks).await,
                            content: ViewContent::Home { tracks },
                        }),
                        Err(e) => Err(e),
                    };
                    (result, Self::Devices, "Не удалось загрузить недавние треки")
                }
                Self::Devices => (
                    api.get_devices(token)
                        .await
                        .map(BackendEvent::DevicesUpdated),
                    Self::Ready,
                    "Не удалось получить устройства",
                ),
                Self::Ready | Self::Unauthorized => return,
            };
            match result {
                Ok(event) => emit(event),
                Err(_) if api.retry_at().is_some() => return,
                Err(err) => {
                    if err
                        .downcast_ref::<reqwest::Error>()
                        .and_then(|e| e.status())
                        == Some(reqwest::StatusCode::UNAUTHORIZED)
                    {
                        *self = Self::Unauthorized;
                        return;
                    }
                    if *self == Self::Home {
                        emit(BackendEvent::ViewUpdated {
                            content: ViewContent::Home { tracks: Vec::new() },
                            liked_ids: HashSet::new(),
                        });
                    }
                    emit_err(emit, message, err);
                }
            }
            *self = next;
        }
    }
}

async fn with_context_fallback(
    result: anyhow::Result<Vec<Track>>,
    player: &EmbeddedPlayer,
    uri: &str,
) -> anyhow::Result<Vec<Track>> {
    if !uri.is_empty()
        && !result.as_ref().is_ok_and(|t| !t.is_empty())
        && let Some(session) = player.session().await
    {
        return library::context_tracks(&session, uri).await;
    }
    result
}

async fn load_library(
    api: &SpotifyApi,
    player: &EmbeddedPlayer,
    token: &str,
    emit: &impl Fn(BackendEvent),
) {
    let session = player.session().await;
    let tracks = if let Some(session) = &session {
        match tokio::time::timeout(Duration::from_secs(18), library::liked(session)).await {
            Ok(Ok(tracks)) => Ok(tracks),
            _ => api.get_liked_tracks(token).await,
        }
    } else {
        api.get_liked_tracks(token).await
    };
    match tracks {
        Ok(tracks) => emit(BackendEvent::ViewUpdated {
            liked_ids: tracks.iter().filter_map(|t| t.id.clone()).collect(),
            content: ViewContent::LikedSongs { tracks },
        }),
        Err(err) => emit(BackendEvent::LibraryError(format!(
            "Не удалось получить любимые треки. {err}"
        ))),
    }
    if api.retry_at().is_some()
        && let Some(session) = session
        && let Ok(lists) = library::playlists(&session).await
        && !lists.is_empty()
    {
        emit(BackendEvent::PlaylistsLoaded(lists));
    }
}

async fn start_embedded_player(
    embedded: &EmbeddedPlayer,
    token: &str,
    device_name: &str,
    emit: &impl Fn(BackendEvent),
) -> Option<String> {
    emit(BackendEvent::EmbeddedPlayerStatus(
        EmbeddedPlayerStatus::Connecting,
    ));
    let started = tokio::time::timeout(
        Duration::from_secs(20),
        embedded.start(token, device_name, !soloist::supported()),
    )
    .await
    .unwrap_or_else(|_| Err(anyhow::anyhow!("Spotify Connect не ответил за 20 секунд")));
    match started {
        Ok(status) => {
            let id = match &status {
                EmbeddedPlayerStatus::Ready { device_id, .. } => Some(device_id.clone()),
                _ => None,
            };
            emit(BackendEvent::EmbeddedPlayerStatus(status));
            id
        }
        Err(e) => {
            emit(BackendEvent::EmbeddedPlayerStatus(
                EmbeddedPlayerStatus::Error(e.to_string()),
            ));
            None
        }
    }
}

async fn ensure_valid_token(
    http: &reqwest::Client,
    auth: &mut Option<StoredAuth>,
    emit: &impl Fn(BackendEvent),
) -> Option<String> {
    let current = auth.as_ref()?.clone();
    if needs_refresh(&current) {
        match refresh_access_token(http, &current).await {
            Ok(updated) => {
                let tok = updated.access_token.clone();
                *auth = Some(updated);
                Some(tok)
            }
            Err(e) => {
                emit(BackendEvent::Toast {
                    message: format!("Не удалось обновить токен: {e}"),
                    is_error: true,
                });
                None
            }
        }
    } else {
        Some(current.access_token)
    }
}

async fn resolve_target_device(
    api: &SpotifyApi,
    token: &str,
    active_device_id: &Option<String>,
    embedded_device_id: &Option<String>,
) -> Option<String> {
    if let Some(id) = active_device_id {
        return Some(id.clone());
    }
    if let Ok(devices) = api.get_devices(token).await {
        if let Some(active) = devices
            .iter()
            .find(|d| d.is_active)
            .and_then(|d| d.id.clone())
        {
            return Some(active);
        }
        if let Some(emb) = embedded_device_id
            && devices
                .iter()
                .any(|d| d.id.as_deref() == Some(emb.as_str()))
        {
            return Some(emb.clone());
        }
        if let Some(first) = devices.into_iter().find_map(|d| d.id) {
            return Some(first);
        }
    }
    embedded_device_id.clone()
}

async fn next_player_event(player: &mut Option<Soloist>) -> Option<serde_json::Value> {
    match player {
        Some(player) => player.next_event().await,
        None => std::future::pending().await,
    }
}

async fn poll_playback_once(
    api: &SpotifyApi,
    token: &str,
    active_device_id: &mut Option<String>,
    emit: &impl Fn(BackendEvent),
) {
    if let Ok(state) = api.get_playback_state(token).await {
        match &state {
            // A paused phone should not take over from this computer.
            Some(st) if st.is_playing || !soloist::supported() => {
                if let Some(id) = st.device.as_ref().and_then(|d| d.id.clone()) {
                    *active_device_id = Some(id);
                }
            }
            None if soloist::supported() => *active_device_id = None,
            _ => {}
        }
        emit(BackendEvent::PlaybackUpdated(state));
    }
}

async fn fetch_liked_set(api: &SpotifyApi, token: &str, tracks: &[Track]) -> HashSet<String> {
    let ids: Vec<String> = tracks.iter().filter_map(|t| t.id.clone()).collect();
    if ids.is_empty() {
        return HashSet::new();
    }
    let flags = api
        .check_saved_tracks(token, &ids)
        .await
        .unwrap_or_default();
    ids.into_iter()
        .zip(flags)
        .filter_map(|(id, liked)| if liked { Some(id) } else { None })
        .collect()
}

fn emit_err(emit: &impl Fn(BackendEvent), prefix: &str, err: anyhow::Error) {
    emit(BackendEvent::Toast {
        message: format!("{prefix}: {err}"),
        is_error: true,
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    async fn mock_spotify(
        responses: Vec<(&'static str, &'static str, &'static str)>,
    ) -> (SpotifyApi, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = SpotifyApi::for_test(format!("http://{}", listener.local_addr().unwrap()));
        let server = tokio::spawn(async move {
            for (path, status, body) in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut lines = BufReader::new(&mut stream).lines();
                let request = lines.next_line().await.unwrap().unwrap();
                assert!(request.starts_with(&format!("GET {path} ")), "{request}");
                while let Some(line) = lines.next_line().await.unwrap() {
                    if line.is_empty() {
                        break;
                    }
                }
                let response = format!(
                    "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).await.unwrap();
            }
        });
        (api, server)
    }

    #[tokio::test]
    async fn startup_resumes_without_replaying_completed_requests_or_commands() {
        let (api, server) = mock_spotify(vec![
            ("/me", "200 OK", r#"{"id":"user"}"#),
            (
                "/me/playlists?limit=50",
                "429 Too Many Requests\r\nRetry-After: 1",
                "",
            ),
            ("/me/playlists?limit=50", "200 OK", r#"{"items":[]}"#),
            ("/me/albums?limit=50", "200 OK", r#"{"items":[]}"#),
            (
                "/me/player/recently-played?limit=40",
                "200 OK",
                r#"{"items":[]}"#,
            ),
            ("/me/player/devices", "200 OK", r#"{"devices":[]}"#),
        ])
        .await;
        let mut startup = Startup::Profile;
        let (tx, rx) = mpsc::channel();
        let emit = |event| tx.send(event).unwrap();
        startup.load(&api, "test", &emit).await;
        assert_eq!(startup, Startup::Playlists);
        assert!(matches!(rx.try_recv(), Ok(BackendEvent::ProfileLoaded(_))));
        let until = api.retry_at().unwrap();
        assert!(until <= Instant::now() + Duration::from_secs(1));
        assert!(api.get_playback_state("test").await.is_err());
        assert!(api.next_track("test", None).await.is_err());
        tokio::time::sleep_until(until.into()).await;
        startup.load(&api, "test", &emit).await;
        assert_eq!(startup, Startup::Ready);
        assert!(matches!(
            rx.try_recv(),
            Ok(BackendEvent::PlaylistsLoaded(_))
        ));
        assert!(matches!(rx.try_recv(), Ok(BackendEvent::AlbumsLoaded(_))));
        assert!(matches!(
            rx.try_recv(),
            Ok(BackendEvent::ViewUpdated { .. })
        ));
        assert!(matches!(rx.try_recv(), Ok(BackendEvent::DevicesUpdated(_))));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn rejected_session_stops_startup() {
        let (api, server) = mock_spotify(vec![("/me", "401 Unauthorized", "")]).await;
        let mut startup = Startup::Profile;
        startup
            .load(&api, "test", &|_| panic!("unexpected event"))
            .await;
        assert_eq!(startup, Startup::Unauthorized);
        assert!(api.retry_at().is_none());
        server.await.unwrap();
    }
}
