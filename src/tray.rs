//! The menu bar icon. With it MX Driver can keep working with no window
//! open and nothing in the Dock. Also the app's own menu at the top left.

use crate::update::Updater;
use crate::{actions, login};
use eframe::egui;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

pub struct Tray {
    _icon: TrayIcon,
    _app_menu: Menu,
    status: MenuItem,
    check: MenuItem,
    login: Option<CheckMenuItem>,
}

/// The menus shown at the top left while the window is in front: the usual
/// app menu with "Check for Updates…" added, and a Window menu so that ⌘W
/// and ⌘M work.
fn app_menu(check: &MenuItem) -> Option<Menu> {
    let app = Submenu::with_items(
        "MX Driver",
        true,
        &[
            &PredefinedMenuItem::about(None, None),
            check,
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::services(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(None),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::quit(None),
        ],
    )
    .ok()?;
    let window = Submenu::with_items(
        "Window",
        true,
        &[&PredefinedMenuItem::minimize(None), &PredefinedMenuItem::close_window(None)],
    )
    .ok()?;
    let menu = Menu::with_items(&[&app, &window]).ok()?;
    menu.init_for_nsapp();
    Some(menu)
}

impl Tray {
    /// Must be called on the main thread, once the app is up.
    pub fn new(ctx: egui::Context, updater: Updater) -> Option<Self> {
        let menu = Menu::new();
        let status = MenuItem::new("Looking for your mouse", false, None);
        let open = MenuItem::new("Open MX Driver", true, None);
        let check = MenuItem::new("Check for updates…", true, None);
        let quit = MenuItem::new("Quit MX Driver", true, None);
        let check_in_app_menu = MenuItem::new("Check for Updates…", true, None);
        let login = login::available().then(|| CheckMenuItem::new("Start at login", true, login::enabled(), None));

        menu.append(&status).ok()?;
        menu.append(&PredefinedMenuItem::separator()).ok()?;
        menu.append(&open).ok()?;
        if let Some(item) = &login {
            menu.append(item).ok()?;
        }
        menu.append(&check).ok()?;
        menu.append(&PredefinedMenuItem::separator()).ok()?;
        menu.append(&quit).ok()?;
        let app_menu = app_menu(&check_in_app_menu)?;

        let (open_id, quit_id) = (open.id().clone(), quit.id().clone());
        let check_ids = [check.id().clone(), check_in_app_menu.id().clone()];
        let login_id = login.as_ref().map(|item| item.id().clone());
        // Runs on the main thread, also while the window is closed.
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            if event.id == open_id {
                actions::show_app();
            } else if event.id == quit_id {
                actions::quit_app();
            } else if check_ids.contains(&event.id) {
                // the answer, or the progress, shows in the window
                actions::show_app();
                match updater.status().0 {
                    crate::update::Status::Available(_) => updater.install(),
                    _ => updater.check_now(),
                }
            } else if Some(&event.id) == login_id.as_ref() {
                if let Err(e) = login::set(!login::enabled()) {
                    eprintln!("could not change the login setting: {e}");
                }
            }
            ctx.request_repaint();
        })));

        let size = 54;
        let icon = Icon::from_rgba(glyph(size), size, size).ok()?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_icon_templated(icon)
            .with_tooltip("MX Driver")
            .build()
            .ok()?;
        Some(Self { _icon: tray, _app_menu: app_menu, status, check, login })
    }

    /// The first line of the menu: what the mouse is up to.
    pub fn set_status(&self, text: &str) {
        if self.status.text() != text {
            self.status.set_text(text);
        }
    }

    /// Say in the menu that a newer version is waiting, or go back to the
    /// plain "Check for updates…".
    pub fn set_update(&self, version: Option<&str>) {
        let text = match version {
            Some(v) => format!("Update to {v}…"),
            None => "Check for updates…".to_string(),
        };
        if self.check.text() != text {
            self.check.set_text(text);
        }
    }

    pub fn set_login(&self, on: bool) {
        if let Some(item) = &self.login {
            if item.is_checked() != on {
                item.set_checked(on);
            }
        }
    }
}

/// A small mouse seen from above, drawn in black so macOS can tint it to
/// suit a light or dark menu bar. Returns RGBA pixels.
pub fn glyph(size: u32) -> Vec<u8> {
    let px = 2.0 / size as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for row in 0..size {
        for col in 0..size {
            let x = (col as f32 + 0.5) * px - 1.0;
            let y = 1.0 - (row as f32 + 0.5) * px;
            // body: a tall rounded shape, drawn as an outline
            let (hx, hy, r) = (0.50, 0.80, 0.46);
            let (qx, qy) = ((x.abs() - hx + r).max(0.0), (y.abs() - hy + r).max(0.0));
            let body = (qx * qx + qy * qy).sqrt() + (x.abs() - hx + r).max(y.abs() - hy + r).min(0.0) - r;
            let outline = body.abs() - 0.075;
            // wheel: a filled pill near the front
            let wy = (y - 0.36).abs() - 0.13;
            let wheel = (x * x + wy.max(0.0) * wy.max(0.0)).sqrt() - 0.12;
            let d = outline.min(wheel);
            let alpha = (0.5 - d / px).clamp(0.0, 1.0);
            out.extend_from_slice(&[0, 0, 0, (alpha * 255.0).round() as u8]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_bar_icon_is_a_clean_black_shape() {
        let size = 54;
        let pixels = glyph(size);
        assert_eq!(pixels.len(), (size * size * 4) as usize);
        let alpha = |x: u32, y: u32| pixels[((y * size + x) * 4 + 3) as usize];
        assert!(pixels.chunks(4).all(|p| p[..3] == [0, 0, 0]), "only the alpha varies");
        assert_eq!(alpha(0, 0), 0, "corners are empty");
        assert_eq!(alpha(size / 2, size - 3), 0, "nothing below the body");
        assert_eq!(alpha(size / 2, size / 2 - 10), 255, "the wheel is solid");
        assert_eq!(alpha(size / 2, size / 2 + 10), 0, "the body is hollow");
        let solid = pixels.chunks(4).filter(|p| p[3] > 128).count();
        assert!((250..900).contains(&solid), "{solid} solid pixels");
    }
}
