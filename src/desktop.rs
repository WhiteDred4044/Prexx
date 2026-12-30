use eframe::egui;
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::sync::mpsc::{self, Receiver};

pub enum Action {
    Compress,
    Convert,
    Show,
    Quit,
}
pub struct Desktop {
    manager: Option<GlobalHotKeyManager>,
    keys: Vec<HotKey>,
    pub events: Receiver<Action>,
    #[cfg(windows)]
    tray: Option<tray_icon::TrayIcon>,
}
impl Desktop {
    pub fn new(ctx: &egui::Context) -> Self {
        let (tx, events) = mpsc::channel();
        let sender = tx.clone();
        let repaint = ctx.clone();
        let ids = std::sync::Arc::new(std::sync::Mutex::new((0_u32, 0_u32)));
        let callback_ids = ids.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state != HotKeyState::Pressed {
                return;
            }
            let (compress, convert) = *callback_ids.lock().unwrap_or_else(|e| e.into_inner());
            let action = if event.id == compress {
                Some(Action::Compress)
            } else if event.id == convert {
                Some(Action::Convert)
            } else {
                None
            };
            if let Some(action) = action {
                let _ = sender.send(action);
                repaint.request_repaint();
            }
        }));
        let manager = GlobalHotKeyManager::new().ok();
        #[cfg(windows)]
        {
            let sender = tx.clone();
            let repaint = ctx.clone();
            tray_icon::menu::MenuEvent::set_event_handler(Some(
                move |e: tray_icon::menu::MenuEvent| {
                    let action = match e.id.as_ref() {
                        "show" => Some(Action::Show),
                        "quit" => Some(Action::Quit),
                        _ => None,
                    };
                    if let Some(action) = action {
                        let _ = sender.send(action);
                        repaint.request_repaint();
                    }
                },
            ));
        }
        let _ = HOTKEY_IDS.set(ids);
        Self {
            manager,
            keys: Vec::new(),
            events,
            #[cfg(windows)]
            tray: None,
        }
    }
    pub fn keys(&mut self, compress: &str, convert: &str) -> Result<(), String> {
        let a = parse_key(compress).map_err(|e| format!("Compress: {e}"))?;
        let b = parse_key(convert).map_err(|e| format!("Convert: {e}"))?;
        if a.id() == b.id() {
            return Err("Shortcuts must differ".into());
        }
        let manager = self
            .manager
            .as_ref()
            .ok_or("Global hotkeys unavailable on this desktop")?;
        let old = std::mem::take(&mut self.keys);
        for key in &old {
            let _ = manager.unregister(*key);
        }
        if let Err(e) = manager.register(a) {
            for key in &old {
                if manager.register(*key).is_ok() {
                    self.keys.push(*key);
                }
            }
            return Err(e.to_string());
        }
        if let Err(e) = manager.register(b) {
            let _ = manager.unregister(a);
            for key in &old {
                if manager.register(*key).is_ok() {
                    self.keys.push(*key);
                }
            }
            return Err(e.to_string());
        }
        if let Some(ids) = HOTKEY_IDS.get() {
            *ids.lock().unwrap_or_else(|e| e.into_inner()) = (a.id(), b.id());
        }
        self.keys = vec![a, b];
        Ok(())
    }
    pub fn tray(&mut self, enabled: bool, show: &str, quit: &str) -> Result<(), String> {
        #[cfg(windows)]
        {
            use tray_icon::{
                menu::{Menu, MenuItem},
                Icon, TrayIconBuilder,
            };
            if !enabled {
                self.tray = None;
                return Ok(());
            }
            if self.tray.is_some() {
                return Ok(());
            }
            let menu = Menu::new();
            menu.append(&MenuItem::with_id("show", show, true, None))
                .map_err(|e| e.to_string())?;
            menu.append(&MenuItem::with_id("quit", quit, true, None))
                .map_err(|e| e.to_string())?;
            let mut pixels = Vec::new();
            for y in 0..32 {
                for x in 0..32 {
                    let mark = (7..12).contains(&x) && (6..26).contains(&y)
                        || (12..23).contains(&x) && ((6..11).contains(&y) || (15..20).contains(&y));
                    pixels.extend_from_slice(if mark {
                        &[255, 255, 255, 255]
                    } else {
                        &[43, 91, 197, 255]
                    });
                }
            }
            let icon = Icon::from_rgba(pixels, 32, 32).map_err(|e| e.to_string())?;
            self.tray = Some(
                TrayIconBuilder::new()
                    .with_tooltip("Prexx")
                    .with_icon(icon)
                    .with_menu(Box::new(menu))
                    .build()
                    .map_err(|e| e.to_string())?,
            );
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = (show, quit);
            if enabled {
                Err("Tray integration is available on Windows".into())
            } else {
                Ok(())
            }
        }
    }
}
#[cfg(windows)]
pub fn startup(enabled: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new("reg");
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    if enabled {
        cmd.args(["add", key, "/v", "Prexx", "/t", "REG_SZ", "/d"])
            .arg(format!("\"{}\" --background", exe.display()))
            .arg("/f");
    } else {
        cmd.args(["delete", key, "/v", "Prexx", "/f"]);
    }
    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}
static HOTKEY_IDS: std::sync::OnceLock<std::sync::Arc<std::sync::Mutex<(u32, u32)>>> =
    std::sync::OnceLock::new();
fn parse_key(value: &str) -> Result<HotKey, global_hotkey::hotkey::HotKeyParseError> {
    let normalized = value
        .split('+')
        .map(|part| {
            if part.trim().eq_ignore_ascii_case("LShift")
                || part.trim().eq_ignore_ascii_case("RShift")
            {
                "Shift"
            } else {
                part.trim()
            }
        })
        .collect::<Vec<_>>()
        .join("+");
    normalized.parse()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_shortcuts_are_distinct() -> Result<(), Box<dyn std::error::Error>> {
        let a = parse_key("LShift+Alt+C")?;
        let b = parse_key("LShift+Alt+V")?;
        assert_ne!(a.id(), b.id());
        assert_eq!(a.id(), parse_key("Shift+Alt+C")?.id());
        Ok(())
    }
}
