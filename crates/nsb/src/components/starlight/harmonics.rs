// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! The brightness of the whole sky as a few spherical harmonics.
//!
//! Air scatters light from every direction into the line of sight, and blurs the sky while
//! doing so. Harmonics up to [`DEGREE`] describe what is left of it. They turn to the
//! horizon of an observer with a few thousand operations, instead of one visit to every
//! pixel, and change smoothly in time while stars rise and set.
//!
//! The harmonics are `P(l, m, cos θ) · exp(i m φ)`, orthonormal over the sphere, with the
//! Condon–Shortley sign. A sky is real, so orders below zero follow from the others.

use std::f64::consts::PI;

/// Highest degree that is kept.
pub(super) const DEGREE: usize = 12;
/// Number of orders, from zero to the degree.
pub(super) const ORDERS: usize = DEGREE + 1;
/// Number of pairs of a degree and an order.
pub(super) const TERMS: usize = ORDERS * (DEGREE + 2) / 2;

/// Place of a pair of a degree and an order in a list of terms.
pub(super) const fn term(degree: usize, order: usize) -> usize {
    degree * (degree + 1) / 2 + order
}

/// Real and imaginary part.
pub(super) type Complex = [f64; 2];

fn product(a: Complex, b: Complex) -> Complex {
    [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]]
}

/// `exp(i m angle)` for every order, given the cosine and sine of the angle.
fn powers(turn: Complex) -> [Complex; ORDERS] {
    let mut powers = [[1.0, 0.0]; ORDERS];
    for m in 1..ORDERS {
        powers[m] = product(powers[m - 1], turn);
    }
    powers
}

/// `exp(i m angle)` for every order.
pub(super) fn turns(angle: f64) -> [Complex; ORDERS] {
    powers([angle.cos(), angle.sin()])
}

/// `P(l, m, cosine)` for every term.
pub(super) fn polar_parts(cosine: f64) -> [f64; TERMS] {
    let sine = (1.0 - cosine * cosine).max(0.0).sqrt();
    let mut parts = [0.0; TERMS];
    let mut diagonal = 0.5 / PI.sqrt();
    for m in 0..=DEGREE {
        if m > 0 {
            diagonal *= -sine * (1.0 + 0.5 / m as f64).sqrt();
        }
        parts[term(m, m)] = diagonal;
        let ratio = |l: usize| {
            let [l, m] = [l, m].map(|n| (n * n) as f64);
            ((l - m) / (4.0 * l - 1.0)).sqrt()
        };
        for l in m + 1..=DEGREE {
            let two_below = if l > m + 1 {
                ratio(l - 1) * parts[term(l - 2, m)]
            } else {
                0.0
            };
            parts[term(l, m)] = (cosine * parts[term(l - 1, m)] - two_below) / ratio(l);
        }
    }
    parts
}

/// A smooth function over the sphere: its coefficient for each term.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Harmonics(pub(super) [Complex; TERMS]);

impl Harmonics {
    /// Add up samples of `N` functions, given as unit vectors and values times solid angle.
    ///
    /// Samples of the same height that follow each other share the slow part of the work,
    /// as in a HEALPix map in ring order.
    pub(super) fn of<const N: usize>(
        samples: impl IntoIterator<Item = ([f64; 3], [f64; N])>,
    ) -> [Self; N] {
        let mut skies = std::array::from_fn(|_| Self([[0.0; 2]; TERMS]));
        let mut ring = [[[0.0; 2]; ORDERS]; N];
        let mut height = f64::NAN;
        let finish = |height: f64, ring: &mut [[Complex; ORDERS]; N], skies: &mut [Self; N]| {
            let polar = polar_parts(height);
            for (Self(sky), ring) in skies.iter_mut().zip(ring) {
                for l in 0..=DEGREE {
                    for m in 0..=l {
                        for part in 0..2 {
                            sky[term(l, m)][part] += polar[term(l, m)] * ring[m][part];
                        }
                    }
                }
                *ring = [[0.0; 2]; ORDERS];
            }
        };
        for ([x, y, z], values) in samples {
            // The heights of one ring differ by rounding.
            if (z - height).abs() > 1e-12 {
                finish(height, &mut ring, &mut skies);
            }
            height = z;
            let radius = x.hypot(y);
            let turns = if radius > 0.0 {
                powers([x / radius, -y / radius])
            } else {
                turns(0.0)
            };
            for (ring, value) in ring.iter_mut().zip(values) {
                for (sum, turn) in ring.iter_mut().zip(turns) {
                    sum[0] += value * turn[0];
                    sum[1] += value * turn[1];
                }
            }
        }
        if !height.is_nan() {
            finish(height, &mut ring, &mut skies);
        }
        skies
    }

    /// The same function when azimuths are counted from `origin`.
    pub(super) fn with_azimuths_from(mut self, origin: f64) -> Self {
        let turns = turns(origin);
        for l in 0..=DEGREE {
            for m in 0..=l {
                self.0[term(l, m)] = product(self.0[term(l, m)], turns[m]);
            }
        }
        self
    }
}

/// A turn to a pole at some distance from the old one, along azimuth zero.
///
/// The new azimuth zero points away from the old pole, which is then at azimuth π. These are
/// Wigner's `d(l, m′, m)`, with the orders `m′` and `−m′` of the old axes joined into one
/// factor for the real part and another for the imaginary part.
#[derive(Debug)]
pub(super) struct Tilt(Vec<Complex>);

impl Tilt {
    pub(super) fn new(angle: f64) -> Self {
        let mut factors = vec![[0.0; 2]; ORDERS * TERMS];
        for new in 0..=DEGREE {
            for old in 0..=DEGREE {
                let sign = if old % 2 == 0 { 1.0 } else { -1.0 };
                let [plus, minus] = [old as i32, -(old as i32)].map(|m| wigner(angle, m, new));
                let half = if old == 0 { 0.5 } else { 1.0 };
                for l in new.max(old)..=DEGREE {
                    factors[term(l, new) * ORDERS + old] = [
                        half * (plus[l] + sign * minus[l]),
                        half * (plus[l] - sign * minus[l]),
                    ];
                }
            }
        }
        Self(factors)
    }

    pub(super) fn apply(&self, sky: &Harmonics) -> Harmonics {
        let mut turned = [[0.0; 2]; TERMS];
        for l in 0..=DEGREE {
            let old = &sky.0[term(l, 0)..=term(l, l)];
            for m in 0..=l {
                let factors = &self.0[term(l, m) * ORDERS..][..=l];
                let mut sum = [0.0; 2];
                for (factor, value) in factors.iter().zip(old) {
                    sum[0] += factor[0] * value[0];
                    sum[1] += factor[1] * value[1];
                }
                turned[term(l, m)] = sum;
            }
        }
        Harmonics(turned)
    }
}

/// Wigner's `d(l, m1, m2)` of one pair of orders, for every degree.
///
/// Edmonds (1957), *Angular Momentum in Quantum Mechanics*, chapter 4, gives the first value
/// and the recurrence in the degree, which is stable upwards.
fn wigner(angle: f64, m1: i32, m2: usize) -> [f64; ORDERS] {
    let m2 = m2 as i32;
    let first = m1.abs().max(m2);
    // The first degree has one term. `power` counts the half cosines above that degree.
    let (power, negative) = if m1 >= m2 {
        (m2, (m1 - m2) % 2 != 0)
    } else if m1 <= -m2 {
        (-m2, false)
    } else {
        (m1, false)
    };
    let (sine, cosine) = (0.5 * angle).sin_cos();
    let ways: f64 = (1..=first - power)
        .map(|k| f64::from(first + power + k) / f64::from(k))
        .product();
    let start = ways.sqrt() * cosine.powi(first + power) * sine.powi(first - power);
    let mut values = [0.0; ORDERS];
    values[first as usize] = if negative { -start } else { start };
    let root = |l: f64| {
        let [a, b] = [m1, m2].map(|m| l * l - f64::from(m * m));
        (a * b).sqrt()
    };
    for l in first as usize..DEGREE {
        let n = l as f64;
        values[l + 1] = if l == 0 {
            angle.cos()
        } else {
            let middle = n * (n + 1.0) * angle.cos() - f64::from(m1 * m2);
            let before = if l > first as usize {
                values[l - 1]
            } else {
                0.0
            };
            ((2.0 * n + 1.0) * middle * values[l] - (n + 1.0) * root(n) * before)
                / (n * root(n + 1.0))
        };
    }
    values
}

#[cfg(test)]
pub(super) mod test_support {
    use super::*;

    /// A sky of the same radiance everywhere.
    pub(in super::super) fn uniform(radiance: f64) -> Harmonics {
        let mut sky = [[0.0; 2]; TERMS];
        sky[0][0] = radiance * (4.0 * PI).sqrt();
        Harmonics(sky)
    }

    /// Any sky with every term.
    pub(in super::super) fn varied() -> Harmonics {
        let mut sky = [[0.0; 2]; TERMS];
        for l in 0..=DEGREE {
            for m in 0..=l {
                let phase = (7 * l + 3 * m) as f64;
                sky[term(l, m)] = [phase.sin(), if m == 0 { 0.0 } else { phase.cos() }];
            }
        }
        Harmonics(sky)
    }

    /// Value of a sky towards a unit vector.
    pub(in super::super) fn value(sky: &Harmonics, [x, y, z]: [f64; 3]) -> f64 {
        let (polar, turns) = (polar_parts(z), turns(y.atan2(x)));
        let mut sum = 0.0;
        for l in 0..=DEGREE {
            for m in 0..=l {
                let orders = if m == 0 { 1.0 } else { 2.0 };
                sum += orders * polar[term(l, m)] * product(sky.0[term(l, m)], turns[m])[0];
            }
        }
        sum
    }

    pub(in super::super) fn largest_difference(a: &Harmonics, b: &Harmonics) -> f64 {
        let parts = a.0.iter().flatten().zip(b.0.iter().flatten());
        parts.map(|(a, b)| (a - b).abs()).fold(0.0, f64::max)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{largest_difference, value, varied};
    use super::*;
    use std::f64::consts::{FRAC_PI_2, TAU};

    /// Evenly spread unit vectors.
    fn directions(count: usize) -> impl Iterator<Item = [f64; 3]> {
        (0..count).map(move |i| {
            let z = 1.0 - (2 * i + 1) as f64 / count as f64;
            let azimuth = i as f64 * PI * (3.0 - 5.0_f64.sqrt());
            let radius = (1.0 - z * z).sqrt();
            [radius * azimuth.cos(), radius * azimuth.sin(), z]
        })
    }

    #[test]
    fn low_degrees_are_the_known_functions() {
        let z: f64 = 0.3;
        let sine = (1.0 - z * z).sqrt();
        let parts = polar_parts(z);
        for (l, m, expected) in [
            (0, 0, (0.25 / PI).sqrt()),
            (1, 0, (0.75 / PI).sqrt() * z),
            (1, 1, -(0.375 / PI).sqrt() * sine),
            (2, 0, (0.3125 / PI).sqrt() * (3.0 * z * z - 1.0)),
            (2, 1, -(1.875 / PI).sqrt() * sine * z),
            (2, 2, (0.46875 / PI).sqrt() * sine * sine),
        ] {
            assert!((parts[term(l, m)] - expected).abs() < 1e-15, "{l} {m}");
        }
        for (m1, m2, expected) in [
            (0, 0, 0.5),
            (1, 1, 0.75),
            (-1, 1, 0.25),
            (1, 0, -(0.375_f64).sqrt()),
            (0, 1, (0.375_f64).sqrt()),
        ] {
            let actual = wigner(PI / 3.0, m1, m2)[1];
            assert!((actual - expected).abs() < 1e-15, "{m1} {m2}: {actual}");
        }
    }

    #[test]
    fn samples_of_a_sky_give_back_its_terms() {
        // Gauss–Legendre heights and equal azimuths integrate the products exactly.
        let azimuths = 2 * DEGREE + 1;
        let heights = crate::transport::gauss_unit_interval(ORDERS).unwrap();
        let samples = heights.iter().flat_map(|(height, weight)| {
            (0..azimuths).map(move |k| {
                let z = 2.0 * height - 1.0;
                let azimuth = TAU * k as f64 / azimuths as f64;
                let radius = (1.0 - z * z).sqrt();
                let area = 2.0 * weight * TAU / azimuths as f64;
                ([radius * azimuth.cos(), radius * azimuth.sin(), z], area)
            })
        });
        let expected = varied();
        let [actual, twice] = Harmonics::of(samples.map(|(direction, area)| {
            let value = area * value(&expected, direction);
            (direction, [value, 2.0 * value])
        }));
        assert!(largest_difference(&actual, &expected) < 1e-12);
        assert!((twice.0[term(3, 2)][1] / actual.0[term(3, 2)][1] - 2.0).abs() < 1e-12);
        let [nothing] = Harmonics::of([]);
        assert_eq!(nothing, Harmonics([[0.0; 2]; TERMS]));
    }

    #[test]
    fn a_turned_sky_has_the_same_value_in_every_direction() {
        let sky = varied();
        for (azimuth, polar) in [
            (0.7, 0.4),
            (-2.0, FRAC_PI_2),
            (3.0, 2.5),
            (1.0, 0.0),
            (0.0, PI),
        ] {
            let turned = Tilt::new(polar).apply(&sky.clone().with_azimuths_from(azimuth));
            for [x, y, z] in directions(50) {
                // The new axes: away from the old pole, across, and the new pole.
                let (sine, cosine) = f64::sin_cos(polar);
                let x_old = cosine * x + sine * z;
                let z_old = -sine * x + cosine * z;
                let (sine, cosine) = f64::sin_cos(azimuth);
                let old = [cosine * x_old - sine * y, sine * x_old + cosine * y, z_old];
                let error = value(&turned, [x, y, z]) - value(&sky, old);
                assert!(error.abs() < 1e-11, "{azimuth} {polar}: {error}");
            }
        }
    }
}
