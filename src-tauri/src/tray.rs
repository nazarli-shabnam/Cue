//! System tray: the only always-available way to hide the HUD, switch mode or quit.
use tauri::menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::AppHandle;

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let toggle = MenuItemBuilder::with_id("toggle_hud", "Show / hide HUD").build(app)?;
    let mode = MenuItemBuilder::with_id("toggle_mode", "Switch Copilot / Tutor").build(app)?;
    let listen = MenuItemBuilder::with_id("toggle_listen", "Start / stop listening").build(app)?;
    let settings = MenuItemBuilder::with_id("settings", "Settings…").build(app)?;
    let companion = MenuItemBuilder::with_id("toggle_companion", "Show / hide cursor companion").build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "Quit Cue").build(app)?;
    let stop = MenuItemBuilder::with_id("tutorial_stop", "Stop tutorial").build(app)?;
    let (entries, _) = crate::runner::list(app);
    let mut menu = MenuBuilder::new(app).items(&[&toggle, &mode, &listen, &companion, &settings, &PredefinedMenuItem::separator(app)?]);
    for e in &entries {
        let item = MenuItemBuilder::with_id(format!("tutorial:{}", e.id), format!("Start tutorial: {}", e.title)).build(app)?;
        menu = menu.item(&item);
    }
    let menu = menu.item(&stop).item(&PredefinedMenuItem::separator(app)?).item(&quit).build()?;
    let mut builder = TrayIconBuilder::new().tooltip("Cue").menu(&menu).on_menu_event(|app, event| {
        let id = event.id().as_ref();
        if let Some(t) = id.strip_prefix("tutorial:") {
            return crate::runner::start(app, t);
        }
        match id {
            "toggle_hud" => crate::ctl::toggle_visible(app),
            "toggle_mode" => crate::ctl::toggle_mode(app),
            "toggle_listen" => crate::ctl::listen_toggle(app),
            "toggle_companion" => crate::companion::toggle(app),
            "settings" => crate::ctl::settings_open(app),
            "tutorial_stop" => crate::runner::stop(app, Some("Tutorial stopped")),
            "quit" => app.exit(0),
            _ => {}
        }
    });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}
