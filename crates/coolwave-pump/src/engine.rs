//! What the app does, without a window: the screen worker that talks to one
//! screen (the pump's or the case's), the jobs that wait on it, and the state both
//! front ends show. The WinUI window on Windows and the GTK window on Linux draw
//! from `Controller`, one per screen.

use crate::firmware;
use crate::lock;
use crate::media::{self, photo_jpeg, video_jpegs, Crop};
use crate::model::Model;
// `Panel` is the USB session with the screen; `stats_panel` draws the widgets.
use crate::panel as stats_panel;
use crate::session::Setting;
use crate::settings::{self, Settings, Source};
use crate::tray::{TrayAction, TrayMenu, Wake};
use crate::worker::{Request, Snapshot, Worker};
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// The pump state, the chosen picture, and the settings. Every action the
/// window offers is a method here, so both windows behave the same.
pub struct Controller {
    /// The screen this controller drives.
    pub model: Model,
    pub worker: Worker,
    pub snapshot: Option<Snapshot>,
    /// The brightness slider. It follows the pump unless the screen is off.
    pub brightness: u8,
    pub status: String,
    pub busy: bool,
    pub chosen: Option<PathBuf>,
    pub source_width: u32,
    pub source_height: u32,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub speed: f32,
    pending: Option<Receiver<JobResult>>,
    preview_rx: Option<Receiver<Result<media::Preview>>>,
    pub asus_running: bool,
    asus_checked: Instant,
    pub settings: Settings,
    pub tray: TrayMenu,
    pub tray_rx: Receiver<TrayAction>,
    resume_when_ready: bool,
    /// Read by the lock watcher.
    follow_lock: Arc<AtomicBool>,
    /// A checked firmware package waiting for the user to confirm.
    pub firmware_offer: Option<firmware::Package>,
    /// Shared with the stats panel thread and the screen worker.
    pub stats: Arc<stats_panel::Shared>,
    /// The window is on screen. The panel thread reads readings faster then.
    pub window_open: bool,
}

impl Controller {
    /// Loads the settings, starts the worker, and reads the pump. `wake` is
    /// called from other threads when the tray wants the window's attention.
    pub fn new(model: Model, wake: Wake) -> Self {
        let saved = Settings::load(model);
        let stats = Arc::new(stats_panel::Shared::new(model));
        stats.configure(panel_config(&saved, true));
        stats_panel::register(Arc::clone(&stats));
        let worker = Worker::start(model, Arc::clone(&stats));
        worker.set_speed(saved.speed);
        let pending = Some(spawn_snapshot(&worker));
        let mut chosen = None;
        let mut preview_rx = None;
        let mut resume_when_ready = saved.source == Source::Dashboard;
        if let Some(path) = saved.last_path.clone() {
            let path = PathBuf::from(path);
            if path.exists() {
                if saved.source == Source::Picture {
                    resume_when_ready = saved.resume_last;
                }
                preview_rx = Some(spawn_preview(path.clone()));
                chosen = Some(path);
            }
        }
        if saved.start_with_windows {
            let _ = settings::set_run_at_logon(true, saved.start_in_tray);
        }
        let follow_lock = Arc::new(AtomicBool::new(saved.sleep_when_locked));
        spawn_lock_watcher(model, worker.tx.clone(), Arc::clone(&follow_lock));
        let (tray_tx, tray_rx) = mpsc::sync_channel(64);
        Self {
            model,
            worker,
            snapshot: None,
            brightness: 100,
            status: format!("Reading the {}…", model.noun()),
            busy: true,
            chosen,
            source_width: 0,
            source_height: 0,
            zoom: saved.zoom.clamp(1.0, 4.0),
            pan_x: saved.pan_x.clamp(-1.0, 1.0),
            pan_y: saved.pan_y.clamp(-1.0, 1.0),
            speed: saved.speed.clamp(0.25, 2.0),
            pending,
            preview_rx,
            asus_running: false,
            asus_checked: Instant::now()
                .checked_sub(Duration::from_secs(10))
                .unwrap_or_else(Instant::now),
            settings: saved,
            tray: TrayMenu::build(tray_tx, wake),
            tray_rx,
            resume_when_ready,
            follow_lock,
            firmware_offer: if model == Model::Pump { demo_firmware() } else { None },
            stats,
            window_open: true,
        }
    }

    #[cfg_attr(windows, allow(dead_code))]
    pub fn crop(&self) -> Crop {
        Crop {
            zoom: self.zoom,
            pan_x: self.pan_x,
            pan_y: self.pan_y,
            out: (self.model.width(), self.model.height()),
        }
    }

    /// "Quit the ROG STRIX LC app first." with this screen's ASUS app.
    fn quit_asus_first(&self) -> String {
        format!("Quit {} first.", self.model.asus_app())
    }

    /// Firmware updates are only known for the pump.
    pub fn takes_firmware(&self) -> bool {
        self.model == Model::Pump
    }

    /// The preview of the chosen file is still being made.
    pub fn loading_preview(&self) -> bool {
        self.preview_rx.is_some()
    }

    #[cfg_attr(windows, allow(dead_code))]
    pub fn is_video(&self) -> bool {
        self.chosen.as_deref().is_some_and(media::is_video)
    }

    #[cfg_attr(windows, allow(dead_code))]
    pub fn chosen_name(&self) -> Option<String> {
        self.chosen
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
    }

    /// Closing the window keeps the app running in the tray.
    #[cfg(not(windows))]
    pub fn closes_to_tray(&self) -> bool {
        self.settings.close_to_tray && self.tray.available
    }

    /// Tell the panel thread what to draw. Cheap enough to call every frame.
    pub fn sync_stats_panel(&self) {
        let config = panel_config(&self.settings, self.window_open);
        if self.stats.config() != config {
            self.stats.configure(config);
        }
    }

    pub fn persist(&mut self) {
        self.settings.zoom = self.zoom;
        self.settings.pan_x = self.pan_x;
        self.settings.pan_y = self.pan_y;
        self.settings.speed = self.speed;
        self.settings.last_path = self.chosen.as_ref().map(|path| path.display().to_string());
        if let Err(error) = self.settings.save() {
            self.status = format!("{error:#}");
        }
    }

    /// The periodic work: finished jobs, the ASUS app check, and what the
    /// panel thread draws. Returns true when a job finished.
    pub fn tick(&mut self) -> bool {
        let finished = self.poll();
        self.refresh_asus_flag();
        self.sync_stats_panel();
        finished
    }

    /// Something is still running that the window should check on soon.
    #[cfg(windows)]
    pub fn waiting(&self) -> bool {
        self.pending.is_some() || self.preview_rx.is_some()
    }

    fn maybe_resume(&mut self) {
        if !self.resume_when_ready {
            return;
        }
        self.resume_when_ready = false;
        if self.asus_running {
            self.status = format!("{} The last file was not sent.", self.quit_asus_first());
            return;
        }
        if self.settings.source == Source::Dashboard {
            self.show_dashboard();
        } else if self.chosen.as_ref().is_some_and(|path| path.exists()) {
            self.send_chosen();
        }
    }

    pub fn refresh_asus_flag(&mut self) {
        if self.asus_checked.elapsed() < Duration::from_secs(3) {
            return;
        }
        self.asus_running = asus_app_running(self.model);
        self.asus_checked = Instant::now();
    }

    /// Takes a finished job. Returns true when there was one.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = self.pending.as_ref() else {
            return false;
        };
        let Ok(result) = rx.try_recv() else {
            return false;
        };
        self.pending = None;
        self.busy = false;
        match result {
            JobResult::Snapshot(Ok(shot)) => {
                // A switched-off screen reports brightness 0. Keep the slider where it was.
                if shot.screen_on {
                    self.brightness = shot.brightness;
                }
                self.snapshot = Some(shot);
                self.busy = false;
                if self.resume_when_ready {
                    self.maybe_resume();
                } else if self.status.starts_with("Reading the ") {
                    self.status = if self.tray.available {
                        "Ready.".into()
                    } else {
                        "Ready. This desktop has no tray, so closing the window quits.".into()
                    };
                }
            }
            JobResult::Snapshot(Err(error)) => {
                self.busy = false;
                self.status = format!("{error:#}");
                self.maybe_resume();
            }
            JobResult::Applied(Ok(shot), done) => {
                if shot.screen_on {
                    self.brightness = shot.brightness;
                }
                self.snapshot = Some(shot);
                self.status = done;
            }
            JobResult::Applied(Err(error), _) => {
                self.status = format!("{error:#}");
            }
            JobResult::Done(Ok(())) => {
                self.status = format!("On the {}. It stays while this app is open.", self.model.noun());
                self.pending = Some(spawn_snapshot(&self.worker));
                self.busy = true;
            }
            JobResult::Done(Err(error)) => {
                self.status = format!("{error:#}");
            }
            JobResult::Playing(count) => {
                let stay = if self.settings.close_to_tray {
                    "Closing the window leaves it running in the tray."
                } else {
                    "The window has to stay open."
                };
                self.status = format!("Playing {count} frames at {:.2}×. {stay}", self.speed);
            }
            JobResult::Failed(error) => {
                self.status = error;
            }
            JobResult::Firmware(result) => {
                self.status = match result {
                    Ok(()) => "Firmware sent. The pump is installing it and restarting. \
                               This takes about half a minute."
                        .into(),
                    Err(error) => format!("Firmware was not installed: {error:#}"),
                };
                // Read the pump again once it is back, then show what was on it.
                self.snapshot = None;
                self.busy = true;
                self.resume_when_ready = true;
                self.pending = Some(spawn_snapshot_after_restart(&self.worker));
            }
        }
        true
    }

    /// Takes the preview of the chosen file once it is made. The window turns
    /// it into whatever it draws pictures with.
    pub fn take_preview(&mut self) -> Option<media::Preview> {
        let rx = self.preview_rx.as_ref()?;
        let result = rx.try_recv().ok()?;
        self.preview_rx = None;
        match result {
            Ok(preview) => {
                self.source_width = preview.width;
                self.source_height = preview.height;
                self.status = format!("Drag the frame to crop, then show it on the {}.", self.model.noun());
                Some(preview)
            }
            Err(error) => {
                self.status = format!("{error:#}");
                None
            }
        }
    }

    /// Check a firmware package the user picked. A good one waits in
    /// `firmware_offer` for the user to confirm.
    pub fn offer_firmware(&mut self, path: &Path) {
        if !self.takes_firmware() {
            self.status = format!("Firmware updates are not supported for the {} yet.", self.model.noun());
            return;
        }
        match firmware::read(path) {
            Ok(package) => {
                let installed = self.snapshot.as_ref().map(|shot| shot.firmware.clone());
                if installed
                    .as_deref()
                    .is_some_and(|installed| firmware::is_downgrade(&package.version, installed))
                {
                    self.status = format!(
                        "{} is older than the pump's {}. The pump does not go back to older firmware.",
                        package.version,
                        installed.unwrap_or_default()
                    );
                    return;
                }
                self.firmware_offer = Some(package);
            }
            Err(error) => self.status = format!("{error:#}"),
        }
    }

    pub fn install_firmware(&mut self) {
        let Some(package) = self.firmware_offer.take() else {
            return;
        };
        if !self.takes_firmware() {
            return;
        }
        if self.asus_running {
            self.status = self.quit_asus_first();
            return;
        }
        self.busy = true;
        self.status = format!(
            "Sending firmware {}. Keep the computer awake…",
            package.version
        );
        let (tx, rx) = mpsc::channel();
        let worker_tx = self.worker.tx.clone();
        thread::spawn(move || {
            let (reply_tx, reply_rx) = mpsc::channel();
            let result = if worker_tx
                .send(Request::Firmware(package.bytes, reply_tx))
                .is_err()
            {
                Err(anyhow_worker())
            } else {
                reply_rx.recv().unwrap_or_else(|_| Err(anyhow_worker()))
            };
            let _ = tx.send(JobResult::Firmware(result));
        });
        self.pending = Some(rx);
    }

    pub fn refresh(&mut self) {
        self.busy = true;
        self.status = format!("Reading the {}…", self.model.noun());
        self.pending = Some(spawn_snapshot(&self.worker));
    }

    /// Hand one request to the screen worker. The reply refreshes the controls.
    /// `working` shows while the pump is busy and `done` replaces it on success.
    fn run_on_worker(
        &mut self,
        working: String,
        done: String,
        request: impl FnOnce(Sender<Result<Snapshot>>) -> Request + Send + 'static,
    ) {
        if self.asus_running {
            self.status = self.quit_asus_first();
            return;
        }
        self.busy = true;
        self.status = working;
        let (tx, rx) = mpsc::channel();
        let worker_tx = self.worker.tx.clone();
        thread::spawn(move || {
            let (reply_tx, reply_rx) = mpsc::channel();
            let result = if worker_tx.send(request(reply_tx)).is_err() {
                Err(anyhow_worker())
            } else {
                reply_rx.recv().unwrap_or_else(|_| Err(anyhow_worker()))
            };
            let _ = tx.send(JobResult::Applied(result, done));
        });
        self.pending = Some(rx);
    }

    pub fn apply_brightness(&mut self) {
        let value = self.brightness;
        self.run_on_worker(
            "Setting brightness…".into(),
            format!("Brightness is {value}%."),
            move |reply| Request::Brightness(value, reply),
        );
    }

    pub fn apply_rotation(&mut self, degrees: u16) {
        self.run_on_worker(
            format!("Rotating to {degrees}°…"),
            format!("Rotated to {degrees}°."),
            move |reply| Request::Rotate(degrees, reply),
        );
    }

    pub fn apply_power(&mut self, event: &'static str) {
        let (working, done) = match event {
            "resume" => ("Waking the screen…", "The screen is awake."),
            _ => ("Putting the screen to sleep…", "The screen is asleep."),
        };
        self.run_on_worker(working.into(), done.into(), move |reply| {
            Request::Power(event, reply)
        });
    }

    pub fn show_animation(&mut self) {
        if self.asus_running {
            self.status = self.quit_asus_first();
            return;
        }
        self.settings.source = Source::Animation;
        self.persist();
        self.run_on_worker(
            "Stopping the picture…".into(),
            format!(
                "The {} animation comes back about a second after the picture stops.",
                self.model.noun()
            ),
            Request::Animation,
        );
    }

    pub fn show_dashboard(&mut self) {
        if self.asus_running {
            self.status = self.quit_asus_first();
            return;
        }
        if self.worker.tx.send(Request::Dashboard).is_err() {
            self.status = format!("{:#}", anyhow_worker());
            return;
        }
        self.settings.source = Source::Dashboard;
        self.persist();
        self.status = "Showing the stats dashboard. It updates once a second.".into();
    }

    pub fn apply_setting(&mut self, setting: Setting) {
        let (working, done) = match &setting {
            Setting::ScreenOn(true) => ("Turning the screen on…", "The screen is on.".into()),
            Setting::ScreenOn(false) => ("Turning the screen off…", "The screen is off.".into()),
            Setting::DisplayInSleep(true) => (
                "Setting standby mode…",
                "The standby clip plays while the computer sleeps.".into(),
            ),
            Setting::DisplayInSleep(false) => (
                "Setting standby mode…",
                "The screen turns off while the computer sleeps.".into(),
            ),
        };
        self.run_on_worker(working.into(), done, move |reply| {
            Request::Apply(setting, reply)
        });
    }

    pub fn send_chosen(&mut self) {
        if self.asus_running {
            self.status = self.quit_asus_first();
            return;
        }
        let Some(path) = self.chosen.clone() else {
            return;
        };
        if self.settings.source != Source::Picture {
            self.settings.source = Source::Picture;
            self.persist();
        }
        self.worker.stop_playback();
        self.busy = true;
        let (tx, rx) = mpsc::channel();
        let crop = self.crop();
        self.worker.set_speed(self.speed);
        if media::is_video(&path) {
            self.status = "Preparing the video…".into();
            let player = self.worker.clone();
            thread::spawn(move || match video_jpegs(&path, &crop) {
                Ok(clip) => {
                    let count = clip.frames.len();
                    let frame_ms = clip.frame_ms;
                    // Play from this thread. The window may be parked off-screen, and a
                    // parked window must not have to paint before the pump gets frames.
                    if let Err(error) = player.play(clip.frames, frame_ms) {
                        let _ = tx.send(JobResult::Failed(format!("{error:#}")));
                        return;
                    }
                    let _ = tx.send(JobResult::Playing(count));
                }
                Err(error) => {
                    let _ = tx.send(JobResult::Failed(format!("{error:#}")));
                }
            });
        } else {
            self.status = "Sending the photo…".into();
            let worker_tx = self.worker.tx.clone();
            thread::spawn(move || {
                let jpeg = match photo_jpeg(&path, &crop) {
                    Ok(jpeg) => jpeg,
                    Err(error) => {
                        let _ = tx.send(JobResult::Done(Err(error)));
                        return;
                    }
                };
                let (reply_tx, reply_rx) = mpsc::channel();
                if worker_tx.send(Request::ShowStill(jpeg, reply_tx)).is_err() {
                    let _ = tx.send(JobResult::Done(Err(anyhow_worker())));
                    return;
                }
                match reply_rx.recv() {
                    Ok(result) => {
                        let _ = tx.send(JobResult::Done(result));
                    }
                    Err(_) => {
                        let _ = tx.send(JobResult::Done(Err(anyhow_worker())));
                    }
                }
            });
        }
        self.pending = Some(rx);
    }

    pub fn cancel_firmware(&mut self) {
        self.firmware_offer = None;
        self.status = "Firmware update cancelled.".into();
    }

    /// Use this photo or video from now on, starting with a fresh crop.
    pub fn choose(&mut self, path: PathBuf) {
        self.source_width = 0;
        self.source_height = 0;
        self.reset_crop();
        self.chosen = Some(path.clone());
        self.status = "Loading preview…".into();
        self.preview_rx = Some(spawn_preview(path));
        self.persist();
    }

    pub fn reset_crop(&mut self) {
        self.zoom = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.speed = speed.clamp(0.25, 2.0);
        self.worker.set_speed(self.speed);
    }

    pub fn stop_video(&mut self) {
        self.worker.stop_playback();
        self.status = "Stopped. The last frame stays until you quit.".into();
    }

    pub fn set_sleep_when_locked(&mut self, follow: bool) {
        self.settings.sleep_when_locked = follow;
        self.follow_lock.store(follow, Ordering::Relaxed);
        self.persist();
    }
}

fn spawn_preview(path: PathBuf) -> Receiver<Result<media::Preview>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(media::preview_jpeg(&path));
    });
    rx
}

/// A demo opened with "firmware" shows the dialog for the downloaded package.
fn demo_firmware() -> Option<firmware::Package> {
    if !(demo() && std::env::var("STRIX_LC_SCREEN_DEMO").as_deref() == Ok("firmware")) {
        return None;
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let path = PathBuf::from(home)
        .join("Downloads")
        .join("FW_ROG_Strix_LC_IV_360_ARGB_LCD_V1.0.6.zip");
    firmware::read(&path).ok()
}

/// running copy: no USB, no single-instance check, and its own window title.
pub fn demo() -> bool {
    let debug_demo = cfg!(debug_assertions) && std::env::var_os("STRIX_LC_SCREEN_DEMO").is_some();
    debug_demo || std::env::var_os("COOLWAVE_UI_PREVIEW").is_some()
}

enum JobResult {
    Snapshot(Result<Snapshot>),
    /// A setting was sent. The string replaces the "working" status on success.
    Applied(Result<Snapshot>, String),
    Done(Result<()>),
    /// The worker is already playing. The UI only needs the count for its status line.
    Playing(usize),
    Firmware(Result<()>),
    Failed(String),
}

/// Wait for the pump to restart, then read it. It is gone for about ten
/// seconds and takes a while longer to finish booting.
fn spawn_snapshot_after_restart(worker: &Worker) -> Receiver<JobResult> {
    let (tx, rx) = mpsc::channel();
    let worker_tx = worker.tx.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(15));
        let mut last = Err(anyhow_worker());
        for _ in 0..20 {
            let (reply_tx, reply_rx) = mpsc::channel();
            if worker_tx.send(Request::Refresh(reply_tx)).is_err() {
                break;
            }
            last = reply_rx.recv().unwrap_or_else(|_| Err(anyhow_worker()));
            if last.is_ok() {
                break;
            }
            thread::sleep(Duration::from_secs(3));
        }
        let _ = tx.send(JobResult::Snapshot(last));
    });
    rx
}

fn spawn_snapshot(worker: &Worker) -> Receiver<JobResult> {
    let (tx, rx) = mpsc::channel();
    let worker_tx = worker.tx.clone();
    thread::spawn(move || {
        let (reply_tx, reply_rx) = mpsc::channel();
        if worker_tx.send(Request::Refresh(reply_tx)).is_err() {
            let _ = tx.send(JobResult::Snapshot(Err(anyhow_worker())));
            return;
        }
        match reply_rx.recv() {
            Ok(result) => {
                let _ = tx.send(JobResult::Snapshot(result));
            }
            Err(_) => {
                let _ = tx.send(JobResult::Snapshot(Err(anyhow_worker())));
            }
        }
    });
    rx
}

/// What the stats panel thread should draw for these settings.
fn panel_config(settings: &Settings, window_open: bool) -> stats_panel::Config {
    let picture = (settings.stats_on_picture && settings.source == Source::Picture).then(|| {
        settings
            .picture_layout
            .as_ref()
            .map(|layout| layout.widgets.clone())
            .unwrap_or_default()
    });
    let dashboard = (settings.source == Source::Dashboard)
        .then(|| settings.dashboard_layout.clone().unwrap_or_default());
    stats_panel::Config {
        picture,
        dashboard,
        window_open,
        fahrenheit: settings.fahrenheit,
    }
}

fn spawn_lock_watcher(model: Model, worker_tx: Sender<Request>, follow_lock: Arc<AtomicBool>) {
    thread::spawn(move || {
        let mut last: Option<bool> = None;
        loop {
            thread::sleep(lock::POLL);
            if !follow_lock.load(Ordering::Relaxed) || asus_app_running(model) {
                last = None;
                continue;
            }
            let Some(locked) = lock::session_locked() else {
                continue;
            };
            // The first reading only matters if the computer is already locked.
            let changed = match last {
                Some(before) => before != locked,
                None => locked,
            };
            last = Some(locked);
            if changed && worker_tx.send(Request::Locked(locked)).is_err() {
                return;
            }
        }
    });
}

fn asus_app_running(model: Model) -> bool {
    #[cfg(windows)]
    {
        return process_exists(model.asus_exe());
    }
    #[cfg(not(windows))]
    {
        let _ = model;
        false
    }
}

#[cfg(windows)]
fn process_exists(exe_name: &str) -> bool {
    #[repr(C)]
    struct ProcessEntry {
        size: u32,
        usage: u32,
        process_id: u32,
        default_heap_id: usize,
        module_id: u32,
        threads: u32,
        parent_process_id: u32,
        pri_class_base: i32,
        flags: u32,
        exe_file: [u16; 260],
    }
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> *mut core::ffi::c_void;
        fn Process32FirstW(snapshot: *mut core::ffi::c_void, entry: *mut ProcessEntry) -> i32;
        fn Process32NextW(snapshot: *mut core::ffi::c_void, entry: *mut ProcessEntry) -> i32;
        fn CloseHandle(handle: *mut core::ffi::c_void) -> i32;
    }
    const SNAPPROCESS: u32 = 0x0000_0002;
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(SNAPPROCESS, 0);
        if snapshot.is_null() || snapshot == -1isize as *mut core::ffi::c_void {
            return false;
        }
        let mut entry = ProcessEntry {
            size: std::mem::size_of::<ProcessEntry>() as u32,
            usage: 0,
            process_id: 0,
            default_heap_id: 0,
            module_id: 0,
            threads: 0,
            parent_process_id: 0,
            pri_class_base: 0,
            flags: 0,
            exe_file: [0; 260],
        };
        let mut found = false;
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let len = entry
                    .exe_file
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(entry.exe_file.len());
                let name = String::from_utf16_lossy(&entry.exe_file[..len]);
                if name.eq_ignore_ascii_case(exe_name) {
                    found = true;
                    break;
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
        found
    }
}

fn anyhow_worker() -> anyhow::Error {
    anyhow::anyhow!("the screen worker stopped")
}
