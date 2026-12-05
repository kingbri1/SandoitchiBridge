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

pub fn open_parameters() -> io::Result<()> {
    open::that_detached(settings_path()?.with_file_name("parameters"))
}

pub fn settings_path() -> io::Result<PathBuf> {
    let settings_root = dirs::config_dir()
        .ok_or_else(|| io::Error::other("Could not locate the config directory"))?
        .join("SandoitchiBridge");
    let mut assets = std::env::current_exe()?;
    assets.pop();
    #[cfg(target_os = "macos")]
    if assets.ends_with("Contents/MacOS") {
        assets.set_file_name("Resources");
    }
    if !assets.join("settings.sample.yml").try_exists()? {
        assets = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    }

    fs::create_dir_all(&settings_root)?;
    let options = fs_extra::dir::CopyOptions::new().skip_exist(true);

    fs_extra::dir::copy(assets.join("parameters"), &settings_root, &options).map_err(io::Error::other)?;

    let settings_yml = settings_root.join("settings.yml");
    if !settings_yml.try_exists()? {
        fs::copy(assets.join("settings.sample.yml"), &settings_yml)?;
    }
    Ok(settings_yml)
}
