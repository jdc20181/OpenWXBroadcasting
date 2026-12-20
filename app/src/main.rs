//! OpenWXBroadcasting - broadcast weather radar, graphics and presentation suite.
//! Community edition: an on-device backend (OpenWX Relay), setup wizard and modular feeds.

// A GUI app: no console window, in debug or release builds. Logs go to a file instead.
#![windows_subsystem = "windows"]

mod app;
mod engine3d;
mod app_channel;
mod brandkit;
mod golive;
mod isolation;
mod stream_music;
mod stream_dest;
mod crawl_idle;
mod town_pop;
mod camera;
mod stream_out;
mod video_encode;
mod crawl_sponsor;
mod conditions_box;
mod live_viewers;
mod help;
mod audio;
mod backend;
mod audio_catalog;
mod audio_mix;
mod as_run;
mod run_change;
mod astro;
mod autoshow;
mod bench;
mod bugreport;
mod broadcast_ops;
mod cap;
mod cells;
mod channels;
mod collections;
mod acis;
mod climate;
mod clip;
mod community;
mod config;
mod coverage;
mod customdata;
mod data;
mod dcweather;
mod social_graphics;
mod desk;
mod ensemble;
mod eoc;
mod feeds;
mod forecast_edit;
mod formats;
mod devlog;
mod gis;
mod grid;
mod futurecast;
mod hazards;
mod history;
mod homecast;
mod gfx;
mod jobs;
mod library;
mod map;
mod maptheme;
mod model_cache;
mod net;
mod nowcast;
mod obs;
mod outages;
mod ops;
mod places;
mod prep_sheet;
mod find_replace;
mod shortcuts;
mod pdf_export;
mod perf;
mod window_places;
mod quakes;
mod portal;
mod program;
mod publish;
mod record;
mod show;
mod shows;
mod sounding;
mod sources;
mod twc;
mod travel;
mod switcher;
mod ui;
mod updater;
mod verify;
mod workflow;
mod winter;

use gpui_kit::{component::TitleBar, *};

/// Log to %LOCALAPPDATA%\OpenWXBroadcasting\logs (Settings > About shows the path).
/// The previous run's log is kept as .old.log.
fn init_logging() {
    init_logging_to(config::log_path());
}

/// The log, rotated once per start. The on-air process has its own file, so starting it never
/// rotates the studio's log.
fn init_logging_to(path: std::path::PathBuf) {
    let mut builder = env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,wgpu_core=warn,wgpu_hal=warn,naga=warn"),
    );
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::rename(&path, path.with_extension("old.log"));
    if let Ok(file) = std::fs::File::create(&path) {
        builder.target(env_logger::Target::Pipe(Box::new(file)));
    }
    devlog::install(builder);
    // Panics are logged too, since there is no console to print them.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("panic: {info}");
        default_hook(info);
    }));
}

fn main() {
    // CWXB-219 stage 3: a data process runs one model download/decode job and exits.
    if isolation::data_worker::is_data_role() {
        init_logging_to(config::log_path().with_file_name("data-process.log"));
        if let Err(e) = isolation::data_worker::run_process() {
            log::error!("data process: {e:#}");
            std::process::exit(1);
        }
        return;
    }
    // CWXB-219 stage 5: a map process renders one map for the studio.
    if isolation::map_process::is_map_role() {
        init_logging_to(config::log_path().with_file_name("map-process.log"));
        if let Err(e) = isolation::map_process::run_process() {
            log::error!("map process: {e:#}");
            std::process::exit(1);
        }
        return;
    }
    // CWXB-219 stage 4: an export process renders one video and exits.
    if isolation::export_worker::is_export_role() {
        init_logging_to(config::log_path().with_file_name("export-process.log"));
        let _ = config::LibraryPaths::get();
        if let Err(e) = isolation::export_worker::run_process() {
            log::error!("export process: {e:#}");
            std::process::exit(1);
        }
        return;
    }
    // CWXB-219: the on-air process (Go Live + recordings), started by the studio.
    if isolation::is_output_role() {
        init_logging_to(config::log_path().with_file_name("onair-process.log"));
        let _ = net::runtime();
        let _ = config::LibraryPaths::get();
        // The link and outputs run on a thread; the main thread runs the window system for the
        // Program window (stage 2). The process ends when the link loop says so.
        std::thread::Builder::new().name("onair-link".into()).spawn(|| {
            if let Err(e) = isolation::child::run() {
                log::error!("on-air process: {e:#}");
            }
            std::process::exit(0);
        }).expect("start the on-air link");
        isolation::output_window::run_app();
        return;
    }
    init_logging();
    perf::start_watchdog();
    // Start the network runtime before the UI so the first data refresh is immediate.
    let _ = net::runtime();
    // Create the library folders on first run.
    let _ = config::LibraryPaths::get();

    gpui_kit::application()
        .with_assets(crate::ui::icons::AppAssets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            ui::apply_component_theme(cx);
            perf::timed("app init", || app::init(cx));

            let state = app::app_entity(cx);
            let frames = app::frames_entity(cx);
            let (bounds, display) = window_places::open_bounds("studio", WindowBounds::Maximized(Bounds::centered(None, size(px(1600.), px(960.)), cx)), cx);
            let options = WindowOptions {
                window_bounds: Some(bounds),
                display_id: display,
                window_min_size: Some(size(px(960.), px(600.))),
                app_id: Some("openwx-broadcaster".into()),
                ..TitleBar::window_options()
            };
            let opened = perf::timed("main window", || gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("OpenWX Broadcasting");
                cx.new(|cx| ui::shell::MainView::new(state, frames, window, cx))
            }));
            match opened {
                Ok((handle, _)) => {
                    // CWXB-246: the main window gone means the app ends, even if something still
                    // holds its view (which used to leave the app running, with its music, and
                    // no window).
                    let main = handle.window_id();
                    cx.on_window_closed(move |cx, id| {
                        if id == main {
                            app::app_entity(cx).update(cx, |s, _| s.shutdown_everything());
                            ops::mark_clean_exit();
                            isolation::guard::clean_close();
                            cx.quit();
                        }
                    })
                    .detach();
                }
                Err(e) => {
                    log::error!("could not open the main window: {e:?}");
                    cx.quit();
                }
            }
            cx.activate(true);
        });
}
