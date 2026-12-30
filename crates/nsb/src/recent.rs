// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use crate::error::Result;
use std::sync::{Arc, RwLock};

/// Values that take a while to compute, kept for the keys seen most recently.
///
/// No thread waits for the computation of another. Threads that miss the same key at the
/// same time compute it once each, and keep the value of the first one.
#[derive(Debug)]
pub(crate) struct Recent<K, V>(RwLock<Vec<(K, Arc<V>)>>);

impl<K: Copy + PartialEq, V> Recent<K, V> {
    const CAPACITY: usize = 16;

    pub(crate) const fn new() -> Self {
        Self(RwLock::new(Vec::new()))
    }

    pub(crate) fn get(&self, key: K, compute: impl FnOnce() -> Result<V>) -> Result<Arc<V>> {
        let find = |entries: &[(K, Arc<V>)]| {
            let known = entries.iter().find(|(known, _)| *known == key);
            known.map(|(_, value)| Arc::clone(value))
        };
        if let Some(value) = find(&self.0.read().unwrap_or_else(|e| e.into_inner())) {
            return Ok(value);
        }
        let value = Arc::new(compute()?);
        let mut entries = self.0.write().unwrap_or_else(|e| e.into_inner());
        if let Some(value) = find(&entries) {
            return Ok(value);
        }
        if entries.len() == Self::CAPACITY {
            entries.remove(0);
        }
        entries.push((key, Arc::clone(&value)));
        Ok(value)
    }
}
