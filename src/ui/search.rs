use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(super) enum Filter {
    #[default]
    All,
    Tracks,
    Albums,
    Playlists,
}

/// Keeps each keystroke from using up Spotify's request limit.
const SEARCH_DELAY: Duration = Duration::from_millis(400);

pub(super) fn has_match(liked: &[Track], input: &str) -> bool {
    !matching_tracks(liked, &input.trim().to_lowercase()).is_empty()
}

impl VolnaApp {
    pub(super) fn search_field(&mut self, ui: &mut egui::Ui) {
        let width = (ui.available_width() - 166.).clamp(245., 430.);
        let layer = ui.painter().add(egui::Shape::Noop);
        let mut submit = false;
        let mut focused = false;
        let field = egui::Frame::NONE
            .inner_margin(egui::Margin {
                left: 15,
                right: 7,
                top: 6,
                bottom: 6,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                let (r, _) = ui.allocate_exact_size(vec2(19., 30.), Sense::hover());
                icon(ui, r.center(), "search", TEXT_MUTED);
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.search_input)
                        .id_salt("volna-search")
                        .frame(egui::Frame::NONE)
                        .desired_width(width - 113.)
                        .font(FontId::proportional(14.))
                        .hint_text(RichText::new("Найти трек или альбом").color(TEXT_MUTED))
                        .text_color(TEXT_PRIMARY),
                );
                if self.search_focus {
                    edit.request_focus();
                    self.search_focus = false;
                }
                let (end, _) = ui.allocate_exact_size(vec2(60., 30.), Sense::hover());
                let mut clear = false;
                if self.search_input.is_empty() {
                    let shortcut = if cfg!(target_os = "macos") {
                        "⌘ K"
                    } else {
                        "Ctrl K"
                    };
                    let key = end.shrink2(vec2(6., 3.));
                    let action = ui
                        .interact(key, ui.scope_id().with("shortcut"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if action.clicked() {
                        edit.request_focus();
                    }
                    draw::focus(ui, &action, "Перейти к поиску");
                    ui.painter().rect_filled(
                        key,
                        7,
                        Color32::from_white_alpha(if action.hovered() { 35 } else { 15 }),
                    );
                    ui.painter().rect_stroke(
                        key,
                        7,
                        Stroke::new(1., Color32::from_white_alpha(43)),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        key.center(),
                        Align2::CENTER_CENTER,
                        shortcut,
                        FontId::proportional(12.),
                        TEXT_PRIMARY,
                    );
                } else {
                    clear = button(
                        ui,
                        area(end, 0., 2., 26., 26.),
                        "clear",
                        "close",
                        "Очистить поиск",
                        TEXT_MUTED,
                    );
                    submit = button(
                        ui,
                        area(end, 30., 0., 30., 30.),
                        "submit",
                        "arrow",
                        "Искать в Spotify",
                        MINT,
                    ) || (edit.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                }
                if clear {
                    self.search_input.clear();
                    edit.request_focus();
                }
                if clear || edit.changed() || submit {
                    self.last_search = None;
                    self.search_pending = false;
                    self.search_filter = Filter::All;
                    self.navigate(NavSection::Search);
                    self.search_at = (!self.search_input.trim().is_empty())
                        .then(|| Instant::now() + SEARCH_DELAY);
                    if submit {
                        self.search_spotify();
                    }
                }
                focused = edit.has_focus();
            });
        let rect = field.response.rect;
        ui.painter().set(layer, surface(ui, rect, Material::Search));
        if focused {
            ui.painter()
                .rect_stroke(rect, 21, Stroke::new(1.25, MINT), egui::StrokeKind::Inside);
        }
    }

    fn search_spotify(&mut self) {
        self.search_at = None;
        let query = self.search_input.trim();
        self.search_pending = !query.is_empty();
        if self.search_pending {
            self.backend.send(BackendCommand::Search(query.to_owned()));
        }
    }

    /// Searches all of Spotify once typing pauses, if the library has no match.
    pub(super) fn auto_search(&mut self, ctx: &egui::Context) {
        let Some(at) = self.search_at else { return };
        if self.active_nav != NavSection::Search {
            self.search_at = None;
            return;
        }
        let in_library = match &self.liked {
            Some(liked) => has_match(liked, &self.search_input),
            None if self.library_error.is_none() => return,
            None => false,
        };
        let wait = at.saturating_duration_since(Instant::now());
        if in_library {
            self.search_at = None;
        } else if wait.is_zero() {
            self.search_spotify();
        } else {
            ctx.request_repaint_after(wait);
        }
    }

    pub(super) fn search_results(
        &mut self,
        ui: &mut egui::Ui,
        tracks: &[Track],
        albums: &[Album],
        playlists: &[Playlist],
    ) {
        use Filter::*;
        let options = [
            (All, "Все", true),
            (Tracks, "Треки", !tracks.is_empty()),
            (Albums, "Альбомы", !albums.is_empty()),
            (Playlists, "Плейлисты", !playlists.is_empty()),
        ];
        if !options
            .iter()
            .any(|&(filter, _, available)| available && filter == self.search_filter)
        {
            self.search_filter = All;
        }
        if options.iter().filter(|o| o.2).count() > 2 {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                for (filter, title, available) in options {
                    if !available {
                        continue;
                    }
                    let active = self.search_filter == filter;
                    let response = ui.add(
                        egui::Button::new(
                            RichText::new(title)
                                .size(13.)
                                .variation("wght", 570.)
                                .color(if active { INK } else { TEXT_PRIMARY }),
                        )
                        .selected(active)
                        .corner_radius(16)
                        .min_size(vec2(64., 32.))
                        .fill(if active {
                            MINT
                        } else {
                            Color32::from_white_alpha(22)
                        })
                        .stroke(Stroke::NONE),
                    );
                    if response.clicked() {
                        self.search_filter = filter;
                    }
                }
            });
            ui.add_space(12.);
        }
        if matches!(self.search_filter, All | Albums) && !albums.is_empty() {
            if heading(
                ui,
                "Альбомы",
                self.search_filter == All && albums.len() > grid_columns(ui.available_width() - 4.),
            ) {
                self.search_filter = Albums;
            }
            self.grid(
                ui,
                albums,
                self.search_filter == All && (!tracks.is_empty() || !playlists.is_empty()),
            );
        }
        if matches!(self.search_filter, All | Tracks) && !tracks.is_empty() {
            heading(ui, "Треки", false);
            self.rows(ui, tracks, None);
        }
        if matches!(self.search_filter, All | Playlists) && !playlists.is_empty() {
            heading(ui, "Плейлисты", false);
            for pl in playlists {
                if nav_item_list(ui, &pl.name) {
                    self.open_playlist(pl);
                }
            }
        }
    }
}
