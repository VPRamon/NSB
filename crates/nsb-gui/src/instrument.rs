// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Editable telescope definitions. Only checked instruments reach the worker.

use nsb::units::{
    area::SquareMeters,
    length::{Meters, Nanometers},
};
use nsb::DEG;
use nsb_instrument::{Bandpass, Camera, IdealOptics};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Layout {
    Hexagonal { rings: u16 },
    Square { side: u16 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Instrument {
    pub name: String,
    pub area_m2: f64,
    pub focal_m: f64,
    pub layout: Layout,
    pub width_mm: f64,
    pub rotation_deg: f64,
    /// Wavelength in nm and end-to-end efficiency (fraction).
    pub curve: Vec<[f64; 2]>,
}

impl Instrument {
    pub fn synthetic() -> Self {
        // synthetic_telescope, interpolated at the two model limits.
        Self {
            name: "Synthetic telescope".into(),
            area_m2: 370.0,
            focal_m: 28.0,
            layout: Layout::Hexagonal { rings: 24 },
            width_mm: 50.0,
            rotation_deg: 0.0,
            curve: vec![
                [300., 0.085],
                [320., 0.15],
                [380., 0.3],
                [450., 0.28],
                [550., 0.12],
                [650., 0.12 + (0.01 - 0.12) * 100. / 150.],
            ],
        }
    }

    pub fn camera(&self) -> Result<Camera, String> {
        let focal = Meters::new(self.focal_m);
        let width = Meters::new(self.width_mm / 1000.);
        let pitch = width.value() / focal.value();
        if !pitch.is_normal() || !(pitch * 100.).is_finite() {
            return Err("Check the pixel width and focal length.".into());
        }
        // Bound allocations before calling the camera constructors, including on load.
        let camera = match self.layout {
            Layout::Hexagonal { rings } if rings <= 57 => Camera::hexagonal(focal, rings, width),
            Layout::Square {
                side: side @ 1..=100,
            } => Camera::square(focal, usize::from(side), width),
            _ => {
                return Err("Use 0–57 rings or 1–100 pixels per side (up to 10,000 pixels).".into())
            }
        };
        camera
            .and_then(|c| c.with_rotation(self.rotation_deg * DEG))
            .map_err(|e| e.to_string())
    }

    pub fn optics(&self) -> Result<IdealOptics, String> {
        if self.area_m2 <= 0. {
            return Err("The effective area must be positive.".into());
        }
        IdealOptics::new(SquareMeters::new(self.area_m2)).map_err(|e| e.to_string())
    }

    pub fn band(&self) -> Result<Bandpass, String> {
        if self
            .curve
            .iter()
            .any(|[nm, _]| !(300.0..=650.0).contains(nm))
        {
            return Err("The supported band is 300–650 nm.".into());
        }
        Bandpass::new(self.curve.iter().map(|&[nm, e]| (Nanometers::new(nm), e)))
            .map_err(|e| e.to_string())
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("Enter a name.".into());
        }
        self.optics()?;
        self.band()?;
        self.camera()?;
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Library {
    version: u32,
    pub instruments: Vec<Instrument>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            version: 1,
            instruments: vec![Instrument::synthetic()],
        }
    }
}

impl Library {
    pub fn path() -> Result<PathBuf, String> {
        let config = if cfg!(windows) {
            std::env::var_os("APPDATA").map(PathBuf::from)
        } else if cfg!(target_os = "macos") {
            std::env::home_dir().map(|p| p.join("Library/Application Support"))
        } else {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .or_else(|| std::env::home_dir().map(|p| p.join(".config")))
        };
        config
            .map(|p| p.join("nsb/instruments.json"))
            .ok_or_else(|| "No configuration directory found.".into())
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let data = match fs::read(path) {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.to_string()),
        };
        let library: Self = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
        if library.version != 1 {
            return Err(format!(
                "Unknown instrument file version {}.",
                library.version
            ));
        }
        for item in &library.instruments {
            item.validate()?;
        }
        Ok(library)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let dir = path.parent().expect("instrument path includes a directory");
        fs::create_dir_all(dir)?;
        let file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(file.as_file(), self)?;
        file.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
