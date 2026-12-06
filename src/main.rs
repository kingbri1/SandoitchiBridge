#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod tracking;
mod utils;
mod vts;

use std::{
    fs::File,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use crate::{
    tracking::{
        client::{TrackingClient, TrackingClientType},
        ifacialmocap::IFacialMocapTrackingClient,
        vtubestudio::VTubeStudioTrackingClient,
    },
    utils::settings::{open_parameters, open_settings, settings_path},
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

#[derive(Default)]
struct BridgeState {
    stopped: AtomicBool,
    calibrate: AtomicBool,
    last_frame: Mutex<Option<Instant>>,
}

impl BridgeState {
    fn is_active(&self) -> bool {
        !self.stopped.load(Ordering::Relaxed)
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
}

struct Connection {
    state: Arc<BridgeState>,
    started: Instant,
    tracking: thread::JoinHandle<std::io::Result<()>>,
}

fn start_bridge() -> Result<Connection, String> {
    let path = settings_path().map_err(|e| e.to_string())?;
    let file = File::open(&path).map_err(|e| format!("settings.yml: {e}"))?;
    let settings: Settings =
        serde_yaml::from_reader(file).map_err(|e| format!("settings.yml: {e}"))?;
    let preset = std::path::Path::new(&settings.config)
        .file_name()
        .ok_or("Expected a preset filename in settings.yml")?;
    let config = path
        .with_file_name("parameters")
        .join(preset)
        .into_os_string()
        .into_string()
        .map_err(|_| "Profile path contains invalid UTF-8")?;

    let phone_ip = settings.phone_ip;
    let tracking_client = match settings.tracking_client.to_lowercase().as_str() {
        "vts" | "vtubestudio" => TrackingClientType::VTubeStudio,
        "ifm" | "ifacialmocap" => TrackingClientType::IFacialMocap,
        _ => {
            return Err(format!(
                "Invalid tracking client type: {}",
                settings.tracking_client
            ))
        }
    };

    let state = Arc::new(BridgeState::default());
    let plugin_state = Arc::clone(&state);
    let (sender, receiver) = mpsc::channel();

    let calibration_path = std::path::Path::new(&config)
        .with_file_name(format!("calibration.{}.json", tracking_client));

    thread::spawn(move || {
        let addr = settings.vts_addr.unwrap_or_else(|| "localhost:8001".to_string());
        let token_path = path.with_file_name(format!("token.{}", addr.replace([':', '/', '\\'], "_")));
        let mut plugin = VTubeStudioPlugin::new(
            receiver,
            config,
            calibration_path,
            plugin_state,
            settings.config_reload_delay.unwrap_or(0),
            settings.face_search_timeout.unwrap_or(3000),
            addr,
        );

        plugin.run(&token_path);
    });

    let tracking_state = Arc::clone(&state);
    let tracking = thread::spawn(move || {
        let bind = settings.bind.as_deref();
        match tracking_client {
            TrackingClientType::VTubeStudio => {
                VTubeStudioTrackingClient::run(phone_ip, bind, sender, &tracking_state)
            }
            TrackingClientType::IFacialMocap => {
                IFacialMocapTrackingClient::run(phone_ip, bind, sender, &tracking_state)
            }
        }
    });

    Ok(Connection {
        state,
        started: Instant::now(),
        tracking,
    })
}

fn refresh_connection(
    connection: &mut Option<Connection>,
    status: &MenuItem,
    connect: &MenuItem,
    calibrate: &MenuItem,
) {
    let Some(session) = connection.as_ref() else {
        return;
    };
    let last_frame = *session.state.last_frame.lock().unwrap();
    let expired = last_frame.map_or_else(
        || session.started.elapsed() > Duration::from_secs(10),
        |time| time.elapsed() > Duration::from_secs(3),
    );
    if expired {
        session.state.stop();
    }
    if session.tracking.is_finished() {
        let session = connection.take().unwrap();
        session.state.stop();
        match session.tracking.join() {
            Ok(Ok(())) => status.set_text("iPhone disconnected"),
            Ok(Err(error)) => status.set_text(format!("iPhone disconnected: {error}")),
            Err(_) => status.set_text("iPhone tracking stopped unexpectedly"),
        }
        connect.set_text("Connect");
        connect.set_enabled(true);
        calibrate.set_enabled(false);
        return;
    }

    let active = session.state.is_active();
    let label = if !active {
        "Disconnecting…"
    } else if last_frame.is_some() {
        "iPhone connected"
    } else {
        "Connecting to iPhone…"
    };
    if status.text() != label {
        status.set_text(label);
    }
    if connect.text() != "Disconnect" {
        connect.set_text("Disconnect");
    }
    connect.set_enabled(active);
    calibrate.set_enabled(active && last_frame.is_some());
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

    let connect = MenuItem::new("Connect", true, None);
    let calibrate = MenuItem::new("Calibrate", false, None);
    let settings = MenuItem::new("Settings", true, None);
    let parameters = MenuItem::new("Open Parameters Folder", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let status = MenuItem::new("iPhone disconnected", false, None);
    let mut connection: Option<Connection> = None;
    let mut tray = None;
    event_loop.run(move |event, _, control_flow| {
        match event {
            Event::NewEvents(StartCause::Init) => {
                let menu =
                    Menu::with_items(&[&status, &connect, &calibrate, &settings, &parameters, &quit])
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
            Event::UserEvent(event) if event.id == parameters.id() => {
                if let Err(e) = open_parameters() {
                    status.set_text(format!("Could not open parameters folder: {e}"));
                }
            }
            Event::UserEvent(event) if event.id == quit.id() => {
                if let Some(session) = &connection {
                    session.state.stop();
                }
                tray.take();
                *control_flow = ControlFlow::Exit;
                return;
            }
            Event::UserEvent(event) if event.id == calibrate.id() => {
                if let Some(session) = &connection {
                    session.state.calibrate.store(true, Ordering::Relaxed);
                }
            }
            Event::UserEvent(event) if event.id == connect.id() => {
                if let Some(session) = &connection {
                    session.state.stop();
                } else {
                    match start_bridge() {
                        Ok(session) => connection = Some(session),
                        Err(error) => status.set_text(error),
                    }
                }
            }
            _ => {}
        }

        refresh_connection(&mut connection, &status, &connect, &calibrate);
        *control_flow = if connection.is_some() {
            ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(250))
        } else {
            ControlFlow::Wait
        };
    });
}
