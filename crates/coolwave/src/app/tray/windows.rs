//! The tray icon on Windows: a notification area icon with a hidden window of its own, on a thread
//! of its own that runs the window's message loop. GPUI has no tray icon, and its thread is
//! headless while the window is closed, so the icon lives apart from it, as ksni's does on Linux.
//!
//! A left click opens the window; a right click opens the menu. When Explorer restarts, the icon
//! is put up again.

use super::{Command, OnCommand, effects};
use coolwave_core::effects::Effect;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, mpsc};
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, DispatchMessageW,
    GetCursorPos, GetMessageW, GetSystemMetrics, HICON, HMENU, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR,
    LoadIconW, LoadImageW, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, SetForegroundWindow, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP, WM_CLOSE, WM_DESTROY,
    WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
};

/// The icon's clicks come to the hidden window as this message.
const WM_TRAY: u32 = WM_APP + 1;
/// The tooltip changed: put it on the icon.
const WM_REFRESH: u32 = WM_APP + 2;
const ICON_ID: u32 = 1;

// The menu's items.
const ID_SHOW: usize = 1;
const ID_LIGHTS: usize = 2;
const ID_QUIT: usize = 3;
/// The effects' items: `ID_EFFECT` + the effect's place in `effects()`.
const ID_EFFECT: usize = 100;

/// What the menu and the tooltip show, and where its asks go. One tray icon per process.
struct State {
    effect: Effect,
    lighting_on: bool,
    on_command: OnCommand,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// Explorer broadcasts this when it starts again, with a new notification area.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

pub struct Handle {
    /// The hidden window, as a number so the handle can cross threads.
    window: usize,
    thread: JoinHandle<()>,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.lock().unwrap_or_else(|poison| poison.into_inner()).as_mut().map(f)
}

pub fn spawn(effect: Effect, lighting_on: bool, on_command: OnCommand) -> Result<Handle, String> {
    *STATE.lock().unwrap_or_else(|poison| poison.into_inner()) = Some(State { effect, lighting_on, on_command });
    let (made, window) = mpsc::channel::<Result<usize, String>>();
    let thread = std::thread::Builder::new()
        .name("cw-tray".into())
        .spawn(move || {
            // SAFETY: the window and the icon are made, used and destroyed on this thread.
            match unsafe { create() } {
                Ok(hwnd) => {
                    let _ = made.send(Ok(hwnd as usize));
                    // SAFETY: the message loop of this thread's own window.
                    unsafe { run_loop() };
                }
                Err(error) => {
                    let _ = made.send(Err(error));
                }
            }
        })
        .map_err(|error| error.to_string())?;
    match window.recv() {
        Ok(Ok(window)) => Ok(Handle { window, thread }),
        Ok(Err(error)) => {
            let _ = thread.join();
            Err(error)
        }
        Err(_) => Err("the tray's thread ended".into()),
    }
}

pub fn update(handle: &Handle, effect: Effect, lighting_on: bool) {
    with_state(|state| {
        if effect != Effect::Off {
            state.effect = effect;
        }
        state.lighting_on = lighting_on;
    });
    // SAFETY: posting to a window handle is safe; a stale one just fails.
    unsafe { PostMessageW(handle.window as HWND, WM_REFRESH, 0, 0) };
}

pub fn shutdown(handle: Handle) {
    // SAFETY: as in `update`. The window takes the icon down as it closes and ends its loop.
    unsafe { PostMessageW(handle.window as HWND, WM_CLOSE, 0, 0) };
    let _ = handle.thread.join();
    *STATE.lock().unwrap_or_else(|poison| poison.into_inner()) = None;
}

/// Makes the hidden window and puts the icon up.
unsafe fn create() -> Result<HWND, String> {
    let class = wide("CoolwaveTray");
    let title = wide("Coolwave");
    // SAFETY: the strings outlive the calls; the class's procedure is `window_proc`.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(window_proc);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::Relaxed);
        // A top-level window that is never shown: a message-only one wouldn't hear TaskbarCreated.
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return Err("could not make the tray's window".into());
        }
        if !put_up(hwnd, NIM_ADD) {
            DestroyWindow(hwnd);
            return Err("the notification area refused the icon".into());
        }
        Ok(hwnd)
    }
}

unsafe fn run_loop() {
    // SAFETY: a plain message loop on the thread that owns the window.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// The app's icon at the notification area's size: the exe's own (resource 1, as build.rs puts it
/// there), or Windows' generic one.
unsafe fn icon() -> HICON {
    // SAFETY: loading a resource from this module, by number.
    unsafe {
        let (cx, cy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        let own = LoadImageW(GetModuleHandleW(std::ptr::null()), 1 as _, IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR);
        if own.is_null() { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) } else { own as HICON }
    }
}

fn tooltip() -> String {
    with_state(|state| {
        if state.lighting_on { format!("Coolwave: {}", state.effect.name()) } else { "Coolwave: lights off".to_owned() }
    })
    .unwrap_or_else(|| "Coolwave".to_owned())
}

/// Adds the icon (`NIM_ADD`) or brings its tooltip up to date (`NIM_MODIFY`).
unsafe fn put_up(hwnd: HWND, message: u32) -> bool {
    // SAFETY: the structure is filled in full and outlives the call.
    unsafe {
        let mut data: NOTIFYICONDATAW = std::mem::zeroed();
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = ICON_ID;
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = icon();
        let tip: Vec<u16> = tooltip().encode_utf16().take(data.szTip.len() - 1).collect();
        data.szTip[..tip.len()].copy_from_slice(&tip);
        Shell_NotifyIconW(message, &data) != 0
    }
}

unsafe fn take_down(hwnd: HWND) {
    // SAFETY: as in `put_up`.
    unsafe {
        let mut data: NOTIFYICONDATAW = std::mem::zeroed();
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = ICON_ID;
        Shell_NotifyIconW(NIM_DELETE, &data);
    }
}

fn send(command: Command) {
    // Called with the state unlocked: the app may update the tray from its answer.
    if let Some(on_command) = with_state(|state| state.on_command.clone()) {
        on_command(command);
    }
}

/// The menu at the pointer: open, lighting on, the effect, quit. Picks run here, on the tray's thread.
unsafe fn show_menu(hwnd: HWND) {
    let Some((effect, lighting_on)) = with_state(|state| (state.effect, state.lighting_on)) else {
        return;
    };
    let item = |menu: HMENU, flags: u32, id: usize, label: &str| {
        let label = wide(label);
        // SAFETY: the label outlives the call; the menu copies it.
        unsafe { AppendMenuW(menu, flags, id, label.as_ptr()) };
    };
    // SAFETY: the menus are made, shown and destroyed here, on the window's thread.
    unsafe {
        let effect_menu = CreatePopupMenu();
        for (index, choice) in effects().enumerate() {
            let checked = if choice == effect { MF_CHECKED } else { 0 };
            item(effect_menu, MF_STRING | checked, ID_EFFECT + index, choice.name());
        }
        let menu = CreatePopupMenu();
        item(menu, MF_STRING, ID_SHOW, "Open Coolwave");
        item(menu, MF_SEPARATOR, 0, "");
        item(menu, MF_STRING | if lighting_on { MF_CHECKED } else { 0 }, ID_LIGHTS, "Lighting on");
        // The submenu goes with the menu it is in.
        item(menu, MF_STRING | MF_POPUP, effect_menu as usize, "Effect");
        item(menu, MF_SEPARATOR, 0, "");
        item(menu, MF_STRING, ID_QUIT, "Quit");

        let mut at = POINT { x: 0, y: 0 };
        GetCursorPos(&mut at);
        // Without this the menu stays open when the pointer clicks elsewhere.
        SetForegroundWindow(hwnd);
        let picked = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            at.x,
            at.y,
            0,
            hwnd,
            std::ptr::null(),
        ) as usize;
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);

        match picked {
            ID_SHOW => send(Command::Show),
            ID_LIGHTS => {
                with_state(|state| state.lighting_on = !lighting_on);
                send(Command::SetLighting(!lighting_on));
            }
            ID_QUIT => send(Command::Quit),
            id if id >= ID_EFFECT => {
                if let Some(choice) = effects().nth(id - ID_EFFECT) {
                    with_state(|state| {
                        state.effect = choice;
                        state.lighting_on = true;
                    });
                    send(Command::SetEffect(choice));
                }
            }
            _ => return,
        }
        put_up(hwnd, NIM_MODIFY);
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: called by Windows on the window's thread, with its own handle.
    unsafe {
        match message {
            WM_TRAY => {
                match lparam as u32 {
                    WM_LBUTTONUP => send(Command::Show),
                    WM_RBUTTONUP => show_menu(hwnd),
                    _ => {}
                }
                0
            }
            WM_REFRESH => {
                put_up(hwnd, NIM_MODIFY);
                0
            }
            WM_CLOSE => {
                take_down(hwnd);
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ if message != 0 && message == TASKBAR_CREATED.load(Ordering::Relaxed) => {
                put_up(hwnd, NIM_ADD);
                0
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}
