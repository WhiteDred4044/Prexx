use std::{
    path::{Path, PathBuf},
    process::Command,
};

fn command_paths(command: &mut Command) -> Vec<PathBuf> {
    command
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .filter(|p| p.exists())
                .collect()
        })
        .unwrap_or_default()
}
pub fn clipboard_files() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        command_paths(Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command",
        "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-Clipboard -Format FileDropList | ForEach-Object { $_.FullName }"]))
    }
    #[cfg(target_os = "macos")]
    {
        command_paths(&mut Command::new("pbpaste"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut paths = command_paths(Command::new("wl-paste").arg("--no-newline"));
        if paths.is_empty() {
            paths = command_paths(Command::new("xclip").args(["-selection", "clipboard", "-o"]));
        }
        paths
    }
}
pub fn selected_files() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        let hwnd = unsafe { GetForegroundWindow() } as usize;
        let script = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; $s=New-Object -ComObject Shell.Application; foreach($w in $s.Windows()) {{ if ([long]$w.HWND -eq {hwnd}) {{ $w.Document.SelectedItems() | ForEach-Object {{ $_.Path }} }} }}");
        let paths = command_paths(Command::new("powershell").args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &script,
        ]));
        if !paths.is_empty() {
            return paths;
        }
    }
    clipboard_files()
}
pub fn open_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    let mut cmd = Command::new("explorer");
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = Command::new("xdg-open");
    cmd.arg(path).spawn()?;
    Ok(())
}
pub fn copy_text(text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::process::Stdio;
    #[cfg(windows)]
    let mut command = Command::new("clip");
    #[cfg(target_os = "macos")]
    let mut command = Command::new("pbcopy");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            Command::new("wl-copy")
        } else {
            let mut command = Command::new("xclip");
            command.args(["-selection", "clipboard"]);
            command
        }
    };
    let mut child = command.stdin(Stdio::piped()).spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        #[cfg(windows)]
        {
            stdin.write_all(&[0xff, 0xfe])?;
            for unit in text.encode_utf16() {
                stdin.write_all(&unit.to_le_bytes())?;
            }
        }
        #[cfg(not(windows))]
        stdin.write_all(text.as_bytes())?;
    }
    if child.wait()?.success() {
        Ok(())
    } else {
        Err(std::io::Error::other("Clipboard command failed"))
    }
}
