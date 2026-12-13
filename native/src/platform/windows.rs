use super::WindowPlatform;
use crate::model::NativeWindow;
use std::ffi::c_void;
use windows::core::PWSTR;
use windows::{
    core::BOOL,
    Win32::{
        Foundation::{CloseHandle, FILETIME, HWND, LPARAM},
        System::Threading::{
            GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
        UI::WindowsAndMessaging::*,
    },
};

use crate::popover::{Outline, PANEL_RADIUS};
use windows::Win32::{
    Foundation::POINT,
    Graphics::Gdi::{
        CombineRgn, CreatePolygonRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, HRGN,
        RGN_ERROR, RGN_OR, WINDING,
    },
};

// A transparent GL surface can still have a rectangular system backdrop.
// Clip both composition and hit-testing to the panel drawn by egui.
struct Region(HRGN);
impl Drop for Region {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}
impl Region {
    fn panel(outline: Outline, scale: f32) -> Option<Self> {
        let px = |v: f32| (v * scale).round() as i32;
        let rect = outline.panel;
        let diameter = px(2.0 * PANEL_RADIUS);
        // CreateRoundRectRgn excludes its bottom and right endpoints.
        let body = unsafe {
            CreateRoundRectRgn(
                px(rect.left()),
                px(rect.top()),
                px(rect.right()) + 1,
                px(rect.bottom()) + 1,
                diameter,
                diameter,
            )
        };
        if body.is_invalid() {
            return None;
        }
        let region = Self(body);
        if let Some(caret) = outline.caret {
            let vertices = caret.map(|p| POINT {
                x: px(p.x),
                y: px(p.y),
            });
            let triangle = unsafe { CreatePolygonRgn(&vertices, WINDING) };
            if triangle.is_invalid() {
                return None;
            }
            let triangle = Self(triangle);
            if unsafe { CombineRgn(Some(body), Some(body), Some(triangle.0), RGN_OR) } == RGN_ERROR
            {
                return None;
            }
        }
        Some(region)
    }
}

pub struct NativePlatform {
    clip: Option<(Outline, f32)>,
}
impl NativePlatform {
    pub fn clip_panel(&mut self, frame: &eframe::Frame, outline: Outline, scale: f32) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if self.clip == Some((outline, scale)) {
            return;
        }
        let Ok(handle) = frame.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(window) = handle.as_raw() else {
            return;
        };
        let Some(region) = Region::panel(outline, scale) else {
            return;
        };
        let hwnd = HWND(window.hwnd.get() as *mut c_void);
        // The system owns the region only on success. This frame already redraws it.
        if unsafe { SetWindowRgn(hwnd, Some(region.0), false) } != 0 {
            std::mem::forget(region);
            self.clip = Some((outline, scale));
        }
    }
    pub fn hide_system_border(cc: &eframe::CreationContext<'_>) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
        };

        let Ok(handle) = cc.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(window) = handle.as_raw() else {
            return;
        };
        // The popover draws its own edge inside transparent padding. Suppress
        // the extra DWM outline on Windows 11. Older versions ignore this.
        let color = DWMWA_COLOR_NONE;
        // SAFETY: the borrowed window is live and DWM copies the DWORD synchronously.
        unsafe {
            let _ = DwmSetWindowAttribute(
                HWND(window.hwnd.get() as *mut c_void),
                DWMWA_BORDER_COLOR,
                std::ptr::from_ref(&color).cast(),
                std::mem::size_of_val(&color) as u32,
            );
        }
    }

    pub fn new() -> Self {
        Self { clip: None }
    }
}
fn code_window(hwnd: HWND) -> Option<(u32, u64, String)> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool()
            || GetWindow(hwnd, GW_OWNER)
                .ok()
                .is_some_and(|owner| !owner.is_invalid())
        {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut image = [0u16; 32768];
        let mut length = image.len() as u32;
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(image.as_mut_ptr()),
            &mut length,
        );
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let times = GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user);
        let _ = CloseHandle(process);
        if result.is_err() || times.is_err() {
            return None;
        }
        let path = String::from_utf16_lossy(&image[..length as usize]);
        let executable = path.rsplit('\\').next()?.to_ascii_lowercase();
        if executable != "code.exe" && executable != "code - insiders.exe" {
            return None;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return None;
        }
        let mut title = vec![0; len as usize + 1];
        let read = GetWindowTextW(hwnd, &mut title);
        let created = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
        Some((
            pid,
            created,
            String::from_utf16_lossy(&title[..read as usize]),
        ))
    }
}
unsafe extern "system" fn enumerate(hwnd: HWND, data: LPARAM) -> BOOL {
    let windows = unsafe { &mut *(data.0 as *mut Vec<NativeWindow>) };
    if let Some((pid, created, title)) = code_window(hwnd) {
        windows.push(NativeWindow {
            id: format!("{}:{pid}:{created}", hwnd.0 as usize),
            title,
            focused: unsafe { GetForegroundWindow() == hwnd },
        });
    }
    BOOL(1)
}
impl WindowPlatform for NativePlatform {
    fn discover(&mut self) -> Result<Vec<NativeWindow>, String> {
        let mut windows = Vec::new();
        unsafe {
            EnumWindows(
                Some(enumerate),
                LPARAM(&mut windows as *mut Vec<NativeWindow> as isize),
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(windows)
    }
    fn focus(&mut self, id: &str) -> Result<(), String> {
        let (raw, pid) = id.split_once(':').ok_or("Invalid window identity")?;
        let (pid, created) = pid.split_once(':').ok_or("Invalid process identity")?;
        let raw: usize = raw.parse().map_err(|_| "Invalid handle")?;
        let pid: u32 = pid.parse().map_err(|_| "Invalid process")?;
        let created: u64 = created
            .parse()
            .map_err(|_| "Invalid process creation time")?;
        let hwnd = HWND(raw as *mut c_void);
        if code_window(hwnd).is_none_or(|(current, time, _)| current != pid || time != created) {
            return Err("Window has closed".into());
        }
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_RESTORE);
            }
            if !SetForegroundWindow(hwnd).as_bool() {
                return Err(
                    "Windows declined foreground activation. Click the tray icon again.".into(),
                );
            }
        }
        Ok(())
    }
    fn permission_settings(&self) -> Result<(), String> {
        Ok(())
    }
}
