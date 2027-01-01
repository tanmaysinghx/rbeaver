//! Fitting DBeaver's fixed-metric toolbars and tab strips into narrow panels. At the reference size (1920×1080)
//! everything keeps its measured position; below that, things shrink or disappear instead of overlapping.

use std::ops::Range;
use std::sync::Arc;

use egui::{Color32, FontId, Galley, Painter};

/// Single-line text, cut with "…" to fit `max_w`.
pub fn elided(p: &Painter, text: &str, font: FontId, color: Color32, max_w: f32) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping { max_width: max_w.max(12.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    p.layout_job(job)
}

/// Results narrower than this hide the Value panel unless the user asks for it.
pub const VALUE_PANEL_MIN_RESULTS: f32 = 560.0;
const GRID_MIN: f32 = 200.0;
const VALUE_MIN: f32 = 120.0;

/// Value panel (default, max) width in a results area `w` wide; `strips` is what the vertical tab strips take.
pub fn value_panel_width(w: f32, strips: f32) -> (f32, f32) {
    let max = (w - strips - GRID_MIN).max(VALUE_MIN);
    ((w * 0.295).clamp(VALUE_MIN, 285.0).min(max), max)
}

/// Horizontal layout of the results filter row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FilterRow {
    /// Width of the query text (0 = icon only).
    pub query_w: f32,
    /// Filter box, relative to the row's left edge.
    pub box_left: f32,
    pub box_right: f32,
    /// Whether "Filter settings", "Back" and "Forward" fit.
    pub nav: bool,
}

pub fn filter_row(w: f32) -> FilterRow {
    const QUERY_MAX: f32 = 230.0;
    const QUERY_MIN: f32 = 60.0;
    const BOX_MIN: f32 = 200.0;
    // the query text gives way first, then the filter navigation buttons
    let query = |right: f32| (w - right - 40.0 - BOX_MIN).min(QUERY_MAX);
    let (right, nav) = if query(170.0 + 40.0) >= QUERY_MIN { (210.0, true) } else { (108.0, false) };
    let q = query(right);
    let query_w = if q >= QUERY_MIN { q } else { 0.0 };
    let box_left = if query_w > 0.0 { 40.0 + query_w } else { 46.0 };
    FilterRow { query_w, box_left, box_right: (w - right).max(box_left), nav }
}

/// Which toolbar groups are visible: drops groups in `drop_order` until the rest fit in `avail`.
pub fn visible_groups<const N: usize>(widths: [f32; N], drop_order: &[usize], avail: f32) -> [bool; N] {
    let mut on = [true; N];
    let mut total: f32 = widths.iter().sum();
    for &g in drop_order {
        if total <= avail {
            break;
        }
        on[g] = false;
        total -= widths[g];
    }
    on
}

/// Width of the Auto / Manual box.
pub const MODE_W: f32 = 88.0;

/// What the main toolbar shows at a given width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MainToolbar {
    pub ai: bool,
    pub dashboard: bool,
    /// Transaction log and read-only lock.
    pub tx_tools: bool,
    /// "Commit" / "Rollback" next to their icons.
    pub captions: bool,
    pub find: bool,
    /// Room for the active connection's name.
    pub name_w: f32,
}

/// `sql`, `tx` and `name` are the text widths of "SQL", of "Commit" + "Rollback", and of the connection's name.
pub fn main_toolbar(w: f32, sql: f32, tx: f32, name: f32) -> MainToolbar {
    // metrics of `tb`, `grip` and `separator` in app.rs
    const BTN: f32 = 26.0;
    const DROP: f32 = 42.0;
    const CAPTION: f32 = 8.0;
    const GRIP: f32 = 8.0;
    const SEP: f32 = 9.0;
    const NAME_MIN: f32 = 60.0;
    const SEARCH: f32 = 64.0; // the quick search at the right edge
    let connections = GRIP + DROP + SEP + 3.0 * BTN + SEP;
    let transactions = GRIP + 3.0 * DROP + GRIP + MODE_W;
    let base = connections + DROP + CAPTION + sql + transactions + GRIP + 54.0 + GRIP + SEARCH;
    let name_min = name.min(NAME_MIN);
    let widths = [base + name_min, DROP + SEP, 2.0 * DROP + GRIP, DROP + BTN, 2.0 * CAPTION + tx, DROP, name - name_min];
    // a long name gives way before anything that works, but after the buttons that don't
    let [_, ai, dashboard, tx_tools, captions, find, _] = visible_groups(widths, &[1, 2, 3, 6, 4, 5], w);
    let used = widths[0] - name_min
        + [(ai, 1), (dashboard, 2), (tx_tools, 3), (captions, 4), (find, 5)].iter().filter(|g| g.0).map(|g| widths[g.1]).sum::<f32>();
    MainToolbar { ai, dashboard, tx_tools, captions, find, name_w: (w - used).clamp(12.0, name.max(12.0)) }
}

/// Narrowest a long title's tab gets before tabs start moving into the » list ("<connection> Script-1" stays readable).
const TAB_MIN: f32 = 220.0;
/// Room for the "»12" button.
pub const TAB_MORE_W: f32 = 34.0;

/// Fit tabs of the given natural widths into `avail`: long titles shrink first; if that isn't enough, only a run of
/// tabs containing `active` is shown and the rest go to the » list. Returns the visible tabs and their widths.
pub fn tabs(natural: &[f32], active: usize, avail: f32) -> (Range<usize>, Vec<f32>) {
    if natural.is_empty() {
        return (0..0, Vec::new());
    }
    let min_w = |w: f32| w.min(TAB_MIN);
    let min_total: f32 = natural.iter().map(|w| min_w(*w)).sum();
    if min_total <= avail {
        return (0..natural.len(), shrink(natural, avail));
    }
    let avail = (avail - TAB_MORE_W).max(0.0);
    let active = active.min(natural.len() - 1);
    // show from the first tab, scrolled just far enough to include the active one
    let mut start = active;
    let mut used = min_w(natural[active]);
    while start > 0 && used + min_w(natural[start - 1]) <= avail {
        start -= 1;
        used += min_w(natural[start]);
    }
    let mut end = active + 1;
    while end < natural.len() && used + min_w(natural[end]) <= avail {
        used += min_w(natural[end]);
        end += 1;
    }
    (start..end, shrink(&natural[start..end], avail))
}

/// Cap the widest tabs at a common width so that all of them fit.
fn shrink(natural: &[f32], avail: f32) -> Vec<f32> {
    let mut sorted = natural.to_vec();
    sorted.sort_by(f32::total_cmp);
    let mut left = avail.max(0.0);
    let mut cap = f32::INFINITY;
    for (i, w) in sorted.iter().enumerate() {
        let share = left / (sorted.len() - i) as f32;
        if *w > share {
            cap = share;
            break;
        }
        left -= w;
    }
    natural.iter().map(|w| w.min(cap)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_panel_keeps_the_reference_width_and_leaves_room_for_the_grid() {
        assert_eq!(value_panel_width(970.0, 44.0).0, 285.0);
        for w in (300..1500).step_by(10) {
            let w = w as f32;
            let (def, max) = value_panel_width(w, 44.0);
            assert!(def <= max);
            if w >= VALUE_PANEL_MIN_RESULTS {
                assert!(w - 44.0 - max >= GRID_MIN - 0.01, "{w}");
            }
        }
    }

    #[test]
    fn filter_row_never_overlaps() {
        assert_eq!(filter_row(970.0), FilterRow { query_w: 230.0, box_left: 270.0, box_right: 760.0, nav: true });
        for w in 260..1500 {
            let f = filter_row(w as f32);
            assert!(f.box_left >= 40.0 + f.query_w, "{w}");
            assert!(f.box_right - f.box_left >= 100.0, "{w}: {f:?}");
            assert!(f.box_right <= w as f32 - 108.0, "{w}: {f:?}");
        }
    }

    #[test]
    fn main_toolbar_keeps_the_working_buttons() {
        let all = main_toolbar(1920.0, 25.0, 105.0, 110.0);
        assert_eq!(all, MainToolbar { ai: true, dashboard: true, tx_tools: true, captions: true, find: true, name_w: 110.0 });
        let min = main_toolbar(900.0, 25.0, 105.0, 110.0);
        assert!(!min.ai && !min.dashboard && !min.tx_tools && min.find, "{min:?}");
        assert!(min.name_w >= 60.0, "{min:?}");
        // a very long connection name is cut, whatever the window size
        assert!(main_toolbar(900.0, 25.0, 105.0, 2000.0).name_w < 300.0);
    }

    #[test]
    fn toolbar_groups_drop_in_order() {
        assert_eq!(visible_groups([50.0, 30.0, 40.0], &[1, 2], 200.0), [true, true, true]);
        assert_eq!(visible_groups([50.0, 30.0, 40.0], &[1, 2], 100.0), [true, false, true]);
        assert_eq!(visible_groups([50.0, 30.0, 40.0], &[1, 2], 10.0), [true, false, false]);
    }

    #[test]
    fn tabs_shrink_then_overflow_around_the_active_one() {
        // everything fits: natural widths
        assert_eq!(tabs(&[100.0, 200.0], 0, 400.0), (0..2, vec![100.0, 200.0]));
        // only the long title shrinks
        assert_eq!(tabs(&[100.0, 300.0], 0, 340.0), (0..2, vec![100.0, 240.0]));
        for n in 1..20 {
            for active in 0..n {
                let natural = vec![250.0; n];
                let (vis, w) = tabs(&natural, active, 500.0);
                assert!(vis.contains(&active));
                assert_eq!(vis.len(), w.len());
                let room = if vis.len() < n { 500.0 - TAB_MORE_W } else { 500.0 };
                assert!(w.iter().sum::<f32>() <= room + 0.01, "{n} tabs, active {active}");
            }
        }
        // the active tab stays visible even with no room
        assert_eq!(tabs(&[180.0; 3], 2, 40.0).0, 2..3);
    }
}
