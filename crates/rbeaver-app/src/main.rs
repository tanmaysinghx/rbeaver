//! RBeaver — open-source native database client.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod ai_chat;
mod app;
mod clock;
mod compare;
mod dialogs;
mod editor;
mod er;
mod er_edit;
mod export;
mod federate;
mod files_view;
mod fit;
mod git;
mod menus;
mod mock_data;
mod navigator;
mod palette;
mod plan_view;
mod prefs;
mod routine;
mod secrets;
mod splash;
mod state;
mod table;
#[cfg(test)]
mod tests;
mod tree;
mod update;
mod workbench;
mod worker;

const HELP: &str = "\
RBeaver — native database client

Usage: rbeaver [OPTIONS]

Options:
  --portable <DIR>  keep config, history and window state in DIR (passwords stay in memory)
  --demo            open the bundled sample database
  --no-splash       skip the splash screen
  -V, --version     print the version
  -h, --help        print this help

Logs: RUST_LOG=debug for more detail. Without a terminal, logs and crash reports go to
rbeaver.log / crash.log in the data directory.";

/// Config and data folders: inside the portable folder, else the platform's.
fn paths(args: &[String]) -> Option<rbeaver_core::config::Paths> {
    match args.iter().position(|a| a == "--portable").and_then(|i| args.get(i + 1)) {
        Some(dir) => Some(rbeaver_core::config::Paths::rooted(std::path::Path::new(dir))),
        None => rbeaver_core::config::Paths::platform().ok(),
    }
}

fn init_logging(dir: Option<&std::path::Path>) {
    use std::io::IsTerminal;
    let mut builder = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn"));
    // GUI launches (and release builds on Windows) have no console: keep the log in a file instead.
    if !std::io::stderr().is_terminal()
        && let Some(dir) = dir
        && std::fs::create_dir_all(dir).is_ok()
        && let Ok(file) = std::fs::File::create(dir.join("rbeaver.log"))
    {
        builder.target(env_logger::Target::Pipe(Box::new(file)));
    }
    builder.init();
}

/// Appends every panic (with a backtrace) to `crash.log`, then runs the default hook.
fn install_crash_log(dir: Option<std::path::PathBuf>) {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        log::error!("panic on thread {thread}: {info}");
        if let Some(dir) = &dir {
            use std::io::Write;
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let report = format!(
                "--- RBeaver {} crash at unix {secs} ({} {}) ---\nthread: {thread}\n{info}\n{}\n",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH,
                std::backtrace::Backtrace::force_capture()
            );
            if std::fs::create_dir_all(dir).is_ok()
                && let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("crash.log"))
            {
                let _ = f.write_all(report.as_bytes());
            }
        }
        default_hook(info);
    }));
}

/// A database tool draws little: ask for small GPU memory blocks instead of the big ones wgpu reserves for games, and for
/// the integrated GPU where there are two. `WGPU_POWER_PREF` and `WGPU_BACKEND` still override the choice.
fn gpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup};
    use eframe::wgpu;
    let mut options = WgpuConfiguration::default();
    if let WgpuSetup::CreateNew(setup) = &mut options.wgpu_setup {
        setup.power_preference = wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::LowPower);
        // by default wgpu loads the Direct3D, Vulkan and OpenGL drivers just to pick one; Windows always has Direct3D 12
        // (in software if need be)
        if cfg!(windows) && wgpu::Backends::from_env().is_none() {
            setup.instance_descriptor.backends = wgpu::Backends::DX12;
        }
        let describe = setup.device_descriptor.clone();
        setup.device_descriptor = std::sync::Arc::new(move |adapter| wgpu::DeviceDescriptor {
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..describe(adapter)
        });
    }
    options
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("rbeaver {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{HELP}");
        return Ok(());
    }
    let portable = args.iter().any(|a| a == "--portable");
    let migrated = if portable { Vec::new() } else { rbeaver_core::config::Paths::migrate_legacy() };
    let paths = paths(&args);
    let dir = paths.as_ref().map(|p| p.data_dir.clone());
    init_logging(dir.as_deref());
    for (from, to) in migrated {
        log::info!("moved {} to {}", from.display(), to.display());
    }
    install_crash_log(dir);
    log::info!("RBeaver {} starting", env!("CARGO_PKG_VERSION"));
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon/png/rbeaver-256.png")).ok();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("RBeaver")
        .with_app_id("dev.artcraft.rbeaver")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([900.0, 560.0]);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    let mut options = eframe::NativeOptions { viewport, wgpu_options: gpu_options(), ..Default::default() };
    // `--portable <dir>`: keep the window/session state inside that folder too
    if let Some(dir) = args.iter().position(|a| a == "--portable").and_then(|i| args.get(i + 1)) {
        options.persistence_path = Some(std::path::Path::new(dir).join("data").join("app.ron"));
    }
    // first start: nothing saved yet, so open in the middle of the screen
    let saved = options.persistence_path.clone().or_else(|| eframe::storage_dir("dev.artcraft.rbeaver").map(|d| d.join("app.ron")));
    options.centered = !saved.is_some_and(|f| f.exists());
    let splash = !args.iter().any(|a| a == "--no-splash")
        && paths.is_none_or(|p| rbeaver_core::config::load_settings(&p).unwrap_or_default().show_splash);
    if splash {
        options.window_builder = Some(Box::new(splash::as_splash));
    }
    eframe::run_native("RBeaver", options, Box::new(|cc| Ok(Box::new(app::RBeaverApp::new(cc)))))
}
