#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod tracking;
mod utils;
mod vts;

use std::{
    fs::File,
    sync::{atomic::AtomicBool, mpsc, Arc},
    thread,
};

use crate::{
    tracking::{
        client::{TrackingClient, TrackingClientType},
        ifacialmocap::IFacialMocapTrackingClient,
        vtubestudio::VTubeStudioTrackingClient,
    },
    utils::settings::{open_settings, settings_path},
    vts::plugin::VTubeStudioPlugin,
};
use serde::Deserialize;
use tao::{
    event::{Event, StartCause},
    event_loop::{ControlFlow, EventLoopBuilder},
};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    Icon, TrayIconBuilder,
};

fn parse_tracking_client_type(input: &str) -> Result<TrackingClientType, String> {
    match input.to_lowercase().as_str() {
        "vts" | "vtubestudio" => Ok(TrackingClientType::VTubeStudio),
        "ifm" | "ifacialmocap" => Ok(TrackingClientType::IFacialMocap),
        _ => Err(format!("Invalid tracking client type: {}", input)),
    }
}

#[derive(Deserialize)]
struct Settings {
    config: String,
    phone_ip: String,
    tracking_client: String,
    face_search_timeout: Option<u64>,
    config_reload_delay: Option<u64>,
    vts_addr: Option<String>,
    bind: Option<String>,
}

fn tray_icon() -> Icon {
    const SIZE: u32 = 16;
    let blue = [0x33, 0x80, 0xff, 0xff];
    Icon::from_rgba(blue.repeat((SIZE * SIZE) as usize), SIZE, SIZE).expect("Invalid tray icon")
}

fn start_bridge(active_flag: Arc<AtomicBool>, calibrate: Arc<AtomicBool>) -> Result<(), String> {
    let path = settings_path().map_err(|e| e.to_string())?;
    let file = File::open(&path).map_err(|e| format!("settings.yml: {e}"))?;
    let settings: Settings =
        serde_yaml::from_reader(file).map_err(|e| format!("settings.yml: {e}"))?;
    let config = path
        .with_file_name(settings.config)
        .into_os_string()
        .into_string()
        .map_err(|_| "Profile path contains invalid UTF-8")?;

    let phone_ip = settings.phone_ip;
    let tracking_client = parse_tracking_client_type(&settings.tracking_client)?;

    let tracking_active = Arc::clone(&active_flag);

    let (sender, receiver) = mpsc::channel();

    let calibration_path = std::path::Path::new(&config)
        .with_file_name(format!("calibration.{}.json", tracking_client));

    thread::spawn(move || {
        let mut plugin = VTubeStudioPlugin::new(
            receiver,
            config,
            calibration_path,
            calibrate,
            settings.config_reload_delay.unwrap_or(0),
            settings.face_search_timeout.unwrap_or(3000),
            settings
                .vts_addr
                .unwrap_or_else(|| "localhost:8001".to_string()),
        );

        plugin.run(active_flag);
    });

    thread::spawn(move || {
        let bind = settings.bind.as_deref();
        match tracking_client {
            TrackingClientType::VTubeStudio => {
                VTubeStudioTrackingClient::run(phone_ip, bind, sender, tracking_active)
            }
            TrackingClientType::IFacialMocap => {
                IFacialMocapTrackingClient::run(phone_ip, bind, sender, tracking_active)
            }
        }
    });

    Ok(())
}

fn main() {
    env_logger::init();
    let event_loop = EventLoopBuilder::<MenuEvent>::with_user_event().build();

    // Don't start with a dock app
    #[cfg(target_os = "macos")]
    let event_loop = {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        let mut event_loop = event_loop;
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
        event_loop
    };

    let proxy = event_loop.create_proxy();
    let forward_menu_event = move |event| {
        let _ = proxy.send_event(event);
    };
    MenuEvent::set_event_handler(Some(Arc::new(forward_menu_event)));

    let start = MenuItem::new("Start bridge", true, None);
    let calibrate = MenuItem::new("Calibrate", false, None);
    let settings = MenuItem::new("Settings…", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let status = MenuItem::new("SandoitchiBridge", false, None);
    let active = Arc::new(AtomicBool::new(true));

    let calibration_requested = Arc::new(AtomicBool::new(false));

    let mut tray = None;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {
                let menu = Menu::with_items(&[&status, &start, &calibrate, &settings, &quit])
                    .expect("Could not create tray menu");
                let icon = TrayIconBuilder::new()
                    .with_menu(Box::new(menu))
                    .with_tooltip("SandoitchiBridge")
                    .with_icon(tray_icon())
                    .build()
                    .expect("Could not create tray icon");
                tray = Some(icon);

                #[cfg(target_os = "macos")]
                if let Some(run_loop) = objc2_core_foundation::CFRunLoop::main() {
                    run_loop.wake_up();
                }
            }
            Event::UserEvent(event) if event.id == settings.id() => {
                if let Err(e) = open_settings() {
                    status.set_text(format!("Could not open settings: {e}"));
                }
            }
            Event::UserEvent(event) if event.id == quit.id() => {
                active.store(false, std::sync::atomic::Ordering::Relaxed);
                tray.take();
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(event) if event.id == calibrate.id() => {
                calibration_requested.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            Event::UserEvent(event) if event.id == start.id() => {
                if !start.is_enabled() {
                    return;
                }
                match start_bridge(Arc::clone(&active), Arc::clone(&calibration_requested)) {
                    Ok(()) => {
                        status.set_text("Bridge started");
                        start.set_enabled(false);
                        calibrate.set_enabled(true);
                    }
                    Err(error) => status.set_text(error),
                }
            }
            _ => {}
        }
    });
}
