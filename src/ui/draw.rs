use super::*;
use egui::{FontId, Rect, Sense, Shape, StrokeKind, pos2, vec2};

pub(super) fn label(ui: &egui::Ui, rect: Rect, name: &str, size: f32, color: Color32) {
    if !ui.is_rect_visible(rect) || rect.width() <= 0.0 {
        return;
    }
    let job = label_job(name, size, color, rect.width());
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        pos2(rect.left(), rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
}

fn label_job(name: &str, size: f32, color: Color32, width: f32) -> egui::text::LayoutJob {
    let font = if size >= 20. {
        FontId::new(size, egui::FontFamily::Name("Heading".into()))
    } else {
        FontId::proportional(size)
    };
    let mut job = egui::text::LayoutJob::simple_singleline(name.into(), font, color);
    let format = &mut job.sections[0].format;
    let weight = if size >= 20. {
        format.extra_letter_spacing = -0.02 * size;
        HEADING_WEIGHT
    } else if size >= 14. {
        560.
    } else {
        440.
    };
    format.coords.push("wght", weight);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    job
}

pub(super) fn area(rect: Rect, x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(rect.min + vec2(x, y), vec2(w, h))
}

pub(super) fn cover(ui: &egui::Ui, rect: Rect, url: Option<&str>) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let radius = if rect.width() >= 54.0 { 14 } else { 8 };
    ui.painter().rect_filled(rect, radius, BG_CARD);
    icon(ui, rect.center(), "disc", TEXT_MUTED);
    if let Some(url) = url {
        egui::Image::from_uri(url)
            .fit_to_exact_size(rect.size())
            .corner_radius(radius)
            .show_loading_spinner(false)
            .paint_at(ui, rect);
    }
    ui.painter().rect_stroke(
        rect,
        radius,
        Stroke::new(1., Color32::from_white_alpha(28)),
        StrokeKind::Inside,
    );
}

pub(super) fn mark(ui: &egui::Ui, rect: Rect) {
    egui::Image::new(egui::include_image!("../../assets/mark.svg"))
        .fit_to_exact_size(rect.size())
        .paint_at(ui, rect);
}

pub(super) fn brand(ui: &egui::Ui, rect: Rect, font_size: f32) {
    let side = font_size * 1.24;
    mark(
        ui,
        Rect::from_center_size(rect.left_center() + vec2(side * 0.5, 0.), Vec2::splat(side)),
    );
    let name = Rect::from_min_max(rect.min + vec2(side + 9., 0.), rect.max);
    label(ui, name, crate::APP_NAME, font_size, TEXT_PRIMARY);
}

pub(super) fn monogram(ui: &egui::Ui, center: egui::Pos2, radius: f32, text: &str, tint: Color32) {
    let p = ui.painter();
    p.circle_filled(center, radius, tint.gamma_multiply(0.13));
    p.circle_stroke(center, radius, Stroke::new(1., tint.gamma_multiply(0.26)));
    let initial = text
        .chars()
        .next()
        .unwrap_or('•')
        .to_uppercase()
        .to_string();
    p.text(
        center,
        Align2::CENTER_CENTER,
        initial,
        FontId::proportional(radius * 0.88),
        tint,
    );
}

pub(super) fn icon(ui: &egui::Ui, c: egui::Pos2, kind: &str, color: Color32) {
    let p = ui.painter();
    let stroke = Stroke::new(1.65, color);
    let at = |x, y| c + vec2(x, y);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(
            pts.iter().map(|&(x, y)| at(x, y)).collect(),
            stroke,
        ));
    };
    let tri = |x: f32, k: f32| {
        p.add(Shape::convex_polygon(
            vec![at(x - 5. * k, -7.), at(x + 6. * k, 0.), at(x - 5. * k, 7.)],
            color,
            Stroke::NONE,
        ));
    };
    match kind {
        "wave" => {
            for (i, h) in [3., 7., 11., 6., 9., 4.].into_iter().enumerate() {
                let x = (i as f32 - 2.5) * 4.;
                p.rect_filled(
                    Rect::from_center_size(at(x, 0.), vec2(2.6, h * 2.)),
                    2,
                    color,
                );
            }
        }
        "home" => line(&[
            (-8., -1.),
            (0., -8.),
            (8., -1.),
            (8., 7.),
            (3., 7.),
            (3., 1.),
            (-3., 1.),
            (-3., 7.),
            (-8., 7.),
            (-8., -1.),
        ]),
        "search" => {
            p.circle_stroke(at(-2., -2.), 6., stroke);
            line(&[(2.5, 2.5), (8., 8.)]);
        }
        "exit" => {
            line(&[(-1., -8.), (-7., -8.), (-7., 8.), (-1., 8.)]);
            line(&[(-2., 0.), (9., 0.)]);
            line(&[(4., -5.), (9., 0.), (4., 5.)]);
        }
        "close" => {
            line(&[(-5., -5.), (5., 5.)]);
            line(&[(-5., 5.), (5., -5.)]);
        }
        "disc" => {
            p.circle_stroke(c, 8., stroke);
            p.circle_stroke(c, 2.4, stroke);
        }
        "heart" | "liked" => {
            let pts: Vec<_> = (0..=48)
                .map(|i| {
                    let t = std::f32::consts::TAU * i as f32 / 48.;
                    at(
                        8. * t.sin().powi(3),
                        -1. - 0.5
                            * (13. * t.cos()
                                - 5. * (2. * t).cos()
                                - 2. * (3. * t).cos()
                                - (4. * t).cos()),
                    )
                })
                .collect();
            if kind == "liked" {
                // A single mesh avoids antialiasing internal triangle edges at the cusp.
                let mut mesh = egui::Mesh::default();
                mesh.colored_vertex(c, color);
                for point in &pts {
                    mesh.colored_vertex(*point, color);
                }
                for i in 1..pts.len() as u32 {
                    mesh.add_triangle(0, i, i + 1);
                }
                p.add(Shape::mesh(mesh));
            }
            p.add(Shape::line(pts, stroke));
        }
        "play" => tri(1., 1.),
        "pause" => {
            for x in [-3., 3.] {
                p.rect_filled(Rect::from_center_size(at(x, 0.), vec2(3.5, 14.)), 1, color);
            }
        }
        "prev" | "next" => {
            let k = if kind == "next" { 1. } else { -1. };
            tri(-k, k);
            line(&[(6. * k, -7.), (6. * k, 7.)]);
        }
        "speaker" => {
            line(&[
                (-8., -3.),
                (-5., -3.),
                (0., -7.),
                (0., 7.),
                (-5., 3.),
                (-8., 3.),
                (-8., -3.),
            ]);
            line(&[(3., -4.), (5., 0.), (3., 4.)]);
            line(&[(6., -7.), (9., 0.), (6., 7.)]);
        }
        "device" => {
            p.rect_stroke(
                Rect::from_center_size(at(0., -1.5), vec2(17., 11.)),
                2,
                stroke,
                StrokeKind::Middle,
            );
            line(&[(-5., 7.), (5., 7.)]);
        }
        "repeat" | "one" => {
            line(&[(-8., 1.), (-8., -4.), (-6., -6.), (7., -6.), (4., -9.)]);
            line(&[(8., -1.), (8., 4.), (6., 6.), (-7., 6.), (-4., 9.)]);
            if kind == "one" {
                p.text(
                    c,
                    egui::Align2::CENTER_CENTER,
                    "1",
                    FontId::proportional(10.),
                    color,
                );
            }
        }
        "shuffle" => {
            line(&[(-8., -5.), (-5., -5.), (4., 5.), (8., 5.), (5., 2.)]);
            line(&[(-8., 5.), (-5., 5.), (-2., 2.)]);
            line(&[(2., -2.), (5., -5.), (8., -5.), (5., -8.)]);
        }
        "arrow" => line(&[(-3., -6.), (3., 0.), (-3., 6.)]),
        "back" => line(&[(3., -6.), (-3., 0.), (3., 6.)]),
        "clock" => {
            p.circle_stroke(c, 7., stroke);
            line(&[(0., -4.), (0., 0.), (3., 2.)]);
        }
        _ => {}
    }
}

pub(super) fn mint_button(ui: &egui::Ui, rect: Rect, hovered: bool) {
    let painter = ui.painter();
    let radius = rect.height() / 2.;
    let color = if hovered {
        Color32::from_rgb(133, 255, 212)
    } else {
        MINT
    };
    painter.rect_filled(rect.expand(3.), radius + 3., color.gamma_multiply(0.13));
    painter.rect_filled(rect, radius, color);
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1., Color32::from_white_alpha(112)),
        StrokeKind::Inside,
    );
}

pub(super) fn button(
    ui: &mut egui::Ui,
    rect: Rect,
    id: &str,
    kind: &str,
    hint: &str,
    color: Color32,
) -> bool {
    let response = ui
        .interact(rect, ui.scope_id().with(id), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    focus(ui, &response, hint);
    let primary = id == "transport";
    if primary {
        mint_button(
            ui,
            rect.expand(if response.hovered() { 4. } else { 2. }),
            response.hovered(),
        );
    } else if response.hovered() || matches!(id, "submit" | "back") {
        let fill = if response.hovered() {
            Color32::from_white_alpha(40)
        } else {
            Color32::from_white_alpha(19)
        };
        ui.painter()
            .circle_filled(rect.center(), rect.height() * 0.5, fill);
        ui.painter().circle_stroke(
            rect.center(),
            rect.height() * 0.5,
            Stroke::new(1., Color32::from_white_alpha(32)),
        );
    }
    icon(
        ui,
        rect.center(),
        kind,
        if primary {
            INK
        } else if response.hovered() {
            TEXT_PRIMARY
        } else {
            color
        },
    );
    response.on_hover_text(hint).clicked()
}

pub(super) fn nav(
    ui: &mut egui::Ui,
    kind: &str,
    title: &str,
    active: bool,
    count: Option<usize>,
) -> bool {
    sidebar_link(ui, None, kind, title, active, count)
}

pub(super) fn sidebar_link(
    ui: &mut egui::Ui,
    indicator: Option<egui::layers::ShapeIdx>,
    kind: &str,
    title: &str,
    active: bool,
    count: Option<usize>,
) -> bool {
    let (r, res) = ui.allocate_exact_size(vec2(ui.available_width(), 40.), Sense::click());
    if active {
        let mut highlight = r;
        if indicator.is_some() {
            let y = ui.ctx().animate_value_with_time(
                egui::Id::unique("nav-indicator"),
                r.top(),
                ui.style().animation_time * 0.8,
            );
            highlight = r.translate(vec2(0., y - r.top()));
        }
        let shape = egui::epaint::RectShape::new(
            highlight,
            14,
            MINT.gamma_multiply(0.15),
            Stroke::new(1., MINT.gamma_multiply(0.32)),
            StrokeKind::Inside,
        );
        if let Some(index) = indicator {
            ui.painter().set(index, shape);
        } else {
            ui.painter().add(shape);
        }
    } else {
        let hover = ui.ctx().animate_bool_with_time(res.id, res.hovered(), 0.12);
        if hover > 0. {
            ui.painter()
                .rect_filled(r, 14, Color32::from_white_alpha((21. * hover) as u8));
        }
    }
    let color = if active {
        MINT
    } else if res.hovered() {
        TEXT_PRIMARY
    } else {
        TEXT_MUTED
    };
    icon(ui, r.left_center() + vec2(22., 0.), kind, color);
    label(
        ui,
        area(
            r,
            44.,
            0.,
            r.width() - if count.is_some() { 86. } else { 50. },
            40.,
        ),
        title,
        14.,
        if active { TEXT_PRIMARY } else { color },
    );
    if let Some(n) = count {
        ui.painter().text(
            r.right_center() - vec2(12., 0.),
            egui::Align2::RIGHT_CENTER,
            n.to_string(),
            FontId::proportional(12.),
            color,
        );
    }
    focus(ui, &res, title);
    res.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

pub(super) fn focus(ui: &egui::Ui, response: &egui::Response, title: &str) {
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    if response.has_focus() && !response.hovered() {
        ui.painter().rect_stroke(
            response.rect.expand(1.),
            8,
            Stroke::new(1.5, MINT),
            StrokeKind::Outside,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_fit_in_compact_layout_and_long_tracks_are_elided() {
        let ctx = egui::Context::default();
        apply_volna_theme(&ctx);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            for (name, size, width, truncated) in [
                ("Альбомы из любимых", 24., 450., false),
                ("Volna", 34., 98., false),
                ("Слушать", 14., 75., false),
                ("99:59", 11.5, 40., false),
                (
                    "Очень длинное название песни в узкой колонке",
                    15.,
                    150.,
                    true,
                ),
            ] {
                let job = label_job(name, size, TEXT_PRIMARY, width);
                let galley = ui.painter().layout_job(job);
                assert_eq!(galley.rows.len(), 1);
                assert_eq!(galley.elided, truncated, "{name}");
                assert!(galley.size().x <= width, "{name}");
            }
        });
        output.textures_delta.clear();
    }
}
