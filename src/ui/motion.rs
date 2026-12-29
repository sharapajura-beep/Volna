//! Only the scrollable library moves. The player and navigation stay interactive.
use super::*;
use egui::{epaint::ClippedShape, layers::ShapeIdx};

#[derive(Default)]
pub(super) struct Transition {
    page: Option<(NavSection, search::Filter)>,
    started: Option<f64>,
    direction: f32,
    bounds: Option<Rect>,
    // Store just the last visible page, without duplicating the widgets or their handlers.
    previous: Vec<ClippedShape>,
}

fn order(nav: &NavSection) -> u8 {
    match nav {
        NavSection::Home => 0,
        NavSection::Search => 1,
        NavSection::Liked => 2,
        NavSection::Albums => 3,
        NavSection::Playlist(_) => 4,
        NavSection::Album(_) => 5,
    }
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Transition {
    pub(super) fn begin(
        &mut self,
        ui: &egui::Ui,
        nav: &NavSection,
        filter: search::Filter,
    ) -> (ShapeIdx, f32) {
        let page = (
            nav.clone(),
            if *nav == NavSection::Search {
                filter
            } else {
                search::Filter::All
            },
        );
        let now = ui.input(|i| i.time);
        let bounds = ui.available_rect_before_wrap();
        if self.bounds != Some(bounds) {
            self.previous.clear();
            self.started = None;
            self.bounds = Some(bounds);
        }
        let duration = ui.style().animation_time as f64;
        if let Some(old) = &self.page
            && old != &page
            && !self.previous.is_empty()
            // Early clicks retarget the incoming view without replaying the outgoing one.
            && self.started.is_none_or(|start| now - start > duration * 0.65)
        {
            self.direction = if order(&old.0) > order(nav) { -1. } else { 1. };
            self.started = Some(now);
        }
        self.page = Some(page);
        let t = match self.started {
            Some(start) if duration > 0. => ((now - start) / duration) as f32,
            _ => 1.,
        };
        if t < 1. {
            ui.ctx().request_repaint();
            let fade = ease(t / 0.65);
            if fade < 1. {
                let mut painter = ui.painter().clone();
                painter.set_opacity(1. - fade);
                for old in &self.previous {
                    let mut shape = old.shape.clone();
                    shape.translate(vec2(0., -9. * self.direction * fade));
                    painter.set_clip_rect(old.clip_rect.intersect(bounds));
                    painter.add(shape);
                }
            }
        } else {
            self.started = None;
        }
        (ui.painter().add(egui::Shape::Noop), t)
    }

    pub(super) fn finish(&mut self, ui: &egui::Ui, (start, t): (ShapeIdx, f32)) {
        let layer = ui.layer_id();
        ui.ctx().graphics_mut(|layers| {
            let paint = layers.entry(layer);
            if t >= 0.65 {
                self.previous.clear();
                self.previous.extend(
                    paint
                        .all_entries()
                        .skip(start.0 + 1)
                        .filter(|s| {
                            !matches!(s.shape, egui::Shape::Noop | egui::Shape::Callback(_))
                        })
                        .cloned(),
                );
            }
            if t >= 1. {
                return;
            }
            let opacity = ease((t - 0.12) / 0.88);
            let shift = vec2(0., self.direction * 16. * (1. - t).powi(3));
            for i in start.0 + 1..paint.next_idx().0 {
                paint.mutate_shape(ShapeIdx(i), |s| {
                    s.transform_after_tessellation.translation += shift;
                    egui::epaint::shape_transform::adjust_colors(&mut s.shape, move |c| {
                        if *c != Color32::PLACEHOLDER {
                            *c = c.gamma_multiply(opacity);
                        }
                    });
                });
            }
        });
    }
}
