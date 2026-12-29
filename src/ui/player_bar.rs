use super::*;

impl VolnaApp {
    fn device_popup(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let response = ui
            .interact(rect, ui.scope_id().with("devices"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Устройства Spotify Connect");
        draw::focus(ui, &response, "Устройства Spotify Connect");
        if response.clicked() {
            self.show_devices_popup = !self.show_devices_popup;
            if self.show_devices_popup {
                self.backend.send(BackendCommand::RefreshDevices);
            }
        }
        let active = self.show_devices_popup || response.hovered();
        if active {
            ui.painter()
                .circle_filled(rect.center(), 16., MINT.gamma_multiply(0.14));
        }
        icon(
            ui,
            rect.center(),
            "device",
            if active { MINT } else { TEXT_MUTED },
        );
        let plays_here = self.plays_here();
        egui::Popup::from_response(&response)
            .open_bool(&mut self.show_devices_popup)
            .align(egui::emath::RectAlign::TOP_END)
            .gap(37.)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .frame(egui::Frame::NONE)
            .show(|ui| {
                let layer = ui.painter().add(egui::Shape::Noop);
                let panel = egui::Frame::NONE.inner_margin(17).show(ui, |ui| {
                    ui.set_width(248.);
                    let (header, _) = ui.allocate_exact_size(vec2(248., 30.), Sense::hover());
                    label(ui, header, "Spotify Connect", 20., TEXT_PRIMARY);
                    if button(
                        ui,
                        area(header, 220., 1., 28., 28.),
                        "dismiss",
                        "close",
                        "Закрыть",
                        TEXT_MUTED,
                    ) {
                        ui.close();
                    }
                    ui.add_space(10.);
                    egui::ScrollArea::vertical()
                        .max_height(172.)
                        .show(ui, |ui| {
                            if self.soloist == Some(soloist::Status::Ready)
                                && nav(ui, "device", "Этот компьютер", plays_here, None)
                            {
                                self.backend.send(BackendCommand::PlayHere);
                                ui.close();
                            }
                            if self.devices.is_empty() && self.soloist.is_none() {
                                let text = match &self.embedded_status {
                                    EmbeddedPlayerStatus::Ready { device_name, .. } => {
                                        format!("На этом компьютере доступен {device_name}")
                                    }
                                    EmbeddedPlayerStatus::Connecting => {
                                        "Подключаем встроенный плеер…".into()
                                    }
                                    _ => "Нет доступных устройств".into(),
                                };
                                ui.label(RichText::new(text).size(13.).color(TEXT_MUTED));
                            }
                            for dev in &self.devices {
                                // Already listed as this computer.
                                if self.soloist.is_some() && dev.name == self.settings.device_name {
                                    continue;
                                }
                                let name = format!("{} · {}", dev.name, dev.device_type);
                                if nav(ui, "device", &name, dev.is_active, None)
                                    && let Some(id) = &dev.id
                                {
                                    self.backend
                                        .send(BackendCommand::TransferDevice(id.clone()));
                                    ui.close();
                                }
                            }
                        });
                    ui.add_space(12.);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Обновить список").color(MINT).size(13.),
                            )
                            .corner_radius(15)
                            .fill(MINT.gamma_multiply(0.10))
                            .stroke(Stroke::NONE)
                            .min_size(vec2(140., 30.)),
                        )
                        .clicked()
                    {
                        self.backend.send(BackendCommand::RefreshDevices);
                    }
                });
                ui.painter()
                    .set(layer, surface(ui, panel.response.rect, Material::Popup));
            });
    }

    pub(super) fn render_player_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("player_bar")
            .show_separator_line(false)
            .exact_size(110.)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(34, 20)))
            .show(ui, |ui| {
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 70.), Sense::hover());
                ui.painter()
                    .add(surface(ui, r.expand2(vec2(22., 8.)), Material::Player));
                let center = r.center().x - r.left();
                let span = (r.width() * 0.4).min(510.);
                let st = self.playback.as_ref();
                let playing = st.is_some_and(|p| p.is_playing);
                let repeat = st.map(|p| p.repeat_state.as_str()).unwrap_or("off");
                let shuffle = st.is_some_and(|p| p.shuffle_state);
                let item = st.and_then(|p| p.item.as_ref());
                let left = area(r, 0., 8., 54., 54.);
                if let Some(track) = item {
                    cover(ui, left, track.cover_url());
                } else {
                    ui.painter()
                        .rect_filled(left, 14., Color32::from_white_alpha(19));
                    ui.painter().rect_stroke(
                        left,
                        14.,
                        Stroke::new(1., Color32::from_white_alpha(45)),
                        egui::StrokeKind::Inside,
                    );
                    draw::mark(ui, left.shrink(8.));
                }
                let w = center - span / 2. - 80.;
                label(
                    ui,
                    area(r, 68., 11., w, 24.),
                    item.map(|t| t.name.as_str()).unwrap_or("Выберите трек"),
                    15.,
                    TEXT_PRIMARY,
                );
                label(
                    ui,
                    area(r, 68., 35., w, 20.),
                    &item
                        .map(Track::artists_line)
                        .unwrap_or_else(|| crate::APP_NAME.into()),
                    13.,
                    TEXT_MUTED,
                );
                let ctl = |offset: f32| area(r, center + offset - 16., 6., 32., 32.);
                if button(
                    ui,
                    ctl(-90.),
                    "shuffle",
                    "shuffle",
                    "Перемешать",
                    if shuffle { MINT } else { TEXT_MUTED },
                ) {
                    self.backend.send(BackendCommand::ToggleShuffle(!shuffle));
                }
                if button(ui, ctl(-46.), "prev", "prev", "Предыдущий", TEXT_PRIMARY) {
                    self.backend.send(BackendCommand::PrevTrack);
                }
                if button(
                    ui,
                    ctl(0.),
                    "transport",
                    if playing { "pause" } else { "play" },
                    if playing {
                        "Пауза"
                    } else {
                        "Воспроизвести"
                    },
                    BG_MAIN,
                ) {
                    self.backend.send(BackendCommand::TogglePlayPause {
                        currently_playing: playing,
                    });
                }
                if button(ui, ctl(46.), "next", "next", "Следующий", TEXT_PRIMARY) {
                    self.backend.send(BackendCommand::NextTrack);
                }
                if button(
                    ui,
                    ctl(90.),
                    "repeat",
                    if repeat == "track" { "one" } else { "repeat" },
                    match repeat {
                        "off" => "Повторять список",
                        "context" => "Повторять трек",
                        _ => "Выключить повтор",
                    },
                    if repeat == "off" { TEXT_MUTED } else { MINT },
                ) {
                    self.backend
                        .send(BackendCommand::CycleRepeat(repeat.into()));
                }
                let duration = item.map_or(0, |t| t.duration_ms);
                let mut progress = self
                    .seek_drag_ms
                    .unwrap_or(self.current_progress_ms() as f64);
                let x = center - span / 2.;
                label(
                    ui,
                    area(r, x, 47., 40., 18.),
                    &format_duration(progress as u64),
                    11.5,
                    TEXT_MUTED,
                );
                label(
                    ui,
                    area(r, x + span - 38., 47., 42., 18.),
                    &format_duration(duration),
                    11.5,
                    TEXT_MUTED,
                );
                let seek = area(r, x + 46., 47., span - 92., 18.);
                let response = slider(ui, seek, "seek", &mut progress, duration as f64);
                if response.dragged() {
                    self.seek_drag_ms = Some(progress);
                }
                if response.drag_stopped() || response.clicked() || response.changed() {
                    self.seek_drag_ms = None;
                    if duration > 0 {
                        self.backend.send(BackendCommand::SeekMs(progress as u64));
                    }
                }
                let vol = area(r, r.width() - 98., 26., 96., 18.);
                let mut volume = self.volume_slider as f64;
                let response = slider(ui, vol, "volume", &mut volume, 100.);
                self.volume_slider = volume as f32;
                if response.clicked() || response.drag_stopped() || response.changed() {
                    self.backend.send(BackendCommand::SetVolume(volume as u8));
                }
                icon(ui, r.right_center() - vec2(118., 0.), "speaker", TEXT_MUTED);
                let d = area(r, r.width() - 176., 19., 32., 32.);
                self.device_popup(ui, d);
            });
    }
}
fn slider(ui: &mut egui::Ui, r: Rect, id: &str, value: &mut f64, max: f64) -> egui::Response {
    if max <= 0. {
        ui.painter().rect_filled(
            area(r, 0., 7., r.width(), 4.),
            2,
            Color32::from_white_alpha(55),
        );
        return ui.interact(r, ui.scope_id().with(id), Sense::hover());
    }
    let mut resp = ui
        .interact(r, ui.scope_id().with(id), Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.has_focus() {
        let step = if id == "seek" { 5000. } else { 5. };
        let delta = ui.input(|i| {
            i.key_pressed(egui::Key::ArrowRight) as i32 - i.key_pressed(egui::Key::ArrowLeft) as i32
        });
        if delta != 0 {
            *value = (*value + delta as f64 * step).clamp(0., max);
            resp.mark_changed();
        }
    }
    if (resp.dragged() || resp.clicked() || resp.drag_stopped())
        && let Some(p) = resp.interact_pointer_pos()
    {
        *value = ((p.x - r.left()) / r.width()).clamp(0., 1.) as f64 * max;
    }
    let seek = id == "seek";
    resp.widget_info(|| {
        egui::WidgetInfo::slider(
            true,
            *value,
            if seek {
                "Позиция в треке"
            } else {
                "Громкость"
            },
        )
    });
    let track = area(r, 0., 7., r.width(), 4.);
    let fill = area(
        track,
        0.,
        0.,
        track.width() * (*value / max).clamp(0., 1.) as f32,
        4.,
    );
    let active = resp.hovered() || resp.dragged() || resp.has_focus();
    ui.painter()
        .rect_filled(track, 2, Color32::from_white_alpha(84));
    ui.painter().rect_filled(
        fill,
        2,
        if active || id == "volume" {
            MINT
        } else {
            TEXT_PRIMARY
        },
    );
    if active || !seek {
        let center = fill.right_center();
        if active {
            ui.painter()
                .circle_filled(center, 9., MINT.gamma_multiply(0.22));
        }
        ui.painter()
            .circle_filled(center, if active { 5.5 } else { 4. }, TEXT_PRIMARY);
    }
    let hint = if seek {
        let position = ui
            .input(|i| i.pointer.hover_pos())
            .map(|p| ((p.x - r.left()) / r.width()).clamp(0., 1.) as f64 * max)
            .unwrap_or(*value);
        format_duration(position as u64)
    } else {
        format!("{:.0} %", *value)
    };
    resp.on_hover_text_at_pointer(hint)
}
