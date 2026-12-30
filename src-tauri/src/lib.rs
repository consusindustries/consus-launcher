mod chatgpt;
mod claude_code;
mod cline;
mod clipboard;
mod codex;
mod config;
mod custom;
mod factory;
mod keychain;
mod models;
mod opencode;
mod pi;
mod policy;
mod portal;
mod settings;
mod signin;
mod tools;
mod vscode;
mod window;

use std::sync::Mutex;
use tauri::Manager;

// Tools run this binary through a link to get the key; which name they use
// decides the output shape. In that case there is no window, just stdout.
// The stem, so a Windows link's ".exe" does not matter.
fn helper_mode() -> Option<bool> {
    let arg0 = std::env::args_os().next()?;
    let name = std::path::Path::new(&arg0).file_stem()?.to_str()?;
    match name {
        tools::HELPER_NAME => Some(true),
        n if tools::HELPERS.contains(&n) => Some(false),
        _ => None,
    }
}

/// Run as `consus` (macOS): the command, in the person's terminal, with no
/// window (tools/command.rs).
#[cfg(target_os = "macos")]
fn command_mode() -> bool {
    std::env::args_os().next().is_some_and(|a| std::path::Path::new(&a).file_name().and_then(|n| n.to_str()) == Some("consus"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if let Some(json) = helper_mode() {
        // Run by a Consus copy of Claude or ChatGPT, under its own home.
        #[cfg(target_os = "macos")]
        if let Some(code) = keychain::from_moved_home() {
            std::process::exit(code);
        }
        std::process::exit(keychain::print_helper(json));
    }
    #[cfg(target_os = "macos")]
    if command_mode() {
        std::process::exit(tools::command::main());
    }
    // Run by consus.cmd (Windows; tools/command.rs).
    #[cfg(windows)]
    if std::env::args_os().nth(1).is_some_and(|a| a == tools::command::WIN_FLAG) {
        std::process::exit(tools::command::main_win());
    }
    // Opened again while running: the running launcher's window comes
    // forward instead of a second launcher starting.
    #[cfg(windows)]
    if window::hand_off_to_running() {
        return;
    }
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.menu(window::app_menu);
    builder
        .plugin(tauri_plugin_opener::init())
        .on_menu_event(|app, e| window::on_menu_event(app, e.id().as_ref()))
        .on_window_event(window::on_window_event)
        .manage(tools::Children(Mutex::new(Vec::new())))
        .manage(signin::Pending(Mutex::new(None)))
        .setup(|app| {
            if let Err(e) = window::add_tray(app.handle()) {
                eprintln!("tray icon: {e}");
            }
            #[cfg(target_os = "macos")]
            window::show_on_activate(app.handle());
            #[cfg(target_os = "macos")]
            window::hide_after_full_screen(app.handle());
            // Before anything reads the settings, so the startup removal
            // below already sees the org's last document.
            if let Ok(dir) = app.path().app_config_dir() {
                custom::init(dir.clone());
                settings::init(dir);
            }
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                tools::remove_turned_off(&handle);
                // Signed in on a launcher that made the helpers only when it
                // set a tool up: a lock that came later needs them now.
                if keychain::get_key().is_some() {
                    tools::write_helpers(&handle);
                }
                tools::set_up_command(&handle);
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            keychain::keychain_get_key,
            keychain::keychain_set_key,
            keychain::keychain_delete_key,
            portal::validate_key,
            portal::check_update,
            portal::sync_device_policy,
            settings::get_settings,
            signin::start_signin,
            signin::cancel_signin,
            signin::poll_signin,
            signin::signin_info,
            signin::store_pasted_key,
            signin::discard_dead_key,
            signin::adopt_helper_key,
            signin::revoke_key,
            tools::detect_tools,
            tools::connector_notices,
            tools::launch_tool,
            tools::launch_tool_in_folder,
            tools::consus_command_status,
            tools::remove_tool_configs,
            tools::vscode::vscode_copy_key,
            window::quit_launcher,
            window::set_tray,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| match event {
            // macOS: a click on the Dock icon, or opening the app again.
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => window::show_main(app),
            tauri::RunEvent::Exit => {
                tools::terminate_children(app);
                clipboard::clear_pending();
            }
            _ => {}
        });
}
