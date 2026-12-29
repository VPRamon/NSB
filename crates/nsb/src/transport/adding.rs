// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Light that flat layers of air scatter more than once, and that the ground reflects.
//!
//! A very thin layer scatters light only once. When the scattering of two layers is known,
//! that of both together follows from the light that bounces between them, which is the
//! solution of a small linear system. Equal layers are doubled until they have the depth of
//! a layer of air, and the layers of air are put on top of each other. This is the method of
//! adding and doubling: Hansen & Travis (1974), Space Sci. Rev. 16, 527, and de Haan,
//! Bosma & Hovenier (1987), A&A 183, 371.
//!
//! The source is far away, and its irradiance across the beam is one. Radiances are then in
//! sr⁻¹. Their dependence on the azimuth `φ` from the side of the source is
//! `L₀ + 2 Σₘ Lₘ cos(m φ)`. Light has no polarisation here.

use super::gauss_unit_interval;
use super::slant::mean_attenuation;
use crate::error::Result;
use std::array::from_fn;
use std::f64::consts::{PI, TAU};

/// Zenith angles from which the light can come and at which it is observed.
pub(crate) const ANGLES: usize = 12;
/// Legendre terms of a phase function. Light that is scattered again forgets the rest.
pub(crate) const TERMS: usize = 13;
/// Harmonics in azimuth, with the mean.
pub(crate) const MODES: usize = 6;

/// Gauss–Legendre nodes for the light that goes down, and up, between two scatterings.
const STREAMS: usize = 6;
/// Optical depth of a layer that scatters light only once.
const THIN: f64 = 1.0 / 16384.0;

/// The nodes come first, and then the angles of the caller.
const DIRECTIONS: usize = STREAMS + ANGLES;
/// Light toward each direction (first index) from each direction.
type Matrix = [[f64; DIRECTIONS]; DIRECTIONS];
/// The rows of a matrix with the light toward the nodes.
type Nodes = [[f64; DIRECTIONS]; STREAMS];

/// A zenith angle, and the air along it relative to the vertical.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Slant {
    pub(crate) cosine: f64,
    pub(crate) airmass: f64,
}

impl Slant {
    pub(crate) fn sine(self) -> f64 {
        (1.0 - self.cosine * self.cosine).max(0.0).sqrt()
    }
}

/// Air of one composition.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Layer {
    /// Vertical optical depth.
    pub(crate) depth: f64,
    /// The part of the depth that scatters, times each Legendre coefficient of its phase
    /// function: the mean of the phase function times `Pₗ` over the sphere.
    pub(crate) scattering: [f64; TERMS],
}

/// Light at the ground after two scatterings or more, or after a reflection by the ground.
///
/// The indices are the harmonic, the line of sight and the source. The layers go from the
/// top down. The ground reflects a share `albedo` of the light, the same in every direction.
/// Light that was scattered once is not here: it needs the complete phase function.
pub(crate) fn repeated_scattering(
    slants: [Slant; ANGLES],
    layers: &[Layer],
    albedo: f64,
) -> Result<[[[f64; ANGLES]; ANGLES]; MODES]> {
    let directions = Directions::new(slants)?;
    let mut piles = [Pile::NOTHING; MODES];
    // The light among all that was scattered once, with the same phase function.
    let mut once = [[[0.0; DIRECTIONS]; DIRECTIONS]; MODES];
    for layer in layers.iter().filter(|layer| layer.depth > 0.0) {
        let doublings = (layer.depth / THIN).log2().ceil().max(0.0) as i32;
        let thin = Paths::new(&directions, layer.depth * 0.5_f64.powi(doublings));
        let whole = Paths::new(&directions, layer.depth);
        for (m, (pile, once)) in piles.iter_mut().zip(&mut once).enumerate() {
            let kernel = directions.kernel(m, layer);
            let mut slab = thin.scatter(&kernel);
            for _ in 0..doublings {
                slab = slab.on(&slab, &directions);
            }
            let here = whole.scatter(&kernel);
            *once = matrix(|i, j| once[i][j] * here.direct[i] + here.down[i][j] * pile.direct[j]);
            *pile = pile.on(&slab, &directions);
        }
    }
    let reflected = piles[0].reflected(&directions, albedo);
    Ok(from_fn(|m| {
        from_fn(|view| {
            from_fn(|source| {
                let [i, j] = [view, source].map(|angle| STREAMS + angle);
                let ground = if m == 0 { reflected[i][j] } else { 0.0 };
                piles[m].down[i][j] - once[m][i][j] + ground
            })
        })
    }))
}

fn matrix(value: impl Fn(usize, usize) -> f64) -> Matrix {
    from_fn(|i| from_fn(|j| value(i, j)))
}

struct Directions {
    cosine: [f64; DIRECTIONS],
    airmass: [f64; DIRECTIONS],
    /// Solid angle of the nodes.
    solid_angle: [f64; STREAMS],
}

impl Directions {
    fn new(slants: [Slant; ANGLES]) -> Result<Self> {
        let nodes = gauss_unit_interval(STREAMS)?;
        let slant = |i: usize| match i.checked_sub(STREAMS) {
            Some(angle) => slants[angle],
            None => Slant {
                cosine: nodes[i].0,
                airmass: nodes[i].0.recip(),
            },
        };
        Ok(Self {
            cosine: from_fn(|i| slant(i).cosine),
            airmass: from_fn(|i| slant(i).airmass),
            solid_angle: from_fn(|q| TAU * nodes[q].1),
        })
    }

    /// Light that a layer scatters onwards and back per unit of optical depth, in the
    /// harmonic `m`.
    fn kernel(&self, m: usize, layer: &Layer) -> [Matrix; 2] {
        let mut kernel = [[[0.0; DIRECTIONS]; DIRECTIONS]; 2];
        for (l, function) in self.legendre(m).iter().enumerate().skip(m) {
            let onwards = (2 * l + 1) as f64 * layer.scattering[l] / (4.0 * PI * layer.depth);
            let back = if (l + m) % 2 == 0 { onwards } else { -onwards };
            for (part, strength) in kernel.iter_mut().zip([onwards, back]) {
                for (row, toward) in part.iter_mut().zip(function) {
                    for (value, from) in row.iter_mut().zip(function) {
                        *value += strength * toward * from;
                    }
                }
            }
        }
        kernel
    }

    /// Legendre functions `√((l−m)!/(l+m)!) Pₗᵐ` of every direction, by their degree.
    fn legendre(&self, m: usize) -> [[f64; DIRECTIONS]; TERMS] {
        let mut functions = [[0.0; DIRECTIONS]; TERMS];
        for (i, cosine) in self.cosine.iter().enumerate() {
            let sine = (1.0 - cosine * cosine).max(0.0).sqrt();
            let step = |k: usize| sine * ((2 * k - 1) as f64 / (2 * k) as f64).sqrt();
            let (mut before, mut now) = (0.0, (1..=m).map(step).product::<f64>());
            for (l, function) in functions.iter_mut().enumerate().skip(m) {
                function[i] = now;
                let root = |l: usize| ((l * l - m * m) as f64).sqrt();
                let next = ((2 * l + 1) as f64 * cosine * now - root(l) * before) / root(l + 1);
                (before, now) = (now, next);
            }
        }
        functions
    }
}

/// How much light a layer of some depth scatters once between each pair of directions,
/// relative to its kernel.
struct Paths {
    down: Matrix,
    back: Matrix,
    direct: [f64; DIRECTIONS],
}

impl Paths {
    fn new(directions: &Directions, depth: f64) -> Self {
        let airmass = directions.airmass;
        let along = airmass.map(|airmass| depth * airmass);
        Self {
            down: matrix(|i, j| {
                let [near, far] = [along[i].min(along[j]), along[i].max(along[j])];
                along[i] * (-near).exp() * mean_attenuation(far - near)
            }),
            back: matrix(|i, j| along[i] * mean_attenuation(along[i] + along[j])),
            direct: along.map(|along| (-along).exp()),
        }
    }

    fn scatter(&self, [onwards, back]: &[Matrix; 2]) -> Pile {
        Pile {
            down: matrix(|i, j| self.down[i][j] * onwards[i][j]),
            back: matrix(|i, j| self.back[i][j] * back[i][j]),
            direct: self.direct,
        }
    }
}

/// What some layers do with the light of one harmonic.
#[derive(Clone, Copy)]
struct Pile {
    /// Scattered light that leaves them below when the source is above.
    down: Matrix,
    /// Light that leaves them below when the source is below.
    back: Matrix,
    /// Share of the direct light that crosses them.
    direct: [f64; DIRECTIONS],
}

impl Pile {
    const NOTHING: Self = Self {
        down: [[0.0; DIRECTIONS]; DIRECTIONS],
        back: [[0.0; DIRECTIONS]; DIRECTIONS],
        direct: [1.0; DIRECTIONS],
    };

    /// These layers on top of a homogeneous one, which reflects the same on both sides.
    fn on(&self, below: &Self, directions: &Directions) -> Self {
        let scattered = |matrix: &Matrix, i: usize, light: &Nodes, sum: [f64; DIRECTIONS]| {
            let share: [f64; STREAMS] = from_fn(|q| matrix[i][q] * directions.solid_angle[q]);
            from_fn(|j| (0..STREAMS).fold(sum[j], |sum, q| sum + share[q] * light[q][j]))
        };
        // The light that leaves below is what crosses the place between both layers downwards,
        // directly or not, and what leaves without crossing it. `down` and `up` cross that
        // place before any light bounces between the layers.
        let leaving = |down: Matrix, up: Matrix, without_crossing: Matrix| -> Matrix {
            let up: Nodes = from_fn(|q| up[q]);
            let first = from_fn(|q| scattered(&self.back, q, &up, down[q]));
            let bounced = solve(self.bounce(below, directions), first);
            let up = from_fn(|q| scattered(&below.back, q, &bounced, up[q]));
            from_fn(|i| {
                let down = scattered(&self.back, i, &up, down[i]);
                let sum = from_fn(|j| without_crossing[i][j] + below.direct[i] * down[j]);
                scattered(&below.down, i, &bounced, sum)
            })
        };
        Self {
            down: leaving(
                self.down,
                matrix(|i, j| below.back[i][j] * self.direct[j]),
                matrix(|i, j| below.down[i][j] * self.direct[j]),
            ),
            back: leaving(
                matrix(|i, j| self.back[i][j] * below.direct[j]),
                below.down,
                below.back,
            ),
            direct: from_fn(|i| self.direct[i] * below.direct[i]),
        }
    }

    /// One minus the share of the light at the nodes that comes back from below and above.
    fn bounce(&self, below: &Self, directions: &Directions) -> [[f64; STREAMS]; STREAMS] {
        let share = |matrix: &Matrix, i: usize, q: usize| matrix[i][q] * directions.solid_angle[q];
        from_fn(|i| {
            from_fn(|j| {
                let returned = |q| share(&self.back, i, q) * share(&below.back, q, j);
                f64::from(u8::from(i == j)) - (0..STREAMS).map(returned).sum::<f64>()
            })
        })
    }

    /// Light that comes back to the ground after the ground reflected it.
    fn reflected(&self, directions: &Directions, albedo: f64) -> Matrix {
        let (cosine, solid_angle) = (directions.cosine, directions.solid_angle);
        let irradiance = |light: &dyn Fn(usize) -> f64| -> f64 {
            (0..STREAMS)
                .map(|q| cosine[q] * solid_angle[q] * light(q))
                .sum()
        };
        // For a ground whose radiance is one.
        let back: [f64; DIRECTIONS] =
            from_fn(|i| (0..STREAMS).map(|q| self.back[i][q] * solid_angle[q]).sum());
        let returned = irradiance(&|q| back[q]) / PI;
        let ground: [f64; DIRECTIONS] = from_fn(|j| {
            let arriving = cosine[j] * self.direct[j] + irradiance(&|q| self.down[q][j]);
            albedo / PI * arriving / (1.0 - albedo * returned)
        });
        matrix(|i, j| back[i] * ground[j])
    }
}

/// Solves `a x = b`. Light that bounces gets weaker each time, so the diagonal of `a` is the
/// largest and the order of the rows does not matter.
fn solve(mut a: [[f64; STREAMS]; STREAMS], mut b: Nodes) -> Nodes {
    for pivot in 0..STREAMS {
        let (equation, light) = (a[pivot], b[pivot]);
        for row in (0..STREAMS).filter(|&row| row != pivot) {
            let factor = a[row][pivot] / equation[pivot];
            for (a, pivot) in a[row].iter_mut().zip(equation) {
                *a -= factor * pivot;
            }
            for (b, pivot) in b[row].iter_mut().zip(light) {
                *b -= factor * pivot;
            }
        }
    }
    from_fn(|row| b[row].map(|b| b / a[row][row]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GREATEST_ZENITH: f64 = 1.4;

    fn cosine(angle: usize) -> f64 {
        (GREATEST_ZENITH * angle as f64 / (ANGLES - 1) as f64).cos()
    }

    fn slants() -> [Slant; ANGLES] {
        from_fn(|angle| Slant {
            cosine: cosine(angle),
            airmass: cosine(angle).recip(),
        })
    }

    /// Particles that scatter forwards and absorb a little.
    fn haze(depth: f64) -> Layer {
        Layer {
            depth,
            scattering: from_fn(|l| 0.95 * depth * 0.6_f64.powi(l as i32)),
        }
    }

    /// Largest difference relative to the mean light from each source.
    fn difference(
        one: &[[[f64; ANGLES]; ANGLES]; MODES],
        other: &[[[f64; ANGLES]; ANGLES]; MODES],
    ) -> f64 {
        let mut largest = 0.0_f64;
        for source in 0..ANGLES {
            let mean = (0..ANGLES).map(|view| other[0][view][source]).sum::<f64>() / ANGLES as f64;
            for (one, other) in one.iter().zip(other) {
                for (one, other) in one.iter().zip(other) {
                    largest = largest.max((one[source] - other[source]).abs() / mean);
                }
            }
        }
        largest
    }

    #[test]
    fn layers_of_the_same_air_are_one_layer() {
        let whole = repeated_scattering(slants(), &[haze(0.8)], 0.4).unwrap();
        let parts = [haze(0.1), haze(0.0), haze(0.45), haze(0.25)];
        let parts = repeated_scattering(slants(), &parts, 0.4).unwrap();
        // The thin layers from which each one starts have other depths.
        let difference = difference(&parts, &whole);
        assert!(difference < 1.0e-3, "{difference:e}");
    }

    /// Reciprocity: the same air is seen from above and from below.
    #[test]
    fn a_source_and_a_line_of_sight_can_change_places_in_uniform_air() {
        let light = repeated_scattering(slants(), &[haze(0.5)], 0.0).unwrap();
        for (m, light) in light.iter().enumerate() {
            for (view, source) in (0..ANGLES).flat_map(|i| (0..i).map(move |j| (i, j))) {
                let there = light[view][source] * cosine(view);
                let back = light[source][view] * cosine(source);
                assert!(
                    (there - back).abs() < 1.0e-14,
                    "{m} {view} {source}: {there} {back}"
                );
            }
        }
    }

    #[test]
    fn thin_air_scatters_light_again_in_proportion_to_its_square() {
        let light = |depth| repeated_scattering(slants(), &[haze(depth)], 0.0).unwrap()[0][3][5];
        assert_eq!(light(0.0), 0.0);
        let ratio = light(2.0e-3) / light(1.0e-3);
        assert!((ratio - 4.0).abs() < 0.2, "{ratio}");
    }

    /// Without air, each point of the ground sends back light, and none of it returns.
    #[test]
    fn the_ground_needs_air_above_it() {
        let ground = repeated_scattering(slants(), &[haze(1.0e-9)], 1.0).unwrap();
        assert!(ground[0].as_flattened().iter().all(|&light| light < 1.0e-8));
        let black = repeated_scattering(slants(), &[haze(0.3)], 0.0).unwrap();
        let bright = repeated_scattering(slants(), &[haze(0.3)], 0.5).unwrap();
        for (black, bright) in black[0].iter().zip(&bright[0]) {
            assert!(black
                .iter()
                .zip(bright)
                .all(|(black, bright)| black < bright));
        }
        assert_eq!(black[1..], bright[1..]);
    }
}
