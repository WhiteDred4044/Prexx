use std::{
    path::{Path, PathBuf},
    process::Command,
};

/// Start helper programs without a console window in Windows release builds.
pub fn background_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
}
fn command_paths(command: &mut Command) -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| parse_clipboard_paths(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}
pub fn parse_clipboard_paths(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "copy" && *s != "cut" && !s.starts_with('#'))
        .filter_map(|line| {
            let decoded = if let Some(uri) = line.strip_prefix("file://") {
                let uri = uri.strip_prefix("localhost").unwrap_or(uri);
                let mut bytes = Vec::new();
                let mut iter = uri.bytes().peekable();
                while let Some(b) = iter.next() {
                    if b == b'%' {
                        let a = char::from(iter.next()?).to_digit(16)?;
                        let c = char::from(iter.next()?).to_digit(16)?;
                        bytes.push((a * 16 + c) as u8);
                    } else {
                        bytes.push(b);
                    }
                }
                String::from_utf8(bytes).ok()?
            } else {
                line.to_owned()
            };
            #[cfg(windows)]
            let decoded = if decoded.as_bytes().get(0) == Some(&b'/')
                && decoded.as_bytes().get(2) == Some(&b':')
            {
                decoded[1..].to_owned()
            } else {
                decoded
            };
            let path = PathBuf::from(decoded);
            path.exists().then_some(path)
        })
        .collect()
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
        let mut paths = command_paths(Command::new("wl-paste").args([
            "--no-newline",
            "--type",
            "text/uri-list",
        ]));
        if paths.is_empty() {
            paths = command_paths(Command::new("wl-paste").args([
                "--no-newline",
                "--type",
                "x-special/gnome-copied-files",
            ]));
        }
        if paths.is_empty() {
            paths = command_paths(Command::new("xclip").args([
                "-selection",
                "clipboard",
                "-t",
                "text/uri-list",
                "-o",
            ]));
        }
        if paths.is_empty() {
            paths = command_paths(Command::new("xclip").args([
                "-selection",
                "clipboard",
                "-t",
                "x-special/gnome-copied-files",
                "-o",
            ]));
        }
        paths
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_uri_clipboard() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a b.txt");
        std::fs::write(&path, "x")?;
        let normalized = path
            .to_string_lossy()
            .replace('\\', "/")
            .replace(' ', "%20");
        let uri = if cfg!(windows) {
            format!("file:///{normalized}")
        } else {
            format!("file://{normalized}")
        };
        assert_eq!(parse_clipboard_paths(&format!("copy\n{uri}")), vec![path]);
        Ok(())
    }
}
/// Capture the foreground window before showing Prexx, so selection is read from the right app.
pub fn foreground_window() -> usize {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        return unsafe { GetForegroundWindow() } as usize;
    }
    #[cfg(not(windows))]
    {
        0
    }
}
pub fn selected_files_for(hwnd: usize) -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        // Shell windows expose selected paths directly. Other managers may expose them
        // through UI Automation selection/value patterns.
        let script = format!(
            r#"
[Console]::OutputEncoding=[Text.Encoding]::UTF8
$ErrorActionPreference='SilentlyContinue'
$paths=@()
try {{
  $shell=New-Object -ComObject Shell.Application
  foreach($w in $shell.Windows()) {{
    if ([long]$w.HWND -eq {hwnd}) {{ $paths+=@($w.Document.SelectedItems() | ForEach-Object {{ $_.Path }}) }}
  }}
}} catch {{}}
if (!$paths.Count) {{
  try {{
    Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
    $root=[System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]::new([long]{hwnd}))
    $condition=New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.SelectionItemPattern]::IsSelectedProperty, $true)
    $items=$root.FindAll([System.Windows.Automation.TreeScope]::Descendants,$condition)
    foreach($item in $items) {{
      $values=@($item.Current.Name)
      $pattern=$null
      if ($item.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern,[ref]$pattern)) {{ $values+= $pattern.Current.Value }}
      $pattern=$null
      if ($item.TryGetCurrentPattern([System.Windows.Automation.LegacyIAccessiblePattern]::Pattern,[ref]$pattern)) {{ $values+= $pattern.Current.Value }}
      foreach($value in $values) {{ if ($value -and [System.IO.Path]::IsPathRooted($value) -and (Test-Path -LiteralPath $value)) {{ $paths+= $value; break }} }}
    }}
  }} catch {{}}
}}
$paths | Select-Object -Unique
"#
        );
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
    #[cfg(not(windows))]
    let _ = hwnd;
    clipboard_files()
}
pub fn open_folder(path: &Path) -> std::io::Result<()> {
    if !path.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "Output directory not found",
        ));
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                std::ptr::null(),
                wide.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        };
        if result as isize <= 32 {
            return Err(std::io::Error::other(format!(
                "Folder handler failed ({})",
                result as isize
            )));
        }
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = if std::process::Command::new("gio")
        .arg("version")
        .output()
        .is_ok()
    {
        let mut command = Command::new("gio");
        command.arg("open");
        command
    } else {
        Command::new("xdg-open")
    };
    #[cfg(unix)]
    {
        let output = cmd.arg(path).output()?;
        if output.status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other(
                String::from_utf8_lossy(&output.stderr).into_owned(),
            ))
        }
    }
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
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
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
