// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Instants for which the orientation of the Earth is known.

use crate::{NsbError, Result};
use siderust::qtty::Days;
use tempoch::{ModifiedJulianDate, Time, TimeContext, DELTA_T_PREDICTION_HORIZON_MJD, UT1, UTC};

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
