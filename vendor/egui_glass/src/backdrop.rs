use egui::{Color32, ColorImage, Context, Id, Rect, TextureId, Ui};
use egui_wgpu::RenderState;

use crate::renderer::GlassResources;

/// Where the backdrop image is mapped on screen. Stored in egui memory so
/// widgets can find it without touching wgpu.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BackdropState {
    pub texture: TextureId,

    /// Screen rect (points) the *whole* image is mapped to.
    pub rect: Rect,
    /// Colour glass shows where it samples outside `rect`.
    pub fill: Color32,
}

fn state_id() -> Id {
    Id::unique("egui_glass::backdrop")
}

pub(crate) fn backdrop_state(ctx: &Context) -> Option<BackdropState> {
    ctx.data(|d| d.get_temp(state_id()))
}

/// Uploads `image` as the backdrop every glass surface refracts, replacing any
/// previous one. Returns the egui texture id so the app can draw it.
/// The previous backdrop's texture id is freed and must no longer be used.
/// Image dimensions and pixel storage must be consistent and fit the device's
/// texture limits.
///
/// # Panics
///
/// Panics if [`crate::init`] has not been called. Invalid images or dimensions
/// exceeding the GPU's limits can produce wgpu validation errors.
pub fn set_backdrop(ctx: &Context, render_state: &RenderState, image: &ColorImage) -> TextureId {
    let [w, h] = [
        image.resolution()[0].max(1) as u32,
        image.resolution()[1].max(1) as u32,
    ];
    let mut renderer = render_state.renderer.write();
    let mipgen = renderer
        .callback_resources
        .get::<GlassResources>()
        .map(|g| g.mipgen.clone())
        .expect("egui_glass::init must be called before set_backdrop");
    let pyramid = mipgen.create(&render_state.device, w, h, wgpu::TextureUsages::COPY_DST);
    let pixels: &[u8] = if image.pixels().is_empty() {
        &[0; 4]
    } else {
        bytemuck::cast_slice(image.pixels())
    };
    render_state.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &pyramid.texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * w),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    let mut encoder = render_state
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("egui_glass_backdrop_mips"),
        });
    mipgen.generate(&mut encoder, &pyramid);
    render_state.queue.submit([encoder.finish()]);
    let view = pyramid.sample_view.clone();
    let mip_levels = pyramid.mip_levels();

    if let Some(previous) = backdrop_state(ctx) {
        renderer.free_texture(&previous.texture);
    }
    let texture_id =
        renderer.register_native_texture(&render_state.device, &view, wgpu::FilterMode::Linear);
    let resources: &mut GlassResources = renderer
        .callback_resources
        .get_mut()
        .expect("egui_glass::init must be called before set_backdrop");
    resources.set_backdrop(&render_state.device, view, mip_levels);
    drop(renderer);

    let state = BackdropState {
        texture: texture_id,
        rect: Rect::ZERO,
        fill: Color32::TRANSPARENT,
    };
    ctx.data_mut(|d| d.insert_temp(state_id(), state));
    texture_id
}

/// Draws the whole backdrop image into `image_rect` (clipped to `clip`) and
/// records that mapping. Use this when you place the image yourself. Glass that
/// samples outside `image_rect` shows `outside` (typically your page colour).
pub fn show_backdrop_mapped(ui: &mut Ui, image_rect: Rect, clip: Rect, outside: Color32) {
    let Some(mut state) = backdrop_state(ui.ctx()) else {
        return;
    };
    state.rect = image_rect;
    state.fill = outside;
    ui.ctx().data_mut(|d| d.insert_temp(state_id(), state));
    let painter = ui.painter().with_clip_rect(clip);
    painter.image(
        state.texture,
        image_rect,
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
}
