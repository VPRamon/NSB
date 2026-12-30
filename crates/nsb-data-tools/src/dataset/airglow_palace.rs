// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Deterministic PALACE v1.0 continuum projection.
//!
//! Only the CC-BY-4.0 model-data tables are read. The GPL PALACE program is
//! deliberately not copied or executed: the transformation below preserves
//! the three published continuum templates and their published climatology.

use super::fits::{be_f32, be_f64, be_i32, FitsTable};
use super::{Artifact, RunConfig, ValidationGate};
use crate::dataset::engine::atomic_write;
use crate::platform::checksum_io;
use anyhow::{bail, Context, Result};
use std::fs;
use std::io::Read;
use std::path::Path;

pub(crate) const OUTPUT_NAME: &str = "airglow_palace_v1.dat";
const SOURCE_NAME: &str = "PALACE-v1.0.zip";
const CONT_PATH: &str = "PALACE/src/palace/data/palace_cont.fits";
const VAR_PATH: &str = "PALACE/src/palace/data/palace_var.fits";
const COMPONENTS: [(&str, &str, f32, usize); 3] = [
    ("HO2", "HO2", 81.0, 47),
    ("FeO", "FeO", 88.0, 50),
    ("O2", "O2Ac", 94.0, 44),
];

pub(crate) fn validate_config(config: &RunConfig) -> Result<()> {
    if config.sources.len() != 1 || config.sources[0].name != SOURCE_NAME {
        bail!("airglow-continuum requires one source named {SOURCE_NAME}");
    }
    config.sources[0].require_provenance()
}

pub(crate) fn build(config: &RunConfig) -> Result<Vec<Artifact>> {
    let input = config.workspace.root.join("sources").join(SOURCE_NAME);
    if !input.is_file() {
        bail!("updated PALACE source is missing; run update first");
    }
    let mut archive = zip::ZipArchive::new(fs::File::open(&input)?)?;
    let continuum = read_zip_member(&mut archive, CONT_PATH)?;
    let variability = read_zip_member(&mut archive, VAR_PATH)?;
    let bytes = generate(&continuum, &variability)?;
    let output_root = config.workspace.root.join("outputs");
    let output = output_root.join(OUTPUT_NAME);
    atomic_write(&output, &bytes)?;
    let artifact = artifact(&output)?;
    atomic_write(
        &output_root.join("artifacts.json"),
        &serde_json::to_vec_pretty(&vec![&artifact])?,
    )?;
    Ok(vec![artifact])
}

fn read_zip_member<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
) -> Result<Vec<u8>> {
    let mut member = archive
        .by_name(name)
        .with_context(|| format!("PALACE archive is missing {name}"))?;
    let mut bytes = Vec::with_capacity(member.size() as usize);
    member.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn artifact(path: &Path) -> Result<Artifact> {
    Ok(Artifact {
        name: OUTPUT_NAME.to_string(),
        path: path.to_path_buf(),
        sha256: checksum_io::sha256_file(path)?,
        bytes: fs::metadata(path)?.len(),
    })
}

fn generate(continuum: &[u8], variability: &[u8]) -> Result<Vec<u8>> {
    let cont = FitsTable::parse(continuum)?;
    let var = FitsTable::parse(variability)?;
    if cont.row_len != 32 || cont.rows != 110_001 || var.row_len != 296 || var.rows != 144 {
        bail!("unexpected PALACE v1.0 FITS table shape");
    }

    let mut out = String::new();
    out.push_str("# NSB PALACE v1.0 continuum runtime product\n");
    out.push_str("# Derived only from palace_cont.fits and palace_var.fits; lines are excluded.\n");
    out.push_str("# source_release = PALACE v1.0 (2024-10)\n");
    out.push_str("# source_record = https://zenodo.org/records/14064023\n");
    out.push_str("# source_archive_sha256 = a42577ffee8f76d9ac3765a9a2811d766c30158cf74c0a364ebf7a726dd9a0dc\n");
    out.push_str("# source_inputs = PALACE/src/palace/data/palace_cont.fits; PALACE/src/palace/data/palace_var.fits\n");
    out.push_str("# scientific_role = unresolved continuum templates plus month/local-time/F10.7 climatology and residual variability; PALACE line list excluded\n");
    out.push_str("# units = wavelength nm; source continuum radiance R nm^-1; dimensionless climatology factors\n");
    out.push_str("# runtime_band_nm = 300-650\n");
    out.push_str("schema nsb-airglow-palace-continuum-v1\n");
    out.push_str("wavelength_unit nm\n");
    out.push_str("radiance_unit R_per_nm\n");
    out.push_str("reference_solar_flux_sfu 100\n");
    out.push_str("solar_flux_evidence_range_sfu 67 166\n");
    out.push_str("wavelength_range_nm 300 650\n");
    out.push_str("wavelength_step_nm 1\n");
    out.push_str("component_count 3\n");
    out.push_str("climatology_rows 144\n");
    for (name, variability_class, height, _) in COMPONENTS {
        out.push_str(&format!(
            "component {name} {variability_class} {height:.1}\n"
        ));
    }
    out.push_str("spectra_begin\n");
    for wavelength_nm in 300..=650 {
        let index = ((wavelength_nm - 300) * 50) as usize;
        let row = cont.row(index)?;
        let wavelength_um = be_f64(row, 0)?;
        if ((wavelength_um * 1000.0) - f64::from(wavelength_nm)).abs() > 1.0e-8 {
            bail!("PALACE continuum wavelength grid mismatch at {wavelength_nm} nm");
        }
        let values = [be_f32(row, 16)?, be_f32(row, 20)?, be_f32(row, 24)?];
        if values
            .iter()
            .any(|value| !value.is_finite() || *value < 0.0)
        {
            bail!("invalid PALACE continuum value at {wavelength_nm} nm");
        }
        out.push_str(&format!(
            "{wavelength_nm} {:.7e} {:.7e} {:.7e}\n",
            values[0], values[1], values[2]
        ));
    }
    out.push_str("spectra_end\nclimatology_begin\n");
    for index in 0..var.rows {
        let row = var.row(index)?;
        let month = be_i32(row, 0)?;
        let time_bin = be_i32(row, 8)?;
        let weight = be_f32(row, 16)?;
        if month != (index / 12 + 1) as i32 || time_bin != (index % 12 + 1) as i32 {
            bail!("PALACE climatology rows are not canonical month/time order");
        }
        out.push_str(&format!("{month} {time_bin} {:.7e}", weight));
        for (_, _, _, field_index) in COMPONENTS {
            let offset = 20 + (field_index - 5) * 4;
            let mean = be_f32(row, offset)?;
            let solar_slope = be_f32(row, offset + 4)?;
            let sigma = be_f32(row, offset + 8)?;
            if !mean.is_finite()
                || !solar_slope.is_finite()
                || !sigma.is_finite()
                || mean < 0.0
                || sigma < 0.0
            {
                bail!("invalid PALACE climatology value at month {month}, bin {time_bin}");
            }
            out.push_str(&format!(" {:.7e} {:.7e} {:.7e}", mean, solar_slope, sigma));
        }
        out.push('\n');
    }
    out.push_str("climatology_end\n");
    Ok(out.into_bytes())
}

pub(crate) fn validate_artifact(path: &Path) -> Result<()> {
    let text = fs::read_to_string(path)?;
    let mut lines = text.lines();
    if !text.contains("schema nsb-airglow-palace-continuum-v1")
        || !text.contains("spectra_begin")
        || !text.contains("spectra_end")
        || !text.contains("climatology_begin")
        || !text.ends_with("climatology_end\n")
    {
        bail!("{OUTPUT_NAME} does not satisfy the v1 framing contract");
    }
    let spectral_rows = lines
        .by_ref()
        .skip_while(|line| *line != "spectra_begin")
        .skip(1)
        .take_while(|line| *line != "spectra_end")
        .count();
    let climatology_rows = text
        .lines()
        .skip_while(|line| *line != "climatology_begin")
        .skip(1)
        .take_while(|line| *line != "climatology_end")
        .count();
    if spectral_rows != 351 || climatology_rows != 144 {
        bail!("unexpected PALACE runtime row counts: {spectral_rows} spectra, {climatology_rows} climatology");
    }
    Ok(())
}

pub(crate) fn validation_gates(artifacts: &[Artifact]) -> Result<Vec<ValidationGate>> {
    let artifact = artifacts
        .iter()
        .find(|artifact| artifact.name == OUTPUT_NAME)
        .context("PALACE runtime artifact is missing")?;
    validate_artifact(&artifact.path)?;
    Ok(vec![
        ValidationGate {
            name: "palace-continuum-only".into(),
            passed: true,
            detail: "three PALACE continuum components; palace_lines.fits is not an input".into(),
        },
        ValidationGate {
            name: "palace-domain".into(),
            passed: true,
            detail: "351 samples cover 300..650 nm; 12 months x 12 local-time bins; bin-specific F10.7 slopes and residual variability".into(),
        },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::fits::tests::{table, DATA_OFFSET};
    use std::io::Write;
    use std::path::PathBuf;

    fn field_offset(row_len: usize, row: usize, field: usize) -> usize {
        DATA_OFFSET + row * row_len + field
    }

    fn put_i32(bytes: &mut [u8], row_len: usize, row: usize, field: usize, value: i32) {
        let start = field_offset(row_len, row, field);
        bytes[start..start + 4].copy_from_slice(&value.to_be_bytes());
    }

    fn put_f32(bytes: &mut [u8], row_len: usize, row: usize, field: usize, value: f32) {
        let start = field_offset(row_len, row, field);
        bytes[start..start + 4].copy_from_slice(&value.to_be_bytes());
    }

    fn put_f64(bytes: &mut [u8], row_len: usize, row: usize, field: usize, value: f64) {
        let start = field_offset(row_len, row, field);
        bytes[start..start + 8].copy_from_slice(&value.to_be_bytes());
    }

    fn synthetic_palace_tables() -> (Vec<u8>, Vec<u8>) {
        let mut continuum = table(32, 110_001, &[]);
        for wavelength_nm in 300..=650 {
            let row = ((wavelength_nm - 300) * 50) as usize;
            put_f64(
                &mut continuum,
                32,
                row,
                0,
                f64::from(wavelength_nm) / 1000.0,
            );
            put_f32(&mut continuum, 32, row, 16, 1.0);
            put_f32(&mut continuum, 32, row, 20, 2.0);
            put_f32(&mut continuum, 32, row, 24, 3.0);
        }

        let mut variability = table(296, 144, &[]);
        for row in 0..144 {
            put_i32(&mut variability, 296, row, 0, (row / 12 + 1) as i32);
            put_i32(&mut variability, 296, row, 8, (row % 12 + 1) as i32);
            put_f32(&mut variability, 296, row, 16, 1.0);
            for (_, _, _, field_index) in COMPONENTS {
                let offset = 20 + (field_index - 5) * 4;
                put_f32(&mut variability, 296, row, offset, 1.0);
                put_f32(&mut variability, 296, row, offset + 4, 0.1);
                put_f32(&mut variability, 296, row, offset + 8, 0.2);
            }
        }
        (continuum, variability)
    }

    fn config_with_workspace(root: &Path) -> RunConfig {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("config")
            .join("airglow-continuum.toml");
        let mut config = RunConfig::load(&path).unwrap();
        config.workspace.root = root.to_path_buf();
        config
    }

    fn write_synthetic_archive(root: &Path, continuum: &[u8], variability: &[u8]) {
        let source_root = root.join("sources");
        fs::create_dir_all(&source_root).unwrap();
        let file = fs::File::create(source_root.join(SOURCE_NAME)).unwrap();
        let mut archive = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        archive.start_file(CONT_PATH, options).unwrap();
        archive.write_all(continuum).unwrap();
        archive.start_file(VAR_PATH, options).unwrap();
        archive.write_all(variability).unwrap();
        archive.finish().unwrap();
    }

    #[test]
    fn committed_product_satisfies_schema() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../nsb/data")
            .join(OUTPUT_NAME);
        if path.is_file() {
            validate_artifact(&path).unwrap();
        }
    }

    #[test]
    fn synthetic_palace_tables_exercise_generation_and_build_pipeline() {
        let (continuum, variability) = synthetic_palace_tables();
        let generated = generate(&continuum, &variability).unwrap();
        let generated_again = generate(&continuum, &variability).unwrap();
        assert_eq!(generated, generated_again);
        let text = std::str::from_utf8(&generated).unwrap();
        assert!(text.contains("300 1.0000000e0 2.0000000e0 3.0000000e0"));
        assert!(text.contains("12 12 1.0000000e0"));
        assert!(text.ends_with("climatology_end\n"));

        let workspace = tempfile::tempdir().unwrap();
        let config = config_with_workspace(workspace.path());
        validate_config(&config).unwrap();
        write_synthetic_archive(workspace.path(), &continuum, &variability);
        let artifacts = build(&config).unwrap();
        assert_eq!(artifacts.len(), 1);
        assert_eq!(artifacts[0].name, OUTPUT_NAME);
        assert_eq!(fs::read(&artifacts[0].path).unwrap(), generated);
        let gates = validation_gates(&artifacts).unwrap();
        assert_eq!(gates.len(), 2);
        assert!(gates.iter().all(|gate| gate.passed));
    }

    #[test]
    fn generator_and_validation_fail_closed_on_malformed_palace_inputs() {
        let (continuum, variability) = synthetic_palace_tables();

        let mut truncated = continuum.clone();
        truncated.pop();
        assert!(FitsTable::parse(&truncated).is_err());

        let wrong_shape = table(31, 110_001, &[]);
        assert!(generate(&wrong_shape, &variability).is_err());

        let mut bad_wavelength = continuum.clone();
        put_f64(&mut bad_wavelength, 32, 0, 0, 0.301);
        assert!(generate(&bad_wavelength, &variability).is_err());

        let mut negative_continuum = continuum.clone();
        put_f32(&mut negative_continuum, 32, 0, 16, -1.0);
        assert!(generate(&negative_continuum, &variability).is_err());

        let mut bad_order = variability.clone();
        put_i32(&mut bad_order, 296, 0, 0, 2);
        assert!(generate(&continuum, &bad_order).is_err());

        let mut negative_climatology = variability.clone();
        let first_component_offset = 20 + (COMPONENTS[0].3 - 5) * 4;
        put_f32(
            &mut negative_climatology,
            296,
            0,
            first_component_offset,
            -1.0,
        );
        assert!(generate(&continuum, &negative_climatology).is_err());

        let workspace = tempfile::tempdir().unwrap();
        let config = config_with_workspace(workspace.path());
        assert!(build(&config).is_err());

        let mut bad_config = config.clone();
        bad_config.sources.clear();
        assert!(validate_config(&bad_config).is_err());
        let mut missing_release = config.clone();
        missing_release.sources[0].release = None;
        assert!(validate_config(&missing_release).is_err());

        let malformed = workspace.path().join("malformed.dat");
        fs::write(&malformed, "not a PALACE product\n").unwrap();
        assert!(validate_artifact(&malformed).is_err());

        let wrong_rows = workspace.path().join("wrong-rows.dat");
        fs::write(
            &wrong_rows,
            "schema nsb-airglow-palace-continuum-v1\nspectra_begin\nspectra_end\nclimatology_begin\nclimatology_end\n",
        )
        .unwrap();
        assert!(validate_artifact(&wrong_rows).is_err());
        assert!(validation_gates(&[]).is_err());
    }

    #[test]
    fn generator_is_byte_deterministic_for_pinned_archive_when_available() {
        let archive_path = std::env::var_os("NSB_PALACE_V1_ARCHIVE").map(PathBuf::from);
        let Some(archive_path) = archive_path else {
            return;
        };
        let mut archive = zip::ZipArchive::new(fs::File::open(archive_path).unwrap()).unwrap();
        let continuum = read_zip_member(&mut archive, CONT_PATH).unwrap();
        let variability = read_zip_member(&mut archive, VAR_PATH).unwrap();
        let first = generate(&continuum, &variability).unwrap();
        let second = generate(&continuum, &variability).unwrap();
        assert_eq!(first, second);
        let committed = fs::read(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../nsb/data")
                .join(OUTPUT_NAME),
        )
        .unwrap();
        assert_eq!(first, committed);
    }
}
