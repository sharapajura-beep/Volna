//! Shared window background and materials for the navigation and player.
use super::*;
use egui::{ColorImage, Shape, load::ImagePoll};
use egui_glass::GlassStyle;

#[derive(Clone, Copy)]
pub(super) enum Material {
    Sidebar,
    Player,
    Search,
    Login,
    Popup,
}

pub(super) fn surface(ui: &egui::Ui, rect: Rect, material: Material) -> Shape {
    let (radius, blur, depth, tint, specular) = match material {
        Material::Sidebar => (28., 22., 24., [13, 26, 35, 136], 0.70),
        Material::Player => (30., 16., 27., [13, 28, 37, 114], 0.96),
        Material::Search => (21., 10., 15., [39, 62, 74, 133], 0.75),
        Material::Popup => (23., 20., 19., [21, 38, 48, 203], 0.78),
        Material::Login => (32., 24., 26., [16, 28, 37, 145], 0.80),
    };
    let [r, g, b, a] = tint;
    egui_glass::glass_shape(
        ui,
        rect,
        GlassStyle {
            corner_radius: radius,
            corner_smoothing: 0.65,
            blur,
            refraction: depth,
            edge_width: 11.,
            chromatic: 0.16,
            brightness: 1.04,
            saturation: 1.14,
            tint: Color32::from_rgba_unmultiplied(r, g, b, a),
            specular,
            border: 0.38,
            shadow: 0.32,
            shadow_radius: 10.,
            shadow_offset: 3.,
            shadow_spread: 0.,
        },
    )
}

const DEFAULT_ACCENT: [f32; 3] = [0.48, 0.53, 1.];

#[derive(Default)]
pub(super) struct Background {
    source: Option<String>,
    initialized: bool,
}

impl Background {
    pub(super) fn show(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame, cover: Option<&str>) {
        let Some(rs) = frame.wgpu_render_state() else {
            return;
        };
        if !self.initialized {
            egui_glass::init(rs, 1);
        }
        // Reuse the image loader's decoded pixels. No extra HTTP requests or per-frame uploads.
        if !self.initialized || self.source.as_deref() != cover {
            let image = cover.and_then(|uri| {
                match ui
                    .ctx()
                    .try_load_image(uri, egui::load::SizeHint::default())
                {
                    Ok(ImagePoll::Ready { image }) => Some(image),
                    _ => None,
                }
            });
            if !self.initialized || cover.is_none() || image.is_some() {
                let accent = image.as_deref().map(palette).unwrap_or(DEFAULT_ACCENT);
                let background = wallpaper(accent);
                egui_glass::set_backdrop(ui.ctx(), rs, &background);
                self.source = image.and_then(|_| cover.map(str::to_owned));
                self.initialized = true;
            }
        }
        let rect = ui.max_rect();
        egui_glass::show_backdrop_mapped(ui, rect, rect, Color32::TRANSPARENT);
    }
}

// Sample vivid midtones, skipping blank borders and highlights.
fn palette(image: &ColorImage) -> [f32; 3] {
    let mut total = 0.;
    let mut rgb = [0.; 3];
    for pixel in image
        .pixels()
        .iter()
        .step_by((image.pixels().len() / 512).max(1))
    {
        let [r, g, b, _] = pixel.to_array();
        let high = r.max(g).max(b);
        if high < 52 {
            continue;
        }
        let weight = f32::from(high - r.min(g).min(b)).powi(2);
        total += weight;
        for (sum, c) in rgb.iter_mut().zip([r, g, b]) {
            *sum += f32::from(c) / f32::from(high) * weight;
        }
    }
    if total < 1000. {
        return DEFAULT_ACCENT;
    }
    rgb.map(|c| c / total)
}

// Smooth folds underneath the glass. The centre stays dark behind text and album art.
fn wallpaper(accent: [f32; 3]) -> ColorImage {
    let [w, h] = [768, 512];
    let mut pixels = Vec::with_capacity(w * h);
    let mut seed = 77u32;
    for j in 0..h {
        let y = j as f32 / h as f32;
        let bank = 0.07 + 0.12 * (y * 6.4 + 0.45).cos();
        for i in 0..w {
            let x = i as f32 / w as f32;
            let bell = |d: f32| 1. / (1. + d * d);
            let d = x - bank - 0.18 * (y - 0.5).powi(2);
            let tide = y - 0.99 + 0.102 * (x * 6.9 + 0.15).sin() + 0.07 * x;
            let crest = y + 0.028 - 0.09 * (x * 6.0 - 0.6).cos();
            let blue = bell(d * 9.) * (0.45 + 0.55 * y) + 0.65 * bell(crest * 11.);
            let jade = bell((d + 0.09) * 13.) * (1. - y) + bell(tide * 14.) * (0.26 + 0.74 * x);
            let glow =
                bell((tide + 0.06) * 11.) * (1. - x * 0.55) + bell((x - 0.97) * 6.) * bell(y * 5.);
            let edge = bell(d * 130.) * 0.32 + bell(tide * 155.) * 0.45 + bell(crest * 128.) * 0.22;
            let fade = 1. - 0.87 * (x * 3.4).min(1.) * (y * 5.).min(1.) * ((1. - y) * 6.5).min(1.);
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = ((seed >> 24) as f32 / 255. - 0.5) * 3.;
            let channel = |k: usize, base: f32, b: f32, g: f32| {
                let color = b * blue + g * jade + accent[k] * glow * 99. + edge * 95.;
                (base + noise + color * fade).clamp(0., 255.) as u8
            };
            pixels.push(Color32::from_rgb(
                channel(0, 9., 29., 1.),
                channel(1, 15., 82., 143.),
                channel(2, 22., 126., 104.),
            ));
        }
    }
    ColorImage::new([w, h], pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neutral_art_uses_default_and_color_uses_vivid_pixels() {
        assert_eq!(
            palette(&ColorImage::filled([3, 3], Color32::WHITE)),
            DEFAULT_ACCENT
        );
        assert_eq!(
            palette(&ColorImage::filled([3, 3], Color32::RED)),
            [1., 0., 0.]
        );
    }
}
