//! Stroke icons drawn with the painter on a 16-unit grid (same artwork as the FigCraft file).
//! No image assets and no icon font: they scale crisply and take their colour from tokens.

use egui::{Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, pos2};
use rbeaver_core::Engine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Play,
    Script,
    Plan,
    Stop,
    Plus,
    Refresh,
    Collapse,
    Search,
    ChevronRight,
    ChevronDown,
    Table,
    View,
    Folder,
    Function,
    Database,
    Schema,
    Index,
    Key,
    Column,
    Check,
    Undo,
    Close,
    Filter,
    File,
    Save,
    Trash,
    Download,
    Clock,
    Diagram,
    Minus,
    Info,
    // ---- DBeaver workbench (our own drawings in DBeaver's style)
    /// Toolbar drag handle (column of dots).
    Grip,
    /// Vertical "more" menu.
    Kebab,
    /// Database connection plug.
    Plug,
    /// New connection: plug with a plus (plus drawn in the accent colour by `paint2`).
    PlugAdd,
    /// Invalidate / reconnect.
    Reconnect,
    /// Disconnect: plug with a slash.
    Disconnect,
    /// "AI" lettering.
    Ai,
    /// SQL script (scroll).
    SqlScroll,
    Commit,
    Rollback,
    /// Transaction mode ("T" with lines).
    TxMode,
    /// Dashboards (gauge).
    Gauge,
    /// Database tasks.
    Tasks,
    /// Transaction log (clock with arrow).
    TxLog,
    Lock,
    Minimize,
    Maximize,
    /// Link with editor (two arrows).
    Link,
    /// Collapse all (two bars).
    CollapseAll,
    Gear,
    Panels,
    Grid,
    /// Plain-text results (I-beam).
    TextView,
    Record,
    RowEdit,
    RowAdd,
    RowCopy,
    RowDelete,
    First,
    Prev,
    Next,
    Last,
    Export,
    FetchAll,
    Console,
    Attach,
    Send,
    NewConversation,
    /// Execute in new tab: play with a small plus.
    PlayAdd,
    Problems,
    FormatSql,
    Outline,
    /// Filled folder (navigator / Files view).
    FolderFilled,
    /// Fullscreen / maximize results.
    Expand,
    /// Filled dot inside a ring (grid corner: record mode).
    Target,
    Bookmark,
}

/// Paint `icon` into `rect` (any size; drawn on a 16×16 grid).
pub fn paint(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height()) / 16.0;
    let o = rect.center() - Vec2::splat(8.0 * s);
    let p = |x: f32, y: f32| -> Pos2 { o + Vec2::new(x * s, y * s) };
    let st = Stroke::new(1.4 * s.max(0.8), color);
    let line = |pts: &[(f32, f32)]| Shape::line(pts.iter().map(|&(x, y)| p(x, y)).collect(), st);
    let closed = |pts: &[(f32, f32)]| Shape::closed_line(pts.iter().map(|&(x, y)| p(x, y)).collect(), st);
    let filled = |pts: &[(f32, f32)]| Shape::convex_polygon(pts.iter().map(|&(x, y)| p(x, y)).collect(), color, Stroke::NONE);
    let rect_shape = |x0: f32, y0: f32, x1: f32, y1: f32| {
        Shape::rect_stroke(Rect::from_min_max(p(x0, y0), p(x1, y1)), 1.0 * s, st, egui::StrokeKind::Middle)
    };
    let circle = |x: f32, y: f32, r: f32| Shape::circle_stroke(p(x, y), r * s, st);
    let shapes: Vec<Shape> = match icon {
        Icon::Play => vec![filled(&[(4.5, 3.0), (13.0, 8.0), (4.5, 13.0)])],
        Icon::Script => vec![
            line(&[(2.0, 3.5), (8.0, 3.5)]),
            line(&[(2.0, 7.0), (6.0, 7.0)]),
            line(&[(2.0, 10.5), (6.0, 10.5)]),
            filled(&[(8.5, 6.0), (14.0, 9.5), (8.5, 13.0)]),
        ],
        Icon::Plan => vec![
            line(&[(2.0, 13.5), (14.0, 13.5)]),
            line(&[(4.5, 13.5), (4.5, 8.0)]),
            line(&[(8.0, 13.5), (8.0, 3.5)]),
            line(&[(11.5, 13.5), (11.5, 10.0)]),
        ],
        Icon::Stop => vec![Shape::rect_filled(Rect::from_min_max(p(4.0, 4.0), p(12.0, 12.0)), 1.0 * s, color)],
        Icon::Plus => vec![line(&[(8.0, 3.0), (8.0, 13.0)]), line(&[(3.0, 8.0), (13.0, 8.0)])],
        Icon::Refresh => {
            let pts: Vec<Pos2> = (0..=20)
                .map(|i| -> Pos2 {
                    let a = -0.6 + i as f32 * 0.25;
                    p(8.0 + 5.0 * a.cos(), 8.0 + 5.0 * a.sin())
                })
                .collect();
            vec![Shape::line(pts, st), line(&[(13.5, 2.5), (13.0, 5.5), (10.0, 5.0)])]
        }
        Icon::Collapse => vec![line(&[(3.0, 4.5), (13.0, 4.5)]), line(&[(3.0, 8.0), (13.0, 8.0)]), line(&[(3.0, 11.5), (13.0, 11.5)])],
        Icon::Search => vec![circle(7.0, 7.0, 4.3), line(&[(10.3, 10.3), (14.0, 14.0)])],
        Icon::ChevronRight => vec![line(&[(6.0, 4.0), (10.0, 8.0), (6.0, 12.0)])],
        Icon::ChevronDown => vec![line(&[(4.0, 6.0), (8.0, 10.0), (12.0, 6.0)])],
        Icon::Table => vec![rect_shape(2.0, 3.0, 14.0, 13.0), line(&[(2.0, 6.5), (14.0, 6.5)]), line(&[(6.5, 6.5), (6.5, 13.0)])],
        Icon::View => {
            let top: Vec<(f32, f32)> = (0..=12)
                .map(|i| {
                    let x = 1.5 + i as f32 * 13.0 / 12.0;
                    (x, 8.0 - 4.5 * (1.0 - ((x - 8.0) / 6.5).powi(2)).max(0.0).sqrt())
                })
                .collect();
            let mut pts = top.clone();
            pts.extend(top.iter().rev().map(|&(x, y)| (x, 16.0 - y)));
            vec![closed(&pts), circle(8.0, 8.0, 2.0)]
        }
        Icon::Folder => vec![closed(&[(2.0, 4.0), (6.0, 4.0), (7.5, 5.5), (14.0, 5.5), (14.0, 12.5), (2.0, 12.5)])],
        Icon::Function => vec![
            line(&[(11.0, 2.5), (9.5, 2.5), (8.2, 3.5), (8.0, 4.5), (8.0, 11.5), (7.8, 12.8), (6.5, 13.5), (5.0, 13.5)]),
            line(&[(5.5, 7.0), (10.5, 7.0)]),
        ],
        Icon::Database => vec![
            Shape::ellipse_stroke(p(8.0, 4.0), Vec2::new(5.0 * s, 1.8 * s), st),
            line(&[(3.0, 4.0), (3.0, 12.0)]),
            line(&[(13.0, 4.0), (13.0, 12.0)]),
            line(&[(3.0, 12.0), (4.5, 13.3), (8.0, 13.8), (11.5, 13.3), (13.0, 12.0)]),
        ],
        Icon::Schema => {
            vec![rect_shape(2.5, 2.5, 7.0, 7.0), rect_shape(9.0, 9.0, 13.5, 13.5), line(&[(4.75, 7.0), (4.75, 11.25), (9.0, 11.25)])]
        }
        Icon::Index => vec![
            line(&[(3.0, 3.5), (13.0, 3.5)]),
            line(&[(3.0, 6.5), (10.0, 6.5)]),
            line(&[(3.0, 9.5), (13.0, 9.5)]),
            line(&[(3.0, 12.5), (8.0, 12.5)]),
        ],
        Icon::Key => vec![circle(5.5, 6.5, 3.0), line(&[(7.6, 8.6), (14.0, 14.0)]), line(&[(11.5, 11.9), (13.0, 10.4)])],
        Icon::Column => vec![rect_shape(5.0, 2.5, 11.0, 13.5), line(&[(5.0, 6.0), (11.0, 6.0)])],
        Icon::Check => vec![line(&[(3.0, 8.5), (6.5, 12.0), (13.0, 4.5)])],
        Icon::Undo => vec![
            line(&[(5.5, 3.5), (2.5, 6.5), (5.5, 9.5)]),
            line(&[(2.5, 6.5), (10.0, 6.5), (12.5, 7.6), (13.5, 10.0), (12.5, 12.4), (10.0, 13.5), (6.5, 13.5)]),
        ],
        Icon::Close => vec![line(&[(4.0, 4.0), (12.0, 12.0)]), line(&[(12.0, 4.0), (4.0, 12.0)])],
        Icon::Filter => vec![closed(&[(2.0, 3.0), (14.0, 3.0), (9.5, 8.5), (9.5, 13.0), (6.5, 11.5), (6.5, 8.5)])],
        Icon::File => {
            vec![closed(&[(4.0, 2.0), (9.5, 2.0), (12.5, 5.0), (12.5, 14.0), (4.0, 14.0)]), line(&[(9.5, 2.0), (9.5, 5.0), (12.5, 5.0)])]
        }
        Icon::Save => vec![
            closed(&[(3.0, 2.5), (11.0, 2.5), (13.5, 5.0), (13.5, 13.5), (3.0, 13.5)]),
            line(&[(5.5, 2.5), (5.5, 6.0), (10.0, 6.0), (10.0, 2.5)]),
        ],
        Icon::Trash => vec![
            line(&[(3.0, 4.5), (13.0, 4.5)]),
            line(&[(6.0, 4.5), (6.0, 2.5), (10.0, 2.5), (10.0, 4.5)]),
            line(&[(4.5, 4.5), (5.2, 13.5), (10.8, 13.5), (11.5, 4.5)]),
        ],
        Icon::Download => {
            vec![line(&[(8.0, 2.5), (8.0, 10.5)]), line(&[(4.5, 7.5), (8.0, 11.0), (11.5, 7.5)]), line(&[(3.0, 13.5), (13.0, 13.5)])]
        }
        Icon::Clock => vec![circle(8.0, 8.0, 5.5), line(&[(8.0, 4.8), (8.0, 8.0), (10.4, 9.6)])],
        Icon::Diagram => vec![
            rect_shape(2.0, 2.5, 7.0, 6.5),
            rect_shape(9.0, 9.5, 14.0, 13.5),
            rect_shape(9.0, 2.5, 14.0, 6.5),
            line(&[(7.0, 4.5), (9.0, 4.5)]),
            line(&[(4.5, 6.5), (4.5, 11.5), (9.0, 11.5)]),
        ],
        Icon::Minus => vec![line(&[(3.0, 8.0), (13.0, 8.0)])],
        Icon::Info => vec![circle(8.0, 8.0, 5.5), line(&[(8.0, 7.2), (8.0, 11.2)]), line(&[(8.0, 4.8), (8.0, 5.4)])],
        Icon::Grip => (0..4).map(|i| Shape::circle_filled(p(8.0, 2.5 + i as f32 * 3.6), 0.8 * s, color)).collect(),
        Icon::Kebab => (0..3).map(|i| Shape::circle_filled(p(8.0, 3.5 + i as f32 * 4.5), 1.1 * s, color)).collect(),
        Icon::Plug | Icon::PlugAdd => vec![
            line(&[(6.0, 2.0), (6.0, 5.5)]),
            line(&[(10.0, 2.0), (10.0, 5.5)]),
            closed(&[(4.0, 5.5), (12.0, 5.5), (12.0, 8.0), (10.0, 11.0), (6.0, 11.0), (4.0, 8.0)]),
            line(&[(8.0, 11.0), (8.0, 14.5)]),
        ],
        Icon::Reconnect => vec![
            line(&[(3.0, 7.0), (3.5, 4.8), (5.5, 3.2), (8.0, 2.8), (10.5, 3.4), (12.3, 5.0)]),
            line(&[(12.6, 2.6), (12.6, 5.4), (9.8, 5.4)]),
            line(&[(13.0, 9.0), (12.5, 11.2), (10.5, 12.8), (8.0, 13.2), (5.5, 12.6), (3.7, 11.0)]),
            line(&[(3.4, 13.4), (3.4, 10.6), (6.2, 10.6)]),
        ],
        Icon::Disconnect => vec![
            line(&[(6.0, 2.0), (6.0, 5.5)]),
            line(&[(10.0, 2.0), (10.0, 5.5)]),
            closed(&[(4.0, 5.5), (12.0, 5.5), (12.0, 8.0), (10.0, 11.0), (6.0, 11.0), (4.0, 8.0)]),
            line(&[(8.0, 11.0), (8.0, 14.5)]),
            line(&[(2.0, 14.0), (14.0, 2.0)]),
        ],
        Icon::Ai => vec![
            line(&[(1.5, 13.0), (5.0, 3.0), (8.5, 13.0)]),
            line(&[(2.9, 9.5), (7.1, 9.5)]),
            line(&[(12.0, 3.0), (12.0, 13.0)]),
            line(&[(10.5, 3.0), (13.5, 3.0)]),
            line(&[(10.5, 13.0), (13.5, 13.0)]),
        ],
        Icon::SqlScroll => vec![
            closed(&[(4.0, 2.0), (12.5, 2.0), (12.5, 12.0), (10.5, 14.0), (3.0, 14.0), (4.0, 12.5)]),
            line(&[(6.5, 5.5), (10.5, 5.5)]),
            line(&[(6.5, 8.0), (10.5, 8.0)]),
            line(&[(6.5, 10.5), (9.0, 10.5)]),
        ],
        Icon::Commit => vec![
            line(&[
                (4.5, 11.5),
                (2.5, 11.0),
                (1.8, 9.0),
                (3.0, 7.2),
                (4.8, 7.0),
                (5.8, 4.8),
                (8.5, 4.0),
                (10.8, 5.2),
                (11.6, 7.0),
                (13.6, 7.6),
                (14.3, 9.6),
                (13.2, 11.3),
                (11.5, 11.5),
            ]),
            line(&[(8.0, 14.0), (8.0, 8.5)]),
            line(&[(6.0, 10.5), (8.0, 8.5), (10.0, 10.5)]),
        ],
        Icon::Rollback => vec![
            closed(&[(3.5, 2.0), (9.5, 2.0), (12.5, 5.0), (12.5, 14.0), (3.5, 14.0)]),
            line(&[(9.5, 2.0), (9.5, 5.0), (12.5, 5.0)]),
            line(&[(6.0, 8.0), (10.0, 8.0), (10.0, 11.5)]),
            line(&[(7.5, 6.5), (6.0, 8.0), (7.5, 9.5)]),
        ],
        Icon::TxMode => vec![
            line(&[(2.0, 3.0), (10.0, 3.0)]),
            line(&[(6.0, 3.0), (6.0, 13.0)]),
            line(&[(11.0, 7.0), (14.5, 7.0)]),
            line(&[(11.0, 10.0), (14.5, 10.0)]),
            line(&[(11.0, 13.0), (14.5, 13.0)]),
        ],
        Icon::Gauge => {
            let arc: Vec<Pos2> = (0..=16)
                .map(|i| std::f32::consts::PI * (1.0 + i as f32 / 16.0))
                .map(|a| p(8.0 + 6.0 * a.cos(), 11.0 + 6.0 * a.sin()))
                .collect();
            vec![Shape::line(arc, st), line(&[(2.0, 11.0), (14.0, 11.0)]), line(&[(8.0, 11.0), (11.0, 6.5)])]
        }
        Icon::Tasks => vec![
            rect_shape(2.5, 2.5, 7.0, 7.0),
            rect_shape(9.0, 2.5, 13.5, 7.0),
            rect_shape(2.5, 9.0, 13.5, 13.5),
            line(&[(8.0, 9.0), (8.0, 13.5)]),
        ],
        Icon::TxLog => vec![
            line(&[
                (2.5, 8.0),
                (3.2, 5.0),
                (5.5, 2.9),
                (8.5, 2.5),
                (11.4, 3.6),
                (13.3, 6.2),
                (13.5, 9.2),
                (12.2, 11.9),
                (9.6, 13.4),
                (6.6, 13.4),
                (4.2, 12.0),
            ]),
            line(&[(1.2, 6.4), (2.5, 8.2), (4.3, 6.8)]),
            line(&[(8.0, 5.2), (8.0, 8.4), (10.4, 9.8)]),
        ],
        Icon::Lock => vec![
            rect_shape(3.5, 7.0, 12.5, 14.0),
            line(&[(5.5, 7.0), (5.5, 4.5), (6.4, 2.9), (8.0, 2.3), (9.6, 2.9), (10.5, 4.5), (10.5, 5.5)]),
            line(&[(8.0, 9.5), (8.0, 11.5)]),
        ],
        Icon::Minimize => vec![Shape::rect_filled(Rect::from_min_max(p(3.0, 6.5), p(13.0, 8.5)), 0.0, color)],
        Icon::Maximize => vec![rect_shape(3.0, 3.5, 13.0, 13.0), line(&[(3.0, 5.5), (13.0, 5.5)])],
        Icon::Link => vec![
            line(&[(2.5, 6.0), (12.5, 6.0)]),
            line(&[(10.0, 3.5), (12.5, 6.0), (10.0, 8.5)]),
            line(&[(13.5, 10.5), (3.5, 10.5)]),
            line(&[(6.0, 8.0), (3.5, 10.5), (6.0, 13.0)]),
        ],
        Icon::CollapseAll => vec![line(&[(2.5, 6.0), (13.5, 6.0)]), line(&[(2.5, 9.5), (13.5, 9.5)]), line(&[(4.5, 12.0), (11.5, 12.0)])],
        Icon::Gear => {
            let mut v: Vec<Shape> = vec![circle(8.0, 8.0, 2.2)];
            let teeth: Vec<Pos2> = (0..=32)
                .map(|i| {
                    let a = i as f32 * std::f32::consts::TAU / 32.0;
                    let r = if (i / 2) % 2 == 0 { 6.3 } else { 4.9 };
                    p(8.0 + r * a.cos(), 8.0 + r * a.sin())
                })
                .collect();
            v.push(Shape::line(teeth, st));
            v
        }
        Icon::Panels => vec![rect_shape(2.0, 2.5, 14.0, 13.5), line(&[(10.0, 2.5), (10.0, 13.5)]), line(&[(11.5, 5.5), (12.5, 5.5)])],
        Icon::Grid => vec![
            rect_shape(2.0, 2.5, 14.0, 13.5),
            line(&[(2.0, 6.2), (14.0, 6.2)]),
            line(&[(2.0, 9.8), (14.0, 9.8)]),
            line(&[(6.0, 2.5), (6.0, 13.5)]),
            line(&[(10.0, 2.5), (10.0, 13.5)]),
        ],
        Icon::TextView => vec![
            line(&[(5.0, 2.5), (11.0, 2.5)]),
            line(&[(8.0, 2.5), (8.0, 13.5)]),
            line(&[(5.0, 13.5), (11.0, 13.5)]),
            line(&[(2.5, 9.0), (4.0, 10.5), (2.5, 12.0)]),
        ],
        Icon::Record => vec![
            rect_shape(2.0, 2.5, 14.0, 13.5),
            line(&[(4.0, 5.5), (7.0, 5.5)]),
            line(&[(9.0, 5.5), (12.0, 5.5)]),
            line(&[(4.0, 8.0), (7.0, 8.0)]),
            line(&[(9.0, 8.0), (12.0, 8.0)]),
            line(&[(4.0, 10.5), (7.0, 10.5)]),
            line(&[(9.0, 10.5), (12.0, 10.5)]),
        ],
        Icon::RowEdit => vec![
            line(&[(2.0, 4.0), (10.0, 4.0)]),
            line(&[(2.0, 7.5), (7.0, 7.5)]),
            line(&[(2.0, 11.0), (5.0, 11.0)]),
            closed(&[(7.5, 13.5), (8.0, 11.0), (12.5, 6.5), (14.5, 8.5), (10.0, 13.0)]),
        ],
        Icon::RowAdd => vec![
            line(&[(2.0, 4.0), (14.0, 4.0)]),
            line(&[(2.0, 7.5), (9.0, 7.5)]),
            line(&[(12.0, 8.0), (12.0, 14.0)]),
            line(&[(9.0, 11.0), (15.0, 11.0)]),
        ],
        Icon::RowCopy => {
            vec![rect_shape(2.0, 2.0, 10.0, 7.0), rect_shape(6.0, 9.0, 14.0, 14.0), line(&[(4.0, 7.0), (4.0, 11.5), (6.0, 11.5)])]
        }
        Icon::RowDelete => vec![
            line(&[(2.0, 4.0), (14.0, 4.0)]),
            line(&[(2.0, 7.5), (8.0, 7.5)]),
            line(&[(9.5, 8.5), (14.5, 13.5)]),
            line(&[(14.5, 8.5), (9.5, 13.5)]),
        ],
        Icon::First => vec![line(&[(4.0, 3.5), (4.0, 12.5)]), line(&[(11.5, 3.5), (7.0, 8.0), (11.5, 12.5)])],
        Icon::Prev => vec![line(&[(10.5, 3.5), (6.0, 8.0), (10.5, 12.5)])],
        Icon::Next => vec![line(&[(5.5, 3.5), (10.0, 8.0), (5.5, 12.5)])],
        Icon::Last => vec![line(&[(12.0, 3.5), (12.0, 12.5)]), line(&[(4.5, 3.5), (9.0, 8.0), (4.5, 12.5)])],
        Icon::Export => vec![
            line(&[(8.0, 11.0), (8.0, 2.5)]),
            line(&[(5.0, 5.5), (8.0, 2.5), (11.0, 5.5)]),
            line(&[(3.0, 9.0), (3.0, 13.5), (13.0, 13.5), (13.0, 9.0)]),
        ],
        Icon::FetchAll => {
            vec![line(&[(3.0, 2.5), (13.0, 2.5)]), line(&[(8.0, 5.0), (8.0, 13.5)]), line(&[(4.5, 10.0), (8.0, 13.5), (11.5, 10.0)])]
        }
        Icon::Console => {
            vec![rect_shape(1.5, 3.0, 14.5, 13.5), line(&[(4.0, 6.5), (6.5, 8.5), (4.0, 10.5)]), line(&[(8.0, 11.0), (11.5, 11.0)])]
        }
        Icon::Attach => vec![line(&[
            (10.5, 5.0),
            (10.5, 11.5),
            (9.5, 13.5),
            (8.0, 14.2),
            (6.5, 13.5),
            (5.5, 11.5),
            (5.5, 3.8),
            (6.4, 2.2),
            (7.8, 1.8),
            (8.4, 2.6),
            (8.5, 4.0),
            (8.5, 11.0),
        ])],
        Icon::Send => vec![closed(&[(2.0, 2.5), (14.5, 8.0), (2.0, 13.5), (4.5, 8.0)]), line(&[(4.5, 8.0), (9.0, 8.0)])],
        Icon::NewConversation => {
            let mut v: Vec<Shape> = Vec::new();
            for i in 0..6 {
                let a = 2.0 + i as f32 * 2.2;
                v.push(line(&[(a, 2.5), (a + 1.0, 2.5)]));
                v.push(line(&[(a, 13.5), (a + 1.0, 13.5)]));
                v.push(line(&[(2.5, a), (2.5, a + 1.0)]));
                v.push(line(&[(13.5, a), (13.5, a + 1.0)]));
            }
            v.push(rect_shape(5.5, 5.5, 10.5, 10.5));
            v
        }
        Icon::PlayAdd => {
            vec![filled(&[(3.0, 2.5), (10.5, 7.0), (3.0, 11.5)]), line(&[(12.0, 10.0), (12.0, 15.0)]), line(&[(9.5, 12.5), (14.5, 12.5)])]
        }
        Icon::Problems => vec![
            closed(&[(3.0, 2.0), (9.0, 2.0), (12.0, 5.0), (12.0, 9.5)]),
            line(&[(3.0, 2.0), (3.0, 14.0), (8.5, 14.0)]),
            Shape::rect_filled(Rect::from_min_max(p(9.5, 10.0), p(14.5, 15.0)), 1.0 * s, color),
        ],
        Icon::FormatSql => vec![
            closed(&[(3.5, 2.0), (9.5, 2.0), (12.5, 5.0), (12.5, 14.0), (3.5, 14.0)]),
            line(&[(6.5, 7.0), (5.5, 8.5), (5.5, 10.5), (6.5, 12.0)]),
            line(&[(9.5, 7.0), (10.5, 8.5), (10.5, 10.5), (9.5, 12.0)]),
        ],
        Icon::Outline => vec![
            rect_shape(2.0, 2.5, 5.5, 6.0),
            line(&[(7.5, 4.2), (14.0, 4.2)]),
            rect_shape(2.0, 9.5, 5.5, 13.0),
            line(&[(7.5, 9.5), (14.0, 9.5)]),
            line(&[(7.5, 12.5), (12.0, 12.5)]),
        ],
        Icon::FolderFilled => vec![Shape::convex_polygon(
            [(1.5, 3.5), (6.0, 3.5), (7.5, 5.0), (14.5, 5.0), (14.5, 13.0), (1.5, 13.0)].iter().map(|&(x, y)| p(x, y)).collect(),
            color,
            Stroke::NONE,
        )],
        Icon::Expand => vec![
            line(&[(2.5, 6.0), (2.5, 2.5), (6.0, 2.5)]),
            line(&[(10.0, 2.5), (13.5, 2.5), (13.5, 6.0)]),
            line(&[(13.5, 10.0), (13.5, 13.5), (10.0, 13.5)]),
            line(&[(6.0, 13.5), (2.5, 13.5), (2.5, 10.0)]),
        ],
        Icon::Target => vec![circle(8.0, 8.0, 5.0), Shape::circle_filled(p(8.0, 8.0), 2.6 * s, color)],
        Icon::Bookmark => vec![closed(&[(4.0, 2.0), (12.0, 2.0), (12.0, 14.0), (8.0, 10.5), (4.0, 14.0)])],
    };
    painter.extend(shapes);
}

/// Paint a two-colour icon: the base in `color`, the badge (e.g. the plus of `PlugAdd`) in `accent`.
pub fn paint2(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32, accent: Color32) {
    paint(painter, rect, icon, color);
    let s = rect.width().min(rect.height()) / 16.0;
    let o = rect.center() - Vec2::splat(8.0 * s);
    let p = |x: f32, y: f32| -> Pos2 { o + Vec2::new(x * s, y * s) };
    let st = Stroke::new(1.6 * s.max(0.8), accent);
    if icon == Icon::PlugAdd {
        painter.line_segment([p(12.0, 9.5), p(12.0, 14.5)], st);
        painter.line_segment([p(9.5, 12.0), p(14.5, 12.0)], st);
    }
}

/// Allocate a fixed square and draw `icon` in it (no interaction).
pub fn icon(ui: &mut Ui, icon: Icon, color: Color32, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui.painter(), rect, icon, color);
    resp
}

/// A flat toolbar button: icon, optional caption, hover background, tooltip.
pub fn tool_button(ui: &mut Ui, ic: Icon, color: Color32, caption: Option<&str>, tooltip: &str, enabled: bool) -> Response {
    let t = crate::theme::tokens(ui.ctx());
    let font = crate::fonts::mono(11.0);
    let caption_galley = caption.map(|c| ui.painter().layout_no_wrap(c.to_owned(), font, t.text_muted));
    let w = 30.0 + caption_galley.as_ref().map(|g| g.size().x + 6.0).unwrap_or(0.0) - if caption.is_some() { 4.0 } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, caption.unwrap_or(tooltip)));
    if resp.hovered() && enabled {
        ui.painter().rect_filled(rect, t.radius, t.elevated);
    }
    let color = if enabled { color } else { t.text_muted.gamma_multiply(0.6) };
    let ir = Rect::from_center_size(pos2(rect.left() + 15.0, rect.center().y), Vec2::splat(16.0));
    paint(ui.painter(), ir, ic, color);
    if let Some(g) = caption_galley {
        ui.painter().galley(pos2(ir.right() + 6.0, rect.center().y - g.size().y / 2.0), g, t.text_muted);
    }
    resp.on_hover_text(tooltip)
}

/// Draw a crisp vector database engine badge (scales smoothly from 16px navigator icons
/// up to 48px+ dialog cards). Colours come strictly from `docs/VISION.md` tokens.
pub fn engine_badge(p: &egui::Painter, rect: Rect, e: Engine, t: &crate::Tokens) {
    let (bg, fg) = match e {
        Engine::Postgres => (t.engine_pg, t.engine_fg),
        Engine::MySql => (t.engine_mysql, t.engine_fg),
        Engine::MariaDb => (t.engine_maria, t.engine_fg),
        Engine::Sqlite => (t.engine_sqlite, t.engine_fg),
        Engine::ClickHouse => (t.engine_ch, t.engine_ch_fg),
        Engine::SqlServer => (t.engine_mssql, t.engine_fg),
        Engine::DuckDb => (t.engine_duckdb, t.engine_duckdb_fg),
        Engine::Oracle => (t.engine_oracle, t.engine_fg),
    };
    let radius = (rect.width() * 0.22).max(3.0);
    p.rect_filled(rect, radius, bg);
    // Subtle rim on dark badges (e.g. DuckDB on Pro theme) so they separate cleanly from cards.
    if e == Engine::DuckDb {
        p.rect_stroke(rect, radius, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
    }

    // Normalized 24x24 icon coordinate space inside the tile.
    let s = rect.width().min(rect.height()) / 24.0;
    let o = rect.center() - Vec2::splat(12.0 * s);
    let pt = |x: f32, y: f32| -> Pos2 { o + Vec2::new(x * s, y * s) };
    let sw = (1.6 * s).max(1.0);
    let st = Stroke::new(sw, fg);
    let bg_st = Stroke::new((1.1 * s).max(0.8), bg);

    let bezier = |p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32), n: usize| -> Vec<Pos2> {
        (0..=n)
            .map(|i| {
                let u = i as f32 / n as f32;
                let inv = 1.0 - u;
                let x = inv.powi(3) * p0.0 + 3.0 * inv.powi(2) * u * p1.0 + 3.0 * inv * u.powi(2) * p2.0 + u.powi(3) * p3.0;
                let y = inv.powi(3) * p0.1 + 3.0 * inv.powi(2) * u * p1.1 + 3.0 * inv * u.powi(2) * p2.1 + u.powi(3) * p3.1;
                pt(x, y)
            })
            .collect()
    };

    match e {
        Engine::Postgres => {
            // Smooth elephant profile: rounded ear, domed skull, curved trunk, eye dot.
            p.add(Shape::ellipse_filled(pt(8.0, 10.6), Vec2::new(3.5 * s, 4.9 * s), fg));
            p.add(Shape::ellipse_filled(pt(13.5, 9.5), Vec2::new(4.3 * s, 4.3 * s), fg));
            // Subtle ear crease separating ear from head
            let crease = bezier((10.6, 7.1), (11.5, 9.5), (11.4, 12.2), (10.1, 14.3), 10);
            p.add(Shape::line(crease, bg_st));
            // Smooth curving trunk (tapered tip via round end cap circle)
            let trunk = bezier((15.4, 11.4), (17.2, 14.8), (16.4, 18.8), (13.3, 18.8), 14);
            let tw = (2.5 * s).max(1.5);
            p.add(Shape::line(trunk, Stroke::new(tw, fg)));
            p.circle_filled(pt(13.3, 18.8), tw * 0.5, fg);
            // Small tusk
            let tusk = bezier((13.0, 13.0), (11.6, 14.5), (11.0, 15.8), (11.1, 16.8), 8);
            p.add(Shape::line(tusk, Stroke::new((1.2 * s).max(0.8), fg)));
            // Crisp eye
            p.circle_filled(pt(14.3, 8.8), (0.95 * s).max(0.7), bg);
        }
        Engine::MySql => {
            // Smooth leaping dolphin silhouette with dorsal fin and forked tail.
            let body = bezier((5.0, 15.8), (8.2, 7.6), (16.0, 7.4), (18.6, 16.8), 18);
            p.add(Shape::line(body, Stroke::new((2.5 * s).max(1.5), fg)));
            // Rounded nose tip
            p.circle_filled(pt(5.0, 15.8), (1.15 * s).max(0.8), fg);
            // Dorsal fin
            p.add(Shape::convex_polygon(vec![pt(11.3, 9.4), pt(14.3, 5.4), pt(14.2, 9.9)], fg, Stroke::NONE));
            // Tail fluke
            p.add(Shape::line(vec![pt(18.6, 16.8), pt(16.6, 18.9)], Stroke::new((1.6 * s).max(1.0), fg)));
            p.add(Shape::line(vec![pt(18.6, 16.8), pt(20.6, 15.5)], Stroke::new((1.6 * s).max(1.0), fg)));
            // Inner belly highlight wave
            let wave = bezier((7.8, 15.8), (10.8, 13.2), (13.6, 13.4), (15.8, 15.8), 10);
            p.add(Shape::line(wave, Stroke::new((1.15 * s).max(0.75), fg)));
            // Eye dot
            p.circle_filled(pt(8.6, 11.4), (0.75 * s).max(0.55), bg);
        }
        Engine::MariaDb => {
            // Smooth sea-lion silhouette over a crisp wave arc.
            p.circle_filled(pt(9.2, 8.2), 2.8 * s, fg);
            // Snout pointing left
            p.add(Shape::line(vec![pt(7.2, 8.1), pt(4.6, 9.2)], Stroke::new((1.8 * s).max(1.1), fg)));
            p.circle_filled(pt(4.6, 9.2), (0.85 * s).max(0.6), fg);
            // Graceful arched neck and back
            let spine = bezier((10.1, 9.5), (10.5, 13.5), (14.2, 15.6), (19.0, 14.8), 14);
            let sw_body = (3.2 * s).max(1.8);
            p.add(Shape::line(spine, Stroke::new(sw_body, fg)));
            p.circle_filled(pt(19.0, 14.8), sw_body * 0.45, fg);
            // Flipper accent
            p.add(Shape::line(vec![pt(11.6, 13.8), pt(9.8, 16.8)], Stroke::new((1.7 * s).max(1.0), fg)));
            // Wave crest
            let wave = bezier((4.6, 18.7), (9.0, 16.8), (14.8, 19.6), (19.4, 17.8), 14);
            p.add(Shape::line(wave, Stroke::new((1.25 * s).max(0.8), fg)));
            // Crisp eye
            p.circle_filled(pt(8.3, 7.6), (0.78 * s).max(0.55), bg);
        }
        Engine::Sqlite => {
            // Rounded document sheet with a crisp diagonal feather/quill plume.
            let sheet = Rect::from_min_max(pt(4.8, 5.2), pt(15.6, 19.2));
            p.rect_stroke(sheet, 2.0 * s, Stroke::new((1.5 * s).max(1.0), fg), egui::StrokeKind::Middle);
            // Data lines inside sheet
            for y in [9.2, 12.6, 16.0] {
                p.line_segment([pt(7.2, y), pt(12.2, y)], Stroke::new((1.1 * s).max(0.7), fg));
            }
            // Diagonal feather plume sweeping across top-right corner
            let plume = [pt(11.8, 14.4), pt(14.2, 8.2), pt(18.6, 4.4), pt(20.0, 6.2), pt(17.8, 11.0), pt(13.2, 15.0)];
            p.add(Shape::convex_polygon(plume.to_vec(), fg, Stroke::NONE));
            p.line_segment([pt(19.0, 5.2), pt(9.4, 18.2)], bg_st);
            p.line_segment([pt(11.8, 14.4), pt(8.8, 19.0)], Stroke::new((1.3 * s).max(0.9), fg));
        }
        Engine::ClickHouse => {
            // Iconic 5 vertical bars (far-right bar is shorter/centered like ClickHouse's mark).
            let bars: [(f32, f32, f32); 5] = [(4.6, 5.6, 18.4), (8.1, 5.6, 18.4), (11.6, 5.6, 18.4), (15.1, 5.6, 18.4), (18.6, 9.6, 14.4)];
            let bw = (2.1 * s).max(1.3);
            for (x, y0, y1) in bars {
                let r = Rect::from_min_max(pt(x - 1.05, y0), pt(x + 1.05, y1));
                p.rect_filled(r, (bw * 0.25).max(0.5), fg);
            }
        }
        Engine::SqlServer => {
            // Classic 3-tier database cylinder stack.
            let rx = 6.2 * s;
            let ry = 2.0 * s;
            // Lower arcs + side walls
            p.line_segment([pt(5.8, 7.6), pt(5.8, 16.6)], st);
            p.line_segment([pt(18.2, 7.6), pt(18.2, 16.6)], st);
            p.add(Shape::ellipse_filled(pt(12.0, 7.6), Vec2::new(rx, ry), fg));
            for y in [10.6, 13.6, 16.6] {
                let arc: Vec<Pos2> = (0..=14)
                    .map(|i| {
                        let a = std::f32::consts::PI * (i as f32 / 14.0);
                        pt(12.0 + 6.2 * a.cos(), y + 2.0 * a.sin())
                    })
                    .collect();
                p.add(Shape::line(arc, st));
            }
        }
        Engine::Oracle => {
            // Wide rounded ring.
            let ring = Rect::from_min_max(pt(4.0, 7.2), pt(20.0, 16.8));
            p.rect_stroke(ring, 4.8 * s, Stroke::new((2.6 * s).max(1.4), fg), egui::StrokeKind::Inside);
        }
        Engine::DuckDb => {
            // DuckDB emblem: bright yellow duck head + rounded bill + wing stripe.
            p.circle_filled(pt(10.0, 12.0), 5.6 * s, fg);
            let bill = Rect::from_center_size(pt(16.6, 12.0), Vec2::new(5.6 * s, 2.8 * s));
            p.rect_filled(bill, 1.4 * s, fg);
            p.circle_filled(pt(11.4, 10.6), (1.05 * s).max(0.7), bg);
            // Subtle bottom ripple
            let bar = Rect::from_center_size(pt(12.0, 19.2), Vec2::new(10.0 * s, 1.4 * s));
            p.rect_filled(bar, 0.7 * s, fg);
        }
    }
}
