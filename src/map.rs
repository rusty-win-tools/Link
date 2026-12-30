use crate::{
    graph::{Id, Node},
    index::Snapshot,
};
use pulse_ui::{
    self as ui, Palette,
    egui::{
        self, Align, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
    },
};

const ROW: f32 = 84.;
const PER_SIDE: usize = 5;

struct Canvas<'a> {
    ui: &'a Ui,
    palette: Palette,
}

impl Canvas<'_> {
    fn arrow(&self, start: Pos2, end: Pos2, color: Color32) {
        let mid = (start.x + end.x) * 0.5;
        let line = Stroke::new(1.7_f32, color);
        self.ui
            .painter()
            .add(egui::epaint::CubicBezierShape::from_points_stroke(
                [start, pos2(mid, start.y), pos2(mid, end.y), end],
                false,
                Color32::TRANSPARENT,
                line,
            ));
        for y in [-4., 4.] {
            self.ui
                .painter()
                .line_segment([end + vec2(-7., y), end], line);
        }
    }

    fn card(&self, rect: Rect, node: &Node, subtitle: &str, edge: Option<Id>) -> bool {
        let id = self.ui.make_persistent_id(("map", node.id, edge));
        let response = self.ui.interact(rect, id, Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                self.ui.is_enabled(),
                format!("{}, {subtitle}", node.title),
            )
        });
        let t = self.palette;
        let color = t.series[node.reference.kind() as usize];
        let painter = self.ui.painter();
        let highlighted = edge.is_none() || response.hovered() || response.has_focus();
        painter.rect_filled(rect, 10, if highlighted { t.hover } else { t.surface });
        painter.rect_stroke(
            rect,
            10,
            Stroke::new(if highlighted { 2_f32 } else { 1_f32 }, color),
            StrokeKind::Inside,
        );
        let inner = rect.shrink2(vec2(10., 0.));
        let row =
            |y: f32| Rect::from_center_size(inner.center() + vec2(0., y), vec2(inner.width(), 22.));
        ui::text(
            self.ui,
            row(-12.),
            &node.title,
            ui::bold(ui::BODY),
            t.ink,
            Align::Center,
        );
        ui::text(
            self.ui,
            row(12.),
            subtitle,
            FontId::proportional(ui::CAPTION),
            color,
            Align::Center,
        );
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!(
                "{}  ·  #{}\n{subtitle}\n{}",
                node.title,
                node.id,
                node.reference.location()
            ))
            .clicked()
    }
}

pub fn show(
    ui: &mut Ui,
    t: Palette,
    view: &Snapshot,
    focus: Id,
    relation: &str,
    page: &mut usize,
) -> Option<Id> {
    let (incoming, outgoing): (Vec<_>, Vec<_>) = view
        .edges("", relation, Some(focus))
        .into_iter()
        .partition(|&i| view.edge(i).to == focus);
    let pages = incoming.len().max(outgoing.len()).div_ceil(PER_SIDE).max(1);
    *page = (*page).min(pages - 1);
    if pages > 1 {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(*page > 0, egui::Button::new("Previous"))
                .clicked()
            {
                *page -= 1;
            }
            ui.label(format!("{} / {pages}", *page + 1));
            if ui
                .add_enabled(*page + 1 < pages, egui::Button::new("Next"))
                .clicked()
            {
                *page += 1;
            }
        });
    }
    let visible = |group: &[usize]| group.len().saturating_sub(*page * PER_SIDE).min(PER_SIDE);
    let rows = visible(&incoming).max(visible(&outgoing)).max(3);
    let (area, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), ROW * rows as f32 + 40.),
        Sense::hover(),
    );
    let canvas = Canvas { ui, palette: t };
    let column = (area.width() * 0.32).min(350.);
    let middle = (area.width() * 0.24).min(275.);
    let center = area.center() + vec2(0., 20.);
    let focus_rect = Rect::from_center_size(center, vec2(middle, 86.));
    let mut selected = None;
    for (left, group, label) in [
        (true, &incoming, "Backlinks"),
        (false, &outgoing, "Outgoing"),
    ] {
        let x = if left {
            area.left() + column * 0.5
        } else {
            area.right() - column * 0.5
        };
        let count = visible(group);
        ui.painter().text(
            pos2(x, area.top() + 14.),
            Align2::CENTER_CENTER,
            format!("{label}  ·  {}", group.len()),
            ui::bold(ui::BODY),
            t.sub,
        );
        if count == 0 {
            let caption = if group.is_empty() {
                "No links"
            } else {
                "On earlier pages"
            };
            ui.painter().text(
                pos2(x, center.y),
                Align2::CENTER_CENTER,
                caption,
                FontId::proportional(ui::CAPTION),
                t.sub,
            );
        }
        for (i, &pos) in group
            .iter()
            .skip(*page * PER_SIDE)
            .take(PER_SIDE)
            .enumerate()
        {
            let edge = view.edge(pos);
            let neighbor = view.endpoint(if left { edge.from } else { edge.to });
            let offset = i as f32 + 0.5 - count as f32 * 0.5;
            let rect = Rect::from_center_size(pos2(x, center.y + offset * ROW), vec2(column, 66.));
            let anchor_y = center.y + offset * 15.;
            let color = t.series[neighbor.reference.kind() as usize];
            if left {
                canvas.arrow(
                    rect.right_center(),
                    pos2(focus_rect.left(), anchor_y),
                    color,
                );
            } else {
                canvas.arrow(
                    pos2(focus_rect.right(), anchor_y),
                    rect.left_center(),
                    color,
                );
            }
            let text = format!("{} · {}", edge.relation, neighbor.reference.label());
            if canvas.card(rect, neighbor, &text, Some(edge.id)) {
                selected = Some(neighbor.id);
            }
        }
    }
    let node = view.endpoint(focus);
    if canvas.card(focus_rect, node, &node.reference.label(), None) {
        selected = Some(focus);
    }
    selected
}
