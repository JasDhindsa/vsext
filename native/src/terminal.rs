use std::{io, path::Path, process::Command};

pub fn open(directory: &Path) -> io::Result<()> {
    if !directory.is_absolute() || !directory.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Folder unavailable.",
        ));
    }
    let mut command = launcher(directory)?;
    // Keep the extension host's temporary Git overrides out of the user's shell.
    for key in std::env::vars_os().map(|(key, _)| key) {
        let name = key.to_string_lossy();
        if matches!(
            name.as_ref(),
            "GIT_CONFIG_COUNT" | "GIT_CONFIG_PARAMETERS" | "ELECTRON_RUN_AS_NODE"
        ) || name.starts_with("GIT_CONFIG_KEY_")
            || name.starts_with("GIT_CONFIG_VALUE_")
        {
            command.env_remove(key);
        }
    }
    let mut child = command.spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(windows)]
fn windows_terminal(directory: &Path, exe: &Path) -> Command {
    // Resolve "." at launch. Never pass a repository name to wt's command
    // parser, where even a semicolon in a quoted path starts another tab.
    let mut command = Command::new(exe);
    command
        .current_dir(directory)
        .args(["-w", "new", "new-tab", "-d", "."]);
    command
}

#[cfg(windows)]
fn launcher(directory: &Path) -> io::Result<Command> {
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    if let Some(apps) = std::env::var_os("LOCALAPPDATA") {
        let wt = PathBuf::from(apps).join(r"Microsoft\WindowsApps\wt.exe");
        if wt.is_absolute() && wt.symlink_metadata().is_ok() {
            return Ok(windows_terminal(directory, &wt));
        }
    }
    let root = std::env::var_os("SystemRoot")
        .ok_or_else(|| io::Error::other("Windows directory not found."))?;
    let mut cmd = Command::new(PathBuf::from(root).join(r"System32\cmd.exe"));
    cmd.arg("/d")
        .current_dir(directory)
        .creation_flags(windows::Win32::System::Threading::CREATE_NEW_CONSOLE.0);
    Ok(cmd)
}

#[cfg(target_os = "macos")]
fn launcher(directory: &Path) -> io::Result<Command> {
    let mut cmd = Command::new("/usr/bin/open");
    cmd.args(["-a", "Terminal"]).arg(directory);
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    #[test]
    fn no_launch_for_relative_path() {
        assert!(super::open(std::path::Path::new(".")).is_err());
    }
    #[cfg(windows)]
    #[test]
    fn windows_terminal_uses_a_new_window_and_a_literal_working_directory() {
        let directory = std::path::Path::new(r"C:\Code\Team & UI; extra");
        let cmd = super::windows_terminal(directory, std::path::Path::new("wt.exe"));
        assert_eq!(cmd.get_current_dir(), Some(directory));
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            ["-w", "new", "new-tab", "-d", "."]
        );
    }
}
