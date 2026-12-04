use crate::BridgeState;
use crate::{
    tracking::{
        client::TrackingClient,
        response::{Cords, Shape, TrackingResponse},
    },
    utils::timestamps::get_current_timestamp,
};
use regex::Regex;
use std::collections::HashMap;

use std::{
    io::Read,
    net::{TcpListener, UdpSocket},
    sync::mpsc::Sender,
    thread, time,
};

#[derive(Clone)]
pub struct IFacialMocapTrackingClient;

impl TrackingClient for IFacialMocapTrackingClient {
    fn run(
        ip: String,
        bind: Option<&str>,
        sender: Sender<TrackingResponse>,
        state: &BridgeState,
    ) -> std::io::Result<()> {
        let listener = TcpListener::bind("0.0.0.0:49986")?;
        listener.set_nonblocking(true)?;
        let socket = UdpSocket::bind(bind.unwrap_or("0.0.0.0:0"))?;
        socket.send_to(
            b"iFacialMocap_UDPTCP_sahuasouryya9218sauhuiayeta91555dy3719",
            format!("{ip}:49983"),
        )?;

        let marker = Regex::new(r"___iFacialMocaptrackingStatus-[01]\|").unwrap();
        while state.is_active() {
            let mut stream = match listener.accept() {
                Ok((stream, _)) => stream,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(time::Duration::from_millis(100));
                    continue;
                }
                Err(e) => return Err(e),
            };
            stream.set_nonblocking(false)?;
            stream.set_read_timeout(Some(time::Duration::from_millis(250)))?;
            let mut partial_buffer = String::new();
            let mut buffer = [0; 8192];
            while state.is_active() {
                match stream.read(&mut buffer) {
                    Ok(0) => return Ok(()),
                    Ok(n) => {
                        partial_buffer.push_str(&String::from_utf8_lossy(&buffer[..n]));
                        while let Some(first) = marker.find(&partial_buffer) {
                            let Some(next) = marker.find_at(&partial_buffer, first.end()) else {
                                break;
                            };
                            if let Ok(frame) =
                                parse_tracking_string(&partial_buffer[first.start()..next.start()])
                            {
                                Self::send(&sender, state, frame);
                            }
                            partial_buffer.drain(..next.start());
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        continue
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    }
}

fn get_coordinate_values(part: &str) -> Result<(String, Vec<f64>), Box<dyn std::error::Error>> {
    let mut split_iter = part.split('#');
    let name = split_iter.next().ok_or("Missing name")?.to_string();
    let values_str = split_iter.next().ok_or("Missing values")?;
    let values: Vec<f64> = values_str
        .split(',')
        .map(|v| v.parse::<f64>())
        .collect::<Result<Vec<f64>, _>>()?;
    Ok((name, values))
}

fn capitalize_first_letter(string: &str) -> String {
    let mut characters = string.chars();
    match characters.next() {
        None => String::new(),
        Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
    }
}

fn parse_tracking_string(string: &str) -> Result<TrackingResponse, Box<dyn std::error::Error>> {
    let parts: Vec<&str> = string.split('=').collect();
    if parts.len() != 2 {
        return Err("Invalid input string format".into());
    }

    let status_part = parts[0];
    let coords_part = parts[1];

    let mut status_map: HashMap<String, i16> = HashMap::new();
    for item in status_part.trim().split('|') {
        if !item.is_empty() {
            let kv: Vec<&str> = item.split('-').collect();
            if kv.len() == 2 {
                let mut key = capitalize_first_letter(&kv[0].to_string());
                if !key.eq("___iFacialMocaptrackingStatus-0") && key.contains("_") {
                    let end_index = key.len();
                    let start_index = end_index - 2;

                    if key.ends_with("_L") {
                        key.replace_range(start_index..end_index, "Left");
                    } else if key.ends_with("_R") {
                        key.replace_range(start_index..end_index, "Right");
                    }
                }

                let value: i16 = kv[1].parse()?;
                status_map.insert(key, value);
            }
        }
    }

    let coords_parts: Vec<&str> = coords_part.trim().split('|').collect();

    let (_, head_values) = get_coordinate_values(
        *(coords_parts
            .get(0)
            .ok_or("Missing coordinates for \"head\"")?),
    )?;
    let head_rotation = Cords {
        // I really don't understand why that thing reverted
        x: head_values[1],
        y: head_values[0],
        z: head_values[2],
    };
    let head_position = Cords {
        x: head_values[3],
        y: head_values[4],
        z: head_values[5],
    };

    // Useless thing for now
    let (_, right_eye_values) = get_coordinate_values(
        *(coords_parts
            .get(1)
            .ok_or("Missing coordinates for \"rightEye\"")?),
    )?;
    let (_, left_eye_values) = get_coordinate_values(
        *(coords_parts
            .get(2)
            .ok_or("Missing coordinates for \"leftEye\"")?),
    )?;
    let left_eye = Cords {
        x: left_eye_values[0],
        y: left_eye_values[1],
        z: left_eye_values[2],
    };

    let face_found = status_map["___iFacialMocaptrackingStatus"] == 1;

    let mut blend_shapes: Vec<Shape> = status_map
        .iter()
        .filter(|(k, _)| !k.starts_with("___"))
        .map(|(k, v)| Shape {
            k: k.clone(),
            v: (*v as f64) / 100.0, // magic value, nevermind
        })
        .collect();
    blend_shapes.push(Shape {
        k: "RightEyeX".into(),
        v: right_eye_values[0],
    });
    blend_shapes.push(Shape {
        k: "RightEyeY".into(),
        v: right_eye_values[1],
    });
    blend_shapes.push(Shape {
        k: "RightEyeZ".into(),
        v: right_eye_values[2],
    });
    blend_shapes.push(Shape {
        k: "LeftEyeX".into(),
        v: left_eye_values[0],
    });
    blend_shapes.push(Shape {
        k: "LeftEyeY".into(),
        v: left_eye_values[1],
    });
    blend_shapes.push(Shape {
        k: "LeftEyeZ".into(),
        v: left_eye_values[0],
    });

    let timestamp = get_current_timestamp();

    Ok(TrackingResponse {
        timestamp,
        hotkey: 0,
        face_found,
        rotation: head_rotation,
        position: head_position,
        eye_left: left_eye,
        blend_shapes,
    })
}
