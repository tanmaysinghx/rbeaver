//! DBeaver's workbench layout (reference: `design/reference/dbeaver-26.3-linux/*-01-sql-editor.png`):
//!
//! ```text
//! ┌ Connections │ Projects ┐┌ <conn> Script ● │ orders ───────────┐┌ AI Chat ┐
//! │ navigator              ││ editor area                        ││         │
//! ├ Files ─────────────────┤│                                    ││         │
//! │ Bookmarks / Scripts …  ││                                    ││         │
//! └────────────────────────┘└────────────────────────────────────┘└─────────┘
//! ```
//!
//! Each stack has DBeaver's header: tabs (icon, title, ✕), the view's own toolbar, then minimise / maximise.
//! The selected tab carries a 2px highlight: blue in the focused stack, grey elsewhere (under the tab for views,
//! above it for editors). Minimise closes the stack's views (Window menu reopens them); maximise or double-clicking
//! a tab shows only that stack.

use std::collections::HashSet;

use egui::{Align2, Color32, Rect, Sense, Stroke, Vec2, pos2};
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Tokens, fonts, theme, widgets};

use crate::fit;
use crate::state::{AppState, Tab};

pub const HEADER_H: f32 = 33.0;
const GAP: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stack {
    /// Connections | Projects
    Left,
    Files,
    Editors,
    /// AI Chat
    Right,
}

pub struct Workbench {
    pub editors: Vec<Tab>,
    active_editor: Option<Tab>,
    pub left_active: Tab,
    open: HashSet<Tab>,
    pub maximized: Option<Stack>,
    pub focused: Stack,
}

impl Default for Workbench {
    fn default() -> Self {
        Self {
            editors: Vec::new(),
            active_editor: None,
            left_active: Tab::Navigator,
            open: [Tab::Navigator, Tab::Projects, Tab::Files, Tab::AiChat].into_iter().collect(),
            maximized: None,
            focused: Stack::Editors,
        }
    }
}

/// What a header asked for this frame.
#[derive(Default)]
struct HeaderOut {
    select: Option<Tab>,
    close: Option<Tab>,
    minimize: bool,
    maximize: bool,
    clicked: bool,
}

impl Workbench {
    /// Window ▸ Reset Perspective: default views, editors kept.
    pub fn reset(&mut self) {
        let editors = std::mem::take(&mut self.editors);
        let active = self.active_editor;
        *self = Self { editors, active_editor: active, ..Self::default() };
    }

    pub fn is_open(&self, tab: Tab) -> bool {
        self.open.contains(&tab)
    }

    pub fn toggle_view(&mut self, tab: Tab) {
        if !self.open.remove(&tab) {
            self.open.insert(tab);
            if matches!(tab, Tab::Navigator | Tab::Projects) {
                self.left_active = tab;
            }
        } else if self.left_active == tab {
            self.left_active = if tab == Tab::Navigator { Tab::Projects } else { Tab::Navigator };
        }
    }

    /// Make sure a view can be seen.
    pub fn show_view(&mut self, tab: Tab) {
        self.open.insert(tab);
        self.maximized = None;
    }

    /// The active editor-area tab (script, table, routine, ER diagram).
    pub fn active(&self) -> Option<Tab> {
        self.active_editor.filter(|t| self.editors.contains(t))
    }

    pub fn active_routine(&self) -> Option<u64> {
        match self.active() {
            Some(Tab::Routine(id)) => Some(id),
            _ => None,
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn has_tab(&self, tab: Tab) -> bool {
        self.editors.contains(&tab) || self.open.contains(&tab)
    }

    /// Activate `tab`, opening it in the editor area if needed.
    pub fn push(&mut self, tab: Tab) {
        if !self.editors.contains(&tab) {
            let at = self.active().and_then(|a| self.editors.iter().position(|t| *t == a)).map_or(self.editors.len(), |i| i + 1);
            self.editors.insert(at, tab);
        }
        self.active_editor = Some(tab);
        self.focused = Stack::Editors;
        if self.maximized.is_some_and(|m| m != Stack::Editors) {
            self.maximized = None;
        }
    }

    pub fn close(&mut self, tab: Tab) {
        if let Some(i) = self.editors.iter().position(|t| *t == tab) {
            self.editors.remove(i);
            if self.active_editor == Some(tab) {
                self.active_editor = self.editors.get(i.min(self.editors.len().saturating_sub(1))).copied();
            }
        }
    }

    pub fn editor_ids(&self) -> Vec<u64> {
        self.editors.iter().filter_map(|t| if let Tab::Editor(id) = t { Some(*id) } else { None }).collect()
    }
}

/// Draw the whole workbench into `ui`.
pub fn show(ui: &mut egui::Ui, s: &mut AppState, wb: &mut Workbench) {
    let t = theme::tokens(ui.ctx());
    let left_views: Vec<Tab> = [Tab::Navigator, Tab::Projects].into_iter().filter(|v| wb.is_open(*v)).collect();
    if !left_views.contains(&wb.left_active)
        && let Some(v) = left_views.first()
    {
        wb.left_active = *v;
    }
    let files = wb.is_open(Tab::Files);
    let right = wb.is_open(Tab::AiChat);
    let maximized = wb.maximized;
    let show_stack = move |st: Stack| maximized.is_none_or(|m| m == st);
    let gap = egui::Frame::new().fill(t.app_bg).inner_margin(egui::Margin::same(GAP as i8 / 2));

    if (!left_views.is_empty() || files) && show_stack(Stack::Left) | show_stack(Stack::Files) {
        let panel = egui::Panel::left("wb-left").resizable(true).frame(gap);
        // DBeaver's proportions (480 / 1920); never wider than a third of the window
        let w = ui.available_width();
        let panel = if wb.maximized.is_some() {
            panel.exact_size(w)
        } else {
            panel.default_size((w * 0.25).clamp(220.0, 480.0)).size_range(180.0..=(w * 0.45).max(200.0))
        };
        panel.show(ui, |ui| {
            if files && show_stack(Stack::Files) {
                let fp = egui::Panel::bottom("wb-files")
                    .resizable(true)
                    .frame(egui::Frame::new().inner_margin(egui::Margin { top: GAP as i8, ..Default::default() }));
                let fp = if wb.maximized == Some(Stack::Files) || left_views.is_empty() {
                    fp.exact_size(ui.available_height())
                } else {
                    fp.default_size((ui.available_height() * 0.3).clamp(120.0, 292.0))
                        .size_range(60.0..=(ui.available_height() * 0.8).max(80.0))
                };
                fp.show(ui, |ui| {
                    stack(ui, s, wb, t, Stack::Files, &[Tab::Files], Tab::Files);
                });
            }
            if !left_views.is_empty() && show_stack(Stack::Left) {
                egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
                    let active = wb.left_active;
                    stack(ui, s, wb, t, Stack::Left, &left_views, active);
                });
            }
        });
    }
    if right && show_stack(Stack::Right) {
        let panel = egui::Panel::right("wb-right").resizable(true).frame(gap);
        // DBeaver's proportions (430 / 1920)
        let w = ui.available_width();
        let panel = if wb.maximized.is_some() {
            panel.exact_size(w)
        } else {
            panel.default_size((w * 0.22).clamp(240.0, 430.0)).size_range(220.0..=(w * 0.45).max(240.0))
        };
        panel.show(ui, |ui| stack(ui, s, wb, t, Stack::Right, &[Tab::AiChat], Tab::AiChat));
    }
    if show_stack(Stack::Editors) {
        egui::CentralPanel::default().frame(gap).show(ui, |ui| {
            let tabs = wb.editors.clone();
            match wb.active() {
                Some(active) => stack(ui, s, wb, t, Stack::Editors, &tabs, active),
                None => empty_editor_area(ui, t),
            }
        });
    }
}

fn stack(ui: &mut egui::Ui, s: &mut AppState, wb: &mut Workbench, t: &Tokens, which: Stack, tabs: &[Tab], active: Tab) {
    let outer = ui.available_rect_before_wrap();
    // Claim the whole area. egui sizes a side panel from what its content allocates; painting without allocating
    // made the panel remember itself ~1 px smaller every frame, so it crept narrower with each repaint.
    ui.expand_to_include_rect(outer);
    ui.painter().rect_filled(outer, 0.0, t.panel);
    ui.painter().rect_stroke(outer, 0.0, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
    let focused = wb.focused == which;
    let editors = which == Stack::Editors;
    let header_rect = Rect::from_min_size(outer.min, Vec2::new(outer.width(), HEADER_H));
    let out =
        ui.scope_builder(egui::UiBuilder::new().max_rect(header_rect), |ui| header(ui, s, t, tabs, active, focused, editors, which)).inner;
    if let Some(tab) = out.select {
        if editors {
            wb.push(tab);
        } else if which == Stack::Left {
            wb.left_active = tab;
        }
        wb.focused = which;
    }
    if out.clicked {
        wb.focused = which;
    }
    if let Some(tab) = out.close {
        if editors {
            s.actions.push(crate::state::Action::CloseTab(tab));
        } else {
            wb.toggle_view(tab);
        }
    }
    if out.maximize {
        wb.maximized = if wb.maximized == Some(which) { None } else { Some(which) };
    }
    if out.minimize {
        if editors {
            wb.maximized = None;
        } else {
            for tab in tabs {
                if wb.is_open(*tab) {
                    wb.toggle_view(*tab);
                }
            }
        }
    }
    let body = Rect::from_min_max(pos2(outer.left() + 1.0, header_rect.bottom()), pos2(outer.right() - 1.0, outer.bottom() - 1.0));
    let resp = ui.scope_builder(egui::UiBuilder::new().max_rect(body).id_salt(("stack-body", format!("{which:?}"))), |ui| {
        ui.set_clip_rect(body);
        crate::app::tab_ui(ui, s, active);
    });
    if resp.response.contains_pointer() && ui.input(|i| i.pointer.any_pressed()) {
        wb.focused = which;
    }
}

#[allow(clippy::too_many_arguments)]
fn header(
    ui: &mut egui::Ui,
    s: &mut AppState,
    t: &Tokens,
    tabs: &[Tab],
    active: Tab,
    focused: bool,
    editors: bool,
    which: Stack,
) -> HeaderOut {
    let mut out = HeaderOut::default();
    let r = ui.max_rect();
    // first, so that it lies under the tabs and buttons: egui gives a click to the last widget under the pointer
    if ui.interact(r, ui.id().with("hdr-bg"), Sense::click()).clicked() {
        out.clicked = true;
    }
    let p = ui.painter().clone();
    p.rect_filled(r.shrink(1.0), 0.0, t.app_bg);
    p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, t.border));
    let font = egui::FontId::proportional(fonts::UI_SIZE);
    let mut x = r.left() + 1.0;
    let closable = |tab: Tab| editors || matches!(tab, Tab::Navigator | Tab::Files | Tab::AiChat) || tab == active;
    let pad = |tab: Tab| 8.0 + 16.0 + 6.0 + if closable(tab) { 22.0 } else { 10.0 };
    let titles: Vec<(Icon, String)> = tabs.iter().map(|tab| crate::app::tab_title(s, *tab)).collect();
    let natural: Vec<f32> = tabs
        .iter()
        .zip(&titles)
        .map(|(tab, (_, title))| pad(*tab) + p.layout_no_wrap(title.clone(), font.clone(), t.text).size().x)
        .collect();
    let at = tabs.iter().position(|tab| *tab == active).unwrap_or(0);
    // the view's own toolbar: (all buttons, the ones that work); the greyed ones go first when space is short
    let (all, working) = match which {
        Stack::Left => (3.0, 1.0),
        Stack::Files => (4.0, 1.0),
        Stack::Editors | Stack::Right => (0.0, 0.0),
    };
    let room = |buttons: f32| r.width() - 12.0 - (2.0 + buttons) * 27.0;
    let show_greyed = natural.iter().sum::<f32>() <= room(all);
    let show_working = show_greyed || natural.get(at).is_some_and(|w| *w <= room(working));
    let buttons = if show_greyed {
        all
    } else if show_working {
        working
    } else {
        0.0
    };
    let (visible, widths) = fit::tabs(&natural, at, room(buttons));
    for (i, w) in visible.clone().zip(widths) {
        let tab = tabs[i];
        let (icon, title) = (titles[i].0, &titles[i].1);
        let closable = closable(tab);
        let g = if w < natural[i] {
            fit::elided(&p, title, font.clone(), t.text, w - pad(tab))
        } else {
            p.layout_no_wrap(title.clone(), font.clone(), t.text)
        };
        let tr = Rect::from_min_size(pos2(x, r.top() + 1.0), Vec2::new(w, HEADER_H - 2.0));
        let resp = ui.interact(tr, ui.id().with(("tab", format!("{tab:?}"))), Sense::click());
        let selected = tab == active;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, title));
        if selected {
            p.rect_filled(tr, 0.0, t.tab_active);
            p.vline(tr.right() - 0.5, tr.y_range(), Stroke::new(1.0, t.border));
            if tr.left() > r.left() + 2.0 {
                p.vline(tr.left() + 0.5, tr.y_range(), Stroke::new(1.0, t.border));
            }
            let hl = if focused { t.focus } else { t.tab_highlight_inactive };
            let y = if editors { tr.top() } else { tr.bottom() - 2.0 };
            p.rect_filled(Rect::from_min_size(pos2(tr.left(), y), Vec2::new(tr.width(), 2.0)), 0.0, hl);
        }
        icons::paint(&p, Rect::from_center_size(pos2(tr.left() + 8.0 + 8.0, tr.center().y), Vec2::splat(16.0)), icon, t.accent);
        p.galley(pos2(tr.left() + 30.0, tr.center().y - g.size().y / 2.0), g.clone(), t.text);
        let dirty = editors && matches!(tab, Tab::Editor(id) if s.editors.get(&id).is_some_and(|d| d.is_dirty() || d.running));
        let cr = Rect::from_center_size(pos2(tr.right() - 12.0, tr.center().y), Vec2::splat(14.0));
        let cresp = ui.interact(
            cr.expand(3.0),
            ui.id().with(("close", format!("{tab:?}"))),
            if closable { Sense::click() } else { Sense::hover() },
        );
        cresp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, closable, format!("Close {title}")));
        if closable && (cresp.hovered() || (!dirty && (selected || resp.hovered()))) {
            icons::paint(&p, cr.shrink(2.0), Icon::Close, if cresp.hovered() { t.danger } else { t.text });
        } else if dirty {
            // DBeaver shows an unsaved script's dot where the close button sits until you hover it
            p.circle_filled(cr.center(), 3.5, t.text);
        }
        if closable && cresp.clicked() {
            out.close = Some(tab);
        }
        if resp.clicked() {
            out.select = Some(tab);
        }
        if resp.double_clicked() {
            out.maximize = true;
        }
        resp.context_menu(|ui| {
            widgets::menu(ui);
            if ui.button("Close").clicked() {
                out.close = Some(tab);
                ui.close();
            }
            if ui.button(if editors { "Maximize" } else { "Maximize view" }).clicked() {
                out.maximize = true;
                ui.close();
            }
        });
        if w < natural[i] {
            resp.on_hover_text(title);
        }
        x = tr.right();
    }
    // DBeaver's » list with the tabs that don't fit
    if visible.len() < tabs.len() {
        let hidden = tabs.len() - visible.len();
        let br = Rect::from_min_size(pos2(x, r.top() + 1.0), Vec2::new(fit::TAB_MORE_W, HEADER_H - 2.0));
        let resp = ui.interact(br, ui.id().with("tab-list"), Sense::click()).on_hover_text("Show List");
        if resp.hovered() {
            p.rect_filled(br.shrink(3.0), t.radius, t.hover);
        }
        p.text(br.center(), Align2::CENTER_CENTER, format!("»{hidden}"), font.clone(), t.text);
        egui::Popup::menu(&resp).show(|ui| {
            widgets::menu(ui);
            for (i, tab) in tabs.iter().enumerate().filter(|(i, _)| !visible.contains(i)) {
                if ui.push_id(i, |ui| ui.button(&titles[i].1)).inner.clicked() {
                    out.select = Some(*tab);
                }
            }
        });
    }
    // right side: minimise / maximise, then the view's own toolbar to their left
    let mut rx = r.right() - 6.0;
    // view toolbar buttons that RBeaver can't act on yet are drawn disabled, like DBeaver's greyed actions
    let mut btn = |icon: Icon, tip: &str, color: Color32, enabled: bool| -> bool {
        if !(if enabled { show_working } else { show_greyed }) {
            return false;
        }
        let br = Rect::from_center_size(pos2(rx - 12.0, r.center().y), Vec2::splat(22.0));
        rx -= 27.0;
        let resp =
            ui.interact(br, ui.id().with(("hdr-btn", tip)), if enabled { Sense::click() } else { Sense::hover() }).on_hover_text(tip);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, tip));
        if resp.hovered() && enabled {
            p.rect_filled(br, t.radius, t.hover);
        }
        icons::paint(&p, br.shrink(4.0), icon, if enabled { color } else { t.icon_secondary });
        resp.clicked()
    };
    if btn(Icon::Maximize, "Maximize", t.text, true) {
        out.maximize = true;
    }
    if btn(Icon::Minimize, "Minimize", t.text, true) {
        out.minimize = true;
    }
    match which {
        Stack::Left => {
            btn(Icon::Kebab, "View Menu", t.icon, false);
            btn(Icon::Link, "Link with Editor", t.icon_secondary, false);
            if btn(Icon::CollapseAll, "Collapse All", t.accent, true) {
                s.expanded.retain(|k| k.starts_with("nav:") || k.starts_with("files/") || k.starts_with("projects/"));
            }
        }
        Stack::Files => {
            btn(Icon::Link, "Link with Editor", t.icon_secondary, false);
            btn(Icon::Plus, "Create New Folder", t.accent, false);
            if btn(Icon::CollapseAll, "Collapse All", t.accent, true) {
                s.expanded.retain(|k| !k.starts_with("files/"));
            }
            btn(Icon::Gear, "Configure Columns", t.accent, false);
        }
        Stack::Editors | Stack::Right => {}
    }
    out
}

/// DBeaver's empty editor area: key-assist hints in the centre.
fn empty_editor_area(ui: &mut egui::Ui, t: &Tokens) {
    let r = ui.available_rect_before_wrap();
    ui.expand_to_include_rect(r);
    let p = ui.painter();
    p.rect_filled(r, 0.0, t.app_bg);
    p.rect_stroke(r, 0.0, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
    let font = egui::FontId::proportional(fonts::UI_SIZE);
    let hints = [
        ("New Database Connection", "Shift+Ctrl+N", Some(13)),
        ("Last edited SQL script", "Ctrl+Enter", None),
        ("Open File...", "Ctrl+O", None),
        ("Show Key Assist", "Shift+Ctrl+L", None),
        ("Find Actions", "Ctrl+3", None),
    ];
    let line_h = 17.0;
    let top = r.center().y - hints.len() as f32 * line_h / 2.0;
    for (i, (label, keys, mnemonic)) in hints.into_iter().enumerate() {
        let y = top + i as f32 * line_h + line_h / 2.0;
        let lr = p.text(pos2(r.center().x - 4.0, y), Align2::RIGHT_CENTER, label, font.clone(), t.text_muted);
        p.text(pos2(r.center().x + 4.0, y), Align2::LEFT_CENTER, keys, font.clone(), t.text_muted);
        if let Some(m) = mnemonic {
            let pre: String = label.chars().take(m).collect();
            let ch: String = label.chars().skip(m).take(1).collect();
            let x0 = p.layout_no_wrap(pre, font.clone(), t.text).size().x;
            let cw = p.layout_no_wrap(ch, font.clone(), t.text).size().x;
            p.hline((lr.left() + x0)..=(lr.left() + x0 + cw), lr.bottom() - 1.0, Stroke::new(1.0, t.text_muted));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editors_push_focus_and_close_to_neighbour() {
        let mut wb = Workbench::default();
        assert_eq!(wb.active(), None);
        wb.push(Tab::Editor(1));
        wb.push(Tab::Editor(2));
        wb.push(Tab::Table(3));
        assert_eq!(wb.active(), Some(Tab::Table(3)));
        wb.push(Tab::Editor(1));
        assert_eq!(wb.editors.len(), 3);
        assert_eq!(wb.active(), Some(Tab::Editor(1)));
        wb.close(Tab::Editor(1));
        assert_eq!(wb.active(), Some(Tab::Editor(2)));
        assert_eq!(wb.editor_ids(), vec![2]);
    }

    #[test]
    fn views_toggle_and_reset() {
        let mut wb = Workbench::default();
        assert!(wb.is_open(Tab::AiChat));
        wb.toggle_view(Tab::Navigator);
        assert!(!wb.is_open(Tab::Navigator));
        assert_eq!(wb.left_active, Tab::Projects);
        wb.push(Tab::Editor(7));
        wb.reset();
        assert!(wb.is_open(Tab::Navigator));
        assert_eq!(wb.active(), Some(Tab::Editor(7)));
    }
}
