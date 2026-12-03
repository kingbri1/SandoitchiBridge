use std::{fs, io, path::PathBuf};

pub fn open_settings() -> io::Result<()> {
    let path = settings_path()?;
    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("/usr/bin/open")
            .arg("-t")
            .arg(path)
            .status()?;
        if !status.success() {
            return Err(io::Error::other(format!("open -t exited with {status}")));
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("notepad.exe")
            .arg(path)
            .spawn()?;
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use gio::prelude::*;
        let editor = gio::AppInfo::default_for_type("text/plain", false)
            .ok_or_else(|| io::Error::other("No default text editor configured"))?;
        editor
            .launch(&[gio::File::for_path(path)], None::<&gio::AppLaunchContext>)
            .map_err(|e| io::Error::other(e.to_string()))
    }
}

pub fn settings_path() -> io::Result<PathBuf> {
    let root = std::env::current_dir()?;
    let path = root.join("settings.yml");

    if !path.try_exists()? {
        fs::copy(root.join("settings.sample.yml"), &path)?;
    }
    Ok(path)
}
