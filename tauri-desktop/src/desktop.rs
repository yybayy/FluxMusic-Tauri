// Sistem yardımcıları (Kotlin Desktop). Windows odaklı; Linux için basit eşdeğerler.
use std::path::PathBuf;
use tokio::process::Command;

pub fn windows() -> bool {
    cfg!(windows)
}

/// PATH'te program ara (Windows'ta PATHEXT ile).
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT".into())
            .split(';')
            .map(|s| s.to_lowercase())
            .collect()
    } else {
        vec![String::new()]
    };
    for dir in std::env::split_paths(&path) {
        for ext in &exts {
            let f = dir.join(format!("{name}{ext}"));
            if f.is_file() {
                return Some(f);
            }
        }
    }
    None
}

/// FLUX_<AD> env → uygulama klasörü (ad/, bin/) → PATH → Windows bilinen yerleri.
pub fn tool(name: &str) -> Option<PathBuf> {
    let env_key = format!("FLUX_{}", name.to_uppercase().replace('-', "_"));
    if let Ok(p) = std::env::var(&env_key) {
        if !p.is_empty() && PathBuf::from(&p).is_file() {
            return Some(PathBuf::from(p));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let file = if cfg!(windows) {
                format!("{name}.exe")
            } else {
                name.to_string()
            };
            for cand in [
                dir.join(&file),
                dir.join(name).join(&file),
                dir.join("bin").join(&file),
            ] {
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    which(name)
}

/// Tarayıcıda adres aç.
pub async fn open_url(url: &str) {
    if cfg!(windows) {
        let mut c = Command::new("rundll32.exe");
        c.args(["url.dll,FileProtocolHandler", url]);
        crate::util::hide_console_tokio(&mut c);
        let _ = c.spawn();
    } else if cfg!(target_os = "macos") {
        let _ = Command::new("open").arg(url).spawn();
    } else {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
}

/// Klasör seç (Windows: PowerShell FolderBrowserDialog; Linux: kdialog/zenity).
pub async fn pick_folder(title: &str, start: &str) -> Option<String> {
    if cfg!(windows) {
        let script = format!(
            "$ErrorActionPreference='Stop'; Add-Type -AssemblyName System.Windows.Forms | Out-Null; \
             $d=New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description='{title}'; \
             if (Test-Path -LiteralPath '{start}') {{ $d.SelectedPath='{start}' }}; \
             if ($d.ShowDialog() -eq 'OK') {{ [Console]::Out.Write($d.SelectedPath) }}"
        );
        let mut c = Command::new("powershell.exe");
        c.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-STA",
            "-Command",
            &script,
        ]);
        crate::util::hide_console_tokio(&mut c);
        let out = c.output().await.ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return if s.is_empty() { None } else { Some(s) };
    }
    for (cmd, args) in [
        ("kdialog", vec!["--getexistingdirectory", start]),
        (
            "zenity",
            vec!["--file-selection", "--directory", "--title", title],
        ),
    ] {
        if which(cmd).is_some() {
            if let Ok(out) = Command::new(cmd).args(&args).output().await {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }
    None
}

/// Resim seç (kapak).
pub async fn pick_image(title: &str) -> Option<String> {
    if cfg!(windows) {
        let script = format!(
            "$ErrorActionPreference='Stop'; Add-Type -AssemblyName System.Windows.Forms | Out-Null; \
             $d=New-Object System.Windows.Forms.OpenFileDialog; $d.Title='{title}'; \
             $d.Filter='Resim|*.jpg;*.jpeg;*.png;*.webp;*.bmp'; \
             if ($d.ShowDialog() -eq 'OK') {{ [Console]::Out.Write($d.FileName) }}"
        );
        let mut c = Command::new("powershell.exe");
        c.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-STA",
            "-Command",
            &script,
        ]);
        crate::util::hide_console_tokio(&mut c);
        let out = c.output().await.ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return if s.is_empty() { None } else { Some(s) };
    }
    for (cmd, args) in [
        ("kdialog", vec!["--getopenfilename"]),
        ("zenity", vec!["--file-selection", "--title", title]),
    ] {
        if which(cmd).is_some() {
            if let Ok(out) = Command::new(cmd).args(&args).output().await {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }
    None
}
