// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    let argument = std::env::args_os().nth(1);
    let result = match argument.as_deref().and_then(std::ffi::OsStr::to_str) {
        Some("--version") => {
            println!("nsb {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some("--smoke-test") => nsb_gui::run_smoke_test(),
        _ => nsb_gui::run().map_err(|error| error.to_string()),
    };
    if let Err(error) = result {
        eprintln!("NSB: {error}");
        #[cfg(windows)]
        {
            use std::io::Write;
            if let Ok(mut log) = tempfile::Builder::new()
                .prefix("nsb-error-")
                .suffix(".log")
                .tempfile()
            {
                if writeln!(log, "NSB: {error}").is_ok() {
                    let _ = log.keep();
                }
            }
        }
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
