use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::fmt::Display;
use std::future::Future;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio::task::AbortHandle;
use transcoder::{auto_download_supported, FfmpegManager, TranscodeManager, TranscodeRequest};
use uuid::Uuid;
use yt_dlp_backend::{DownloadManager, DownloadRequest, VersionManager};
use ytdlp_core::{
    AppConfig, AppEvent, AppUpdateInfo, AudioCodec, AudioFormat, ContainerFormat, ContentType,
    DownloadJob, DownloadPreset, DownloadStatus, EncodingPreset, HdrPolicy, Resolution,
    ThemeChoice, TranscodeJob, TranscodePreset, TranscodeStatus, VideoCodec, VideoContainer,
    VideoQuality, YtDlpVersion,
};

slint::include_modules!();
use slint::winit_030::WinitWindowAccessor;

const MAX_JOBS: usize = 200;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` against the UI-thread app state. Skipped if the state is already borrowed.
fn with_app(f: impl FnOnce(&mut App, &MainWindow)) {
    APP.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(app) = guard.as_mut() {
                if let Some(ui) = app.ui.upgrade() {
                    f(app, &ui);
                }
            }
        }
    });
}

/// Runs a future on tokio, then applies its result on the UI thread.
fn spawn_ui<T: Send + 'static>(
    fut: impl Future<Output = T> + Send + 'static,
    apply: fn(&mut App, &MainWindow, T),
) {
    tokio::spawn(async move {
        let v = fut.await;
        let _ = slint::invoke_from_event_loop(move || with_app(|a, u| apply(a, u, v)));
    });
}

fn pick<T: Clone>(v: Vec<T>, i: i32) -> T {
    v[(i.max(0) as usize).min(v.len() - 1)].clone()
}

fn index_of<T: PartialEq>(v: &[T], x: &T) -> i32 {
    v.iter().position(|y| y == x).unwrap_or(0) as i32
}

fn names<T: Display>(v: &[T]) -> ModelRc<SharedString> {
    let items: Vec<SharedString> = v.iter().map(|x| x.to_string().into()).collect();
    ModelRc::new(VecModel::from(items))
}

fn count_label(active: usize, total: usize) -> SharedString {
    if active > 0 {
        format!("{active} active").into()
    } else {
        format!("{total} items").into()
    }
}

fn dir_of(p: &Option<PathBuf>) -> SharedString {
    p.as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
        .into()
}

pub struct App {
    ui: slint::Weak<MainWindow>,
    config: AppConfig,

    // downloads
    dl_manager: Arc<DownloadManager>,
    dl_jobs: Vec<DownloadJob>,
    dl_model: Rc<VecModel<Job>>,

    // transcoder
    tc_manager: Arc<TranscodeManager>,
    tc_jobs: Vec<TranscodeJob>,
    tc_model: Rc<VecModel<Job>>,
    presets: Vec<TranscodePreset>,
    preset: TranscodePreset,
    tc_input: Option<PathBuf>,
    tc_output_dir: Option<PathBuf>,
    ffmpeg_available: bool,

    // yt-dlp manager
    version_manager: Arc<VersionManager>,
    versions: Vec<YtDlpVersion>,
    release_model: Rc<VecModel<Release>>,
    loading_ytdlp: bool,
    active_version: Option<String>,
    active_path: Option<PathBuf>,
    system_path: Option<PathBuf>,
    downloading_version: Option<String>,
    ytdlp_progress: f32,
    ytdlp_error: Option<String>,
    detected_ytdlp_version: Option<String>,
    ytdlp_abort: Option<AbortHandle>,

    // ffmpeg manager
    ffmpeg_manager: Arc<FfmpegManager>,
    ffmpeg_path: Option<PathBuf>,
    detected_ffmpeg_version: Option<String>,
    downloading_ffmpeg: bool,
    ffmpeg_progress: f32,
    ffmpeg_error: Option<String>,
    ffmpeg_abort: Option<AbortHandle>,

    update_available: Option<AppUpdateInfo>,
}

pub fn run() -> Result<(), slint::PlatformError> {
    let mut config = AppConfig::load().unwrap_or_default();
    if let Ok(t) = std::env::var("CLIPKIT_THEME") {
        match t.as_str() {
            "light" => config.theme = ThemeChoice::Light,
            "dark" => config.theme = ThemeChoice::Dark,
            _ => {}
        }
    }

    let (event_tx, _) = broadcast::channel::<AppEvent>(512);
    let event_tx = Arc::new(event_tx);
    let ui = MainWindow::new()?;
    ui.set_custom_chrome(!cfg!(target_os = "macos"));

    let presets = TranscodePreset::builtin_presets();
    let app = App {
        ui: ui.as_weak(),
        dl_manager: Arc::new(DownloadManager::new(
            config.active_ytdlp_path(),
            Arc::clone(&event_tx),
            config.max_concurrent_downloads,
        )),
        dl_jobs: Vec::new(),
        dl_model: Rc::new(VecModel::default()),
        tc_manager: Arc::new(TranscodeManager::new(
            config.ffmpeg_path.clone(),
            Arc::clone(&event_tx),
            config.max_concurrent_transcodes,
        )),
        tc_jobs: Vec::new(),
        tc_model: Rc::new(VecModel::default()),
        preset: presets[0].clone(),
        presets,
        tc_input: None,
        tc_output_dir: None,
        ffmpeg_available: false,
        version_manager: Arc::new(VersionManager::new(
            config.ytdlp_bin_dir.clone(),
            Arc::clone(&event_tx),
        )),
        versions: Vec::new(),
        release_model: Rc::new(VecModel::default()),
        loading_ytdlp: false,
        active_version: config.active_ytdlp_version.clone(),
        active_path: config.active_ytdlp_path(),
        system_path: VersionManager::detect_system_ytdlp(),
        downloading_version: None,
        ytdlp_progress: 0.0,
        ytdlp_error: None,
        detected_ytdlp_version: None,
        ytdlp_abort: None,
        ffmpeg_manager: Arc::new(FfmpegManager::new(
            config.ffmpeg_bin_dir.clone(),
            Arc::clone(&event_tx),
        )),
        ffmpeg_path: config.ffmpeg_path.clone(),
        detected_ffmpeg_version: None,
        downloading_ffmpeg: false,
        ffmpeg_progress: 0.0,
        ffmpeg_error: None,
        ffmpeg_abort: None,
        update_available: None,
        config,
    };
    app.init_ui(&ui);
    wire_callbacks(&ui);
    APP.with(|cell| *cell.borrow_mut() = Some(app));

    // Engine/transcoder events: tokio broadcast -> UI thread.
    let mut rx = event_tx.subscribe();
    tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_app(|a, u| a.handle_event(&ev, u))
                    });
                }
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    eprintln!("Event subscription lagged by {n} events");
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });

    with_app(|app, _| app.startup_tasks());
    ui.run()
}

fn wire_callbacks(ui: &MainWindow) {
    ui.on_quit(|| {
        let _ = slint::quit_event_loop();
    });
    let weak = ui.as_weak();
    ui.on_win_minimize(move || {
        if let Some(u) = weak.upgrade() {
            u.window().set_minimized(true);
        }
    });
    let weak = ui.as_weak();
    ui.on_win_maximize(move || {
        if let Some(u) = weak.upgrade() {
            let w = u.window();
            w.set_maximized(!w.is_maximized());
        }
    });
    let weak = ui.as_weak();
    ui.on_win_drag(move || {
        if let Some(u) = weak.upgrade() {
            u.window().with_winit_window(|w| {
                let _ = w.drag_window();
            });
        }
    });
    ui.on_open_url(|u| {
        let _ = open::that(u.as_str());
    });
    ui.on_open_update(|| {
        with_app(|a, _| {
            if let Some(i) = &a.update_available {
                let _ = open::that(&i.release_url);
            }
        })
    });
    ui.on_check_updates(|| spawn_ui(yt_dlp_backend::check_for_app_update(), App::set_update));

    // download
    ui.on_dl_start(|| with_app(|a, u| a.start_download(u)));
    ui.on_dl_pick_dir(|| {
        let current = with_app_get(|u| u.get_dl_dir().to_string());
        let picked = rfd::FileDialog::new()
            .set_title("Choose download folder")
            .set_directory(&current)
            .pick_folder();
        if let Some(p) = picked {
            with_app(|_, u| u.set_dl_dir(p.display().to_string().into()));
        }
    });
    ui.on_dl_cancel(|i| {
        with_app(|a, _| {
            if let Some(j) = a.dl_job_at(i) {
                a.dl_manager.cancel_download(j.id);
            }
        })
    });
    ui.on_dl_open_file(|i| {
        with_app(|a, _| {
            if let Some(p) = a.dl_job_at(i).and_then(|j| j.output_path.clone()) {
                let _ = open::that(p);
            }
        })
    });
    ui.on_dl_open_folder(|i| {
        with_app(|a, u| {
            if let Some(j) = a.dl_job_at(i) {
                let dir = j
                    .output_path
                    .as_ref()
                    .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                    .unwrap_or_else(|| PathBuf::from(u.get_dl_dir().as_str()));
                let _ = open::that(dir);
            }
        })
    });

    // transcoder
    ui.on_tc_pick_input(|| {
        let current = APP.with(|c| {
            c.try_borrow().ok().and_then(|a| {
                a.as_ref().and_then(|a| {
                    a.tc_input
                        .as_ref()
                        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                })
            })
        });
        let mut dlg = rfd::FileDialog::new().set_title("Select video or audio file");
        if let Some(d) = current {
            dlg = dlg.set_directory(d);
        }
        let picked = dlg
            .add_filter(
                "Video/Audio",
                &[
                    "mp4", "mkv", "webm", "mov", "avi", "mp3", "flac", "aac", "ogg",
                ],
            )
            .pick_file();
        if let Some(p) = picked {
            with_app(|a, u| {
                a.tc_input = Some(p);
                a.refresh_tc(u);
            });
        }
    });
    ui.on_tc_pick_dir(|| {
        let current = APP.with(|c| {
            c.try_borrow().ok().and_then(|a| {
                a.as_ref().and_then(|a| {
                    a.tc_output_dir.clone().or_else(|| {
                        a.tc_input
                            .as_ref()
                            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                    })
                })
            })
        });
        let mut dlg = rfd::FileDialog::new().set_title("Choose output folder");
        if let Some(d) = current {
            dlg = dlg.set_directory(d);
        }
        if let Some(p) = dlg.pick_folder() {
            with_app(|a, u| {
                a.tc_output_dir = Some(p);
                a.refresh_tc(u);
            });
        }
    });
    ui.on_tc_start(|| with_app(|a, u| a.start_transcode(u)));
    ui.on_tc_cancel(|i| {
        with_app(|a, _| {
            if let Some(j) = a.tc_job_at(i) {
                a.tc_manager.cancel_transcode(j.id);
            }
        })
    });
    ui.on_tc_open_file(|i| {
        with_app(|a, _| {
            if let Some(j) = a.tc_job_at(i) {
                let _ = open::that(&j.output);
            }
        })
    });
    ui.on_tc_preset_changed(|i| {
        with_app(|a, u| {
            if i > 0 {
                a.preset = a.presets[(i as usize - 1).min(a.presets.len() - 1)].clone();
            }
            a.refresh_tc(u);
        })
    });
    ui.on_tc_container_changed(|i| {
        with_app(|a, u| {
            a.preset.container = pick(ContainerFormat::all_variants(), i);
            a.customize(u);
        })
    });
    ui.on_tc_vcodec_changed(|i| {
        with_app(|a, u| {
            let v = pick(VideoCodec::all_variants(), i);
            if matches!(v, VideoCodec::Copy) {
                a.preset.resolution = Resolution::Source;
                a.preset.hdr_policy = HdrPolicy::Preserve;
            }
            a.preset.video_codec = v;
            a.customize(u);
        })
    });
    ui.on_tc_acodec_changed(|i| {
        with_app(|a, u| {
            a.preset.audio_codec = pick(AudioCodec::all_variants(), i);
            a.customize(u);
        })
    });
    ui.on_tc_resolution_changed(|i| {
        with_app(|a, u| {
            let r = pick(Resolution::all_variants(), i);
            if !matches!(r, Resolution::Source) && matches!(a.preset.video_codec, VideoCodec::Copy)
            {
                a.preset.video_codec = VideoCodec::H264;
            }
            a.preset.resolution = r;
            a.customize(u);
        })
    });
    ui.on_tc_speed_changed(|i| {
        with_app(|a, u| {
            a.preset.speed = pick(EncodingPreset::all_variants(), i);
            a.customize(u);
        })
    });
    ui.on_tc_crf_changed(|v| {
        with_app(|a, u| {
            a.preset.crf = v.max(0) as u32;
            a.customize(u);
        })
    });
    ui.on_tc_hdr_changed(|b| {
        with_app(|a, u| {
            let policy = if b {
                HdrPolicy::Preserve
            } else {
                HdrPolicy::ToneMapToSdr
            };
            if matches!(policy, HdrPolicy::ToneMapToSdr)
                && matches!(a.preset.video_codec, VideoCodec::Copy)
            {
                a.preset.video_codec = VideoCodec::H264;
            }
            a.preset.hdr_policy = policy;
            a.customize(u);
        })
    });

    // manager
    ui.on_yt_fetch(|| {
        with_app(|a, u| {
            a.loading_ytdlp = true;
            a.ytdlp_error = None;
            let vm = Arc::clone(&a.version_manager);
            // Results arrive as AppEvent::YtDlpVersionsFetched.
            tokio::spawn(async move { vm.fetch_releases().await });
            a.refresh_manager(u);
        })
    });
    ui.on_yt_download(|i| {
        with_app(|a, u| {
            let Some(version) = a.versions.get(i as usize).cloned() else {
                return;
            };
            if let Some(h) = a.ytdlp_abort.take() {
                h.abort();
            }
            a.downloading_version = Some(version.tag_name.clone());
            a.ytdlp_progress = 0.0;
            let vm = Arc::clone(&a.version_manager);
            a.ytdlp_abort = Some(
                tokio::spawn(async move { vm.download_version(version).await }).abort_handle(),
            );
            a.refresh_manager(u);
        })
    });
    ui.on_yt_activate(|i| {
        with_app(|a, u| {
            let Some(version) = a.versions.get(i as usize).cloned() else {
                return;
            };
            let path = a.version_manager.version_path(&version.tag_name);
            a.active_version = Some(version.tag_name.clone());
            a.active_path = Some(path.clone());
            a.config.active_ytdlp_version = Some(version.tag_name);
            a.config.use_system_ytdlp = false;
            a.apply_config();
            a.detect_ytdlp(path);
            a.refresh_manager(u);
        })
    });
    ui.on_yt_cancel(|| {
        with_app(|a, u| {
            if let Some(h) = a.ytdlp_abort.take() {
                h.abort();
            }
            a.downloading_version = None;
            a.ytdlp_progress = 0.0;
            a.refresh_manager(u);
        })
    });
    ui.on_yt_use_system(|| {
        with_app(|a, u| {
            if let Some(path) = a.system_path.clone() {
                a.active_path = Some(path.clone());
                a.active_version = Some("system".to_string());
                a.config.use_system_ytdlp = true;
                a.config.system_ytdlp_path = Some(path);
                a.apply_config();
                a.refresh_manager(u);
            }
        })
    });
    ui.on_yt_open_dir(|| {
        with_app(|a, _| {
            let _ = open::that(&a.config.ytdlp_bin_dir);
        })
    });
    ui.on_ff_download(|| with_app(|a, u| a.download_ffmpeg(u)));
    ui.on_ff_cancel(|| {
        with_app(|a, u| {
            if let Some(h) = a.ffmpeg_abort.take() {
                h.abort();
            }
            a.downloading_ffmpeg = false;
            a.ffmpeg_progress = 0.0;
            a.refresh_manager(u);
        })
    });
    ui.on_ff_open_dir(|| {
        with_app(|a, _| {
            let _ = open::that(&a.config.ffmpeg_bin_dir);
        })
    });

    // settings
    ui.on_set_theme_changed(|i| {
        with_app(|a, u| {
            a.config.theme = pick(
                vec![ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::System],
                i,
            );
            apply_theme(u, &a.config.theme);
            let _ = a.config.save();
        })
    });
    ui.on_set_browse_ffmpeg(|| {
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Locate ffmpeg executable")
            .pick_file()
        {
            with_app(|_, u| u.set_set_ffmpeg_path(p.display().to_string().into()));
        }
    });
    ui.on_set_browse_dir(|| {
        let current = with_app_get(|u| u.get_set_download_dir().to_string());
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Choose default download folder")
            .set_directory(&current)
            .pick_folder()
        {
            with_app(|_, u| u.set_set_download_dir(p.display().to_string().into()));
        }
    });
    ui.on_set_open_config(|| {
        if let Ok(dir) = ytdlp_core::config_dir() {
            let _ = open::that(dir);
        }
    });
    ui.on_set_save(|| {
        with_app(|a, u| {
            let ff = u.get_set_ffmpeg_path().to_string();
            a.config.ffmpeg_path = if ff.is_empty() {
                None
            } else {
                Some(PathBuf::from(ff))
            };
            a.config.default_download_dir = PathBuf::from(u.get_set_download_dir().as_str());
            a.config.max_concurrent_downloads = u.get_set_max_downloads().max(1) as usize;
            a.config.max_concurrent_transcodes = u.get_set_max_transcodes().max(1) as usize;
            a.config.use_gpu = u.get_set_gpu();
            a.apply_config();
            u.set_saved_notice("Settings saved".into());
            slint::Timer::single_shot(Duration::from_secs(3), || {
                with_app(|_, u| u.set_saved_notice("".into()))
            });
        })
    });
}

/// Reads a value from the UI without keeping the app borrowed.
fn with_app_get<T: Default>(f: impl FnOnce(&MainWindow) -> T) -> T {
    let mut out = T::default();
    with_app(|_, u| out = f(u));
    out
}

fn apply_theme(ui: &MainWindow, theme: &ThemeChoice) {
    use slint::language::ColorScheme;
    ui.global::<Palette>().set_color_scheme(match theme {
        ThemeChoice::Light => ColorScheme::Light,
        ThemeChoice::Dark => ColorScheme::Dark,
        ThemeChoice::System => ColorScheme::Unknown,
    });
}

impl App {
    fn init_ui(&self, ui: &MainWindow) {
        let c = &self.config;
        ui.set_app_version(env!("CARGO_PKG_VERSION").into());
        ui.set_license_text(include_str!("../../../LICENSE").into());

        match std::env::var("CLIPKIT_PANE").as_deref() {
            Ok("transcoder") => ui.set_page(1),
            Ok("manager") => ui.set_page(2),
            Ok("settings") => ui.set_page(3),
            _ => {}
        }
        if std::env::var("CLIPKIT_ADVANCED").is_ok() {
            ui.set_dl_advanced(true);
            ui.set_tc_advanced(true);
        }
        if std::env::var("CLIPKIT_SETTINGS_TAB").as_deref() == Ok("about") {
            ui.set_settings_tab(1);
        }
        if c.theme != ThemeChoice::System {
            apply_theme(ui, &c.theme);
        }

        ui.set_dl_jobs(self.dl_model.clone().into());
        ui.set_tc_jobs(self.tc_model.clone().into());
        ui.set_releases(self.release_model.clone().into());
        ui.set_quality_names(names(&VideoQuality::all_variants()));
        ui.set_container_names(names(&VideoContainer::all_variants()));
        ui.set_audio_format_names(names(&AudioFormat::all_variants()));
        ui.set_dl_dir(c.default_download_dir.display().to_string().into());

        let mut presets = vec!["Custom".to_string()];
        presets.extend(self.presets.iter().map(|p| p.name.clone()));
        ui.set_tc_preset_names(names(&presets));
        ui.set_tc_container_names(names(&ContainerFormat::all_variants()));
        ui.set_tc_vcodec_names(names(&VideoCodec::all_variants()));
        ui.set_tc_acodec_names(names(&AudioCodec::all_variants()));
        ui.set_tc_resolution_names(names(&Resolution::all_variants()));
        ui.set_tc_speed_names(names(&EncodingPreset::all_variants()));

        ui.set_set_theme(index_of(
            &[ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::System],
            &c.theme,
        ));
        ui.set_set_gpu(c.use_gpu);
        ui.set_set_ffmpeg_path(dir_of(&c.ffmpeg_path));
        ui.set_set_download_dir(c.default_download_dir.display().to_string().into());
        ui.set_set_max_downloads(c.max_concurrent_downloads as i32);
        ui.set_set_max_transcodes(c.max_concurrent_transcodes as i32);

        self.refresh_tc(ui);
        self.refresh_manager(ui);
    }

    fn startup_tasks(&mut self) {
        let custom = self.config.ffmpeg_path.clone();
        spawn_ui(
            async move {
                tokio::task::spawn_blocking(move || transcoder::detect_ffmpeg(custom.as_deref()))
                    .await
                    .ok()
                    .flatten()
            },
            App::ffmpeg_detected,
        );
        spawn_ui(yt_dlp_backend::check_for_app_update(), App::set_update);
    }

    fn apply_config(&mut self) {
        self.dl_manager
            .set_ytdlp_path(self.config.active_ytdlp_path());
        self.tc_manager
            .set_ffmpeg_path(self.config.ffmpeg_path.clone());
        let _ = self.config.save();
    }

    fn set_update(&mut self, ui: &MainWindow, info: Option<AppUpdateInfo>) {
        self.update_available = info;
        self.refresh_status(ui);
    }

    // ── ffmpeg / yt-dlp detection ────────────────────────────────────────────

    fn ffmpeg_detected(&mut self, ui: &MainWindow, path: Option<PathBuf>) {
        let found = path.or_else(|| self.ffmpeg_manager.managed_path());
        match found {
            Some(p) => {
                self.set_ffmpeg(Some(p.clone()));
                if self.config.ffmpeg_path.is_none() {
                    self.config.ffmpeg_path = Some(p.clone());
                }
                spawn_ui(
                    async move {
                        tokio::task::spawn_blocking(move || transcoder::detect_ffmpeg_version(&p))
                            .await
                            .ok()
                            .flatten()
                    },
                    |a, u, v| {
                        a.detected_ffmpeg_version = v;
                        a.refresh_manager(u);
                    },
                );
            }
            // Nothing installed: fetch a managed build in the background.
            None => self.download_ffmpeg(ui),
        }
        self.refresh_tc(ui);
        self.refresh_manager(ui);
    }

    fn set_ffmpeg(&mut self, path: Option<PathBuf>) {
        self.ffmpeg_available = path.is_some();
        self.ffmpeg_path = path.clone();
        self.tc_manager.set_ffmpeg_path(path);
    }

    fn detect_ytdlp(&self, path: PathBuf) {
        spawn_ui(
            async move {
                tokio::task::spawn_blocking(move || yt_dlp_backend::detect_ytdlp_version(&path))
                    .await
                    .ok()
                    .flatten()
            },
            |a, u, v| {
                a.detected_ytdlp_version = v;
                a.refresh_manager(u);
            },
        );
    }

    fn download_ffmpeg(&mut self, ui: &MainWindow) {
        if !auto_download_supported() {
            self.ffmpeg_error = Some(
                "Auto-download is not available on this platform. Please install ffmpeg manually."
                    .to_string(),
            );
        } else {
            if let Some(h) = self.ffmpeg_abort.take() {
                h.abort();
            }
            self.downloading_ffmpeg = true;
            self.ffmpeg_progress = 0.0;
            self.ffmpeg_error = None;
            let fm = Arc::clone(&self.ffmpeg_manager);
            self.ffmpeg_abort =
                Some(tokio::spawn(async move { fm.download_latest().await }).abort_handle());
        }
        self.refresh_manager(ui);
    }

    // ── downloads ────────────────────────────────────────────────────────────

    fn dl_job_at(&self, shown: i32) -> Option<&DownloadJob> {
        self.dl_jobs.iter().rev().nth(shown as usize)
    }

    fn tc_job_at(&self, shown: i32) -> Option<&TranscodeJob> {
        self.tc_jobs.iter().rev().nth(shown as usize)
    }

    fn start_download(&mut self, ui: &MainWindow) {
        let url = ui.get_url().trim().to_string();
        if url.is_empty() {
            return;
        }
        let content_type = pick(
            vec![
                ContentType::VideoAudio,
                ContentType::AudioOnly,
                ContentType::SubtitlesOnly,
            ],
            ui.get_dl_content_type(),
        );
        let preset = DownloadPreset {
            content_type,
            video_quality: pick(VideoQuality::all_variants(), ui.get_dl_quality()),
            video_container: pick(VideoContainer::all_variants(), ui.get_dl_container()),
            audio_format: pick(AudioFormat::all_variants(), ui.get_dl_audio_format()),
            embed_metadata: ui.get_dl_embed_metadata(),
            embed_thumbnail: ui.get_dl_embed_thumbnail(),
            sponsorblock: ytdlp_core::SponsorBlockOptions {
                enabled: ui.get_dl_sponsorblock(),
                ..Default::default()
            },
            output_template: ui.get_dl_template().to_string(),
            subtitles: ytdlp_core::SubtitleOptions {
                download: ui.get_dl_sub_download(),
                embed: ui.get_dl_sub_embed(),
                auto_generated: ui.get_dl_sub_auto(),
                languages: ui
                    .get_dl_sub_langs()
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect(),
            },
            prefer_hdr: ui.get_dl_prefer_hdr(),
            ..Default::default()
        };

        let job = DownloadJob::new(url.clone());
        let job_id = job.id;
        prune(&mut self.dl_jobs, |j| {
            matches!(
                j.status,
                DownloadStatus::Completed | DownloadStatus::Failed | DownloadStatus::Cancelled
            )
        });
        self.dl_jobs.push(job);

        self.dl_manager.start_download(DownloadRequest {
            job_id,
            url,
            output_dir: PathBuf::from(ui.get_dl_dir().as_str()),
            preset,
        });
        ui.set_url("".into());
        self.refresh_downloads(ui);
    }

    fn refresh_downloads(&self, ui: &MainWindow) {
        let rows = self
            .dl_jobs
            .iter()
            .rev()
            .map(|j| {
                let status = match j.status {
                    DownloadStatus::Completed => "Completed",
                    DownloadStatus::Failed => "Failed",
                    DownloadStatus::Cancelled => "Cancelled",
                    DownloadStatus::Downloading => "Downloading",
                    DownloadStatus::Processing => "Processing",
                    DownloadStatus::Pending => "Pending",
                };
                let speed = match (&j.speed, &j.eta) {
                    (Some(sp), Some(eta)) => format!("{sp} · ETA {eta} · "),
                    (Some(sp), None) => format!("{sp} · "),
                    _ => String::new(),
                };
                let running = matches!(
                    j.status,
                    DownloadStatus::Downloading | DownloadStatus::Processing
                );
                let done = j.status == DownloadStatus::Completed;
                Job {
                    title: j.title.clone().unwrap_or_else(|| j.url.clone()).into(),
                    subtitle: j.url.clone().into(),
                    status: status.into(),
                    detail: if running {
                        format!("{speed}{:.0}%", j.progress).into()
                    } else {
                        "".into()
                    },
                    error: j
                        .error_detail
                        .as_ref()
                        .map(|e| format!("Error: {e}"))
                        .unwrap_or_default()
                        .into(),
                    progress: j.progress,
                    running,
                    can_cancel: matches!(
                        j.status,
                        DownloadStatus::Downloading | DownloadStatus::Pending
                    ),
                    can_open: done && j.output_path.is_some(),
                    can_open_folder: done,
                }
            })
            .collect::<Vec<_>>();
        self.dl_model.set_vec(rows);
        let active = self
            .dl_jobs
            .iter()
            .filter(|j| {
                matches!(
                    j.status,
                    DownloadStatus::Downloading | DownloadStatus::Pending
                )
            })
            .count();
        ui.set_dl_count(count_label(active, self.dl_jobs.len()));
        self.refresh_status(ui);
    }

    // ── transcoder ───────────────────────────────────────────────────────────

    /// Any manual tweak turns the selected preset into "Custom".
    fn customize(&mut self, ui: &MainWindow) {
        self.preset.name = "Custom".to_string();
        self.refresh_tc(ui);
    }

    fn refresh_tc(&self, ui: &MainWindow) {
        let p = &self.preset;
        ui.set_tc_preset(
            self.presets
                .iter()
                .position(|x| x.name == p.name)
                .map_or(0, |i| i as i32 + 1),
        );
        ui.set_tc_container(index_of(&ContainerFormat::all_variants(), &p.container));
        ui.set_tc_vcodec(index_of(&VideoCodec::all_variants(), &p.video_codec));
        ui.set_tc_acodec(index_of(&AudioCodec::all_variants(), &p.audio_codec));
        ui.set_tc_resolution(index_of(&Resolution::all_variants(), &p.resolution));
        ui.set_tc_speed(index_of(&EncodingPreset::all_variants(), &p.speed));
        ui.set_tc_crf(p.crf as f32);
        ui.set_tc_hdr_available(p.container.supports_hdr());
        ui.set_tc_hdr(matches!(p.hdr_policy, HdrPolicy::Preserve));
        ui.set_ffmpeg_ok(self.ffmpeg_available);
        ui.set_tc_can_start(self.tc_input.is_some() && self.ffmpeg_available);
        ui.set_tc_input_name(
            self.tc_input
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
                .into(),
        );
        ui.set_tc_output_dir(dir_of(&self.tc_output_dir));

        let request = TranscodeRequest {
            job_id: Uuid::nil(),
            input: self
                .tc_input
                .clone()
                .unwrap_or_else(|| PathBuf::from("input.mp4")),
            output: PathBuf::from("output.ext"),
            preset: p.clone(),
        };
        ui.set_tc_command(
            format!(
                "ffmpeg {}",
                transcoder::build_ffmpeg_args(&request).join(" ")
            )
            .into(),
        );
        self.refresh_status(ui);
    }

    fn start_transcode(&mut self, ui: &MainWindow) {
        let Some(input) = self.tc_input.clone() else {
            return;
        };
        let ext = match &self.preset.container {
            ContainerFormat::Mp4 => "mp4",
            ContainerFormat::Mkv => "mkv",
            ContainerFormat::WebM => "webm",
            ContainerFormat::Mov => "mov",
            ContainerFormat::Avi => "avi",
            ContainerFormat::Flv => "flv",
            ContainerFormat::Mp3 => "mp3",
            ContainerFormat::Aac => "aac",
            ContainerFormat::Flac => "flac",
            ContainerFormat::Ogg => "ogg",
            ContainerFormat::Wav => "wav",
            ContainerFormat::Wma => "wma",
            ContainerFormat::M4a => "m4a",
            ContainerFormat::ThreeGp => "3gp",
            ContainerFormat::Ts => "ts",
            ContainerFormat::Vob => "vob",
            ContainerFormat::Gif => "gif",
        };
        let stem = input
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "output".to_string());
        let base_dir = self.tc_output_dir.clone().unwrap_or_else(|| {
            input
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."))
        });
        let mut output = base_dir.join(format!("{stem}_transcoded.{ext}"));
        if output == input {
            output = base_dir.join(format!("{stem}_transcoded_out.{ext}"));
        }

        prune(&mut self.tc_jobs, |j| {
            matches!(
                j.status,
                TranscodeStatus::Completed | TranscodeStatus::Failed | TranscodeStatus::Cancelled
            )
        });
        let mut job = TranscodeJob::new(input.clone(), output.clone());
        job.preset = Some(self.preset.clone());
        let job_id = job.id;
        self.tc_jobs.push(job);

        self.tc_manager.start_transcode(TranscodeRequest {
            job_id,
            input,
            output,
            preset: self.preset.clone(),
        });
        self.refresh_transcodes(ui);
    }

    fn refresh_transcodes(&self, ui: &MainWindow) {
        let rows = self
            .tc_jobs
            .iter()
            .rev()
            .map(|j| {
                let status = match j.status {
                    TranscodeStatus::Completed => "Completed",
                    TranscodeStatus::Failed => "Failed",
                    TranscodeStatus::Cancelled => "Cancelled",
                    TranscodeStatus::Running => "Running",
                    TranscodeStatus::Pending => "Pending",
                };
                let running = j.status == TranscodeStatus::Running;
                let fps = j.fps.map(|f| format!("{f:.0} fps · ")).unwrap_or_default();
                Job {
                    title: j
                        .input
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default()
                        .into(),
                    subtitle: j
                        .preset
                        .as_ref()
                        .map_or("(preset)".to_string(), |p| p.name.clone())
                        .into(),
                    status: status.into(),
                    detail: if running {
                        format!("{fps}{:.0}%", j.progress).into()
                    } else {
                        "".into()
                    },
                    error: j
                        .error_detail
                        .as_ref()
                        .map(|e| format!("Error: {e}"))
                        .unwrap_or_default()
                        .into(),
                    progress: j.progress,
                    running,
                    can_cancel: matches!(
                        j.status,
                        TranscodeStatus::Running | TranscodeStatus::Pending
                    ),
                    can_open: j.status == TranscodeStatus::Completed,
                    can_open_folder: false,
                }
            })
            .collect::<Vec<_>>();
        self.tc_model.set_vec(rows);
        let active = self
            .tc_jobs
            .iter()
            .filter(|j| {
                matches!(
                    j.status,
                    TranscodeStatus::Running | TranscodeStatus::Pending
                )
            })
            .count();
        ui.set_tc_count(count_label(active, self.tc_jobs.len()));
        self.refresh_status(ui);
    }

    // ── manager + status ─────────────────────────────────────────────────────

    fn refresh_manager(&self, ui: &MainWindow) {
        ui.set_yt_version(
            self.active_version
                .clone()
                .unwrap_or_else(|| "No version configured".to_string())
                .into(),
        );
        ui.set_yt_path(
            self.active_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "—".to_string())
                .into(),
        );
        ui.set_yt_reported(
            self.detected_ytdlp_version
                .as_ref()
                .map(|v| format!("Reported: {v}"))
                .unwrap_or_default()
                .into(),
        );
        ui.set_yt_error(self.ytdlp_error.clone().unwrap_or_default().into());
        ui.set_yt_system_path(dir_of(&self.system_path));
        ui.set_yt_loading(self.loading_ytdlp);
        ui.set_yt_downloading(self.downloading_version.clone().unwrap_or_default().into());
        ui.set_yt_progress(self.ytdlp_progress);

        let rows = self
            .versions
            .iter()
            .map(|v| {
                let state = if self.active_version.as_deref() == Some(v.tag_name.as_str()) {
                    3
                } else if self.downloading_version.as_deref() == Some(v.tag_name.as_str()) {
                    1
                } else if self.version_manager.is_version_installed(&v.tag_name) {
                    2
                } else {
                    0
                };
                Release {
                    tag: v.tag_name.clone().into(),
                    date: v.published_at.format("%Y-%m-%d").to_string().into(),
                    kind: if v.is_prerelease {
                        "pre-release"
                    } else {
                        "stable"
                    }
                    .into(),
                    state,
                }
            })
            .collect::<Vec<_>>();
        self.release_model.set_vec(rows);

        ui.set_ff_version(
            if self.ffmpeg_path.is_some() {
                self.detected_ffmpeg_version
                    .as_deref()
                    .unwrap_or("Detected")
            } else {
                "Not found"
            }
            .into(),
        );
        ui.set_ff_path(
            self.ffmpeg_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "—".to_string())
                .into(),
        );
        ui.set_ff_error(self.ffmpeg_error.clone().unwrap_or_default().into());
        ui.set_ff_downloading(self.downloading_ffmpeg);
        ui.set_ff_progress(self.ffmpeg_progress);
        ui.set_ff_can_download(auto_download_supported());
        ui.set_ff_download_text(
            if self.ffmpeg_path.is_some() {
                "Update to Latest ffmpeg"
            } else {
                "Download Latest ffmpeg"
            }
            .into(),
        );
        self.refresh_status(ui);
    }

    fn refresh_status(&self, ui: &MainWindow) {
        let engine = if self.config.use_system_ytdlp {
            "System yt-dlp".to_string()
        } else {
            match &self.config.active_ytdlp_version {
                Some(v) => format!("yt-dlp {v}"),
                None => "yt-dlp ready".to_string(),
            }
        };
        let ffmpeg = if self.ffmpeg_available {
            "ffmpeg ready"
        } else if self.downloading_ffmpeg {
            "ffmpeg downloading…"
        } else {
            "ffmpeg not found"
        };
        let active = self
            .dl_jobs
            .iter()
            .filter(|j| {
                matches!(
                    j.status,
                    DownloadStatus::Downloading | DownloadStatus::Pending
                )
            })
            .count()
            + self
                .tc_jobs
                .iter()
                .filter(|j| {
                    matches!(
                        j.status,
                        TranscodeStatus::Running | TranscodeStatus::Pending
                    )
                })
                .count();
        let tail = if active > 0 {
            format!("{active} active")
        } else {
            "Idle".to_string()
        };
        ui.set_status(format!("{engine}  ·  {ffmpeg}  ·  {tail}").into());
        ui.set_update_text(
            self.update_available
                .as_ref()
                .map(|i| format!("Update {} available", i.version))
                .unwrap_or_default()
                .into(),
        );
    }

    // ── events ───────────────────────────────────────────────────────────────

    fn handle_event(&mut self, event: &AppEvent, ui: &MainWindow) {
        match event {
            AppEvent::DownloadProgress { job_id, progress } => {
                if let Some(j) = self.dl_jobs.iter_mut().find(|j| j.id == *job_id) {
                    j.status = DownloadStatus::Downloading;
                    j.progress = progress.percent;
                    j.speed = progress.speed.clone();
                    j.eta = progress.eta.clone();
                }
                self.refresh_downloads(ui);
            }
            AppEvent::DownloadTitle { job_id, title } => {
                if let Some(j) = self.dl_jobs.iter_mut().find(|j| j.id == *job_id) {
                    j.title = Some(title.clone());
                }
                self.refresh_downloads(ui);
            }
            AppEvent::DownloadOutputPath { job_id, path } => {
                if let Some(j) = self.dl_jobs.iter_mut().find(|j| j.id == *job_id) {
                    j.output_path = Some(path.clone());
                }
                self.refresh_downloads(ui);
            }
            AppEvent::DownloadCompleted { job_id, .. } => {
                if let Some(j) = self.dl_jobs.iter_mut().find(|j| j.id == *job_id) {
                    j.status = DownloadStatus::Completed;
                    j.progress = 100.0;
                }
                self.refresh_downloads(ui);
            }
            AppEvent::DownloadFailed { job_id, error } => {
                if let Some(j) = self.dl_jobs.iter_mut().find(|j| j.id == *job_id) {
                    j.status = DownloadStatus::Failed;
                    j.error_detail = Some(error.clone());
                }
                self.refresh_downloads(ui);
            }
            AppEvent::DownloadCancelled { job_id } => {
                if let Some(j) = self.dl_jobs.iter_mut().find(|j| j.id == *job_id) {
                    j.status = DownloadStatus::Cancelled;
                }
                self.refresh_downloads(ui);
            }

            AppEvent::TranscodeProgress { job_id, progress } => {
                if let Some(j) = self.tc_jobs.iter_mut().find(|j| j.id == *job_id) {
                    j.status = TranscodeStatus::Running;
                    j.progress = progress.percent;
                    j.fps = progress.fps;
                    j.eta = progress.eta;
                }
                self.refresh_transcodes(ui);
            }
            AppEvent::TranscodeCompleted { job_id, result } => {
                if let Some(j) = self.tc_jobs.iter_mut().find(|j| j.id == *job_id) {
                    j.status = TranscodeStatus::Completed;
                    j.progress = 100.0;
                    j.output = result.output_path.clone();
                }
                self.refresh_transcodes(ui);
            }
            AppEvent::TranscodeFailed { job_id, error } => {
                if let Some(j) = self.tc_jobs.iter_mut().find(|j| j.id == *job_id) {
                    j.status = TranscodeStatus::Failed;
                    j.error_detail = Some(error.clone());
                }
                self.refresh_transcodes(ui);
            }
            AppEvent::TranscodeCancelled { job_id } => {
                if let Some(j) = self.tc_jobs.iter_mut().find(|j| j.id == *job_id) {
                    j.status = TranscodeStatus::Cancelled;
                }
                self.refresh_transcodes(ui);
            }

            AppEvent::YtDlpVersionsFetched(result) => {
                self.loading_ytdlp = false;
                match result {
                    Ok(v) => {
                        self.versions = v.clone();
                        self.ytdlp_error = None;
                    }
                    Err(e) => self.ytdlp_error = Some(e.clone()),
                }
                self.refresh_manager(ui);
            }
            AppEvent::YtDlpBinaryDownloadProgress { version, percent } => {
                if self.downloading_version.as_deref() == Some(version.as_str()) {
                    self.ytdlp_progress = *percent;
                    self.refresh_manager(ui);
                }
            }
            AppEvent::YtDlpBinaryDownloaded { version, path } => {
                self.downloading_version = None;
                self.ytdlp_progress = 0.0;
                self.ytdlp_abort = None;
                self.active_version = Some(version.clone());
                self.active_path = Some(path.clone());
                self.ytdlp_error = None;
                self.config.active_ytdlp_version = Some(version.clone());
                self.config.use_system_ytdlp = false;
                self.dl_manager.set_ytdlp_path(Some(path.clone()));
                let _ = self.config.save();
                self.detect_ytdlp(path.clone());
                self.refresh_manager(ui);
            }
            AppEvent::YtDlpBinaryDownloadFailed { error, .. } => {
                self.downloading_version = None;
                self.ytdlp_progress = 0.0;
                self.ytdlp_abort = None;
                self.ytdlp_error = Some(error.clone());
                self.refresh_manager(ui);
            }
            AppEvent::FfmpegDownloadProgress { percent } => {
                self.ffmpeg_progress = *percent;
                self.refresh_manager(ui);
            }
            AppEvent::FfmpegDownloaded { path, version } => {
                self.downloading_ffmpeg = false;
                self.ffmpeg_progress = 0.0;
                self.ffmpeg_abort = None;
                self.ffmpeg_error = None;
                self.detected_ffmpeg_version = Some(version.clone());
                self.config.ffmpeg_path = Some(path.clone());
                self.config.managed_ffmpeg_version = Some(version.clone());
                self.set_ffmpeg(Some(path.clone()));
                let _ = self.config.save();
                self.refresh_tc(ui);
                self.refresh_manager(ui);
            }
            AppEvent::FfmpegDownloadFailed { error } => {
                self.downloading_ffmpeg = false;
                self.ffmpeg_progress = 0.0;
                self.ffmpeg_abort = None;
                self.ffmpeg_error = Some(error.clone());
                self.refresh_manager(ui);
            }
            _ => {}
        }
    }
}

/// Drops the oldest finished jobs once the list reaches `MAX_JOBS`, bounding memory.
fn prune<T>(jobs: &mut Vec<T>, finished: impl Fn(&T) -> bool) {
    if jobs.len() >= MAX_JOBS {
        let mut excess = jobs.len() - MAX_JOBS + 1;
        jobs.retain(|j| {
            if excess > 0 && finished(j) {
                excess -= 1;
                false
            } else {
                true
            }
        });
    }
}
