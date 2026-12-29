use super::*;
use soloist::Status;

pub(super) fn summary(status: &Status) -> (&'static str, Color32) {
    match status {
        Status::Ready => ("Плеер подключён", MINT),
        Status::Installing => ("Скачиваем плеер…", TEXT_MUTED),
        Status::Starting => ("Подключение…", TEXT_MUTED),
        Status::NeedsKey | Status::NeedsPairing => ("Настроить звук", ERR_RED),
        Status::Error(_) => ("Плеер не запущен", ERR_RED),
    }
}

impl VolnaApp {
    pub(super) fn plays_here(&self) -> bool {
        self.playback
            .as_ref()
            .and_then(|p| p.device.as_ref())
            .is_some_and(|d| d.id.is_none())
    }

    /// Walks through the one-time Spotify Soloist setup.
    pub(super) fn render_setup(&mut self, ui: &mut egui::Ui) {
        let Some(status) = self.soloist.clone().filter(|_| self.show_setup) else {
            return;
        };
        let modal = egui::Modal::new(egui::Id::unique("soloist-setup"))
            .frame(egui::Frame::NONE)
            .backdrop_color(Color32::from_black_alpha(130))
            .show(ui.ctx(), |ui| {
                let layer = ui.painter().add(egui::Shape::Noop);
                let panel = egui::Frame::NONE.inner_margin(28).show(ui, |ui| {
                    ui.set_width(400.);
                    ui.spacing_mut().item_spacing.y = 8.;
                    let (header, _) = ui.allocate_exact_size(vec2(400., 34.), Sense::hover());
                    label(ui, header, "Звук на этом компьютере", 22., TEXT_PRIMARY);
                    if button(
                        ui,
                        area(header, 370., 2., 30., 30.),
                        "close-setup",
                        "close",
                        "Закрыть",
                        TEXT_MUTED,
                    ) {
                        self.show_setup = false;
                    }
                    self.setup_step(ui, &status);
                });
                ui.painter()
                    .set(layer, surface(ui, panel.response.rect, Material::Popup));
            });
        if modal.should_close() {
            self.show_setup = false;
        }
    }

    fn setup_step(&mut self, ui: &mut egui::Ui, status: &Status) {
        let text = |ui: &mut egui::Ui, text: &str| {
            ui.label(RichText::new(text).size(14.).color(TEXT_MUTED));
        };
        match status {
            Status::NeedsKey => {
                text(
                    ui,
                    "Музыку играет Spotify Soloist, официальный плеер без окна. Ему нужен ваш личный ключ. Настроить это нужно один раз.",
                );
                ui.add_space(6.);
                text(
                    ui,
                    "1. Войдите на сайт Spotify с аккаунтом Premium и создайте ключ.",
                );
                if action(ui, "Открыть страницу ключа", false) {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(soloist::KEY_PAGE));
                }
                ui.add_space(6.);
                text(
                    ui,
                    "2. Вставьте ключ сюда. Он останется на этом компьютере.",
                );
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.soloist_key)
                        .password(true)
                        .hint_text("Ключ Soloist")
                        .margin(egui::Margin::symmetric(12, 9))
                        .desired_width(f32::INFINITY),
                );
                let submit = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.add_space(4.);
                if (action(ui, "Продолжить", true) || submit) && !self.soloist_key.trim().is_empty()
                {
                    self.backend
                        .send(BackendCommand::SaveSoloistKey(std::mem::take(
                            &mut self.soloist_key,
                        )));
                }
            }
            Status::NeedsPairing => {
                text(ui, "Остался один шаг. Подключите плеер к своему аккаунту:");
                ui.add_space(4.);
                text(
                    ui,
                    "1. Откройте приложение Spotify на этом компьютере или на телефоне в той же сети Wi-Fi.",
                );
                text(ui, "2. Включите любую песню и нажмите значок устройств.");
                text(ui, &format!("3. Выберите «{}».", self.settings.device_name));
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    ui.spinner();
                    text(ui, "Ждём подключения…");
                });
                ui.add_space(4.);
                if ui
                    .link(
                        RichText::new("Ввести другой ключ")
                            .size(13.)
                            .color(TEXT_MUTED),
                    )
                    .clicked()
                {
                    self.soloist = Some(Status::NeedsKey);
                }
            }
            Status::Installing | Status::Starting => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    text(ui, summary(status).0);
                });
            }
            Status::Error(error) => {
                ui.label(RichText::new(error).size(14.).color(ERR_RED));
                ui.add_space(4.);
                if action(ui, "Попробовать снова", true) {
                    self.backend.send(BackendCommand::StartSoloist);
                }
                if ui
                    .link(
                        RichText::new("Ввести другой ключ")
                            .size(13.)
                            .color(TEXT_MUTED),
                    )
                    .clicked()
                {
                    self.soloist = Some(Status::NeedsKey);
                }
            }
            Status::Ready => {
                text(ui, "Плеер подключён, музыка играет на этом компьютере.");
                ui.add_space(4.);
                if action(ui, "Готово", true) {
                    self.show_setup = false;
                }
            }
        }
    }
}

fn action(ui: &mut egui::Ui, title: &str, primary: bool) -> bool {
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = vec2(20., 9.);
        ui.add(
            egui::Button::new(
                RichText::new(title)
                    .size(14.)
                    .variation("wght", 620.)
                    .color(if primary { INK } else { MINT }),
            )
            .corner_radius(18)
            .fill(if primary {
                MINT
            } else {
                MINT.gamma_multiply(0.12)
            })
            .stroke(Stroke::NONE),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    })
    .inner
}
