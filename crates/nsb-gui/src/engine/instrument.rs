// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! One instrument at the selected instant, independent of the display scale.

use super::{SkyRequest, Wake, Worker};
use crate::instrument::Instrument;
use crate::model::{library_time, ComponentSet, ModelChoice};
use nsb::{NsbEvaluator, PointQuery, StarlightSpectrum};
use nsb_instrument::{CameraSignal, IdealOptics, InstrumentEvaluator};

#[derive(Clone, PartialEq)]
pub struct Request {
    pub sky: SkyRequest,
    pub shown: ComponentSet,
    pub instrument: Instrument,
}

struct Prepared {
    instrument: Instrument,
    model: ModelChoice,
    evaluator: InstrumentEvaluator<IdealOptics>,
}

impl Request {
    fn prepare(&self) -> Result<Prepared, String> {
        let model = self.sky.model;
        let config = model
            .config()
            .with_starlight_spectrum(StarlightSpectrum::SolarShape);
        let sky = NsbEvaluator::with_config(config).map_err(|e| e.to_string())?;
        let i = &self.instrument;
        let evaluator = InstrumentEvaluator::new(sky, i.camera()?, i.optics()?, i.band()?)
            .map_err(|e| e.to_string())?;
        Ok(Prepared {
            instrument: i.clone(),
            model,
            evaluator,
        })
    }

    fn evaluate(&self, cache: &mut Option<Prepared>) -> Result<CameraSignal, String> {
        if self.shown.is_empty() {
            return Err("Turn on a component to see the camera signal.".into());
        }
        let sky = &self.sky;
        if !cache
            .as_ref()
            .is_some_and(|p| p.instrument == self.instrument && p.model == sky.model)
        {
            *cache = Some(self.prepare()?);
        }
        let query = PointQuery::new(
            sky.site.observer(),
            library_time(sky.time),
            sky.pointing.direction(),
        )
        .with_components(self.shown.mask());
        cache
            .as_ref()
            .unwrap()
            .evaluator
            .evaluate(&query)
            .map_err(|e| e.to_string())
    }
}

type Update = Result<(Request, Result<CameraSignal, String>), String>;

/// Match both successes and scientific errors to the exact inputs on screen.
pub struct CameraWorker {
    worker: Worker<Request, Update>,
    requested: Option<Request>,
    result: Option<Result<CameraSignal, String>>,
}

impl CameraWorker {
    pub fn new(wake: Wake) -> Self {
        let worker = Worker::spawn(
            "nsb-camera",
            wake,
            || None,
            |cache, request: Request, job| {
                let result = request.evaluate(cache);
                if !job.superseded() {
                    job.publish(Ok((request, result)));
                }
                Ok(())
            },
            Err,
        );
        Self {
            worker,
            requested: None,
            result: None,
        }
    }

    pub fn signal(&mut self, request: Request) -> Option<Result<&CameraSignal, &String>> {
        if self.requested.as_ref() != Some(&request) {
            self.worker.submit(request.clone());
            self.requested = Some(request);
            self.result = None;
        }
        while let Some(update) = self.worker.try_recv() {
            match update {
                Ok((key, result)) if Some(&key) == self.requested.as_ref() => {
                    self.result = Some(result)
                }
                Ok(_) => (),
                Err(error) => self.result = Some(Err(error)),
            }
        }
        self.result.as_ref().map(Result::as_ref)
    }
}

#[cfg(test)]
mod tests;
