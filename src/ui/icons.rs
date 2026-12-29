//! Íconos vectoriales minimalistas dibujados con `egui::Painter` sin dependencias SVG.

use eframe::egui::{Color32, Painter, Rect, Shape, Stroke, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    ShieldBolt,
    Refresh,
    Export,
    Search,
    Admin,
    Lock,
    Copy,
    FolderOpen,
    Restore,
    Warning,
    Sparkles,
    Trash,
}

pub fn paint(icon: Icon, painter: &Painter, rect: Rect, color: Color32) {
    let side = rect.width().min(rect.height());
    let square = Rect::from_center_size(rect.center(), vec2(side, side));
    let w = (side * 0.10).clamp(1.25, 2.0);
    let stroke = Stroke::new(w, color);
    let p = |x: f32, y: f32| pos2(square.left() + x * side, square.top() + y * side);

    match icon {
        Icon::ShieldBolt => {
            let shield = vec![
                p(0.50, 0.10),
                p(0.84, 0.22),
                p(0.82, 0.54),
                p(0.50, 0.88),
                p(0.18, 0.54),
                p(0.16, 0.22),
            ];
            painter.add(Shape::closed_line(shield, stroke));
            painter.line(
                vec![p(0.55, 0.28), p(0.38, 0.52), p(0.54, 0.52), p(0.44, 0.74)],
                stroke,
            );
        }
        Icon::Refresh => {
            painter.line(
                vec![
                    p(0.22, 0.45),
                    p(0.30, 0.25),
                    p(0.55, 0.20),
                    p(0.76, 0.32),
                    p(0.78, 0.52),
                ],
                stroke,
            );
            painter.line(vec![p(0.78, 0.20), p(0.78, 0.35), p(0.63, 0.35)], stroke);
            painter.line(
                vec![
                    p(0.78, 0.56),
                    p(0.68, 0.76),
                    p(0.45, 0.80),
                    p(0.24, 0.68),
                    p(0.22, 0.48),
                ],
                stroke,
            );
            painter.line(vec![p(0.22, 0.78), p(0.22, 0.63), p(0.37, 0.63)], stroke);
        }
        Icon::Export => {
            painter.line(
                vec![p(0.20, 0.58), p(0.20, 0.82), p(0.80, 0.82), p(0.80, 0.58)],
                stroke,
            );
            painter.line(vec![p(0.50, 0.62), p(0.50, 0.18)], stroke);
            painter.line(vec![p(0.32, 0.34), p(0.50, 0.16), p(0.68, 0.34)], stroke);
        }
        Icon::Search => {
            painter.circle_stroke(p(0.43, 0.43), side * 0.24, stroke);
            painter.line(vec![p(0.61, 0.61), p(0.84, 0.84)], stroke);
        }
        Icon::Admin => {
            let shield = vec![
                p(0.50, 0.12),
                p(0.82, 0.24),
                p(0.80, 0.55),
                p(0.50, 0.86),
                p(0.20, 0.55),
                p(0.18, 0.24),
            ];
            painter.add(Shape::closed_line(shield, stroke));
            painter.line(vec![p(0.36, 0.50), p(0.47, 0.62), p(0.66, 0.39)], stroke);
        }
        Icon::Lock => {
            painter.rect_stroke(
                Rect::from_min_max(p(0.24, 0.46), p(0.76, 0.84)),
                2.0,
                stroke,
                eframe::egui::StrokeKind::Middle,
            );
            painter.line(
                vec![p(0.34, 0.46), p(0.34, 0.26), p(0.66, 0.26), p(0.66, 0.46)],
                stroke,
            );
        }
        Icon::Copy => {
            painter.rect_stroke(
                Rect::from_min_max(p(0.34, 0.30), p(0.80, 0.82)),
                1.5,
                stroke,
                eframe::egui::StrokeKind::Middle,
            );
            painter.line(vec![p(0.62, 0.22), p(0.20, 0.22), p(0.20, 0.70)], stroke);
        }
        Icon::FolderOpen => {
            let pts = vec![
                p(0.14, 0.24),
                p(0.40, 0.24),
                p(0.48, 0.34),
                p(0.86, 0.34),
                p(0.86, 0.78),
                p(0.14, 0.78),
            ];
            painter.add(Shape::closed_line(pts, stroke));
        }
        Icon::Restore => {
            painter.line(vec![p(0.24, 0.38), p(0.24, 0.18), p(0.44, 0.18)], stroke);
            painter.line(
                vec![
                    p(0.26, 0.32),
                    p(0.50, 0.20),
                    p(0.76, 0.32),
                    p(0.78, 0.62),
                    p(0.52, 0.80),
                    p(0.26, 0.68),
                ],
                stroke,
            );
        }
        Icon::Warning => {
            let tri = vec![p(0.50, 0.14), p(0.86, 0.82), p(0.14, 0.82)];
            painter.add(Shape::closed_line(tri, stroke));
            painter.line(vec![p(0.50, 0.38), p(0.50, 0.58)], stroke);
            painter.circle_filled(p(0.50, 0.70), (side * 0.06).clamp(1.0, 1.8), color);
        }
        Icon::Sparkles => {
            painter.line(vec![p(0.46, 0.16), p(0.46, 0.78)], stroke);
            painter.line(vec![p(0.15, 0.47), p(0.77, 0.47)], stroke);
            painter.line(vec![p(0.72, 0.18), p(0.72, 0.34)], stroke);
            painter.line(vec![p(0.64, 0.26), p(0.80, 0.26)], stroke);
        }
        Icon::Trash => {
            painter.line(vec![p(0.20, 0.28), p(0.80, 0.28)], stroke);
            painter.line(vec![p(0.38, 0.16), p(0.62, 0.16)], stroke);
            painter.rect_stroke(
                Rect::from_min_max(p(0.28, 0.32), p(0.72, 0.84)),
                1.5,
                stroke,
                eframe::egui::StrokeKind::Middle,
            );
            painter.line(vec![p(0.42, 0.44), p(0.42, 0.72)], stroke);
            painter.line(vec![p(0.58, 0.44), p(0.58, 0.72)], stroke);
        }
    }
}
