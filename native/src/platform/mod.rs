use crate::model::NativeWindow;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "macos")]
pub use macos::NativePlatform;
#[cfg(windows)]
pub use windows::NativePlatform;

pub trait WindowPlatform {
    fn discover(&mut self) -> Result<Vec<NativeWindow>, String>;
    fn focus(&mut self, id: &str) -> Result<(), String>;
    fn permission_settings(&self) -> Result<(), String>;
}
