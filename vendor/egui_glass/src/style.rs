use egui::Color32;

/// Visual parameters of a glass surface. All lengths are in logical points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassStyle {
    /// Corner radius. Use [`f32::INFINITY`] for a capsule.
    pub corner_radius: f32,
    /// Continuous-corner smoothing, 0 = circular arc, 1 = fully smoothed.
    /// 0.6 matches the look of iOS continuous corners. Same model as Figma's
    /// corner smoothing: the transition spans `(1 + smoothing) * radius`.
    pub corner_smoothing: f32,
    /// Backdrop blur radius.
    pub blur: f32,
    /// Maximum displacement of the backdrop at the edge (lens effect).
    pub refraction: f32,
    /// Width of the lens zone measured inwards from the edge.
    pub edge_width: f32,
    /// Chromatic aberration inside the lens zone, 0..=1.
    pub chromatic: f32,
    /// Tint mixed over the backdrop; alpha is the mix amount.
    pub tint: Color32,
    /// Backdrop brightness multiplier.
    pub brightness: f32,
    /// Backdrop saturation multiplier.
    pub saturation: f32,
    /// Specular rim/sheen strength, 0..=1.
    pub specular: f32,
    /// Inner border strength, 0..=1.
    pub border: f32,
    /// Drop shadow strength, 0..=1.
    pub shadow: f32,
    /// Drop shadow blur radius.
    pub shadow_radius: f32,
    /// How far the shadow is pushed down.
    pub shadow_offset: f32,
    /// How far the shadow shape grows beyond the glass before it is blurred.
    pub shadow_spread: f32,
}

impl Default for GlassStyle {
    fn default() -> Self {
        Self::regular()
    }
}

impl GlassStyle {
    /// Apple "regular" glass: legible, slightly frosted.
    pub const fn regular() -> Self {
        Self {
            corner_radius: 22.0,
            corner_smoothing: 0.6,
            blur: 10.0,
            refraction: 14.0,
            edge_width: 8.0,
            chromatic: 0.3,
            tint: Color32::from_rgba_unmultiplied_const(255, 255, 255, 52),
            brightness: 1.06,
            saturation: 1.2,
            specular: 0.5,
            border: 0.3,
            // iOS on a white page: no drop shadow, just a faint wide halo (Photos toolbar).
            shadow: 0.045,
            shadow_radius: 18.0,
            shadow_offset: 3.0,
            shadow_spread: 0.0,
        }
    }
}
