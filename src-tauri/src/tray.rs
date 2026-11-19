//! System tray: the only always-available way to hide the HUD, switch mode or quit.
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::TrayIconBuilder;
use tauri::AppHandle;

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let toggle = MenuItemBuilder::with_id("toggle_hud", "Show / hide HUD").build(app)?;
    let mode = MenuItemBuilder::with_id("toggle_mode", "Switch Copilot / Tutor").build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "Quit Cue").build(app)?;
    let menu = MenuBuilder::new(app).items(&[&toggle, &mode, &quit]).build()?;
    let mut builder = TrayIconBuilder::new().tooltip("Cue").menu(&menu).on_menu_event(|app, event| {
        match event.id().as_ref() {
            "toggle_hud" => crate::ctl::toggle_visible(app),
            "toggle_mode" => crate::ctl::toggle_mode(app),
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
