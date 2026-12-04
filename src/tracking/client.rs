use std::{
    fmt::{Display, Error, Formatter},
    sync::mpsc::Sender,
    time::Instant,
};

use crate::BridgeState;

use serde::{Deserialize, Serialize};

use crate::tracking::response::TrackingResponse;

pub trait TrackingClient {
    fn run(
        ip: String,
        bind: Option<&str>,
        sender: Sender<TrackingResponse>,
        state: &BridgeState,
    ) -> std::io::Result<()>;

    fn send(sender: &Sender<TrackingResponse>, state: &BridgeState, frame: TrackingResponse) {
        *state.last_frame.lock().unwrap() = Some(Instant::now());
        let _ = sender.send(frame);
    }
}

#[derive(PartialEq, Debug, Clone, Serialize, Deserialize, Default)]
pub enum TrackingClientType {
    #[default]
    VTubeStudio,
    IFacialMocap,
}

impl Display for TrackingClientType {
    fn fmt(&self, f: &mut Formatter) -> Result<(), Error> {
        match self {
            TrackingClientType::VTubeStudio => write!(f, "VTubeStudio"),
            TrackingClientType::IFacialMocap => write!(f, "iFacialMocap"),
        }
    }
}
