//! Indicador de orientação dos eixos X, Y e Z no canto inferior direito da área de
//! visualização, oposto à árvore. É só pintura: não captura o mouse, e painéis e menus
//! (que ficam em camadas acima) o cobrem sem conflito.
use super::{Camera, Point3, egui, theme};
use nator_geometry::dot;

const SIZE: f32 = 76.;
const MARGIN: f32 = 12.;
const LENGTH: f32 = 26.;
const RADIUS: f32 = 8.;

/// Retângulo ocupado pelo indicador; vazio quando a área é pequena demais.
pub(super) fn rect(canvas: egui::Rect) -> egui::Rect {
    if canvas.width() < SIZE + 2. * MARGIN || canvas.height() < SIZE + 2. * MARGIN {
        return egui::Rect::NOTHING;
    }
    egui::Rect::from_min_size(
        canvas.right_bottom() - egui::vec2(SIZE + MARGIN, SIZE + MARGIN),
        egui::Vec2::splat(SIZE),
    )
}

/// Um eixo já projetado na tela, com a profundidade para ordenar a pintura.
struct Arm {
    label: &'static str,
    color: egui::Color32,
    tip: egui::Pos2,
    /// Positivo quando a ponta aponta para o observador.
    depth: f64,
}

fn arms(camera: &Camera, center: egui::Pos2) -> Vec<Arm> {
    let direction = camera.direction();
    let axes: [(&str, egui::Color32, Point3); 3] = [
        ("X", theme::axis_x(), [1., 0., 0.]),
        ("Y", theme::axis_y(), [0., 1., 0.]),
        ("Z", theme::axis_z(), [0., 0., 1.]),
    ];
    let mut arms: Vec<_> = axes
        .into_iter()
        .map(|(label, color, axis)| {
            let p = camera.axis_projection(axis);
            Arm {
                label,
                color,
                tip: center + egui::vec2(p[0] as f32, p[1] as f32) * LENGTH,
                depth: dot(axis, direction),
            }
        })
        .collect();
    // Do fundo para a frente: o eixo mais próximo do observador fica por cima.
    arms.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    arms
}

pub(super) fn show(ui: &egui::Ui, camera: &Camera, canvas: egui::Rect) {
    let area = rect(canvas);
    if !area.is_positive() {
        return;
    }
    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    let center = area.center();
    for arm in arms(camera, center) {
        // Eixos voltados para trás ficam mais claros, como na maioria dos CADs.
        let alpha = if arm.depth >= 0. { 1. } else { 0.55 };
        let color = arm.color.gamma_multiply(alpha);
        painter.line_segment([center, arm.tip], egui::Stroke::new(2., color));
        painter.circle_filled(arm.tip, RADIUS, color);
        painter.text(
            arm.tip,
            egui::Align2::CENTER_CENTER,
            arm.label,
            egui::FontId::proportional(11.),
            egui::Color32::WHITE,
        );
    }
    painter.circle_filled(center, 2.5, theme::muted());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sits_in_the_bottom_right_corner_and_hides_in_small_canvases() {
        let canvas = egui::Rect::from_min_size(egui::pos2(10., 20.), egui::vec2(800., 600.));
        let area = rect(canvas);
        assert!(canvas.contains_rect(area));
        assert!(area.right() > canvas.right() - 2. * MARGIN);
        assert!(area.bottom() > canvas.bottom() - 2. * MARGIN);
        assert!(
            !rect(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(50., 50.)
            ))
            .is_positive()
        );
    }

    #[test]
    fn nearest_axis_is_painted_last() {
        let camera = Camera::default();
        let arms = arms(&camera, egui::Pos2::ZERO);
        assert_eq!(arms.len(), 3);
        assert!(arms.windows(2).all(|pair| pair[0].depth <= pair[1].depth));
    }
}
