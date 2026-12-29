mod draw;
mod glass;
mod motion;
mod player_bar;
mod search;
mod setup;
use crate::library::albums_from_tracks;
use crate::spotify_api::Album;
use draw::{area, button, cover, icon, label, nav};
use egui::{Align2, FontId, Rect, Sense, vec2};
use glass::{Material, surface};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, Vec2};

use crate::backend::{BackendCommand, BackendEvent, BackendHandle, ViewContent};
use crate::config::AppSettings;
use crate::player::EmbeddedPlayerStatus;
use crate::soloist;
use crate::spotify_api::{Device, PlaybackState, Playlist, Track, UserProfile};

const BG_MAIN: Color32 = Color32::from_rgb(10, 16, 23);
const INK: Color32 = Color32::from_rgb(4, 33, 32);
const BG_CARD: Color32 = Color32::from_rgb(26, 37, 49);
const BG_HOVER: Color32 = Color32::from_rgb(40, 56, 68);
const MINT: Color32 = Color32::from_rgb(86, 240, 189);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(244, 249, 251);
const TEXT_MUTED: Color32 = Color32::from_rgb(179, 197, 209);
const ERR_RED: Color32 = Color32::from_rgb(255, 138, 139);
const HEADING_WEIGHT: f32 = 760.;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum NavSection {
    Home,
    Search,
    Liked,
    Albums,
    Playlist(String),
    Album(String),
}

#[derive(Debug, Clone)]
struct Toast {
    message: String,
    is_error: bool,
    until: Instant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AuthScreenState {
    Checking,
    NeedsLogin,
    Authenticating,
    Authenticated,
}

pub struct VolnaApp {
    backend: BackendHandle,
    background: glass::Background,
    transition: motion::Transition,
    auth_state: AuthScreenState,
    settings: AppSettings,
    show_oauth_settings: bool,

    profile: Option<UserProfile>,
    playlists: Vec<Playlist>,
    active_nav: NavSection,
    view_content: Option<Arc<ViewContent>>,
    liked: Option<Arc<Vec<Track>>>,
    recent: Arc<Vec<Track>>,
    albums: Arc<Vec<Album>>,
    saved: Arc<Vec<Album>>,
    library_error: Option<String>,
    detail_error: Option<String>,
    previous: NavSection,
    previous_content: Option<Arc<ViewContent>>,
    search_pending: bool,
    search_at: Option<Instant>,
    search_filter: search::Filter,
    last_search: Option<Arc<ViewContent>>,
    search_focus: bool,
    liked_ids: HashSet<String>,

    search_input: String,
    playback: Option<PlaybackState>,
    last_playback_sync: Instant,
    seek_drag_ms: Option<f64>,
    volume_slider: f32,
    devices: Vec<Device>,
    show_devices_popup: bool,

    embedded_status: EmbeddedPlayerStatus,
    soloist: Option<soloist::Status>,
    show_setup: bool,
    soloist_key: String,
    retry_at: Option<Instant>,
    toast: Option<Toast>,
}

impl VolnaApp {
    pub fn new(cc: &eframe::CreationContext<'_>, backend: BackendHandle) -> Self {
        apply_volna_theme(&cc.egui_ctx);
        backend.send(BackendCommand::Initialize);
        Self {
            backend,
            background: glass::Background::default(),
            transition: motion::Transition::default(),
            auth_state: AuthScreenState::Checking,
            settings: AppSettings::default(),
            show_oauth_settings: false,
            profile: None,
            playlists: Vec::new(),
            active_nav: NavSection::Home,
            view_content: None,
            liked: None,
            recent: Arc::default(),
            albums: Arc::default(),
            saved: Arc::default(),
            library_error: None,
            detail_error: None,
            previous: NavSection::Home,
            previous_content: None,
            search_pending: false,
            search_at: None,
            search_filter: search::Filter::All,
            last_search: None,
            search_focus: false,
            liked_ids: HashSet::new(),
            search_input: String::new(),
            playback: None,
            last_playback_sync: Instant::now(),
            seek_drag_ms: None,
            volume_slider: 80.0,
            devices: Vec::new(),
            show_devices_popup: false,
            embedded_status: EmbeddedPlayerStatus::Disconnected,
            soloist: None,
            show_setup: false,
            soloist_key: String::new(),
            retry_at: None,
            toast: None,
        }
    }

    fn process_events(&mut self) {
        while let Ok(ev) = self.backend.event_rx.try_recv() {
            match ev {
                BackendEvent::NeedsLogin(settings) => {
                    self.settings = settings;
                    self.auth_state = AuthScreenState::NeedsLogin;
                }
                BackendEvent::Authenticating => {
                    self.auth_state = AuthScreenState::Authenticating;
                }
                BackendEvent::Authenticated(settings) => {
                    self.settings = settings;
                    self.auth_state = AuthScreenState::Authenticated;
                    self.active_nav = NavSection::Home;
                    self.toast = None;
                }
                BackendEvent::ProfileLoaded(profile) => self.profile = Some(profile),
                BackendEvent::PlaylistsLoaded(playlists) => self.playlists = playlists,
                BackendEvent::RateLimited(until) => self.retry_at = Some(until),
                BackendEvent::AlbumsLoaded(albums) => self.saved = Arc::new(albums),
                BackendEvent::LibraryError(message) => self.library_error = Some(message),
                BackendEvent::ViewUpdated { content, liked_ids } => {
                    self.liked_ids.extend(liked_ids);
                    match content {
                        ViewContent::Home { tracks } => self.recent = Arc::new(tracks),
                        ViewContent::LikedSongs { tracks } => {
                            self.library_error = None;
                            self.liked_ids = tracks.iter().filter_map(|t| t.id.clone()).collect();
                            self.albums = Arc::new(albums_from_tracks(&tracks));
                            self.liked = Some(Arc::new(tracks));
                        }
                        ViewContent::Search { ref query, .. }
                            if query == self.search_input.trim() =>
                        {
                            self.search_pending = false;
                            self.last_search = Some(Arc::new(content));
                            if self.active_nav == NavSection::Search {
                                self.view_content = self.last_search.clone();
                            }
                        }
                        ViewContent::Album { ref album, .. }
                            if self.active_nav
                                == NavSection::Album(album.id.clone().unwrap_or_default()) =>
                        {
                            self.view_content = Some(Arc::new(content))
                        }
                        ViewContent::Playlist { ref playlist, .. }
                            if self.active_nav == NavSection::Playlist(playlist.id.clone()) =>
                        {
                            self.view_content = Some(Arc::new(content))
                        }
                        _ => {}
                    }
                }
                BackendEvent::PlaybackUpdated(state) => {
                    if let Some(ref st) = state
                        && let Some(ref dev) = st.device
                        && let Some(vol) = dev.volume_percent
                    {
                        self.volume_slider = vol as f32;
                    }
                    self.playback = state;
                    self.last_playback_sync = Instant::now();
                }
                BackendEvent::DevicesUpdated(devices) => {
                    self.devices = devices;
                }
                BackendEvent::EmbeddedPlayerStatus(status) => {
                    self.embedded_status = status;
                }
                BackendEvent::Soloist(status) => {
                    use soloist::Status::*;
                    match status {
                        // Ask once after sign-in and again when pairing is due.
                        NeedsKey if self.soloist != Some(NeedsKey) => self.show_setup = true,
                        NeedsPairing => self.show_setup = true,
                        Ready if self.soloist == Some(NeedsPairing) => {
                            self.show_setup = false;
                            self.toast = Some(Toast {
                                message: "Плеер готов. Включайте музыку!".into(),
                                is_error: false,
                                until: Instant::now() + Duration::from_secs(5),
                            });
                        }
                        _ => {}
                    }
                    self.soloist = Some(status);
                }
                BackendEvent::SoloistSetup => self.show_setup = true,
                BackendEvent::LikeUpdated { track_id, liked } => {
                    self.backend.send(BackendCommand::LoadLikedSongs);
                    if liked {
                        self.liked_ids.insert(track_id);
                    } else {
                        self.liked_ids.remove(&track_id);
                    }
                }
                BackendEvent::Toast { message, is_error } => {
                    if is_error
                        && self.view_content.is_none()
                        && (self.search_pending
                            || matches!(
                                self.active_nav,
                                NavSection::Playlist(_) | NavSection::Album(_)
                            ))
                    {
                        self.search_pending = false;
                        self.detail_error = Some(message.clone());
                    }
                    self.toast = Some(Toast {
                        message,
                        is_error,
                        until: Instant::now() + Duration::from_secs(5),
                    });
                }
                BackendEvent::LoggedOut => {
                    self.transition = motion::Transition::default();
                    self.show_devices_popup = false;
                    self.show_setup = false;
                    self.soloist = None;
                    self.soloist_key.clear();
                    self.retry_at = None;
                    self.profile = None;
                    self.liked = None;
                    self.albums = Arc::default();
                    self.saved = Arc::default();
                    self.recent = Arc::default();
                    self.last_search = None;
                    self.search_input.clear();
                    self.detail_error = None;
                    self.library_error = None;
                    self.previous = NavSection::Home;
                    self.previous_content = None;
                    self.search_pending = false;
                    self.search_at = None;
                    self.search_filter = search::Filter::All;
                    self.playlists.clear();
                    self.view_content = None;
                    self.playback = None;
                    self.devices.clear();
                    self.liked_ids.clear();
                }
            }
        }
        if let Some(ref t) = self.toast
            && Instant::now() > t.until
        {
            self.toast = None;
        }
    }

    fn current_progress_ms(&self) -> u64 {
        let Some(ref st) = self.playback else {
            return 0;
        };
        let base = st.progress_ms.unwrap_or(0);
        let duration = st.item.as_ref().map(|t| t.duration_ms).unwrap_or(u64::MAX);
        if st.is_playing {
            let delta = self.last_playback_sync.elapsed().as_millis() as u64;
            base.saturating_add(delta).min(duration)
        } else {
            base.min(duration)
        }
    }

    fn render_login_screen(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space((ui.available_height() * 0.16).max(32.0));

                    let layer = ui.painter().add(egui::Shape::Noop);
                    let card = egui::Frame::NONE
                        .inner_margin(egui::Margin::same(32))
                        .show(ui, |ui| {
                            ui.set_max_width(440.0);
                            ui.vertical_centered(|ui| {
                                let (title, _) = ui.allocate_exact_size(vec2(150., 44.), Sense::hover());
                                draw::brand(ui, title, 34.);
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("Ваша музыка на этом компьютере")
                                        .size(16.0)
                                        .color(TEXT_PRIMARY),
                                );
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new(
                                        "Войдите через браузер. Для прослушивания в Volna нужен Spotify Premium.",
                                    )
                                    .size(13.0)
                                    .color(TEXT_MUTED),
                                );
                                ui.add_space(24.0);

                                match self.auth_state {
                                    AuthScreenState::Checking => {
                                        ui.spinner();
                                        ui.add_space(8.0);
                                        ui.label(RichText::new("Проверка сохранённой сессии...").color(TEXT_MUTED));
                                    }
                                    AuthScreenState::Authenticating => {
                                        ui.spinner();
                                        ui.add_space(10.0);
                                        ui.label(
                                            RichText::new("Завершите вход в открывшемся окне браузера...")
                                                .color(TEXT_PRIMARY),
                                        );
                                        ui.add_space(8.0);
                                        if ui.button("Вернуться к настройкам").clicked() {
                                            self.auth_state = AuthScreenState::NeedsLogin;
                                        }
                                    }
                                    AuthScreenState::NeedsLogin => {
                                        let btn = egui::Button::new(
                                            RichText::new("Войти через Spotify в браузере")
                                                .size(15.0)
                                                .variation("wght", 640.)
                                                .color(INK),
                                        )
                                        .fill(MINT)
                                        .corner_radius(CornerRadius::same(22))
                                        .min_size(Vec2::new(280.0, 44.0));

                                        if ui.add(btn).clicked() {
                                            self.backend.send(BackendCommand::LoginWithBrowser(
                                                self.settings.clone(),
                                            ));
                                        }
                                    }
                                    AuthScreenState::Authenticated => {}
                                }

                                ui.add_space(18.0);
                                if ui
                                    .link(
                                        RichText::new(if self.show_oauth_settings {
                                            "Скрыть настройки"
                                        } else {
                                            "Настройки входа и устройства"
                                        })
                                        .size(12.0)
                                        .color(TEXT_MUTED),
                                    )
                                    .clicked()
                                {
                                    self.show_oauth_settings = !self.show_oauth_settings;
                                }

                                if self.show_oauth_settings {
                                    ui.add_space(12.0);
                                    ui.separator();
                                    ui.add_space(8.0);
                                    egui::Grid::new("oauth_settings_grid")
                                        .num_columns(2)
                                        .spacing([10.0, 8.0])
                                        .show(ui, |ui| {
                                            ui.label(RichText::new("Client ID").color(TEXT_MUTED));
                                            ui.add(
                                                egui::TextEdit::singleline(&mut self.settings.client_id)
                                                    .desired_width(260.0),
                                            );
                                            ui.end_row();

                                            ui.label(RichText::new("Redirect URI").color(TEXT_MUTED));
                                            ui.add(
                                                egui::TextEdit::singleline(&mut self.settings.redirect_uri)
                                                    .desired_width(260.0),
                                            );
                                            ui.end_row();

                                            ui.label(RichText::new("Устройство").color(TEXT_MUTED));
                                            ui.add(
                                                egui::TextEdit::singleline(&mut self.settings.device_name)
                                                    .desired_width(260.0),
                                            );
                                            ui.end_row();
                                        });
                                    ui.add_space(6.0);
                                    if ui.small_button("Сохранить настройки").clicked() {
                                        self.backend.send(BackendCommand::SaveSettings(
                                            self.settings.clone(),
                                        ));
                                    }
                                }
                            });
                        });

                    ui.painter().set(layer, surface(ui, card.response.rect, Material::Login));
                    if let Some(ref toast) = self.toast {
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new(&toast.message)
                                .color(if toast.is_error { ERR_RED } else { MINT }),
                        );
                    }
                });
            });
    }
}
impl eframe::App for VolnaApp {
    fn on_exit(&mut self) {
        soloist::stop();
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.process_events();
        let artwork = self
            .playback
            .as_ref()
            .and_then(|p| p.item.as_ref())
            .and_then(Track::cover_url)
            .or_else(|| match self.view_content.as_deref() {
                Some(ViewContent::Album { album, .. }) => {
                    album.images.first().map(|i| i.url.as_str())
                }
                _ => None,
            });
        self.background.show(ui, frame, artwork);
        if ui
            .ctx()
            .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K))
        {
            self.navigate(NavSection::Search);
            self.search_focus = true;
        }
        if self.playback.as_ref().is_some_and(|p| p.is_playing) {
            ui.ctx().request_repaint_after(Duration::from_millis(200));
        }

        if self.auth_state != AuthScreenState::Authenticated {
            self.render_login_screen(ui);
        } else {
            self.render_player_bar(ui);
            self.render_sidebar(ui);
            self.render_main_content(ui);
            self.render_setup(ui);
        }
    }
}

fn format_duration(ms: u64) -> String {
    let secs = ms / 1000;
    let mins = secs / 60;
    let rem = secs % 60;
    format!("{mins:02}:{rem:02}")
}

fn apply_volna_theme(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, data) in [
        (
            "Inter",
            include_bytes!("../assets/fonts/Inter.ttf").as_slice(),
        ),
        (
            "Manrope",
            include_bytes!("../assets/fonts/Manrope.ttf").as_slice(),
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), Arc::new(egui::FontData::from_static(data)));
    }
    let body = fonts
        .families
        .get_mut(&egui::FontFamily::Proportional)
        .unwrap();
    body.insert(0, "Inter".into());
    let mut headings = body.clone();
    headings.insert(0, "Manrope".into());
    fonts
        .families
        .insert(egui::FontFamily::Name("Heading".into()), headings);
    ctx.set_fonts(fonts);
    let mut visuals = egui::Visuals::dark();
    visuals.widgets.noninteractive.fg_stroke.color = TEXT_PRIMARY;
    visuals.widgets.inactive.fg_stroke.color = TEXT_PRIMARY;
    visuals.hyperlink_color = MINT;
    visuals.weak_text_color = Some(TEXT_MUTED);
    visuals.panel_fill = BG_MAIN;
    visuals.window_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.inactive.bg_fill = BG_CARD;
    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.active.bg_fill = MINT;
    visuals.selection.bg_fill = Color32::from_rgb(21, 86, 80);
    ctx.set_visuals(visuals);
}

impl VolnaApp {
    fn navigate(&mut self, nav: NavSection) {
        self.detail_error = None;
        self.view_content = if nav == NavSection::Search {
            self.last_search.clone()
        } else {
            None
        };
        self.active_nav = nav;
    }
    fn open_album(&mut self, album: &Album) {
        if let Some(id) = &album.id {
            if !matches!(self.active_nav, NavSection::Album(_)) {
                self.previous = self.active_nav.clone();
                self.previous_content = self.view_content.clone();
            }
            self.navigate(NavSection::Album(id.clone()));
            self.backend
                .send(BackendCommand::SelectAlbum(album.clone()));
        }
    }
    fn open_playlist(&mut self, list: &Playlist) {
        self.navigate(NavSection::Playlist(list.id.clone()));
        self.backend
            .send(BackendCommand::SelectPlaylist(list.clone()));
    }

    fn render_sidebar(&mut self, ui: &mut egui::Ui) {
        // Paint on the parent so the side panel does not cut off the shadow.
        let backdrop = ui.painter().clone();
        egui::Panel::left("sidebar")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(236.)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                left: 24,
                right: 12,
                top: 26,
                bottom: 14,
            }))
            .show(ui, |ui| {
                backdrop.add(surface(
                    ui,
                    ui.max_rect().expand2(vec2(12., 14.)),
                    Material::Sidebar,
                ));
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 40.), Sense::hover());
                let compact = ui.available_height() < 460.;
                draw::brand(ui, r.shrink2(vec2(5., 0.)), 25.);
                ui.add_space(if compact { 6. } else { 24. });
                let indicator = ui.painter().add(egui::Shape::Noop);
                if draw::sidebar_link(
                    ui,
                    Some(indicator),
                    "home",
                    "Главная",
                    self.active_nav == NavSection::Home,
                    None,
                ) {
                    self.navigate(NavSection::Home);
                    if self.retry_at.is_none_or(|t| t <= Instant::now()) {
                        self.backend.send(BackendCommand::LoadHome);
                    }
                }
                if draw::sidebar_link(
                    ui,
                    Some(indicator),
                    "search",
                    "Поиск",
                    self.active_nav == NavSection::Search,
                    None,
                ) {
                    self.navigate(NavSection::Search);
                    self.search_focus = true;
                }
                ui.add_space(if compact { 8. } else { 22. });
                section(ui, "МЕДИАТЕКА");
                if draw::sidebar_link(
                    ui,
                    Some(indicator),
                    "heart",
                    "Любимые",
                    self.active_nav == NavSection::Liked,
                    self.liked.as_ref().map(|t| t.len()),
                ) {
                    self.navigate(NavSection::Liked);
                }
                if draw::sidebar_link(
                    ui,
                    Some(indicator),
                    "disc",
                    "Альбомы",
                    self.active_nav == NavSection::Albums,
                    if self.saved.is_empty() {
                        self.liked.as_ref().map(|_| self.albums.len())
                    } else {
                        None
                    },
                ) {
                    self.navigate(NavSection::Albums);
                }
                ui.add_space(if compact { 8. } else { 20. });
                let shortcuts = self.playlists.is_empty()
                    && !compact
                    && self.retry_at.is_some_and(|at| at > Instant::now())
                    && self.liked.as_ref().is_some_and(|tracks| !tracks.is_empty());
                section(
                    ui,
                    if shortcuts {
                        "ИСПОЛНИТЕЛИ"
                    } else {
                        "ПЛЕЙЛИСТЫ"
                    },
                );
                let h = (ui.available_height() - 70.).max(20.);
                egui::ScrollArea::vertical()
                    .id_salt("lists")
                    .min_scrolled_height(20.)
                    .max_height(h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if shortcuts {
                            self.artist_shortcuts(
                                ui,
                                (h / (37. + ui.spacing().item_spacing.y)).floor().max(1.) as usize,
                            );
                        } else if self.playlists.is_empty() {
                            ui.label(
                                RichText::new(
                                    if self.retry_at.is_some_and(|t| t > Instant::now()) {
                                        "Список обновится позже"
                                    } else {
                                        "Нет плейлистов"
                                    },
                                )
                                .size(12.)
                                .color(TEXT_MUTED),
                            );
                        }
                        for i in 0..self.playlists.len() {
                            let pl = &self.playlists[i];
                            if nav(
                                ui,
                                "disc",
                                &pl.name,
                                self.active_nav == NavSection::Playlist(pl.id.clone()),
                                None,
                            ) {
                                self.open_playlist(&pl.clone());
                            }
                        }
                    });
                ui.painter().hline(
                    ui.max_rect().x_range(),
                    ui.cursor().top(),
                    Stroke::new(1., Color32::from_white_alpha(34)),
                );
                ui.add_space(10.);
                self.account_row(ui);
            });
    }

    fn artist_shortcuts(&mut self, ui: &mut egui::Ui, limit: usize) {
        let Some(tracks) = self.liked.clone() else {
            return;
        };
        let mut seen = HashSet::new();
        for (i, artist) in tracks
            .iter()
            .filter_map(|t| t.artists.first())
            .map(|a| a.name.as_str())
            .filter(|name| !name.is_empty() && seen.insert(*name))
            .take(limit.min(8))
            .enumerate()
        {
            let (r, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 37.), Sense::click());
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            draw::focus(ui, &response, artist);
            if response.hovered() {
                ui.painter()
                    .rect_filled(r, 12, Color32::from_white_alpha(18));
            }
            let tint = [
                MINT,
                Color32::from_rgb(183, 176, 255),
                Color32::from_rgb(255, 191, 148),
                Color32::from_rgb(127, 211, 255),
            ][i % 4];
            draw::monogram(ui, r.left_center() + vec2(21., 0.), 14., artist, tint);
            label(
                ui,
                area(r, 45., 0., r.width() - 48., 37.),
                artist,
                13.,
                TEXT_PRIMARY,
            );
            if response
                .on_hover_text(format!("Найти в медиатеке · {artist}"))
                .clicked()
            {
                self.search_input = artist.to_owned();
                self.last_search = None;
                self.search_pending = false;
                self.search_at = None;
                self.search_filter = search::Filter::Tracks;
                self.navigate(NavSection::Search);
            }
        }
    }

    fn account_row(&mut self, ui: &mut egui::Ui) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.), Sense::hover());
        let profile = self
            .profile
            .as_ref()
            .map(|p| p.label())
            .unwrap_or("Spotify");
        let (status, color) = match (&self.soloist, &self.embedded_status) {
            (Some(status), _) => setup::summary(status),
            (None, status) => match status {
                EmbeddedPlayerStatus::Ready { .. } => ("Плеер подключён", MINT),
                EmbeddedPlayerStatus::Connecting => ("Подключение…", TEXT_MUTED),
                EmbeddedPlayerStatus::Disconnected => ("Плеер выключен", TEXT_MUTED),
                EmbeddedPlayerStatus::Error(_) => ("Подключить снова", ERR_RED),
            },
        };
        let c = r.left_center() + vec2(21., 0.);
        draw::monogram(ui, c, 18., profile, MINT);
        ui.painter().circle_filled(c + vec2(13., 12.), 6., BG_MAIN);
        ui.painter().circle_filled(c + vec2(13., 12.), 4., color);
        let name = area(r, 49., 2., r.width() - 84., 22.);
        label(ui, name, profile, 14., TEXT_PRIMARY);
        if let Some(product) = self.profile.as_ref().and_then(|p| p.product.as_ref()) {
            ui.interact(name, ui.scope_id().with("account"), Sense::hover())
                .on_hover_text(product);
        }
        let line = area(r, 49., 24., r.width() - 80., 19.);
        label(
            ui,
            line,
            status,
            11.5,
            if color == ERR_RED { color } else { TEXT_MUTED },
        );
        if self.soloist.is_some() {
            if ui
                .interact(line, ui.scope_id().with("setup"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Настройка плеера")
                .clicked()
            {
                self.show_setup = true;
            }
        } else if let EmbeddedPlayerStatus::Error(err) = &self.embedded_status
            && ui
                .interact(line, ui.scope_id().with("retry"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(err)
                .clicked()
        {
            self.backend.send(BackendCommand::RestartEmbeddedPlayer);
        }
        if button(
            ui,
            area(r, r.width() - 32., 7., 32., 32.),
            "sign-out",
            "exit",
            "Выйти из аккаунта",
            TEXT_MUTED,
        ) {
            self.backend.send(BackendCommand::Logout);
        }
    }

    fn render_main_content(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(24, 21)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if matches!(self.active_nav, NavSection::Album(_)) {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(34.), Sense::hover());
                        if button(ui, r, "back", "back", "Назад", TEXT_PRIMARY) {
                            self.navigate(self.previous.clone());
                            self.view_content = self.previous_content.take();
                        }
                    }
                    self.search_field(ui);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(at) = self.retry_at.filter(|at| *at > Instant::now()) {
                            let sec = at.saturating_duration_since(Instant::now()).as_secs() + 1;
                            let (r, response) = ui.allocate_exact_size(vec2(154.,30.),Sense::hover());
                            ui.painter().rect_filled(r,15,Color32::from_black_alpha(54));
                            icon(ui,r.left_center()+vec2(18.,0.),"clock",TEXT_MUTED);
                            label(ui,area(r,34.,0.,117.,30.),"Запросы на паузе",12.5,TEXT_PRIMARY);
                            response.on_hover_text(format!("Spotify ограничил запросы. Новая попытка синхронизации через {sec} с. Плейлисты могут быть временно недоступны."));
                            ui.ctx().request_repaint_after(
                                at.saturating_duration_since(Instant::now()),
                            );
                        }
                    });
                });
                ui.add_space(20.);
                if let Some(t) = &self.toast {
                    ui.label(RichText::new(&t.message).color(if t.is_error {
                        ERR_RED
                    } else {
                        MINT
                    }));
                    ui.ctx()
                        .request_repaint_after(t.until.saturating_duration_since(Instant::now()));
                }
                self.auto_search(ui.ctx());
                let nav = self.active_nav.clone();
                let transition = self.transition.begin(ui, &nav, self.search_filter);
                egui::ScrollArea::vertical()
                    .id_salt(("content", &nav))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let liked = self.liked.clone();
                        let albums = self.albums.clone();
                        let saved = self.saved.clone();
                        let recent = self.recent.clone();
                        match nav {
                            NavSection::Home => {
                                let featured = if !saved.is_empty() { &saved } else { &albums };
                                if !featured.is_empty() {
                                    if heading(
                                        ui,
                                        if saved.is_empty() {
                                            "Альбомы из любимых"
                                        } else {
                                            "Мои альбомы"
                                        },
                                        true,
                                    ) {
                                        self.navigate(NavSection::Albums);
                                    }
                                    self.grid(ui, featured, true);
                                    ui.add_space(16.);
                                }
                                if !recent.is_empty() {
                                    heading(ui, "Недавно слушали", false);
                                    self.rows(ui, &recent, None);
                                } else if let Some(tracks) = liked {
                                    if heading(ui, "Любимые треки", true) {
                                        self.navigate(NavSection::Liked);
                                    }
                                    self.rows(ui, &tracks, None);
                                } else {
                                    self.loading(ui);
                                }
                            }
                            NavSection::Liked => {
                                heading(ui, "Любимые треки", false);
                                if let Some(tracks) = liked {
                                    if !tracks.is_empty() && play_button(ui) {
                                        self.play(&tracks, 0, None);
                                    }
                                    self.rows(ui, &tracks, None);
                                } else {
                                    self.loading(ui);
                                }
                            }
                            NavSection::Albums => {
                                if !saved.is_empty() {
                                    heading(ui, "Сохранённые альбомы", false);
                                    self.grid(ui, &saved, false);
                                    ui.add_space(12.);
                                }
                                heading(ui, "Альбомы из любимых", false);
                                if liked.is_none() {
                                    self.loading(ui);
                                } else {
                                    self.grid(ui, &albums, false);
                                }
                            }
                            _ => match self.view_content.clone().as_deref() {
                                Some(ViewContent::Album { album, tracks }) => {
                                    let artist = album_artists(album);
                                    let sub = album
                                        .release_date
                                        .as_ref()
                                        .map(|d| {
                                            format!(
                                                "{artist}  ·  {}",
                                                d.split('-').next().unwrap_or(d)
                                            )
                                        })
                                        .unwrap_or(artist);
                                    self.detail(
                                        ui,
                                        &album.name,
                                        &sub,
                                        album.images.first().map(|i| i.url.as_str()),
                                        album.uri.as_deref(),
                                        tracks,
                                    );
                                }
                                Some(ViewContent::Playlist { playlist, tracks }) => {
                                    let owner = playlist
                                        .owner
                                        .as_ref()
                                        .and_then(|o| o.display_name.as_deref());
                                    let sub = format!(
                                        "{}Треков — {}",
                                        owner.map(|o| format!("{o}   ·   ")).unwrap_or_default(),
                                        playlist.track_count().max(tracks.len() as u32)
                                    );
                                    self.detail(
                                        ui,
                                        &playlist.name,
                                        &sub,
                                        playlist.cover_url(),
                                        Some(&playlist.uri),
                                        tracks,
                                    );
                                    if let Some(text) = &playlist.description {
                                        ui.label(RichText::new(text).color(TEXT_MUTED));
                                    }
                                }
                                Some(ViewContent::Search { query, results }) => {
                                    if results.albums.is_empty()
                                        && results.tracks.is_empty()
                                        && results.playlists.is_empty()
                                    {
                                        ui.label(format!("По запросу «{query}» ничего не найдено"));
                                    } else {
                                        ui.label(
                                            RichText::new("Результаты из Spotify")
                                                .size(13.)
                                                .color(TEXT_MUTED),
                                        );
                                        ui.add_space(12.);
                                    }
                                    self.search_results(
                                        ui,
                                        &results.tracks,
                                        &results.albums,
                                        &results.playlists,
                                    );
                                }
                                _ => {
                                    if let Some(error) = &self.detail_error {
                                        ui.label(error);
                                    } else if nav == NavSection::Search && self.search_pending {
                                        searching(ui);
                                    } else if nav == NavSection::Search {
                                        self.library_search(ui);
                                    } else {
                                        ui.spinner();
                                    }
                                }
                            },
                        }
                    });
                self.transition.finish(ui,transition);
            });
    }
    fn library_search(&mut self, ui: &mut egui::Ui) {
        let Some(liked) = self.liked.clone() else {
            self.loading(ui);
            return;
        };
        let query = self.search_input.trim().to_lowercase();
        if query.is_empty() {
            self.search_results(ui, &liked, &self.albums.clone(), &[]);
            return;
        }
        let matches = matching_tracks(&liked, &query);
        if matches.is_empty() {
            searching(ui);
            return;
        }
        ui.label(
            RichText::new("Поиск по медиатеке  ·  Enter для поиска во всём Spotify")
                .size(13.)
                .color(TEXT_MUTED),
        );
        ui.add_space(12.);
        self.search_results(ui, &matches, &albums_from_tracks(&matches), &[]);
    }

    fn loading(&self, ui: &mut egui::Ui) {
        if let Some(err) = &self.library_error {
            ui.label(err);
            if ui.button("Повторить").clicked() {
                self.backend.send(BackendCommand::LoadLikedSongs);
            }
        } else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Загружаем медиатеку…");
            });
        }
    }
    fn detail(
        &mut self,
        ui: &mut egui::Ui,
        title: &str,
        sub: &str,
        url: Option<&str>,
        uri: Option<&str>,
        tracks: &[Track],
    ) {
        let compact = ui.clip_rect().height() < 390.;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(
                Vec2::splat(if compact { 122. } else { 138. }),
                Sense::hover(),
            );
            cover(ui, r, url);
            ui.add_space(12.);
            ui.vertical(|ui| {
                ui.add_space(10.);
                ui.add(
                    egui::Label::new(
                        RichText::new(title)
                            .font(FontId::new(27., egui::FontFamily::Name("Heading".into())))
                            .variation("wght", HEADING_WEIGHT)
                            .extra_letter_spacing(-0.45)
                            .color(TEXT_PRIMARY),
                    )
                    .truncate(),
                )
                .on_hover_text(title);
                ui.add(egui::Label::new(RichText::new(sub).size(14.).color(TEXT_MUTED)).truncate());
                ui.add_space(10.);
                if let Some(uri) = uri
                    && play_button(ui)
                {
                    self.backend.send(BackendCommand::PlayContext {
                        context_uri: uri.into(),
                    });
                }
            });
        });
        ui.add_space(if compact { 10. } else { 20. });
        self.rows(ui, tracks, uri);
    }
    fn grid(&mut self, ui: &mut egui::Ui, albums: &[Album], single: bool) {
        if albums.is_empty() {
            ui.label("Здесь появятся альбомы из ваших треков.");
            return;
        }
        let width = ui.available_width() - 4.;
        let cols = grid_columns(width);
        let size = ((width - 16. * (cols - 1) as f32) / cols as f32).floor();
        for row in albums
            .chunks(cols)
            .take(if single { 1 } else { usize::MAX })
        {
            let (r, _) = ui.allocate_exact_size(vec2(width, size + 61.), Sense::hover());
            if !ui.is_rect_visible(r) {
                continue;
            }
            for (i, album) in row.iter().enumerate() {
                let card = area(r, i as f32 * (size + 16.), 0., size, size + 47.);
                let resp = ui
                    .interact(card, ui.next_auto_id().with((i, &album.id)), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                draw::focus(ui, &resp, &album.name);
                let lift = ui
                    .ctx()
                    .animate_bool_with_time(resp.id, resp.hovered(), 0.14);
                let art = area(card, 0., -3. * lift, size, size);
                cover(ui, art, album.images.first().map(|img| img.url.as_str()));
                label(
                    ui,
                    area(card, 0., size + 7., size, 20.),
                    &album.name,
                    15.,
                    if resp.hovered() { MINT } else { TEXT_PRIMARY },
                );
                label(
                    ui,
                    area(card, 0., size + 27., size, 18.),
                    &album_artists(album),
                    13.,
                    TEXT_MUTED,
                );
                if resp.on_hover_text(&album.name).clicked() {
                    self.open_album(album);
                }
            }
        }
    }

    fn rows(&mut self, ui: &mut egui::Ui, tracks: &[Track], context: Option<&str>) {
        if tracks.is_empty() {
            ui.label("Здесь пока нет треков.");
            return;
        }
        let width = ui.available_width() - 4.;
        let show_album = width > 485. && !matches!(self.active_nav, NavSection::Album(_));
        let split = if show_album {
            width * 0.55
        } else {
            width - 100.
        };
        let (head, _) = ui.allocate_exact_size(vec2(width, 28.), Sense::hover());
        label(ui, area(head, 14., 0., 25., 28.), "#", 12., TEXT_MUTED);
        label(
            ui,
            area(head, 44., 0., 134., 28.),
            "Название",
            12.,
            TEXT_MUTED,
        );
        if show_album {
            label(
                ui,
                area(head, split, 0., 100., 28.),
                "Альбом",
                12.,
                TEXT_MUTED,
            );
        }
        icon(ui, head.right_center() - vec2(34., 0.), "clock", TEXT_MUTED);
        ui.painter().line_segment(
            [head.left_bottom(), head.right_bottom()],
            Stroke::new(1., BG_HOVER),
        );
        for (i, t) in tracks.iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(vec2(width, 53.), Sense::hover());
            if !ui.is_rect_visible(r) {
                continue;
            }
            let current = self
                .playback
                .as_ref()
                .and_then(|p| p.item.as_ref())
                .is_some_and(|track| track.uri == t.uri);
            let hover = ui.rect_contains_pointer(r);
            if current || hover {
                ui.painter().rect_filled(
                    r,
                    14,
                    if current {
                        MINT.gamma_multiply(0.13)
                    } else {
                        Color32::from_white_alpha(22)
                    },
                );
            }
            let hit = ui
                .interact(
                    area(r, 0., 0., split - 4., 53.),
                    ui.next_auto_id().with("play"),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            draw::focus(ui, &hit, &t.name);
            if hover || current {
                icon(
                    ui,
                    r.left_center() + vec2(19., 0.),
                    if current && !hover { "wave" } else { "play" },
                    MINT,
                );
            } else {
                ui.painter().text(
                    r.left_center() + vec2(19., 0.),
                    Align2::CENTER_CENTER,
                    (i + 1).to_string(),
                    FontId::proportional(12.),
                    TEXT_MUTED,
                );
            }
            cover(ui, area(r, 44., 6., 41., 41.), t.cover_url());
            label(
                ui,
                area(r, 98., 6., split - 110., 22.),
                &t.name,
                15.,
                if current { MINT } else { TEXT_PRIMARY },
            );
            label(
                ui,
                area(r, 98., 28., split - 110., 18.),
                &t.artists_line(),
                13.,
                TEXT_MUTED,
            );
            if hit.on_hover_text(&t.name).clicked() {
                self.play(tracks, i, context);
            }
            if show_album && let Some(album) = &t.album {
                let col = area(r, split, 0., width - split - 105., 53.);
                let resp = ui
                    .interact(col, ui.next_auto_id().with("release"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                label(
                    ui,
                    col,
                    t.album_name(),
                    13.,
                    if resp.hovered() { MINT } else { TEXT_MUTED },
                );
                if resp.on_hover_text(t.album_name()).clicked() {
                    self.open_album(album);
                }
            }
            if let Some(id) = &t.id {
                let liked = self.liked_ids.contains(id);
                let heart = area(r, width - 98., 11., 30., 30.);
                if ui
                    .interact(heart, ui.next_auto_id().with("like"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(if liked {
                        "Убрать из любимых"
                    } else {
                        "Добавить в любимые"
                    })
                    .clicked()
                {
                    self.backend.send(BackendCommand::ToggleLikeTrack {
                        track_id: id.clone(),
                        currently_liked: liked,
                    });
                }
                icon(
                    ui,
                    heart.center(),
                    if liked { "liked" } else { "heart" },
                    if liked { MINT } else { TEXT_MUTED },
                );
            }
            label(
                ui,
                area(r, width - 54., 0., 53., 53.),
                &format_duration(t.duration_ms),
                13.,
                TEXT_MUTED,
            );
        }
    }

    fn play(&self, tracks: &[Track], index: usize, context: Option<&str>) {
        self.backend.send(BackendCommand::PlayTrackInContext {
            context_uri: context.map(str::to_string),
            tracks: tracks.iter().map(|t| t.uri.clone()).collect(),
            index,
        });
    }
}
fn grid_columns(width: f32) -> usize {
    ((width + 16.) / 158.).floor().clamp(2., 9.) as usize
}

fn matching_tracks(tracks: &[Track], query: &str) -> Vec<Track> {
    tracks
        .iter()
        .filter(|t| {
            [t.name.as_str(), &t.artists_line(), t.album_name()]
                .iter()
                .any(|text| text.to_lowercase().contains(query))
        })
        .cloned()
        .collect()
}

fn searching(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(RichText::new("Ищем в Spotify…").color(TEXT_MUTED));
    });
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.horizontal(|ui| {
        ui.add_space(6.);
        ui.label(
            RichText::new(title)
                .size(11.)
                .variation("wght", 640.)
                .extra_letter_spacing(1.25)
                .color(TEXT_MUTED),
        );
    });
    ui.add_space(5.);
}
fn album_artists(a: &Album) -> String {
    a.artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}
fn heading(ui: &mut egui::Ui, title: &str, link: bool) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - 4., 35.), Sense::hover());
    label(
        ui,
        area(r, 0., 0., r.width() - 80., 35.),
        title,
        24.,
        TEXT_PRIMARY,
    );
    let mut clicked = false;
    if link {
        let more = area(r, r.width() - 70., 3., 70., 29.);
        let resp = ui
            .interact(more, ui.next_auto_id().with("all"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        draw::focus(ui, &resp, &format!("Показать все · {title}"));
        ui.painter().rect_filled(
            more,
            15,
            Color32::from_white_alpha(if resp.hovered() { 30 } else { 14 }),
        );
        label(
            ui,
            area(more, 14., 0., 36., 29.),
            "Все",
            13.,
            if resp.hovered() { MINT } else { TEXT_MUTED },
        );
        icon(
            ui,
            more.right_center() - vec2(17., 0.),
            "arrow",
            if resp.hovered() { MINT } else { TEXT_MUTED },
        );
        clicked = resp.clicked();
    }
    ui.add_space(6.);
    clicked
}
fn play_button(ui: &mut egui::Ui) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(122., 36.), Sense::click());
    draw::focus(ui, &response, "Слушать");
    draw::mint_button(ui, rect, response.hovered());
    icon(ui, rect.left_center() + vec2(25., 0.), "play", INK);
    label(ui, area(rect, 44., 0., 75., 36.), "Слушать", 14., INK);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
fn nav_item_list(ui: &mut egui::Ui, title: &str) -> bool {
    nav(ui, "disc", title, false, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_duration_mm_ss() {
        assert_eq!(format_duration(0), "00:00");
        assert_eq!(format_duration(65_000), "01:05");
        assert_eq!(format_duration(215_999), "03:35");
    }

    #[test]
    fn search_matches_title_artist_and_album() {
        let tracks: Vec<Track> = serde_json::from_str(
            r#"[{"name":"Искры","artists":[{"name":"Север"}],"album":{"name":"Полночь"}}]"#,
        )
        .unwrap();
        for query in ["искры", "сев", "полночь"] {
            assert_eq!(matching_tracks(&tracks, query).len(), 1);
        }
        assert!(matching_tracks(&tracks, "юг").is_empty());
        assert!(search::has_match(&tracks, " Искры "));
        assert!(!search::has_match(&tracks, "юг"));
    }
    #[test]
    fn album_columns_fit_window() {
        assert_eq!(grid_columns(542.), 3);
        assert_eq!(grid_columns(842.), 5);
    }
}
