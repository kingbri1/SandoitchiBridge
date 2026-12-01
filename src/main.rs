mod tracking;
mod vts;
mod utils;

use std::{
    fs::File,
    io::ErrorKind,
    sync::{
        atomic::AtomicBool,
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread,
};

use clap::{CommandFactory, FromArgMatches, Parser};
use crate::{
    tracking::{
        client::{TrackingClient, TrackingClientType},
        ifacialmocap::IFacialMocapTrackingClient,
        response::TrackingResponse,
        vtubestudio::VTubeStudioTrackingClient,
    },
    vts::plugin::VTubeStudioPlugin,
};
use serde::Deserialize;

fn parse_tracking_client_type(input: &str) -> Result<TrackingClientType, String> {
    match input.to_lowercase().as_str() {
        "vts" | "vtubestudio" => Ok(TrackingClientType::VTubeStudio),
        "ifm" | "ifacialmocap" => Ok(TrackingClientType::IFacialMocap),
        _ => Err(format!("Invalid tracking client type: {}", input)),
    }
}

#[derive(Parser)]
#[command(version, about, long_about = None)]
struct Args {
    #[command(flatten)]
    settings: Settings,
}

#[derive(clap::Args, Default, Deserialize)]
struct Settings {
    #[arg(short, long, help = "Path to JSON config with transformations")]
    config: Option<String>,
    #[arg(short, long, help = "Phone IP address")]
    phone_ip: Option<String>,
    #[arg(short, long, help = "Tracking application type")]
    tracking_client: Option<String>,
    #[arg(
        short,
        long,
        help = "The time in milliseconds to wait before changing FaceFound to 0. Default: 3000"
    )]
    face_search_timeout: Option<u64>,
    #[arg(
        short = 'd',
        long,
        help = "Optional delay for config reloading in milliseconds. Default: 0 (disabled)"
    )]
    config_reload_delay: Option<u64>,
    #[arg(
        short = 's',
        long,
        help = "VTube Studio address to use. Default: localhost:8001"
    )]
    vts_addr: Option<String>,
    #[arg(
        short = 'b',
        long,
        hide_default_value = true,
        help = "Bind address for receiving connections"
    )]
    bind: Option<String>,
    #[arg(
        long,
        action = clap::ArgAction::Set,
        num_args = 0,
        default_missing_value = "true",
        help = "Capture and save a new neutral pose for this tracking source"
    )]
    calibrate: Option<bool>,
}

fn main() -> Result<(), String> {
    env_logger::init();

    let matches = Args::command().get_matches();
    let mut settings = match File::open("settings.yml") {
        Ok(file) => serde_yaml::from_reader(file).map_err(|e| format!("settings.yml: {e}"))?,
        Err(e) if e.kind() == ErrorKind::NotFound => Settings::default(),
        Err(e) => return Err(format!("settings.yml: {e}")),
    };
    settings
        .update_from_arg_matches(&matches)
        .map_err(|e| e.to_string())?;

    // Unify settings and args
    let config = settings
        .config
        .ok_or("Set config in the settings file or pass --config")?;
    let phone_ip = settings
        .phone_ip
        .ok_or("Set phone_ip in the settings file or pass --phone-ip")?;
    let tracking_client = settings
        .tracking_client
        .ok_or("Set tracking_client in the settings file or pass --tracking-client")?;
    let tracking_client = parse_tracking_client_type(&tracking_client)?;

    println!("Github: https://github.com/kingbri1/SandoitchiBridge");

    let active_flag = Arc::new(AtomicBool::new(true));
    let active_flag_clone = Arc::clone(&active_flag);

    let (sender, receiver): (Sender<TrackingResponse>, Receiver<TrackingResponse>) =
        mpsc::channel();

    let calibration_path = std::path::Path::new(&config)
        .with_file_name(format!("calibration.{}.json", tracking_client));
    let pctr_handler = thread::spawn(move || {
        let mut plugin = VTubeStudioPlugin::new(
            receiver,
            config,
            settings.config_reload_delay.unwrap_or(0),
            settings.face_search_timeout.unwrap_or(3000),
            settings
                .vts_addr
                .unwrap_or_else(|| "localhost:8001".to_string()),
        );

        if let Err(e) =
            plugin.prepare_calibration(&calibration_path, settings.calibrate.unwrap_or(false))
        {
            eprintln!("{e}");
            return;
        }

        plugin.run(active_flag);
    });

    let function: fn(
        ip: String,
        bind: Option<&str>,
        sender: Sender<TrackingResponse>,
        active: Arc<AtomicBool>,
    );
    match tracking_client {
        TrackingClientType::VTubeStudio => function = VTubeStudioTrackingClient::run,
        TrackingClientType::IFacialMocap => function = IFacialMocapTrackingClient::run,
    }
    let phonetr_handler = thread::spawn(move || {
        function(
            phone_ip,
            settings.bind.as_deref(),
            sender,
            active_flag_clone,
        )
    });

    let _ = pctr_handler.join();
    let _ = phonetr_handler.join();
    Ok(())
}
