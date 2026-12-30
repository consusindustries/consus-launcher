//! The launcher's own window, menu and tray icon. The window must always be
//! findable: the Dock or taskbar icon, Cmd-Tab or Alt-Tab, the tray icon, and
//! opening the app again each bring it back on their own. Quitting is an
//! explicit action, confirmed when it would close tools the launcher started.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Deserialize;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Window, WindowEvent};

use crate::tools;

pub const MAIN: &str = "main";
const TRAY: &str = "consus";
const QUIT: &str = "quit";
const SHOW: &str = "show";
const OPEN_TOOL: &str = "open-tool:";

/// Set once the person has chosen to quit, so the close that follows is
/// not asked about again.
static QUITTING: AtomicBool = AtomicBool::new(false);

/// macOS: set when the window was closed in full screen, so it hides once it
/// has left full screen.
static HIDE_AFTER_FULL_SCREEN: AtomicBool = AtomicBool::new(false);

/// Brings the window back from wherever it is: minimized, hidden, or behind
/// other windows.
pub fn show_main(app: &AppHandle) {
    // Asked back before a close in full screen finished: stay shown.
    HIDE_AFTER_FULL_SCREEN.store(false, Ordering::SeqCst);
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Quit as the person asked (menu, tray, Cmd-Q): at once when nothing the
/// launcher started is open; otherwise the window asks first and says what
/// will close.
pub fn request_quit(app: &AppHandle) {
    let open = tools::open_tools(app);
    if open.is_empty() {
        quit(app);
        return;
    }
    show_main(app);
    let _ = app.emit("quit-requested", open);
}

fn quit(app: &AppHandle) {
    QUITTING.store(true, Ordering::SeqCst);
    // RunEvent::Exit then closes the tools the launcher started (lib.rs).
    app.exit(0);
}

/// The person confirmed: quit, closing the tools the launcher started.
#[tauri::command]
pub fn quit_launcher(app: AppHandle) {
    quit(&app);
}

/// The window's close button.
///
/// macOS: hides the window. The launcher stays in the Dock and the menu bar,
/// and the tools it started keep running; the Dock icon, Cmd-Tab, the menu
/// bar icon and opening the app again bring the window back. In full screen
/// it leaves full screen first, then hides.
///
/// Windows: a hidden window has no taskbar button and no Alt-Tab entry, so
/// the window is never hidden there. Closing quits when no tool the launcher
/// started is open; otherwise the window asks (quit and close them, or
/// minimize instead).
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != MAIN || QUITTING.load(Ordering::SeqCst) {
        return;
    }
    if let WindowEvent::CloseRequested { api, .. } = event {
        if cfg!(target_os = "macos") {
            api.prevent_close();
            if window.is_fullscreen().unwrap_or(false) {
                // Hiding a full-screen window leaves its Space behind, black.
                // Leave full screen first; the window hides once that ends
                // (hide_after_full_screen).
                HIDE_AFTER_FULL_SCREEN.store(true, Ordering::SeqCst);
                let _ = window.set_fullscreen(false);
            } else {
                let _ = window.hide();
            }
            return;
        }
        let open = tools::open_tools(window.app_handle());
        if !open.is_empty() {
            api.prevent_close();
            // A minimized window would ask out of sight.
            show_main(window.app_handle());
            let _ = window.emit("quit-requested", open);
        }
    }
}

/// macOS: the app menu's Quit goes through `request_quit`, so Cmd-Q asks
/// before it closes running tools. The rest is Tauri's default menu.
#[cfg(target_os = "macos")]
pub fn app_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    use tauri::menu::MenuItemKind;
    let menu = Menu::default(app)?;
    if let Some(MenuItemKind::Submenu(first)) = menu.items()?.into_iter().next() {
        if let Some(last @ MenuItemKind::Predefined(_)) = first.items()?.pop() {
            first.remove(&last)?;
        }
        let name = app.package_info().name.clone();
        first.append(&MenuItem::with_id(app, QUIT, format!("Quit {name}"), true, Some("CmdOrCtrl+Q"))?)?;
    }
    Ok(menu)
}

pub fn on_menu_event(app: &AppHandle, id: &str) {
    if id == QUIT {
        request_quit(app);
    } else if id == SHOW {
        show_main(app);
    } else if let Some(tool) = id.strip_prefix(OPEN_TOOL) {
        // Opened by the page, the same path as clicking the tile.
        show_main(app);
        let _ = app.emit("tray-open-tool", tool.to_string());
    }
}

/// A tool the tray menu offers to open, as the page sees it.
#[derive(Deserialize)]
pub struct TrayTool {
    key: String,
    label: String,
}

fn tray_menu(app: &AppHandle, status: &str, tools: &[TrayTool]) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    // Named first, so nobody wonders what this icon is.
    menu.append(&MenuItem::with_id(app, "name", "Consus Launcher", false, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "status", status, false, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, SHOW, "Open Consus Launcher", true, None::<&str>)?)?;
    if !tools.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        for t in tools.iter().take(4) {
            menu.append(&MenuItem::with_id(app, format!("{OPEN_TOOL}{}", t.key), &t.label, true, None::<&str>)?)?;
        }
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, QUIT, "Quit Consus Launcher", true, None::<&str>)?)?;
    Ok(menu)
}

/// The tray (Windows) or menu bar (macOS) icon: a second way back to the
/// window, never the only one, since both systems may hide it.
pub fn add_tray(app: &AppHandle) -> tauri::Result<()> {
    let menu = tray_menu(app, "Not signed in", &[])?;
    let builder = TrayIconBuilder::with_id(TRAY).menu(&menu).tooltip("Consus Launcher");
    #[cfg(target_os = "macos")]
    let builder = builder.icon(template_icon()).icon_as_template(true).show_menu_on_left_click(true);
    #[cfg(not(target_os = "macos"))]
    let builder = {
        let b = builder.show_menu_on_left_click(false);
        match app.default_window_icon() {
            Some(icon) => b.icon(icon.clone()),
            None => b.icon(template_icon()),
        }
    };
    // No on_menu_event here: a tray's menu handler is one more app-wide listener
    // (tauri tray/mod.rs), and the app already has one (lib.rs). Two would run
    // every menu click twice.
    builder
        .on_tray_icon_event(|tray, e| {
            // Windows: a left click opens the window; the right click shows the menu.
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                if !cfg!(target_os = "macos") {
                    show_main(tray.app_handle());
                }
            }
        })
        .build(app)?;
    Ok(())
}

/// The page keeps the tray current: who is signed in and how the connection
/// is, and the tools that can be opened right now.
#[tauri::command]
pub fn set_tray(app: AppHandle, status: String, tools: Vec<TrayTool>) -> Result<(), String> {
    let Some(tray) = app.tray_by_id(TRAY) else { return Ok(()) };
    let menu = tray_menu(&app, &status, &tools).map_err(|e| e.to_string())?;
    tray.set_menu(Some(menu)).map_err(|e| e.to_string())?;
    tray.set_tooltip(Some(format!("Consus Launcher: {status}"))).map_err(|e| e.to_string())?;
    Ok(())
}

/// The menu bar mark, drawn here so no image file or decoder is needed: a
/// ring with a dot, black on transparent (macOS tints a template image to
/// match the menu bar). 36 pixels, shown at 18 points.
fn template_icon() -> Image<'static> {
    const S: u32 = 36;
    let mut rgba = vec![0u8; (S * S * 4) as usize];
    let c = (S as f32 - 1.0) / 2.0;
    for y in 0..S {
        for x in 0..S {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            // Coverage of the ring (radius 15, 3 wide) and the dot (radius 6),
            // softened over one pixel at each edge.
            let ring = (1.5 - (d - 14.5).abs() + 0.5).clamp(0.0, 1.0);
            let dot = (6.0 - d + 0.5).clamp(0.0, 1.0);
            let a = ring.max(dot);
            rgba[((y * S + x) * 4 + 3) as usize] = (a * 255.0).round() as u8;
        }
    }
    Image::new_owned(rgba, S, S)
}

/// macOS: Cmd-Tab and a click on the Dock icon make the app active without
/// touching a hidden or minimized window. Each time the app becomes active
/// the window comes back, so it is never left out of sight.
#[cfg(target_os = "macos")]
pub fn show_on_activate(app: &AppHandle) {
    use block2::RcBlock;
    use objc2_app_kit::NSApplicationDidBecomeActiveNotification;
    use objc2_foundation::{NSNotification, NSNotificationCenter};
    use std::ptr::NonNull;

    let handle = app.clone();
    let block = RcBlock::new(move |_: NonNull<NSNotification>| {
        if let Some(w) = handle.get_webview_window(MAIN) {
            let hidden = !w.is_visible().unwrap_or(true) || w.is_minimized().unwrap_or(false);
            if hidden {
                show_main(&handle);
            }
        }
    });
    // Safety: the observer runs on the main thread (no queue given, and
    // AppKit posts this notification there); it lives as long as the app.
    let observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSApplicationDidBecomeActiveNotification),
            None,
            None,
            &block,
        )
    };
    std::mem::forget(observer);
}

/// macOS: the second half of closing in full screen (on_window_event). Tao
/// sends no event when a window has left full screen, so this listens for
/// AppKit's own notification, then hides the window.
#[cfg(target_os = "macos")]
pub fn hide_after_full_screen(app: &AppHandle) {
    use block2::RcBlock;
    use objc2_foundation::{NSNotification, NSNotificationCenter, NSString};
    use std::ptr::NonNull;

    let handle = app.clone();
    let block = RcBlock::new(move |_: NonNull<NSNotification>| {
        if HIDE_AFTER_FULL_SCREEN.swap(false, Ordering::SeqCst) {
            if let Some(w) = handle.get_webview_window(MAIN) {
                let _ = w.hide();
            }
        }
    });
    // AppKit's NSWindowDidExitFullScreenNotification, by its value (the
    // same as its name), so objc2-app-kit needs no NSWindow feature.
    let name = NSString::from_str("NSWindowDidExitFullScreenNotification");
    // Safety: as in show_on_activate; AppKit posts this on the main thread.
    let observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(&name),
            None,
            None,
            &block,
        )
    };
    std::mem::forget(observer);
}

/// Windows: a second start finds the launcher already running, brings its
/// window forward, and exits. macOS does this itself (LaunchServices opens
/// the running app, which then gets RunEvent::Reopen).
#[cfg(windows)]
pub fn hand_off_to_running() -> bool {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW};

    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let name = wide("Local\\io.consus.launcher.window");
    // Held for the life of this process; Windows releases it on exit.
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if mutex.is_null() || unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        return false;
    }
    // By class as well as title: a File Explorer window on a folder named
    // "Consus Launcher" has the same title. The class is the one Tauri gives
    // its windows (tauri-runtime-wry). The first launcher may hold the mutex
    // a moment before its window exists, so this waits up to three seconds.
    let class = wide("Tauri Window");
    let title = wide("Consus Launcher");
    for _ in 0..20 {
        let hwnd = unsafe { FindWindowW(class.as_ptr(), title.as_ptr()) };
        if !hwnd.is_null() {
            unsafe {
                ShowWindow(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
                SetForegroundWindow(hwnd);
            }
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_bar_mark_is_a_ring_around_a_dot() {
        let icon = template_icon();
        let alpha = |x: u32, y: u32| icon.rgba()[((y * icon.width() + x) * 4 + 3) as usize];
        assert_eq!(alpha(17, 17), 255, "the dot");
        assert_eq!(alpha(17, 8), 0, "the gap between dot and ring");
        assert_eq!(alpha(17, 3), 255, "the ring");
        assert_eq!(alpha(0, 0), 0, "the corner");
    }
}
