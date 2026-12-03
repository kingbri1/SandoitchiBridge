use std::{collections::HashMap, fs, io, path::Path};

use crate::tracking::response::{Shape, TrackingResponse};

#[derive(Default)]
pub(super) struct NeutralPose(HashMap<String, f64>);

impl NeutralPose {
    pub(super) fn load_or_default(path: &Path) -> Self {
        match Self::load(path) {
            Ok(pose) => pose,
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    eprintln!("Using raw inputs. Could not load {}: {e}", path.display());
                }
                Self::default()
            }
        }
    }

    pub(super) fn capture(frame: &TrackingResponse) -> Option<Self> {
        if !frame.face_found {
            return None;
        }
        let mut pose = HashMap::new();
        for shape in &frame.blend_shapes {
            // iFacialMocap includes eye rotation angles in the blendshape list.
            if matches!(
                shape.k.as_str(),
                "LeftEyeX" | "LeftEyeY" | "LeftEyeZ" | "RightEyeX" | "RightEyeY" | "RightEyeZ"
            ) {
                continue;
            }
            if shape.v.is_finite() {
                pose.insert(shape.k.clone(), shape.v.clamp(0.0, 1.0));
            }
        }
        (!pose.is_empty()).then_some(Self(pose))
    }

    fn load(path: &Path) -> io::Result<Self> {
        let pose: HashMap<String, f64> = serde_json::from_reader(fs::File::open(path)?)?;
        if pose.is_empty() || pose.values().any(|v| !(0.0..=1.0).contains(v)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid neutral pose",
            ));
        }
        Ok(Self(pose))
    }

    pub(super) fn save(&self, path: &Path) -> io::Result<()> {
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        let result = serde_json::to_writer_pretty(file, &self.0)
            .map_err(io::Error::from)
            .and_then(|_| fs::rename(&temp, path));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    pub(super) fn apply(&self, shape: &Shape) -> f64 {
        match self.0.get(&shape.k) {
            Some(&rest) if rest < 1.0 => ((shape.v - rest) / (1.0 - rest)).clamp(0.0, 1.0),
            _ => shape.v,
        }
    }
}
