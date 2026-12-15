#![cfg_attr(all(not(debug_assertions), not(test)), windows_subsystem = "windows")]
//! Desktop window for the Nem PvP Coach engine.
mod app;
mod draw;
mod matches_view;
mod model;
mod paths;
mod review_view;
mod settings_view;
mod shell;
mod snapshot;
mod theme;
mod timeline;
mod trends_view;
mod util;
mod worker;

pub const APP_NAME: &str = "Nem PvP Coach";
/// The data folder of the earlier name. Its contents are copied over on first start.
pub const OLD_DATA_NAME: &str = "MatchCoach";

#[derive(Default, Clone)]
pub struct Args {
    pub data_dir: Option<std::path::PathBuf>,
    pub logs: Option<std::path::PathBuf>,
    pub no_detect: bool,
    pub shot: Option<std::path::PathBuf>,
    pub select: Option<String>,
    pub round: Option<usize>,
    pub page: Option<String>,
    pub size: Option<(f32, f32)>,
    pub focus: Option<usize>,
    pub spec: Option<String>,
    pub zoom: Option<f32>,
    pub tab: Option<String>,
    pub trend_tab: Option<String>,
    pub window: Option<String>,
    pub lobby: bool,
}

fn parse_args() -> Args {
    let mut a = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut v = || it.next().unwrap_or_default();
        match k.as_str() {
            "--data-dir" => a.data_dir = Some(v().into()),
            "--logs" => a.logs = Some(v().into()),
            "--no-detect" => a.no_detect = true,
            "--shot" => a.shot = Some(v().into()),
            "--select" => a.select = Some(v()),
            "--round" => a.round = v().parse().ok(),
            "--page" => a.page = Some(v()),
            "--focus" => a.focus = v().parse().ok(),
            "--spec" => a.spec = Some(v()),
            "--zoom" => a.zoom = v().parse().ok(),
            "--tab" => a.tab = Some(v()),
            "--trend-tab" => a.trend_tab = Some(v()),
            "--window" => a.window = Some(v()),
            "--lobby" => a.lobby = true,
            "--size" => {
                let s = v();
                if let Some((w, h)) = s.split_once('x') {
                    a.size = w.parse().ok().zip(h.parse().ok());
                }
            }
            _ => {}
        }
    }
    a
}

fn main() -> eframe::Result {
    let started = std::time::Instant::now();
    let args = parse_args();
    if args.data_dir.is_none() {
        paths::adopt_old_data();
    }
    let data = paths::data_dir(args.data_dir.clone());
    let crash = data.join("crash.log");
    std::panic::set_hook(Box::new(move |info| {
        let _ = std::fs::write(&crash, format!("{info}\n"));
    }));
    let size = args.size.unwrap_or((1440.0, 900.0));
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_inner_size([size.0, size.1])
            .with_min_inner_size([1180.0, 720.0])
            .with_icon(draw::icon()),
        centered: true,
        ..Default::default()
    };
    // Screenshot runs may ask for a window larger than this monitor.
    let mut options = options;
    if args.shot.is_some() {
        options.viewport = options.viewport.with_clamp_size_to_monitor_size(false);
    }
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, args, data, started)))),
    )
}
