#![cfg_attr(
    all(windows, not(debug_assertions), not(test)),
    windows_subsystem = "windows"
)]
//! Desktop window for the Nem PvP Coach engine.
mod app;
mod coordinators;
mod draw;
mod export;
mod logger_addon;
mod matches_view;
mod model;
mod mpv_installer;
mod paths;
mod recorder;
#[cfg(windows)]
mod recorder_win;
mod replay_bridge;
mod review_view;
mod self_update;
mod settings_view;
mod shell;
mod storage;
mod theme;
mod timeline;
mod trends_view;
#[cfg(test)]
mod ui_tests;
mod updater;
mod util;
mod worker;

pub const APP_NAME: &str = "Nem PvP Coach";
/// The data folder of the earlier name. Its contents are copied over on first start.
pub const OLD_DATA_NAME: &str = "MatchCoach";

pub(crate) const WINDOW_ICON_SIZE: u32 = 64;
pub(crate) const WINDOW_ICON_RGBA: &[u8] = include_bytes!("../../../assets/icon_64.rgba");

/// Window and taskbar icon (64x64 RGBA).
fn window_icon() -> eframe::egui::IconData {
    eframe::egui::IconData {
        rgba: WINDOW_ICON_RGBA.to_vec(),
        width: WINDOW_ICON_SIZE,
        height: WINDOW_ICON_SIZE,
    }
}

#[derive(Default, Clone)]
pub struct Args {
    pub data_dir: Option<std::path::PathBuf>,
    pub logs: Option<std::path::PathBuf>,
    pub replays: Option<std::path::PathBuf>,
    pub recording_dir: Option<std::path::PathBuf>,
    pub no_detect: bool,
    pub shot: Option<std::path::PathBuf>,
    pub select: Option<String>,
    pub round: Option<usize>,
    pub page: Option<String>,
    pub size: Option<(f32, f32)>,
    pub focus: Option<usize>,
    pub spec: Option<String>,
    pub zoom: Option<f32>,
    pub timeline_zoom: Option<f32>,
    pub timeline_expanded: bool,
    pub tab: Option<String>,
    pub trend_tab: Option<String>,
    pub window: Option<String>,
    pub lobby: bool,
    pub open_sync: bool,
    pub shot_rec: bool,
}

fn parse_args() -> Args {
    parse_args_from(std::env::args().skip(1))
}

fn parse_args_from<I, S>(iter: I) -> Args
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut a = Args::default();
    let mut it = iter.into_iter().map(Into::into);
    while let Some(k) = it.next() {
        let mut v = || it.next().unwrap_or_default();
        match k.as_str() {
            "--data-dir" => a.data_dir = Some(v().into()),
            "--logs" => a.logs = Some(v().into()),
            "--replays" => a.replays = Some(v().into()),
            "--recording-dir" => a.recording_dir = Some(v().into()),
            "--no-detect" => a.no_detect = true,
            "--shot" => a.shot = Some(v().into()),
            "--select" => a.select = Some(v()),
            "--round" => a.round = v().parse().ok(),
            "--page" => a.page = Some(v()),
            "--focus" => a.focus = v().parse().ok(),
            "--spec" => a.spec = Some(v()),
            "--zoom" => a.zoom = v().parse().ok(),
            "--timeline-zoom" => a.timeline_zoom = v().parse().ok(),
            "--timeline-expanded" => a.timeline_expanded = true,
            "--tab" => a.tab = Some(v()),
            "--trend-tab" => a.trend_tab = Some(v()),
            "--window" => a.window = Some(v()),
            "--lobby" => a.lobby = true,
            "--open-sync" => a.open_sync = true,
            "--shot-rec" => a.shot_rec = true,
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
    let data = match paths::data_dir(args.data_dir.clone()) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    };
    let crash = data.join("crash.log");
    std::panic::set_hook(Box::new(move |info| {
        let _ = std::fs::write(&crash, format!("{info}\n"));
    }));
    if args.data_dir.is_some() && std::env::var_os("NEM_PVP_COACH_VERIFY_MPV_INSTALL").is_some() {
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let res = mpv_installer::install_mpv_with(
            &data,
            &mpv_installer::MpvInstallSpec::default(),
            &mpv_installer::UreqMpvHttpClient,
            &mpv_installer::OsMpvSmokeRunner,
            &cancel,
            |_| {},
        );
        match res {
            Ok(_) => std::process::exit(0),
            Err(err) => {
                let _ = std::fs::write(data.join("mpv_verify_error.txt"), format!("{err}\n"));
                std::process::exit(1);
            }
        }
    }
    if !cfg!(test) && args.shot.is_none() {
        self_update::spawn_startup_cleanup(updater::pvp_coach_self_update_config(
            data.clone(),
            args.data_dir.as_deref(),
        ));
    }
    let size = args.size.unwrap_or((1440.0, 900.0));
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_inner_size([size.0, size.1])
            .with_min_inner_size([1180.0, 720.0])
            .with_icon(window_icon()),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_window_icon_is_valid_64x64_rgba() {
        let icon = window_icon();
        assert_eq!(icon.width, 64);
        assert_eq!(icon.height, 64);
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);
        assert!(
            icon.rgba.chunks_exact(4).any(|px| px[3] > 0),
            "embedded window icon should contain non-zero alpha pixels"
        );
    }

    #[test]
    fn parse_args_from_empty_returns_defaults() {
        let a = parse_args_from(std::iter::empty::<&str>());
        assert!(a.data_dir.is_none());
        assert!(a.logs.is_none());
        assert!(a.replays.is_none());
        assert!(a.recording_dir.is_none());
        assert!(!a.no_detect);
        assert!(a.shot.is_none());
        assert!(a.select.is_none());
        assert!(a.round.is_none());
        assert!(a.page.is_none());
        assert!(a.size.is_none());
        assert!(a.focus.is_none());
        assert!(a.spec.is_none());
        assert!(a.zoom.is_none());
        assert!(a.timeline_zoom.is_none());
        assert!(!a.timeline_expanded);
        assert!(a.tab.is_none());
        assert!(a.trend_tab.is_none());
        assert!(a.window.is_none());
        assert!(!a.lobby);
    }

    #[test]
    fn parse_args_from_parses_all_valid_flags() {
        let a = parse_args_from([
            "--data-dir",
            "data/dir",
            "--logs",
            "wow/Logs",
            "--replays",
            "wr/Videos",
            "--recording-dir",
            "native/Recordings",
            "--no-detect",
            "--shot",
            "out/shot.png",
            "--select",
            "match-42",
            "--round",
            "3",
            "--page",
            "review",
            "--size",
            "1600x900",
            "--focus",
            "2",
            "--spec",
            "Marksmanship Hunter",
            "--zoom",
            "1.25",
            "--timeline-zoom",
            "4.0",
            "--timeline-expanded",
            "--tab",
            "deaths",
            "--trend-tab",
            "matchups",
            "--window",
            "30d",
            "--lobby",
        ]);
        assert_eq!(a.data_dir, Some(std::path::PathBuf::from("data/dir")));
        assert_eq!(a.logs, Some(std::path::PathBuf::from("wow/Logs")));
        assert_eq!(a.replays, Some(std::path::PathBuf::from("wr/Videos")));
        assert_eq!(
            a.recording_dir,
            Some(std::path::PathBuf::from("native/Recordings"))
        );
        assert!(a.no_detect);
        assert_eq!(a.shot, Some(std::path::PathBuf::from("out/shot.png")));
        assert_eq!(a.select.as_deref(), Some("match-42"));
        assert_eq!(a.round, Some(3));
        assert_eq!(a.page.as_deref(), Some("review"));
        assert_eq!(a.size, Some((1600.0, 900.0)));
        assert_eq!(a.focus, Some(2));
        assert_eq!(a.spec.as_deref(), Some("Marksmanship Hunter"));
        assert_eq!(a.zoom, Some(1.25));
        assert_eq!(a.timeline_zoom, Some(4.0));
        assert!(a.timeline_expanded);
        assert_eq!(a.tab.as_deref(), Some("deaths"));
        assert_eq!(a.trend_tab.as_deref(), Some("matchups"));
        assert_eq!(a.window.as_deref(), Some("30d"));
        assert!(a.lobby);
    }

    #[test]
    fn parse_args_from_handles_invalid_numbers_unknown_flags_and_missing_values() {
        let a = parse_args_from([
            "--unknown-flag",
            "ignored",
            "--round",
            "not-a-num",
            "--focus",
            "-5",
            "--zoom",
            "bad",
            "--timeline-zoom",
            "nope",
            "--size",
            "1440xbad",
            "--page",
            "trends",
            "--page",
            "settings",
        ]);
        assert_eq!(a.round, None);
        assert_eq!(a.focus, None);
        assert_eq!(a.zoom, None);
        assert_eq!(a.size, None);
        assert_eq!(a.page.as_deref(), Some("settings"));

        let missing_size_sep = parse_args_from(["--size", "1440"]);
        assert_eq!(missing_size_sep.size, None);

        let missing_trailing = parse_args_from(["--round"]);
        assert_eq!(missing_trailing.round, None);

        let missing_trailing_str = parse_args_from(["--page"]);
        assert_eq!(missing_trailing_str.page.as_deref(), Some(""));
    }
}
