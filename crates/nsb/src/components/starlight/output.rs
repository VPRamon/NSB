// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use crate::units::radiometry::{
    PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance, S10s,
};

#[derive(Debug, Clone, Copy, PartialEq)]
/// Integrated starlight radiance and diagnostic B/V values.
pub(crate) struct StarlightOutputs {
    /// Photon radiance integrated over 300–650 nm.
    pub(crate) integrated: BandPhotonRadiance,
    /// B-reference S10 diagnostic.
    pub(crate) b_flux_s10: S10s,
    /// V-reference S10 diagnostic.
    pub(crate) v_flux_s10: S10s,
    /// Statistical one-sigma uncertainty of the integrated photon radiance.
    pub(crate) statistical_uncertainty: Option<BandPhotonRadiance>,
    /// Systematic one-sigma uncertainty of the integrated photon radiance.
    pub(crate) systematic_uncertainty: Option<BandPhotonRadiance>,
    /// Total one-sigma uncertainty of the integrated photon radiance.
    pub(crate) total_uncertainty: Option<BandPhotonRadiance>,
    /// Whether B/V S10 columns were supplied by the map (false for packed candidate maps).
    pub(crate) s10_diagnostics_provided: bool,
}

impl StarlightOutputs {
    /// Construct starlight outputs.
    pub(crate) fn new(integrated: BandPhotonRadiance, b_flux_s10: S10s, v_flux_s10: S10s) -> Self {
        Self {
            integrated,
            b_flux_s10,
            v_flux_s10,
            statistical_uncertainty: None,
            systematic_uncertainty: None,
            total_uncertainty: None,
            s10_diagnostics_provided: true,
        }
    }

    /// Attach a complete absolute-uncertainty triplet.
    ///
    /// Map validation rejects non-finite, negative, partial, or inconsistent
    /// triplets before an output can be returned by a [`super::StarlightMap`].
    pub(crate) fn with_uncertainties(
        mut self,
        statistical: BandPhotonRadiance,
        systematic: BandPhotonRadiance,
        total: BandPhotonRadiance,
    ) -> Self {
        self.statistical_uncertainty = Some(statistical);
        self.systematic_uncertainty = Some(systematic);
        self.total_uncertainty = Some(total);
        self
    }

    /// The parts of a weighted sum of pixels that are the same sum of these numbers: the
    /// radiance, B, V, the systematic error and what the total error has besides the
    /// statistical one. A missing error counts as zero.
    pub(super) fn linear_parts(self) -> [f64; 5] {
        let error = |part: Option<BandPhotonRadiance>| part.map_or(0.0, |error| error.value());
        let [statistical, total] =
            [self.statistical_uncertainty, self.total_uncertainty].map(error);
        [
            self.integrated.value(),
            self.b_flux_s10.value(),
            self.v_flux_s10.value(),
            error(self.systematic_uncertainty),
            rest(total, statistical),
        ]
    }

    /// Attach the uncertainties of a sum, given its terms as weights and map values.
    ///
    /// Statistical errors add in quadrature: every source is in one pixel, so
    /// those of different pixels are independent. A map does not say how much of
    /// the other errors its pixels share. They add linearly, which is exact when
    /// they share everything and too large otherwise, but never too small. A part
    /// that is missing in one term is missing in the sum.
    pub(super) fn with_uncertainties_of_sum(
        mut self,
        terms: impl IntoIterator<Item = (f64, Self)>,
    ) -> Self {
        let add = |sum: Option<f64>, term: Option<f64>| Some(sum? + term?);
        let (mut variance, mut systematic, mut shared) = (Some(0.0), Some(0.0), Some(0.0));
        for (weight, term) in terms {
            let part = |sigma: Option<BandPhotonRadiance>| Some(weight * sigma?.value());
            let statistical = part(term.statistical_uncertainty);
            variance = add(variance, statistical.map(|sigma| sigma * sigma));
            systematic = add(systematic, part(term.systematic_uncertainty));
            let total = part(term.total_uncertainty).zip(statistical);
            shared = add(shared, total.map(|(total, sigma)| rest(total, sigma)));
        }
        let statistical = variance.map(f64::sqrt);
        let total = statistical
            .zip(shared)
            .zip(systematic)
            .map(|((sigma, shared), systematic)| sigma.hypot(shared).max(systematic));
        self.statistical_uncertainty = statistical.map(BandPhotonRadiance::new);
        self.systematic_uncertainty = systematic.map(BandPhotonRadiance::new);
        self.total_uncertainty = total.map(BandPhotonRadiance::new);
        self
    }

    /// Relative total one-sigma uncertainty when it is mathematically defined.
    pub(crate) fn relative_uncertainty(self) -> Option<f64> {
        let total = self.total_uncertainty?.value();
        let integrated = self.integrated.value();
        if integrated > 0.0 {
            Some(total / integrated)
        } else if integrated == 0.0 && total == 0.0 {
            Some(0.0)
        } else {
            None
        }
    }

    pub(crate) fn is_finite_non_negative(self) -> bool {
        let values_are_valid = self.integrated.is_finite()
            && self.b_flux_s10.is_finite()
            && self.v_flux_s10.is_finite()
            && self.integrated.value() >= 0.0
            && self.b_flux_s10.value() >= 0.0
            && self.v_flux_s10.value() >= 0.0;
        values_are_valid
            && valid_uncertainties(
                self.statistical_uncertainty,
                self.systematic_uncertainty,
                self.total_uncertainty,
            )
    }
}

/// What a total error has besides its statistical part. Maps may count more in it than the
/// systematic part.
fn rest(total: f64, statistical: f64) -> f64 {
    (total * total - statistical * statistical).max(0.0).sqrt()
}

/// Supported states are absent, statistical-only, or a complete triplet.
pub(super) fn valid_uncertainties(
    statistical: Option<BandPhotonRadiance>,
    systematic: Option<BandPhotonRadiance>,
    total: Option<BandPhotonRadiance>,
) -> bool {
    match (statistical, systematic, total) {
        (None, None, None) => true,
        // The XP spectral contract measures statistical covariance but
        // does not claim unavailable systematic or total uncertainties.
        (Some(statistical), None, None) => statistical.is_finite() && statistical.value() >= 0.0,
        (Some(statistical), Some(systematic), Some(total)) => {
            statistical.is_finite()
                && systematic.is_finite()
                && total.is_finite()
                && statistical.value() >= 0.0
                && systematic.value() >= 0.0
                && total >= statistical
                && total >= systematic
        }
        _ => false,
    }
}
