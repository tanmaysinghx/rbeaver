//! Keyboard handling shared by the trees (Connections, Files, Projects): the arrow keys move and expand, Enter opens.

use egui::{EventFilter, Id, Key, Modifiers};

/// One visible row, in the order on screen.
pub struct Row {
    pub key: String,
    pub depth: usize,
    /// None = nothing to expand.
    pub open: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Select(String),
    Toggle(String),
    Open(String),
}

/// What `key` does to the tree while `selected` is the current row.
fn step(rows: &[Row], selected: Option<&str>, key: Key, page: usize) -> Option<Step> {
    let select = |i: usize| rows.get(i).map(|r| Step::Select(r.key.clone()));
    let Some(at) = selected.and_then(|s| rows.iter().position(|r| r.key == s)) else {
        return if key == Key::End { select(rows.len().checked_sub(1)?) } else { select(0) };
    };
    let row = &rows[at];
    match key {
        Key::ArrowUp => select(at.saturating_sub(1)),
        Key::ArrowDown => select((at + 1).min(rows.len() - 1)),
        Key::PageUp => select(at.saturating_sub(page)),
        Key::PageDown => select((at + page).min(rows.len() - 1)),
        Key::Home => select(0),
        Key::End => select(rows.len() - 1),
        Key::ArrowRight => match row.open {
            Some(false) => Some(Step::Toggle(row.key.clone())),
            Some(true) => rows.get(at + 1).filter(|r| r.depth > row.depth).map(|r| Step::Select(r.key.clone())),
            None => None,
        },
        Key::ArrowLeft if row.open == Some(true) => Some(Step::Toggle(row.key.clone())),
        Key::ArrowLeft => rows[..at].iter().rev().find(|r| r.depth < row.depth).map(|r| Step::Select(r.key.clone())),
        Key::Enter => Some(Step::Open(row.key.clone())),
        _ => None,
    }
}

/// Make the area `rect` a keyboard target. Call before the rows; a click on a row should `focus` it.
pub fn area(ui: &egui::Ui, id: Id, rect: egui::Rect) {
    let r = ui.interact(rect, id, egui::Sense::focusable_noninteractive());
    let filter = EventFilter { vertical_arrows: true, horizontal_arrows: true, ..Default::default() };
    if r.has_focus() {
        ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
    }
}

pub fn focus(ctx: &egui::Context, id: Id) {
    ctx.memory_mut(|m| m.request_focus(id));
}

/// The step the keyboard asks for this frame, if the tree has the keyboard.
pub fn keys(ui: &egui::Ui, id: Id, rows: &[Row], selected: Option<&str>, page: usize) -> Option<Step> {
    const KEYS: [Key; 9] =
        [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight, Key::PageUp, Key::PageDown, Key::Home, Key::End, Key::Enter];
    if rows.is_empty() || !ui.memory(|m| m.has_focus(id)) {
        return None;
    }
    let key = ui.input_mut(|i| KEYS.into_iter().find(|k| i.consume_key(Modifiers::NONE, *k)))?;
    let out = step(rows, selected, key, page.max(1));
    if matches!(out, Some(Step::Select(_))) {
        ui.data_mut(|d| d.insert_temp(id, true));
    }
    out
}

/// Whether the selected row has to be scrolled into view: the keyboard moved the selection. Asks once.
pub fn reveal(ui: &egui::Ui, id: Id) -> bool {
    ui.data_mut(|d| d.remove_temp::<bool>(id)).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_move_expand_and_collapse() {
        let row = |key: &str, depth, open| Row { key: key.into(), depth, open };
        let rows = [row("a", 0, Some(true)), row("a/b", 1, Some(false)), row("a/c", 1, None), row("d", 0, None)];
        let go = |at: &str, key| step(&rows, Some(at), key, 2);
        let select = |k: &str| Some(Step::Select(k.into()));
        assert_eq!(go("a", Key::ArrowDown), select("a/b"));
        assert_eq!(go("d", Key::ArrowDown), select("d"));
        assert_eq!(go("a", Key::ArrowRight), select("a/b"));
        assert_eq!(go("a/b", Key::ArrowRight), Some(Step::Toggle("a/b".into())));
        assert_eq!(go("a/c", Key::ArrowRight), None);
        assert_eq!(go("a/c", Key::ArrowLeft), select("a"));
        assert_eq!(go("a", Key::ArrowLeft), Some(Step::Toggle("a".into())));
        assert_eq!(go("a", Key::PageDown), select("a/c"));
        assert_eq!(go("a/c", Key::Enter), Some(Step::Open("a/c".into())));
        assert_eq!(step(&rows, None, Key::ArrowDown, 2), select("a"));
        assert_eq!(step(&rows, Some("gone"), Key::End, 2), select("d"));
    }
}
