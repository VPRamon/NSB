// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Which instants can be evaluated, their calendar date, and their TT scale in searches.

use crate::{NsbError, Result};
use chrono::NaiveDateTime;
use siderust::qtty::{Days, Seconds};
use tempoch::{
    ModifiedJulianDate, Time, TimeContext, DELTA_T_PREDICTION_HORIZON_MJD, MJD, TT, UT1, UTC,
};

/// How long before the last UT1 prediction a query must end.
///
/// A search follows the Earth some hours past its window, and Siderust interpolates
/// between whole days. The rest is margin.
const REACH: Days = Days::new(3.0);

/// Reject instants that cannot be placed on the sky, or around which no search is possible.
///
/// UT1 is only predicted some years ahead. Siderust panics when a transform
/// needs it later than that, so queries are checked before any transform.
pub(crate) fn validate_time(time: Time<UTC>) -> Result<()> {
    let context = TimeContext::new().allow_pre_definition_utc();
    if (time + REACH).to_scale_with::<UT1>(&context).is_ok() {
        return Ok(());
    }
    let built_in_end = ModifiedJulianDate::<UTC>::try_new(DELTA_T_PREDICTION_HORIZON_MJD)
        .ok()
        .and_then(|end| end.to_chrono())
        .map_or_else(String::new, |end| {
            format!("; the built-in ones end on {}", end.date_naive())
        });
    Err(NsbError::OutOfRange(format!(
        "time is beyond the Earth-rotation (UT1) predictions, or less than three days \
         before their end{built_in_end}"
    )))
}

/// The instant of a UTC time on the scale of the searches and of the ephemerides.
pub(crate) fn utc_time_to_tt_mjd(time: Time<UTC>) -> ModifiedJulianDate<TT> {
    ModifiedJulianDate::from(time.to::<TT>().to::<MJD>())
}

pub(crate) fn tt_mjd_to_utc_time(time: ModifiedJulianDate<TT>) -> Time<UTC> {
    Time::<TT>::from(time).to::<UTC>()
}

/// UTC calendar label of an instant. UTC, and so its labels, starts in 1961.
///
/// Until 1972 UTC took steps of a tenth of a second at some midnights, and an instant
/// inside a step has no label. It gets one from the end of the day before.
pub(crate) fn civil_time(time: Time<UTC>) -> Result<NaiveDateTime> {
    const LONGEST_STEP: Seconds = Seconds::new(0.11);
    time.to_chrono()
        .or_else(|| (time - LONGEST_STEP).to_chrono())
        .map(|civil| civil.naive_utc())
        .ok_or_else(|| NsbError::OutOfRange("UTC and its calendar start on 1961-01-01".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_instant_inside_a_step_of_early_utc_belongs_to_the_day_before() {
        for midnight in ["1965-03-01T00:00:00", "1972-01-01T00:00:00"] {
            let midnight: NaiveDateTime = midnight.parse().unwrap();
            let time = Time::<UTC>::from_chrono(midnight.and_utc());
            let inside = time - Seconds::new(0.05);
            assert_eq!(civil_time(time).unwrap().date(), midnight.date());
            assert_eq!(inside.to_chrono(), None);
            assert_eq!(
                civil_time(inside).unwrap().date().succ_opt(),
                Some(midnight.date())
            );
        }
    }
}
