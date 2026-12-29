//! Rustify's egui 0.38 port of the static backdrop renderer from egui_glass.
//! Upstream heonny/egui-glass b4ce512, copyright 2026 heonny, MIT (see LICENSE).
mod backdrop;
mod mipgen;
mod renderer;
mod style;

pub use backdrop::{set_backdrop, show_backdrop_mapped};
use egui::{Rect, Shape, Ui};
pub use renderer::init;
use renderer::GlassCallback;
pub use style::GlassStyle;

/// The shape can be inserted behind a widget after egui has measured it.
pub fn glass_shape(ui: &Ui, rect: Rect, style: GlassStyle) -> Shape {
    let Some(state) = backdrop::backdrop_state(ui.ctx()) else {
        return Shape::rect_filled(rect, egui::CornerRadius::same(20), style.tint);
    };
    let light = ui
        .ctx()
        .pointer_hover_pos()
        .map(|pos| (pos.x - rect.center().x) / (rect.width() * 0.5).max(120.))
        .unwrap_or(-0.45)
        .clamp(-1., 1.);
    let callback = GlassCallback::new(
        rect,
        state.rect,
        state.fill,
        style,
        ui.painter().opacity(),
        ui.ctx().cumulative_pass_nr(),
        light,
    );
    Shape::Callback(egui_wgpu::Callback::new_paint_callback(
        rect.expand(style.shadow_radius * 1.5),
        callback,
    ))
}
