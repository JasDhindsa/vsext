use crate::{AppEvent, AppSender};
use global_hotkey::{
    hotkey::{HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
};

pub struct Shortcut {
    manager: Option<GlobalHotKeyManager>,
    requested: String,
    active: Option<HotKey>,
}
fn parse(value: &str) -> Option<HotKey> {
    let key = value.parse::<HotKey>().ok()?;
    key.mods
        .intersects(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER)
        .then_some(key)
}

impl Shortcut {
    pub fn new(sender: AppSender) -> Self {
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state == HotKeyState::Pressed {
                let _ = sender.send_event(AppEvent::Shortcut(event.id));
            }
        }));
        Self {
            manager: None,
            requested: String::new(),
            active: None,
        }
    }
    pub fn matches(&self, id: u32) -> bool {
        self.active.is_some_and(|key| key.id() == id)
    }
    pub fn active(&self) -> Option<&str> {
        self.active.map(|_| self.requested.as_str())
    }
    pub fn configure(&mut self, value: &str) -> Result<(), &'static str> {
        if self.requested == value {
            return Ok(());
        }
        self.requested = value.to_owned();
        if let (Some(manager), Some(key)) = (&self.manager, self.active.take()) {
            let _ = manager.unregister(key);
        }
        if value.is_empty() {
            return Ok(());
        }
        let key = parse(value).ok_or("Invalid Workspace Switcher shortcut. Set workspaceSwitcher.globalShortcut to a combination such as Ctrl+Alt+K.")?;
        if self.manager.is_none() {
            self.manager = GlobalHotKeyManager::new().ok();
        }
        let manager = self
            .manager
            .as_ref()
            .ok_or("Workspace Switcher could not start global shortcuts.")?;
        manager.register(key).map_err(|_| "Workspace Switcher shortcut unavailable. Choose another key in workspaceSwitcher.globalShortcut, such as Ctrl+Alt+K.")?;
        self.active = Some(key);
        Ok(())
    }
}
impl Drop for Shortcut {
    fn drop(&mut self) {
        let _ = self.configure("");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcuts_require_a_modifier_and_accept_platform_names() {
        assert_eq!(parse("Option+Space"), parse("Alt+Space"));
        assert!(parse("Alt+Space").is_some());
        assert!(parse("Ctrl+Alt+K").is_some());
        for bad in ["", "Shift+A", "A", "Ctrl+", "Alt+A+B"] {
            assert!(parse(bad).is_none());
        }
    }
}
