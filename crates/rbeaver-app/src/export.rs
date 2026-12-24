//! Exporting a result: copy to the clipboard, or save to a file (CSV / TSV / JSON /
//! Markdown / SQL INSERT / XLSX) through the native save dialog.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use rbeaver_core::export::{self, Format};
use rbeaver_core::{Engine, QueryResult, Value};

use crate::worker::Event;

/// Write `rows` of `r` as an Excel workbook.
pub fn write_xlsx(path: &Path, r: &QueryResult, rows: &[usize]) -> Result<(), String> {
    use rust_xlsxwriter::{Format as CellFormat, Workbook};
    let mut book = Workbook::new();
    let sheet = book.add_worksheet();
    let bold = CellFormat::new().set_bold();
    let e = |e: rust_xlsxwriter::XlsxError| e.to_string();
    for (c, col) in r.columns.iter().enumerate() {
        sheet.write_string_with_format(0, c as u16, &col.name, &bold).map_err(e)?;
    }
    for (i, &ri) in rows.iter().enumerate() {
        let row = (i + 1) as u32;
        for (c, v) in r.shown_row(ri).enumerate() {
            let c = c as u16;
            match v.as_ref() {
                Value::Null => {}
                Value::Bool(b) => {
                    sheet.write_boolean(row, c, *b).map_err(e)?;
                }
                Value::Int(n) => {
                    sheet.write_number(row, c, *n as f64).map_err(e)?;
                }
                Value::Float(f) => {
                    sheet.write_number(row, c, *f).map_err(e)?;
                }
                other => {
                    sheet.write_string(row, c, other.to_string()).map_err(e)?;
                }
            }
        }
    }
    sheet.set_freeze_panes(1, 0).map_err(e)?;
    sheet.autofit();
    book.save(path).map_err(e)
}

/// File kinds offered by "Save as".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Text(Format),
    Xlsx,
}

impl FileKind {
    pub const ALL: [FileKind; 6] = [
        FileKind::Text(Format::Csv),
        FileKind::Text(Format::Tsv),
        FileKind::Text(Format::Json),
        FileKind::Text(Format::Markdown),
        FileKind::Text(Format::SqlInsert),
        FileKind::Xlsx,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FileKind::Text(f) => f.label(),
            FileKind::Xlsx => "Excel (XLSX)",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            FileKind::Text(f) => f.extension(),
            FileKind::Xlsx => "xlsx",
        }
    }
}

/// Write `rows` of `r` to `path` in the given format.
pub fn write_file(path: &Path, kind: FileKind, r: &QueryResult, rows: &[usize], table: &str, engine: Engine) -> Result<(), String> {
    match kind {
        FileKind::Text(f) => std::fs::write(path, export::render(r, rows, f, table, engine)).map_err(|e| e.to_string()),
        FileKind::Xlsx => write_xlsx(path, r, rows),
    }
}

/// Ask where to save (native dialog, off the UI thread), write, and report with a toast.
#[allow(clippy::too_many_arguments)]
pub fn save_as(
    kind: FileKind,
    r: QueryResult,
    rows: Vec<usize>,
    table: String,
    engine: Engine,
    name: String,
    events: Sender<Event>,
    ctx: egui::Context,
) {
    std::thread::spawn(move || {
        let file: Option<PathBuf> = rfd::FileDialog::new()
            .set_title("Export result")
            .set_file_name(format!("{name}.{}", kind.extension()))
            .add_filter(kind.label(), &[kind.extension()])
            .save_file();
        let Some(path) = file else { return };
        let (message, ok) = match write_file(&path, kind, &r, &rows, &table, engine) {
            Ok(()) => (format!("Exported {} rows to {}", rows.len(), path.display()), true),
            Err(e) => (format!("Export failed: {e}"), false),
        };
        let _ = events.send(Event::Toast { message, ok });
        ctx.request_repaint();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbeaver_core::Column;

    #[test]
    fn writes_every_file_kind() {
        let r = QueryResult {
            columns: vec![Column { name: "id".into(), type_name: "int".into() }, Column { name: "name".into(), type_name: "text".into() }],
            rows: vec![vec![Value::Int(1), Value::Text("a".into())], vec![Value::Int(2), Value::Null]],
            ..Default::default()
        };
        let dir = std::env::temp_dir().join(format!("rbeaver-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for kind in FileKind::ALL {
            let path = dir.join(format!("out.{}", kind.extension()));
            write_file(&path, kind, &r, &[1, 0], "\"t\"", Engine::Sqlite).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            assert!(!bytes.is_empty(), "{kind:?}");
            if kind == FileKind::Xlsx {
                assert_eq!(&bytes[..2], b"PK", "xlsx is a zip archive");
            }
        }
        assert_eq!(std::fs::read_to_string(dir.join("out.csv")).unwrap(), "id,name\n2,\n1,a\n");
        std::fs::remove_dir_all(dir).ok();
    }
}
