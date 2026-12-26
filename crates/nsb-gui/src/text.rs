// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Reading and writing instants, directions and radiances as text.
//!
//! Everything the interface prints in an editable field can be typed back.

use crate::clock::Zone;
use crate::ephemeris::{julian_date, supported_nights};
use crate::model::{Frame, Pointing, Site};
use chrono::{DateTime, Duration, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use siderust::qtty::Days;
use siderust::time::{JulianDate, ModifiedJulianDate, TT};
use tempoch::{Time, UTC};

/// Unit of every radiance shown by the application.
pub const RADIANCE_UNIT: &str = "ph cm⁻² ns⁻¹ sr⁻¹";

const TIME_FORMATS: &str = "Use HH:MM, an ISO date and time, JD or MJD";
const SKIPPED_TIME: &str = "Clocks skip that time in this time zone";
const NOT_IN_NIGHT: &str = "Clocks do not show that time in this night";

/// An instant from `HH:MM[:SS]` within the night of `date`, an ISO date and
/// time, or `JD`/`MJD` in TT.
///
/// Clock times are those of `zone`, unless they end in `UTC`, `Z` or an offset.
/// The night that contains the instant must be one that can be computed.
pub fn parse_time(
    input: &str,
    site: &Site,
    date: NaiveDate,
    zone: Zone,
) -> Result<DateTime<Utc>, String> {
    let time = read_time(input, site, date, zone)?;
    let nights = supported_nights();
    if nights.contains(&site.night_containing(time)) {
        Ok(time)
    } else {
        Err(format!(
            "Choose a night from {} to {}",
            nights.start(),
            nights.end()
        ))
    }
}

fn read_time(
    input: &str,
    site: &Site,
    date: NaiveDate,
    zone: Zone,
) -> Result<DateTime<Utc>, String> {
    let text = input.trim();
    let explicit = text
        .strip_suffix("UTC")
        .or_else(|| text.strip_suffix(['Z', 'z']));
    let (text, zone) = explicit.map_or((text, zone), |text| (text.trim_end(), Zone::Utc));
    let upper = text.to_ascii_uppercase();
    if let Some(value) = upper.strip_prefix("MJD") {
        return modified_julian_date(parse_finite(value, "MJD")?);
    }
    if let Some(value) = upper.strip_prefix("JD") {
        return from_julian_date(parse_finite(value, "JD")?);
    }
    if let Ok(value) = text.parse::<f64>() {
        // Bare day counts are unambiguous for any plausible observation.
        return if value >= 2_000_000.0 {
            from_julian_date(value)
        } else if (10_000.0..200_000.0).contains(&value) {
            modified_julian_date(value)
        } else {
            Err(TIME_FORMATS.into())
        };
    }
    if let Some(clock) = parse_clock(text) {
        return zone
            .instant_after(site.noon_before_night(date), clock)
            .ok_or_else(|| NOT_IN_NIGHT.into());
    }
    if let Ok(time) = DateTime::parse_from_rfc3339(&text.replacen(' ', "T", 1)) {
        return Ok(time.with_timezone(&Utc));
    }
    let plain = text.replacen('T', " ", 1);
    let local = ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M"]
        .iter()
        .find_map(|format| NaiveDateTime::parse_from_str(&plain, format).ok())
        .ok_or(TIME_FORMATS)?;
    zone.instant(local).ok_or_else(|| SKIPPED_TIME.into())
}

/// An offset from UTC, such as `+1`, `-03:00` or `+5:30`.
pub fn parse_offset(input: &str) -> Result<FixedOffset, String> {
    let text = input.trim().replace('−', "-");
    let text = text.strip_prefix("UTC").unwrap_or(&text);
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1, digits),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let (hours, minutes) = digits.split_once(':').unwrap_or((digits, "0"));
    let read = |field: &str, limit: i32| {
        field
            .parse()
            .ok()
            .filter(|value| (0..=limit).contains(value))
    };
    read(hours, 14)
        .zip(read(minutes, 59))
        .map(|(hours, minutes)| sign * (hours * 60 + minutes))
        .filter(|minutes| (-12 * 60..=14 * 60).contains(minutes))
        .and_then(|minutes| FixedOffset::east_opt(minutes * 60))
        .ok_or_else(|| "Use an offset from −12:00 to +14:00, for example −03:00".into())
}

fn parse_clock(text: &str) -> Option<NaiveTime> {
    ["%H:%M:%S", "%H:%M"]
        .iter()
        .find_map(|format| NaiveTime::parse_from_str(text, format).ok())
}

fn from_julian_date(value: f64) -> Result<DateTime<Utc>, String> {
    let jd = JulianDate::try_new(Days::new(value)).map_err(|e| format!("Invalid JD: {e}"))?;
    to_calendar(Time::<TT>::from(jd).to::<UTC>())
}

fn modified_julian_date(value: f64) -> Result<DateTime<Utc>, String> {
    let mjd =
        ModifiedJulianDate::try_new(Days::new(value)).map_err(|e| format!("Invalid MJD: {e}"))?;
    to_calendar(Time::<TT>::from(mjd).to::<UTC>())
}

fn to_calendar(time: Time<UTC>) -> Result<DateTime<Utc>, String> {
    time.to_chrono()
        .ok_or_else(|| "That instant is outside the supported calendar".into())
}

/// A direction written as two coordinates: RA and Dec, or altitude and azimuth.
///
/// Each may be decimal degrees or sexagesimal; sexagesimal RA is in hours.
pub fn parse_pointing(input: &str, frame: Frame) -> Result<Pointing, String> {
    let (first, second) = split_pair(input)?;
    match frame {
        Frame::Equatorial => {
            let ra = parse_right_ascension(&first)?;
            let dec = parse_angle(&second, "declination")?;
            in_range(dec, -90.0, 90.0, "Declination")?;
            Ok(Pointing::Equatorial { ra, dec })
        }
        Frame::Horizontal => {
            let alt = parse_angle(&first, "altitude")?;
            let az = parse_angle(&second, "azimuth")?;
            in_range(alt, 0.0, 90.0, "Altitude")?;
            in_range(az, 0.0, 360.0, "Azimuth")?;
            Ok(Pointing::Horizontal {
                alt,
                az: az.rem_euclid(360.0),
            })
        }
    }
}

/// Split into two coordinates: at a comma, or into equal halves of fields.
fn split_pair(input: &str) -> Result<(String, String), String> {
    let wrong_count = || "Enter two coordinates, for example 83.63 +22.01".to_string();
    if let Some((first, second)) = input.split_once(',') {
        return Ok((first.trim().into(), second.trim().into()));
    }
    let words: Vec<&str> = input.split_whitespace().collect();
    if words.is_empty() || !words.len().is_multiple_of(2) {
        return Err(wrong_count());
    }
    let (first, second) = words.split_at(words.len() / 2);
    Ok((first.join(" "), second.join(" ")))
}

fn parse_right_ascension(input: &str) -> Result<f64, String> {
    let hours = input.contains(['h', 'H']) || fields(input).len() > 1;
    let value = parse_angle(input, "right ascension")?;
    let degrees = if hours { value * 15.0 } else { value };
    if !(0.0..360.0).contains(&degrees) || input.trim_start().starts_with('-') {
        return Err("Right ascension must be within 0–24 h or 0–360°".into());
    }
    Ok(degrees)
}

/// Numeric fields of an angle, with every accepted separator removed.
fn fields(input: &str) -> Vec<String> {
    input
        .chars()
        .map(|ch| match ch {
            '−' => '-',
            ':' | 'h' | 'H' | 'd' | 'D' | '°' | '\'' | '"' | '′' | '″' | 'm' | 'M' | 's' | 'S' => {
                ' '
            }
            other => other,
        })
        .collect::<String>()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// One to three fields; the sign belongs to the whole angle, so −0° 30′ works.
fn parse_angle(input: &str, label: &str) -> Result<f64, String> {
    let fields = fields(input);
    if !(1..=3).contains(&fields.len()) {
        return Err(format!("Could not read the {label}"));
    }
    let mut magnitude = 0.0;
    for (index, field) in fields.iter().enumerate() {
        let value = parse_finite(field, label)?;
        if index > 0 && (field.starts_with(['-', '+']) || !(0.0..60.0).contains(&value)) {
            return Err(format!(
                "Minutes and seconds of the {label} must be within 0–60"
            ));
        }
        magnitude += value.abs() / 60_f64.powi(index as i32);
    }
    Ok(if fields[0].starts_with('-') {
        -magnitude
    } else {
        magnitude
    })
}

/// A finite number inside `min..=max`.
pub fn parse_number(input: &str, label: &str, min: f64, max: f64) -> Result<f64, String> {
    let value = parse_finite(&input.replace('−', "-"), label)?;
    in_range(value, min, max, label)?;
    Ok(value)
}

fn parse_finite(input: &str, label: &str) -> Result<f64, String> {
    input
        .trim()
        .parse()
        .ok()
        .filter(|value: &f64| value.is_finite())
        .ok_or_else(|| format!("Could not read the {}", label.to_lowercase()))
}

fn in_range(value: f64, min: f64, max: f64, label: &str) -> Result<(), String> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(format!("{label} must be within {min} to {max}"))
    }
}

/// The pointing in the form its input field accepts.
pub fn format_pointing(pointing: Pointing) -> String {
    match pointing {
        Pointing::Equatorial { ra, dec } => {
            format!("{} {}", format_ra(ra), format_dec(dec))
        }
        Pointing::Horizontal { alt, az } => {
            format!("{} {}", format_degrees(alt, 1), format_degrees(az, 1))
        }
    }
}

pub fn format_ra(ra: f64) -> String {
    // Tenths of a second of time, wrapped so rounding never prints 24h.
    let tenths = (ra / 15.0 * 36_000.0).round() as i64 % 864_000;
    format!(
        "{:02}h{:02}m{:02}.{}s",
        tenths / 36_000,
        tenths / 600 % 60,
        tenths / 10 % 60,
        tenths % 10
    )
}

pub fn format_dec(dec: f64) -> String {
    let seconds = (dec.abs() * 3600.0).round() as i64;
    format!(
        "{}{:02}°{:02}′{:02}″",
        if dec < 0.0 { '−' } else { '+' },
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// The shortest text that reads back as `value`, with a typographic minus.
pub fn format_number(value: f64) -> String {
    value.to_string().replace('-', "−")
}

/// Degrees with a typographic minus, as in the rest of the interface.
pub fn format_degrees(value: f64, decimals: usize) -> String {
    format!("{value:.decimals$}°").replace('-', "−")
}

/// Four significant digits; NSB radiances span several decades.
pub fn format_radiance(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let decimals = (3 - value.abs().log10().floor() as i32).clamp(0, 6) as usize;
    format!("{value:.decimals$}")
}

/// `3 h 05 min`, or minutes and seconds below one hour.
pub fn format_duration(duration: Duration) -> String {
    let seconds = duration.num_seconds();
    if seconds >= 3600 {
        format!("{} h {:02} min", seconds / 3600, seconds / 60 % 60)
    } else if seconds >= 60 {
        format!("{} min", seconds / 60)
    } else {
        format!("{seconds} s")
    }
}

/// `23–24 Dec 2026`: the evening and the morning of one night.
pub fn format_night(date: NaiveDate) -> String {
    let next = date.succ_opt().unwrap_or(date);
    let left = if date.format("%Y").to_string() != next.format("%Y").to_string() {
        date.format("%-d %b %Y")
    } else if date.format("%m").to_string() != next.format("%m").to_string() {
        date.format("%-d %b")
    } else {
        date.format("%-d")
    };
    format!("{left} – {}", next.format("%-d %b %Y"))
}

/// Julian and Modified Julian Date (TT) of an instant.
pub fn format_julian_dates(time: DateTime<Utc>) -> String {
    let jd = julian_date(time).value();
    format!("JD {jd:.5} · MJD {:.5} (TT)", jd - 2_400_000.5)
}

#[cfg(test)]
mod tests;
