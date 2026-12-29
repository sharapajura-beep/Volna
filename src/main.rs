#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod auth;
mod backend;
mod config;
mod library;
mod player;
mod soloist;
mod spotify_api;
mod ui;

use eframe::egui;

const APP_NAME: &str = "Volna";

fn app_icon() -> egui::IconData {
    let image = egui_extras::image::load_svg_bytes_with_size(
        include_bytes!("../assets/icon.svg"),
        egui::load::SizeHint::Width(512),
        &Default::default(),
    )
    .expect("Invalid Volna app icon");
    let [width, height] = image.resolution();
    egui::IconData {
        rgba: image
            .pixels()
            .iter()
            .flat_map(|p| p.to_srgba_unmultiplied())
            .collect(),
        width: width as u32,
        height: height as u32,
    }
}

fn main() -> eframe::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed to initialize Tokio runtime");

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_icon(app_icon())
            .with_inner_size([1120.0, 740.0])
            .with_min_inner_size([820.0, 560.0]),
        ..Default::default()
    };

    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            let backend = backend::spawn_backend(runtime, cc.egui_ctx.clone());
            Ok(Box::new(ui::VolnaApp::new(cc, backend)))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_icon_has_transparent_corners_and_mint_mark() {
        let icon = app_icon();
        assert_eq!((icon.width, icon.height), (512, 512));
        assert_eq!(icon.rgba.len(), 512 * 512 * 4);
        assert_eq!(icon.rgba[3], 0);
        let mint = icon
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[1] > 200 && p[2] > 130 && p[3] == 255)
            .count();
        assert!(mint > 10_000);
    }
}
