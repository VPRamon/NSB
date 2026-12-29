// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::{bundled_f107_store, resolve_at, F107Kind, F107Store, SolarActivitySource};
use crate::units::SolarFluxUnits;
use chrono::{DateTime, NaiveDate, NaiveDateTime};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, RwLock};
use tempoch::{Time, UTC};

/// Query-local scalar view of F10.7 evidence.
///
/// Resolution is stable within a UTC date unless a forecast/retrieval record
/// becomes time-valid during that date. Those transition dates deliberately
/// bypass the cache; all other dates reuse the first fully resolved value.
#[derive(Debug, Clone)]
pub(crate) struct SolarActivityValueCache {
    source: SolarActivitySource,
    values: Arc<RwLock<HashMap<NaiveDate, SolarFluxUnits>>>,
    volatile_dates: HashSet<NaiveDate>,
    transitions: Arc<[Time<UTC>]>,
}

impl SolarActivityValueCache {
    pub(crate) fn new(source: &SolarActivitySource) -> crate::Result<Self> {
        let store = match source {
            SolarActivitySource::Explicit(_) => None,
            SolarActivitySource::Dataset(store) => Some(store.as_ref()),
            SolarActivitySource::Automatic => Some(bundled_f107_store()?),
        };
        let transitions: Vec<_> = store.into_iter().flat_map(transition_instants).collect();
        let volatile_dates = transitions
            .iter()
            .filter_map(|t| t.to_chrono().map(|dt| dt.date_naive()))
            .collect();
        Ok(Self {
            source: source.clone(),
            values: Arc::new(RwLock::new(HashMap::new())),
            volatile_dates,
            transitions: transitions.into(),
        })
    }

    pub(crate) fn transitions(&self) -> &[Time<UTC>] {
        &self.transitions
    }

    pub(crate) fn value_at(&self, civil: NaiveDateTime) -> crate::Result<SolarFluxUnits> {
        let date = civil.date();
        if !self.volatile_dates.contains(&date) {
            if let Some(value) = self
                .values
                .read()
                .expect("solar cache lock poisoned")
                .get(&date)
            {
                return Ok(*value);
            }
        }
        let value = resolve_at(civil, &self.source)?.value;
        if !self.volatile_dates.contains(&date) {
            self.values
                .write()
                .expect("solar cache lock poisoned")
                .insert(date, value);
        }
        Ok(value)
    }
}

/// Instants at which a forecast becomes known. Observed values are selected by date.
fn transition_instants(store: &F107Store) -> Vec<Time<UTC>> {
    store
        .records
        .iter()
        .filter(|record| record.kind == F107Kind::Forecast)
        .flat_map(|record| {
            [
                record.forecast_issued_at_utc.as_deref(),
                record.retrieved_at_utc.as_deref(),
            ]
        })
        .flatten()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter_map(|value| DateTime::parse_from_rfc3339(value).ok())
        .map(|date_time| Time::<UTC>::from_chrono(date_time.with_timezone(&chrono::Utc)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone, Utc};

    fn transition_dates(store: &F107Store) -> HashSet<NaiveDate> {
        transition_instants(store)
            .iter()
            .map(|t| t.to_chrono().unwrap().date_naive())
            .collect()
    }

    #[test]
    fn transition_dates_are_normalized_to_utc() {
        let mut store = bundled_f107_store().unwrap().clone();
        let mut record = store
            .records
            .iter()
            .find(|record| record.kind == F107Kind::Forecast)
            .expect("bundled F10.7 store must contain forecasts")
            .clone();
        record.forecast_issued_at_utc = None;
        record.retrieved_at_utc = Some("2026-01-01T23:30:00-02:00".into());
        store.records = vec![record];

        let transitions = transition_dates(&store);
        let local_offset_date = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let utc_date = NaiveDate::from_ymd_opt(2026, 1, 2).unwrap();

        assert!(!transitions.contains(&local_offset_date));
        assert!(transitions.contains(&utc_date));
        // An observed month is selected by its date, not by when it was downloaded.
        store.records[0].kind = F107Kind::Observed;
        assert!(transition_dates(&store).is_empty());
    }

    #[test]
    fn cached_values_match_full_resolution_across_stable_and_transition_dates() {
        let source = SolarActivitySource::Automatic;
        let cache = SolarActivityValueCache::new(&source).unwrap();
        let transitions = transition_dates(bundled_f107_store().unwrap());
        assert!(!transitions.is_empty());
        let start = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).single().unwrap();
        let mut checked_transition = false;
        let mut checked_stable = false;

        for hour in (0..365 * 24).step_by(6) {
            let civil = (start + Duration::hours(hour)).naive_utc();
            let date = civil.date();
            let cached = cache.value_at(civil).unwrap();
            let exact = resolve_at(civil, &source).unwrap().value;
            assert_eq!(cached, exact, "cache changed F10.7 at {date}");
            checked_transition |= transitions.contains(&date);
            checked_stable |= !transitions.contains(&date);
        }

        assert!(checked_transition);
        assert!(checked_stable);
    }
}
