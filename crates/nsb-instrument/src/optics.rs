// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Angular response of the telescope.

use crate::{camera::Camera, camera::Pixel, invalid, Result};
use nsb::units::{area::SquareMeters, solid_angle::Steradians};

/// Light that a pixel gathers from one small patch of sky.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    /// Direction of the patch in tangent-plane coordinates: `x` towards larger
    /// azimuth and `y` towards the zenith, both as tangents of the angle from
    /// the telescope axis.
    pub direction: [f64; 2],
    /// Effective area of the pixel towards the patch, without the losses that
    /// the bandpass already includes.
    pub area: SquareMeters,
    /// Solid angle of the patch.
    pub solid_angle: Steradians,
}

/// Where each pixel looks and how much area it sees with.
///
/// The response of a pixel is a sum over patches of sky. A ray-traced
/// point-spread function or vignetting map fits here as a longer list of rays,
/// without changes in the rest of the crate.
pub trait Optics {
    /// Rays of one pixel of the camera, with its rotation applied.
    ///
    /// # Errors
    /// Implementations may fail for pixels they do not cover.
    fn rays(&self, camera: &Camera, pixel: &Pixel) -> Result<Vec<Ray>>;
}

/// Perfect telescope: sharp images and the same area for the whole field.
///
/// The sky patch of a pixel is the exact projection of its outline. There is no
/// vignetting, shadowing or point-spread function.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IdealOptics {
    area: SquareMeters,
}

impl IdealOptics {
    /// Create the optics from the effective mirror area.
    ///
    /// # Errors
    /// Fails when the area is negative or not finite.
    pub fn new(area: SquareMeters) -> Result<Self> {
        if !area.is_finite() || area.value() < 0.0 {
            return invalid("the effective area must be finite and not negative");
        }
        Ok(Self { area })
    }
}

impl Optics for IdealOptics {
    fn rays(&self, camera: &Camera, pixel: &Pixel) -> Result<Vec<Ray>> {
        let corners = camera.outline(pixel);
        let count = corners.len() as f64;
        let centre = [0, 1].map(|axis| corners.iter().map(|c| c[axis]).sum::<f64>() / count);
        let mut rays = Vec::with_capacity(3 * corners.len());
        for (i, &a) in corners.iter().enumerate() {
            let triangle = [centre, a, corners[(i + 1) % corners.len()]];
            let [u, v] = [1, 2].map(|k| [0, 1].map(|axis| triangle[k][axis] - centre[axis]));
            let area = (u[0] * v[1] - u[1] * v[0]).abs() / 2.0;
            // Three equal weights, exact for quadratic functions.
            for near in 0..3 {
                let weight = |k: usize| if k == near { 2.0 / 3.0 } else { 1.0 / 6.0 };
                let direction =
                    [0, 1].map(|axis| (0..3).map(|k| weight(k) * triangle[k][axis]).sum::<f64>());
                // Solid angle of a tangent-plane element seen from the pole.
                let squared = 1.0 + direction[0].powi(2) + direction[1].powi(2);
                rays.push(Ray {
                    direction,
                    area: self.area,
                    solid_angle: Steradians::new(area / 3.0 / squared.powf(1.5)),
                });
            }
        }
        Ok(rays)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PixelShape;
    use nsb::units::{angular::Degrees, length::Meters};

    fn solid_angle(camera: &Camera, pixel: &Pixel) -> f64 {
        let optics = IdealOptics::new(SquareMeters::new(1.0)).unwrap();
        let rays = optics.rays(camera, pixel).unwrap();
        rays.iter().map(|ray| ray.solid_angle.value()).sum()
    }

    fn metres(value: f64) -> Meters {
        Meters::new(value)
    }

    #[test]
    fn a_square_pixel_subtends_the_exact_rectangle() {
        // Rectangular pyramid of half-width t = w / 2f: 4 asin(t² / (1 + t²)).
        for (width, tolerance) in [(0.05, 1e-10), (1.0, 1e-5)] {
            let camera = Camera::square(metres(10.0), 1, metres(width)).unwrap();
            let t2 = (width / 20.0_f64).powi(2);
            let exact = 4.0 * (t2 / (1.0 + t2)).asin();
            let actual = solid_angle(&camera, &camera.pixels()[0]);
            assert!(
                (actual / exact - 1.0).abs() < tolerance,
                "{width}: {actual} {exact}"
            );
        }
    }

    #[test]
    fn a_hexagonal_pixel_has_the_area_of_its_width() {
        let camera = Camera::hexagonal(metres(28.0), 0, metres(0.05)).unwrap();
        let expected = 0.75_f64.sqrt() * (0.05_f64 / 28.0).powi(2);
        let actual = solid_angle(&camera, &camera.pixels()[0]);
        assert!((actual / expected - 1.0).abs() < 1e-5);
    }

    #[test]
    fn touching_pixels_cover_the_field_once() {
        let whole = Camera::square(metres(10.0), 1, metres(1.0)).unwrap();
        let split = Camera::square(metres(10.0), 8, metres(0.125)).unwrap();
        let sum: f64 = split.pixels().iter().map(|p| solid_angle(&split, p)).sum();
        assert!((sum / solid_angle(&whole, &whole.pixels()[0]) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn rotation_turns_the_field_without_changing_it() {
        let pixel = Pixel::new(metres(1.0), metres(0.0), metres(0.05), PixelShape::Square).unwrap();
        let camera = Camera::new(metres(20.0), vec![pixel]).unwrap();
        let turned = camera.clone().with_rotation(Degrees::new(90.0)).unwrap();
        let centre = |camera: &Camera| {
            let corners = camera.outline(&pixel);
            [0, 1].map(|axis| corners.iter().map(|c| c[axis]).sum::<f64>() / 4.0)
        };
        let [x, y] = centre(&turned);
        assert!(x.abs() < 1e-15 && (y - 0.05).abs() < 1e-15);
        assert!((centre(&camera)[0] - 0.05).abs() < 1e-15);
        let ratio = solid_angle(&turned, &pixel) / solid_angle(&camera, &pixel);
        assert!((ratio - 1.0).abs() < 1e-12);
    }

    #[test]
    fn unusable_values_are_rejected() {
        assert!(IdealOptics::new(SquareMeters::new(-1.0)).is_err());
        assert!(IdealOptics::new(SquareMeters::new(f64::NAN)).is_err());
        assert!(Pixel::new(metres(0.0), metres(0.0), metres(0.0), PixelShape::Square).is_err());
        assert!(Pixel::new(
            metres(f64::NAN),
            metres(0.0),
            metres(1.0),
            PixelShape::Square
        )
        .is_err());
        assert!(Camera::new(metres(1.0), vec![]).is_err());
        assert!(Camera::square(metres(0.0), 1, metres(1.0)).is_err());
        let camera = Camera::square(metres(1.0), 1, metres(1.0)).unwrap();
        assert!(camera.with_rotation(Degrees::new(f64::NAN)).is_err());
    }
}
