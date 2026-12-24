//! The execution plan of a statement as a tree with costs, shown in place of the grid for `EXPLAIN` results. The most
//! expensive steps and full table scans stand out; advice about indexes is listed underneath.

use egui::{Align2, Rect, RichText, Sense, Vec2, pos2};
use rbeaver_core::plan::PlanNode;
use rbeaver_ui::{Tokens, fonts};

use crate::fit::elided;

const ROW_H: f32 = 22.0;
/// A step with this share of the whole cost is worth a look / the main problem.
const NOTABLE: f64 = 0.25;
const MAJOR: f64 = 0.5;

fn amount(v: Option<f64>, digits: usize) -> String {
    v.map(|v| if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.digits$}") }).unwrap_or_default()
}

pub fn ui(ui: &mut egui::Ui, t: &Tokens, plan: &PlanNode) {
    let steps = plan.walk();
    let has = |f: fn(&PlanNode) -> bool| steps.iter().any(|(_, n)| f(n));
    // columns the engine has no numbers for are left out
    let mut numbers: Vec<(&str, f32)> = Vec::new();
    if has(|n| n.cost.is_some()) {
        numbers.push(("Cost", 110.0));
    }
    if has(|n| n.rows.is_some()) {
        numbers.push(("Rows", 80.0));
    }
    if has(|n| n.time.is_some()) {
        numbers.push(("Time, ms", 80.0));
    }
    let total = plan.cost.unwrap_or_else(|| plan.children.iter().filter_map(|c| c.cost).sum()).max(f64::MIN_POSITIVE);
    let font = egui::FontId::proportional(fonts::UI_SIZE);
    let width = ui.available_width();
    let fixed: f32 = numbers.iter().map(|(_, w)| w).sum();
    let has_details = has(|n| !n.details.is_empty());
    let op_w = if has_details { (width - fixed) * 0.55 } else { width - fixed };
    let right = |p: &egui::Painter, r: Rect, i: usize, text: &str, color| {
        let x = r.right() - numbers[i + 1..].iter().map(|(_, w)| w).sum::<f32>() - 8.0;
        p.text(pos2(x, r.center().y), Align2::RIGHT_CENTER, text, font.clone(), color);
    };

    ui.spacing_mut().item_spacing.y = 0.0;
    let (head, _) = ui.allocate_exact_size(Vec2::new(width, ROW_H), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(head, 0.0, t.elevated);
    p.text(pos2(head.left() + 8.0, head.center().y), Align2::LEFT_CENTER, "Operation", font.clone(), t.text);
    if has_details {
        p.text(pos2(head.left() + op_w, head.center().y), Align2::LEFT_CENTER, "Details", font.clone(), t.text);
    }
    for (i, (label, _)) in numbers.iter().enumerate() {
        right(&p, head, i, label, t.text);
    }
    p.hline(head.x_range(), head.bottom(), egui::Stroke::new(1.0, t.border));

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let p = ui.painter().clone();
        for (depth, n) in &steps {
            let (r, resp) = ui.allocate_exact_size(Vec2::new(width, ROW_H), Sense::hover());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &n.operation));
            if !ui.is_rect_visible(r) {
                continue;
            }
            if resp.hovered() {
                p.rect_filled(r, 0.0, t.elevated);
            }
            let share = n.own_cost().map_or(0.0, |c| c / total);
            let heat = if share >= MAJOR {
                Some(t.danger)
            } else if share >= NOTABLE {
                Some(t.warning)
            } else {
                None
            };
            let x = r.left() + 8.0 + *depth as f32 * 18.0;
            if *depth > 0 {
                // the elbow that ties a step to the one above it
                let line = egui::Stroke::new(1.0, t.border);
                p.vline(x - 10.0, r.top()..=r.center().y, line);
                p.hline(x - 10.0..=x - 3.0, r.center().y, line);
            }
            let color = heat.unwrap_or(if n.full_scan().is_some() { t.warning } else { t.text });
            let g = elided(&p, &n.operation, font.clone(), color, r.left() + op_w - x - 8.0);
            p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, color);
            if has_details {
                let g = elided(&p, &n.details.join(" · "), font.clone(), t.text_secondary, width - fixed - op_w - 8.0);
                p.galley(pos2(r.left() + op_w, r.center().y - g.size().y / 2.0), g, t.text_secondary);
            }
            for (i, (label, w)) in numbers.iter().enumerate() {
                let text = match *label {
                    "Cost" => {
                        // this step's own share of the whole, as a bar
                        let end = r.right() - numbers[i + 1..].iter().map(|(_, w)| w).sum::<f32>() - 4.0;
                        let bar = Rect::from_min_max(
                            pos2(end - (w - 8.0) * share.min(1.0) as f32, r.bottom() - 4.0),
                            pos2(end, r.bottom() - 2.0),
                        );
                        p.rect_filled(bar, 0.0, heat.unwrap_or(t.accent));
                        amount(n.cost, 2)
                    }
                    "Rows" => amount(n.rows, 0),
                    _ => amount(n.time, 3),
                };
                right(&p, r, i, &text, heat.unwrap_or(t.text));
            }
            resp.on_hover_ui(|ui| {
                ui.label(&n.operation);
                for d in &n.details {
                    ui.label(RichText::new(d).color(t.text_secondary));
                }
                if let Some(c) = n.own_cost() {
                    ui.label(format!("This step alone: {} ({:.0} % of the plan)", amount(Some(c), 2), 100.0 * c / total));
                }
            });
        }
        ui.add_space(10.0);
        for hint in plan.hints() {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new(hint).color(t.text_secondary));
            });
        }
    });
}
