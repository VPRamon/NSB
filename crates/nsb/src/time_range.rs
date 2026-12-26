// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Instants for which the orientation of the Earth is known.

use crate::{NsbError, Result};
use siderust::qtty::Days;
use tempoch::{ModifiedJulianDate, Time, TimeContext, DELTA_T_PREDICTION_HORIZON_MJD, UT1, UTC};

/// How far past an instant its night may end, except at polar latitudes.
pub(crate) const NIGHT_REACH: Days = Days::new(1.0);

/// How far past its window a solar search needs UT1. Siderust predicts whole
/// days, up to the one after the window.
const SEARCH_REACH: Days = Days::new(2.0);

/// Reject instants that cannot be placed on the sky, with room for their night.
///
/// UT1 is only predicted some years ahead. Siderust panics when a transform
/// needs it later than that, so queries are checked before any transform.
pub(crate) fn validate_time(time: Time<UTC>) -> Result<()> {
    if is_searchable_until(time + NIGHT_REACH) {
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

/// Whether the active time data allow a search that ends at `end`.
pub(crate) fn is_searchable_until(end: Time<UTC>) -> bool {
    let context = TimeContext::new().allow_pre_definition_utc();
    (end + SEARCH_REACH).to_scale_with::<UT1>(&context).is_ok()
}
