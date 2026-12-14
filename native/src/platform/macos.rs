// objc 0.2's macros refer to the historical cargo-clippy feature internally.
#![allow(unexpected_cfgs)]
use super::WindowPlatform;
use crate::model::NativeWindow;
use objc::runtime::Object;
use objc::{class, msg_send, sel, sel_impl};
use std::{
    collections::HashMap,
    ffi::{c_char, c_void, CStr},
    process::Command,
};

type CF = *const c_void;
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> CF;
    fn AXUIElementCopyAttributeValue(element: CF, attribute: CF, value: *mut CF) -> i32;
    fn AXUIElementSetAttributeValue(element: CF, attribute: CF, value: CF) -> i32;
    fn AXUIElementPerformAction(element: CF, action: CF) -> i32;
    fn AXUIElementGetPid(element: CF, pid: *mut i32) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(value: CF);
    fn CFRetain(value: CF) -> CF;
    fn CFEqual(a: CF, b: CF) -> bool;
    fn CFArrayGetCount(array: CF) -> isize;
    fn CFArrayGetValueAtIndex(array: CF, index: isize) -> CF;
    fn CFStringCreateWithCString(allocator: CF, text: *const c_char, encoding: u32) -> CF;
    fn CFStringGetCString(value: CF, buffer: *mut c_char, size: isize, encoding: u32) -> bool;
    static kCFBooleanFalse: CF;
    static kCFBooleanTrue: CF;
}
#[link(name = "AppKit", kind = "framework")]
extern "C" {}
struct Owned(CF);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}
// The SDK defines the AX names as CFSTR macros, not exported symbols.
fn ax_name(name: &CStr) -> Owned {
    let value = unsafe { CFStringCreateWithCString(std::ptr::null(), name.as_ptr(), 0x08000100) };
    assert!(!value.is_null(), "Invalid Accessibility name");
    Owned(value)
}
unsafe fn attribute(element: CF, name: &CStr) -> Option<Owned> {
    let mut value = std::ptr::null();
    if unsafe { AXUIElementCopyAttributeValue(element, ax_name(name).0, &mut value) } == 0
        && !value.is_null()
    {
        Some(Owned(value))
    } else {
        None
    }
}
pub struct NativePlatform {
    handles: HashMap<u64, Owned>,
    next: u64,
}
impl NativePlatform {
    pub fn new() -> Self {
        Self {
            handles: HashMap::new(),
            next: 0,
        }
    }
}
impl WindowPlatform for NativePlatform {
    fn discover(&mut self) -> Result<Vec<NativeWindow>, String> {
        unsafe {
            if !AXIsProcessTrusted() {
                return Err("Grant Workspace Switcher Accessibility access in System Settings, then restart the companion.".into());
            }
            let pool: *mut Object = msg_send![class!(NSAutoreleasePool), new];
            let result = self.discover_inner();
            let _: () = msg_send![pool, drain];
            result
        }
    }
    fn focus(&mut self, id: &str) -> Result<(), String> {
        let key = id.parse::<u64>().map_err(|_| "Invalid window identity")?;
        let handle = self.handles.get(&key).ok_or("Window has closed")?.0;
        unsafe {
            if !AXIsProcessTrusted() {
                return Err("Accessibility permission is required".into());
            }
            let mut pid = 0;
            if AXUIElementGetPid(handle, &mut pid) != 0 {
                return Err("Window has closed".into());
            }
            let app: *mut Object = msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid];
            if app.is_null() {
                return Err("VS Code has exited".into());
            }
            // NSApplicationActivateIgnoringOtherApps, initiated by a user's menu click.
            let activated: bool = msg_send![app, activateWithOptions: 2usize];
            if !activated {
                return Err("macOS declined activation".into());
            }
            // AppKit must be brought forward before AX state changes. During a
            // Space switch macOS otherwise reports kAXErrorCannotComplete.
            if AXUIElementSetAttributeValue(
                handle,
                ax_name(c"AXMinimized").0,
                kCFBooleanFalse,
            ) != 0
            {
                return Err("Accessibility could not restore this window".into());
            }
            if AXUIElementSetAttributeValue(handle, ax_name(c"AXMain").0, kCFBooleanTrue) != 0 {
                return Err("Accessibility could not activate this window".into());
            }
            if AXUIElementPerformAction(handle, ax_name(c"AXRaise").0) != 0 {
                return Err("Accessibility could not raise this window".into());
            }
        }
        Ok(())
    }
    fn permission_settings(&self) -> Result<(), String> {
        Command::new("/usr/bin/open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}
impl NativePlatform {
    unsafe fn discover_inner(&mut self) -> Result<Vec<NativeWindow>, String> {
        let workspace: *mut Object = unsafe { msg_send![class!(NSWorkspace), sharedWorkspace] };
        let apps: *mut Object = unsafe { msg_send![workspace, runningApplications] };
        let front: *mut Object = unsafe { msg_send![workspace, frontmostApplication] };
        let front_pid: i32 = if front.is_null() {
            0
        } else {
            unsafe { msg_send![front, processIdentifier] }
        };
        let count: usize = unsafe { msg_send![apps, count] };
        let mut result = Vec::new();
        let mut alive = Vec::new();
        for index in 0..count {
            let app: *mut Object = unsafe { msg_send![apps, objectAtIndex: index] };
            let bundle: *mut Object = unsafe { msg_send![app, bundleIdentifier] };
            if bundle.is_null() {
                continue;
            }
            let utf8: *const c_char = unsafe { msg_send![bundle, UTF8String] };
            if utf8.is_null() {
                continue;
            }
            let bundle = unsafe { CStr::from_ptr(utf8) }.to_string_lossy();
            if bundle != "com.microsoft.VSCode" && bundle != "com.microsoft.VSCodeInsiders" {
                continue;
            }
            let pid: i32 = unsafe { msg_send![app, processIdentifier] };
            let application = unsafe { AXUIElementCreateApplication(pid) };
            if application.is_null() {
                continue;
            }
            let element = Owned(application);
            let Some(windows) = (unsafe { attribute(element.0, c"AXWindows") }) else {
                continue;
            };
            let focused = unsafe { attribute(element.0, c"AXFocusedWindow") };
            for index in 0..unsafe { CFArrayGetCount(windows.0) } {
                let window = unsafe { CFArrayGetValueAtIndex(windows.0, index) };
                let existing = self
                    .handles
                    .iter()
                    .find(|(_, handle)| unsafe { CFEqual(handle.0, window) })
                    .map(|(key, _)| *key);
                let key = existing.unwrap_or_else(|| {
                    self.next += 1;
                    self.handles
                        .insert(self.next, Owned(unsafe { CFRetain(window) }));
                    self.next
                });
                alive.push(key);
                let mut title = [0i8; 4096];
                let title = unsafe { attribute(window, c"AXTitle") }
                    .and_then(|value| {
                        if unsafe {
                            CFStringGetCString(
                                value.0,
                                title.as_mut_ptr(),
                                title.len() as isize,
                                0x08000100,
                            )
                        } {
                            Some(
                                unsafe { CStr::from_ptr(title.as_ptr()) }
                                    .to_string_lossy()
                                    .into_owned(),
                            )
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| "VS Code Window".into());
                result.push(NativeWindow {
                    id: key.to_string(),
                    title,
                    focused: pid == front_pid
                        && focused
                            .as_ref()
                            .is_some_and(|focused| unsafe { CFEqual(focused.0, window) }),
                });
            }
        }
        self.handles.retain(|key, _| alive.contains(key));
        Ok(result)
    }
}
