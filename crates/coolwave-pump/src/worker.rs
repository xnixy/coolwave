//! The screen worker: one thread that owns the USB session with one screen (the
//! pump's or the case's) and sends it pictures, clips and the dashboard, one frame at a time.

use crate::engine::demo;
use crate::model::Model;
use crate::panel::{self as stats_panel, Composer};
use crate::session::{Panel, Setting};
use anyhow::{Context, Result};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub(crate) enum Request {
    Refresh(Sender<Result<Snapshot>>),
    Brightness(u8, Sender<Result<Snapshot>>),
    Rotate(u16, Sender<Result<Snapshot>>),
    Power(&'static str, Sender<Result<Snapshot>>),
    Apply(Setting, Sender<Result<Snapshot>>),
    /// Stop sending, so the pump goes back to its own animation.
    Animation(Sender<Result<Snapshot>>),
    /// Show the stats dashboard as the picture.
    Dashboard,
    ShowStill(Vec<u8>, Sender<Result<()>>),
    Play(Vec<Vec<u8>>, u64),
    Stop,
    /// The computer was locked (`true`) or unlocked.
    Locked(bool),
    /// Install a checked firmware package. The pump restarts afterwards.
    Firmware(Vec<u8>, Sender<Result<()>>),
    /// Put this picture over whatever is playing (`Some`), or take it away (`None`).
    Cover(Option<Arc<Vec<u8>>>),
}

#[derive(Clone)]
pub struct Snapshot {
    pub serial: String,
    pub firmware: String,
    pub brightness: u8,
    pub rotation: u16,
    pub free_space: String,
    pub screen_on: bool,
    pub display_in_sleep: bool,
}

/// The pump worker's queue, for code that has no handle to the window (the control socket).
static LIVE: Mutex<Option<Sender<Request>>> = Mutex::new(None);

/// Hands a request to the worker that is running now. False when none is.
pub(crate) fn send_live(request: Request) -> bool {
    let live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    live.as_ref().is_some_and(|tx| tx.send(request).is_ok())
}

#[derive(Clone)]
pub struct Worker {
    pub(crate) tx: Sender<Request>,
    cancel: Arc<AtomicBool>,
    /// 1000 means 1×. The playback loop reads this between frames.
    speed: Arc<AtomicU32>,
}

impl Worker {
    pub(crate) fn start(model: Model, stats: Arc<stats_panel::Shared>) -> Self {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let speed = Arc::new(AtomicU32::new(1000));
        let flag = Arc::clone(&cancel);
        let pace = Arc::clone(&speed);
        thread::spawn(move || worker_loop(model, rx, flag, pace, stats));
        if model == Model::Pump {
            *LIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx.clone());
        }
        Self { tx, cancel, speed }
    }

    pub(crate) fn play(&self, frames: Vec<Vec<u8>>, frame_ms: u64) -> Result<()> {
        self.cancel.store(false, Ordering::Relaxed);
        self.tx
            .send(Request::Play(frames, frame_ms))
            .context("screen worker stopped")?;
        Ok(())
    }

    pub(crate) fn set_speed(&self, speed: f32) {
        let thousandths = (speed.clamp(0.25, 2.0) * 1000.0).round() as u32;
        self.speed.store(thousandths.max(250), Ordering::Relaxed);
    }

    pub(crate) fn stop_playback(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Request::Stop);
    }
}

struct Playing {
    frames: Vec<Vec<u8>>,
    frame_ms: u64,
    index: usize,
    next_at: Instant,
    /// A frame has reached the pump. Later failures give up sooner than the login retry.
    delivered: bool,
    /// The live picture channel is open. The next frame can skip the wake and channel setup.
    prepared: bool,
    retries: u8,
    /// One picture, sent again so the panel does not fall back to its built-in clip.
    hold: bool,
    paused: bool,
    /// Send the stats dashboard in place of the frame.
    dashboard: bool,
    /// Made only to carry a cover picture, so taking the cover away leaves nothing playing.
    cover_only: bool,
}

/// The panel drops a live picture about a second after the frames stop.
const HOLD_MS: u64 = 500;

fn hold_of(jpeg: Vec<u8>) -> Playing {
    Playing {
        frames: vec![jpeg],
        frame_ms: HOLD_MS,
        index: 0,
        next_at: Instant::now() + Duration::from_millis(HOLD_MS),
        delivered: true,
        prepared: true,
        retries: 0,
        hold: true,
        paused: false,
        dashboard: false,
        cover_only: false,
    }
}

/// The dashboard is held like a still. Its frame is replaced as it is sent,
/// and stays black until the first dashboard is drawn.
fn dashboard_hold(size: crate::layout::Size) -> Playing {
    let black = image::RgbImage::new(size.w as u32, size.h as u32);
    Playing {
        frames: vec![stats_panel::encode(&black).unwrap_or_default()],
        frame_ms: HOLD_MS,
        index: 0,
        next_at: Instant::now(),
        delivered: false,
        prepared: false,
        retries: 0,
        hold: true,
        paused: false,
        dashboard: true,
        cover_only: false,
    }
}

/// `next_index` is the frame the loop would send next.
fn last_sent_index(next_index: usize, len: usize, delivered: bool) -> Option<usize> {
    if !delivered || len == 0 || next_index >= len {
        return None;
    }
    Some(if next_index == 0 {
        len - 1
    } else {
        next_index - 1
    })
}

fn hold_last(play: Playing) -> Option<Playing> {
    // The dashboard is already a held picture, and a cover has no picture of its own.
    if play.dashboard || play.cover_only {
        return Some(play);
    }
    let index = last_sent_index(play.index, play.frames.len(), play.delivered)?;
    let jpeg = play.frames.get(index)?.clone();
    Some(hold_of(jpeg))
}

fn open_panel(model: Model) -> Option<Panel> {
    if demo() {
        return None;
    }
    Panel::open(model)
        .and_then(|mut panel| {
            panel.connect()?;
            Ok(panel)
        })
        .ok()
}

enum AfterCommand {
    Pause,
    Wake,
    /// Brightness and rotation can kick the panel back to its built-in clip.
    Rewake,
    Keep,
}

fn worker_loop(
    model: Model,
    rx: Receiver<Request>,
    cancel: Arc<AtomicBool>,
    speed: Arc<AtomicU32>,
    stats: Arc<stats_panel::Shared>,
) {
    let mut panel = open_panel(model);
    let mut playing: Option<Playing> = None;
    let mut composer = Composer::default();
    // Set by `Request::Cover`. It is sent in place of every frame, so the picture or clip
    // underneath keeps its place and is back as soon as the cover goes.
    let mut cover: Option<Arc<Vec<u8>>> = None;
    loop {
        let wait = match &playing {
            Some(play) if play.paused => Duration::from_secs(3600),
            Some(play) => play.next_at.saturating_duration_since(Instant::now()),
            None => Duration::from_secs(3600),
        };
        let incoming = if playing.is_some() {
            rx.recv_timeout(wait).ok()
        } else {
            match rx.recv() {
                Ok(request) => Some(request),
                Err(_) => return,
            }
        };
        if let Some(request) = incoming {
            match request {
                Request::Stop => {
                    playing = playing.take().and_then(hold_last);
                    cancel.store(false, Ordering::Relaxed);
                }
                Request::Play(frames, frame_ms) => {
                    playing = Some(Playing {
                        frames,
                        frame_ms: frame_ms.max(1),
                        index: 0,
                        next_at: Instant::now(),
                        delivered: false,
                        prepared: false,
                        retries: 0,
                        hold: false,
                        paused: false,
                        dashboard: false,
                        cover_only: false,
                    });
                    cancel.store(false, Ordering::Relaxed);
                }
                Request::ShowStill(jpeg, reply) => {
                    cancel.store(false, Ordering::Relaxed);
                    playing = None;
                    if panel.is_none() {
                        panel = open_panel(model);
                    }
                    let result = (|| {
                        let panel = panel.as_mut().with_context(|| not_connected(model))?;
                        let composed = composer.frame(&stats, &jpeg, false);
                        let first = composed.as_deref().map_or(jpeg.as_slice(), Vec::as_slice);
                        panel.show_jpeg(first, &|| cancel.load(Ordering::Relaxed))
                    })();
                    if result.is_ok() && !cancel.load(Ordering::Relaxed) {
                        playing = Some(hold_of(jpeg));
                    }
                    let _ = reply.send(result);
                }
                Request::Dashboard => {
                    cancel.store(false, Ordering::Relaxed);
                    playing = Some(dashboard_hold(stats.size()));
                }
                Request::Cover(picture) => {
                    cover = picture;
                    if cover.is_some() && playing.is_none() {
                        playing = Some(Playing {
                            cover_only: true,
                            delivered: false,
                            ..hold_of(Vec::new())
                        });
                    }
                    if cover.is_none() && playing.as_ref().is_some_and(|play| play.cover_only) {
                        playing = None;
                    }
                    // Draw the change now, not at the next frame.
                    if let Some(play) = playing.as_mut() {
                        play.prepared = false;
                        play.next_at = Instant::now();
                    }
                }
                Request::Locked(locked) => {
                    if panel.is_none() {
                        panel = open_panel(model);
                    }
                    let effect = match panel.as_mut() {
                        Some(panel) => lock_change(panel, locked),
                        // Right after the computer wakes the pump may still be
                        // enumerating. Playback opens it once it is back.
                        None if !locked => AfterCommand::Wake,
                        None => AfterCommand::Keep,
                    };
                    after_command(&mut playing, effect);
                }
                Request::Firmware(package, reply) => {
                    // No frames may go out during the transfer: the pump writes
                    // every report it gets into the file.
                    playing = None;
                    cancel.store(false, Ordering::Relaxed);
                    if panel.is_none() {
                        panel = open_panel(model);
                    }
                    let result = (|| {
                        let panel = panel.as_mut().with_context(|| not_connected(model))?;
                        let state = panel.state()?;
                        if state["bootFinish"].as_u64() != Some(1) {
                            anyhow::bail!("the pump is still starting up. Try again in a minute");
                        }
                        let free = state["space"].as_u64().unwrap_or(0) * 1024;
                        if free < package.len() as u64 + 4 * 1024 * 1024 {
                            anyhow::bail!(
                                "the pump does not have enough free space for this package"
                            );
                        }
                        panel.install_firmware(&package)
                    })();
                    // The pump restarts after a good transfer, and a failed one
                    // may have left the handle unusable. Open a new one later.
                    panel = None;
                    let _ = reply.send(result);
                }
                Request::Animation(reply) => {
                    // The pump goes back to its animation about a second after
                    // frames stop. Closing the channel by command left it blank.
                    playing = None;
                    cancel.store(false, Ordering::Relaxed);
                    if panel.is_none() {
                        panel = open_panel(model);
                    }
                    let result = (|| {
                        let panel = panel.as_mut().with_context(|| not_connected(model))?;
                        read_snapshot(panel)
                    })();
                    let _ = reply.send(result);
                }
                other => {
                    let effect = match &other {
                        Request::Power("suspend", _) => AfterCommand::Pause,
                        Request::Power("resume", _) => AfterCommand::Wake,
                        Request::Apply(Setting::ScreenOn(false), _) => AfterCommand::Pause,
                        Request::Apply(Setting::ScreenOn(true), _) => AfterCommand::Wake,
                        Request::Brightness(_, _) | Request::Rotate(_, _) => AfterCommand::Rewake,
                        _ => AfterCommand::Keep,
                    };
                    if panel.is_none() {
                        panel = open_panel(model);
                    }
                    dispatch(&mut panel, model, other);
                    after_command(&mut playing, effect);
                }
            }
        }
        // A failed USB read or write can leave a dead handle. Open a new one next time.
        if panel.as_ref().is_some_and(Panel::io_failed) {
            panel = None;
            if let Some(play) = playing.as_mut() {
                play.prepared = false;
            }
        }
        if cancel.load(Ordering::Relaxed) {
            playing = playing.take().and_then(hold_last);
            cancel.store(false, Ordering::Relaxed);
            continue;
        }
        if playing.as_ref().is_some_and(|play| play.frames.is_empty()) {
            playing = None;
            continue;
        }
        if playing.as_ref().is_some_and(|play| play.paused) {
            continue;
        }
        let ready = match playing.as_ref() {
            Some(play) if Instant::now() < play.next_at => continue,
            // Open the picture channel once. Repeating that for every frame
            // of a one-frame hold blanks the panel.
            Some(play) => Some((!play.prepared, play.index)),
            None => None,
        };
        let Some((prepare, index)) = ready else {
            continue;
        };
        if panel.is_none() {
            panel = open_panel(model);
        }
        if panel.is_none() {
            if let Some(play) = playing.as_mut() {
                play.next_at = Instant::now() + Duration::from_millis(500);
            }
            continue;
        }
        if playing
            .as_ref()
            .is_some_and(|play| play.frames.get(index).is_none())
        {
            playing = None;
            continue;
        }
        let began = Instant::now();
        let result = {
            let panel = panel.as_mut().expect("panel is open");
            let play = playing.as_ref().expect("clip is loaded");
            let base = cover.as_deref().unwrap_or(&play.frames[index]);
            let composed = if cover.is_some() {
                None
            } else {
                composer.frame(&stats, base, play.dashboard)
            };
            let jpeg = composed.as_deref().map_or(base.as_slice(), Vec::as_slice);
            if prepare {
                panel.show_jpeg(jpeg, &|| cancel.load(Ordering::Relaxed))
            } else {
                panel.push_jpeg(jpeg, &|| cancel.load(Ordering::Relaxed))
            }
        };
        if result.is_err() {
            if panel.as_ref().is_some_and(Panel::io_failed) {
                panel = None;
            }
            // At sign-in and after the computer wakes, the pump USB can take a
            // while to come back, and the screen may have closed the live
            // channel. Keep the clip and try again, slower once the quick
            // retries run out. Giving up here left the screen on its own clip.
            if let Some(play) = playing.as_mut() {
                play.prepared = false;
                let limit = if play.delivered { 3 } else { 40 };
                play.retries = play.retries.saturating_add(1);
                let delay = if play.retries <= limit {
                    Duration::from_millis(500)
                } else {
                    if play.retries == limit + 1 {
                        // The handle may be stale without reporting an error.
                        panel = None;
                    } else if panel.as_mut().is_some_and(|panel| {
                        panel
                            .state()
                            .is_ok_and(|state| state["waterBlockScreen"].as_u64() == Some(0))
                    }) {
                        // Switched off. Turning it on again wakes playback.
                        play.paused = true;
                    }
                    Duration::from_secs(5)
                };
                play.next_at = Instant::now() + delay;
            }
            continue;
        }
        if let Some(play) = playing.as_mut() {
            play.delivered = true;
            play.prepared = true;
            play.retries = 0;
            let thousandths = speed.load(Ordering::Relaxed).clamp(250, 2000) as f32 / 1000.0;
            let gap = Duration::from_millis(play.frame_ms);
            // A dashboard that plays a moving lighting effect changes faster than a held still.
            let gap = match stats.dashboard_frame() {
                Some(frame) if play.dashboard && cover.is_none() => frame,
                _ => gap,
            };
            let gap = if play.hold {
                gap
            } else {
                gap.div_f32(thousandths)
            };
            let spent = began.elapsed();
            // If a frame already used up its slot, wait out another full slot.
            // Sending the next one immediately pegs a core trying to catch up.
            play.next_at = Instant::now() + next_frame_delay(gap, spent);
            let count = play.frames.len();
            play.index = (play.index + 1) % count.max(1);
        }
    }
}

fn after_command(playing: &mut Option<Playing>, effect: AfterCommand) {
    let Some(play) = playing.as_mut() else {
        return;
    };
    match effect {
        AfterCommand::Pause => play.paused = true,
        AfterCommand::Wake => {
            play.paused = false;
            play.delivered = false;
            play.prepared = false;
            play.retries = 0;
            play.next_at = Instant::now();
        }
        AfterCommand::Rewake => {
            if !play.paused {
                play.delivered = false;
                play.prepared = false;
                play.retries = 0;
                play.next_at = Instant::now();
            }
        }
        AfterCommand::Keep => {}
    }
}

/// Sleep the screen on lock and wake it on unlock. Like the ASUS app, an
/// unlock does not wake a screen that was switched off.
fn lock_change(panel: &mut Panel, locked: bool) -> AfterCommand {
    if locked {
        return match panel.power("suspend") {
            Ok(()) => AfterCommand::Pause,
            Err(_) => AfterCommand::Keep,
        };
    }
    let switched_off = panel
        .state()
        .is_ok_and(|state| state["waterBlockScreen"].as_u64() == Some(0));
    if switched_off {
        return AfterCommand::Keep;
    }
    // Wake playback even if this fails. After the computer sleeps the handle is
    // often dead, and playback opens a new one and sends resume itself.
    let _ = panel.power("resume");
    AfterCommand::Wake
}

/// Sleep until the next frame. A send that already ran long still waits a full
/// slot, so playback cannot busy-loop to catch up.
fn next_frame_delay(gap: Duration, spent: Duration) -> Duration {
    if gap > spent {
        gap - spent
    } else {
        gap
    }
}

fn dispatch(panel: &mut Option<Panel>, model: Model, request: Request) {
    match request {
        Request::Refresh(reply) => {
            let _ = reply.send(snapshot(panel, model));
        }
        Request::Brightness(value, reply) => {
            let result = (|| {
                let panel = panel.as_mut().with_context(|| not_connected(model))?;
                panel.brightness(value)?;
                read_snapshot(panel)
            })();
            let _ = reply.send(result);
        }
        Request::Rotate(degrees, reply) => {
            let result = (|| {
                let panel = panel.as_mut().with_context(|| not_connected(model))?;
                panel.rotate(degrees)?;
                read_snapshot(panel)
            })();
            let _ = reply.send(result);
        }
        Request::Power(event, reply) => {
            let result = (|| {
                let panel = panel.as_mut().with_context(|| not_connected(model))?;
                panel.power(event)?;
                read_snapshot(panel)
            })();
            let _ = reply.send(result);
        }
        Request::Apply(setting, reply) => {
            let result = (|| {
                let panel = panel.as_mut().with_context(|| not_connected(model))?;
                panel.apply(&setting)?;
                read_snapshot(panel)
            })();
            let _ = reply.send(result);
        }
        Request::ShowStill(_, reply) => {
            let _ = reply.send(Err(anyhow::anyhow!(
                format!("the picture was not handed to the {}", model.noun())
            )));
        }
        Request::Animation(reply) => {
            let _ = reply.send(Err(anyhow::anyhow!(
                format!("the request was not handed to the {}", model.noun())
            )));
        }
        Request::Firmware(_, reply) => {
            let _ = reply.send(Err(anyhow::anyhow!(
                format!("the firmware was not handed to the {}", model.noun())
            )));
        }
        Request::Play(_, _)
        | Request::Stop
        | Request::Dashboard
        | Request::Locked(_)
        | Request::Cover(_) => {}
    }
}

fn snapshot(panel: &mut Option<Panel>, model: Model) -> Result<Snapshot> {
    if demo() {
        anyhow::bail!("demo mode does not open the {}", model.noun());
    }
    if panel.is_none() {
        *panel = Some(Panel::open(model).and_then(|mut panel| {
            panel.connect()?;
            Ok(panel)
        })?);
    }
    read_snapshot(panel.as_mut().with_context(|| not_connected(model))?)
}

fn not_connected(model: Model) -> String {
    format!("the {} is not connected", model.noun())
}

fn read_snapshot(panel: &mut Panel) -> Result<Snapshot> {
    // `conn` is the handshake. Sending it again drops the live picture.
    let identity = panel.identity()?;
    let state = panel.state()?;
    let brightness = state["brightness"].as_u64().unwrap_or(0).min(100) as u8;
    let rotation = state["degree"].as_u64().unwrap_or(0) as u16;
    Ok(Snapshot {
        serial: identity["sn"].as_str().unwrap_or("unknown").to_string(),
        firmware: identity["version"]["firmware"]
            .as_str()
            .unwrap_or("unknown")
            .to_string(),
        brightness,
        rotation,
        free_space: state["space"].to_string(),
        screen_on: state["waterBlockScreen"].as_u64() != Some(0),
        display_in_sleep: state["displayInSleep"].as_u64() == Some(1),
    })
}

/// Set in debug builds by STRIX_LC_SCREEN_DEMO, to look at the window next to a

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_that_just_played_is_the_one_before_the_cursor() {
        assert_eq!(last_sent_index(0, 0, true), None);
        assert_eq!(last_sent_index(0, 4, false), None);
        assert_eq!(last_sent_index(1, 4, true), Some(0));
        assert_eq!(last_sent_index(0, 4, true), Some(3));
        assert_eq!(last_sent_index(0, 1, true), Some(0));
    }

    #[test]
    fn a_slow_frame_still_waits_a_full_slot() {
        let gap = Duration::from_millis(125);
        assert_eq!(
            next_frame_delay(gap, Duration::from_millis(40)),
            Duration::from_millis(85)
        );
        assert_eq!(next_frame_delay(gap, Duration::from_millis(125)), gap);
        assert_eq!(next_frame_delay(gap, Duration::from_millis(400)), gap);
    }
}
