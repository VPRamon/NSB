// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Focal-plane geometry of a camera.

use crate::{invalid, Result};
use nsb::units::{angular::Degrees, length::Meters};

/// Outline of a pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PixelShape {
    /// Square; the width is its side.
    Square,
    /// Regular hexagon; the width is the distance between opposite sides, which
    /// are the left and right ones.
    Hexagon,
}

impl PixelShape {
    /// Corners of a pixel of unit width centred on the origin.
    fn corners(self) -> Vec<[f64; 2]> {
        let (count, radius, first) = match self {
            Self::Square => (4, 0.5_f64.sqrt(), 45.0_f64),
            Self::Hexagon => (6, 1.0 / 3.0_f64.sqrt(), 30.0),
        };
        (0..count)
            .map(|i| {
                let angle = (first + 360.0 * f64::from(i) / f64::from(count)).to_radians();
                [radius * angle.cos(), radius * angle.sin()]
            })
            .collect()
    }
}

/// One pixel of the focal plane.
///
/// Positions describe where the pixel looks, not where it sits behind the
/// mirror: `x` grows towards larger azimuth and `y` towards the zenith. Data
/// given in physical focal-plane coordinates may need a sign change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pixel {
    x: f64,
    y: f64,
    width: f64,
    shape: PixelShape,
}

impl Pixel {
    /// Create a pixel from its centre, width and shape.
    ///
    /// # Errors
    /// Fails when the position is not finite or the width is not positive.
    pub fn new(x: Meters, y: Meters, width: Meters, shape: PixelShape) -> Result<Self> {
        let [x, y, width] = [x, y, width].map(|v| v.value());
        if !x.is_finite() || !y.is_finite() || !width.is_finite() || width <= 0.0 {
            return invalid("pixels need a finite position and a positive width");
        }
        Ok(Self { x, y, width, shape })
    }

    /// Centre of the pixel on the focal plane.
    pub fn position(&self) -> [Meters; 2] {
        [self.x, self.y].map(Meters::new)
    }

    /// Side of a square, or distance between opposite sides of a hexagon.
    pub fn width(&self) -> Meters {
        Meters::new(self.width)
    }

    /// Outline of the pixel.
    pub fn shape(&self) -> PixelShape {
        self.shape
    }
}

/// Pixels behind a focusing telescope.
#[derive(Debug, Clone, PartialEq)]
pub struct Camera {
    focal_length: f64,
    pixels: Vec<Pixel>,
    rotation: f64,
}

impl Camera {
    /// Create a camera from its pixels.
    ///
    /// # Errors
    /// Fails without pixels or when the focal length is not positive.
    pub fn new(focal_length: Meters, pixels: Vec<Pixel>) -> Result<Self> {
        let focal_length = focal_length.value();
        if !focal_length.is_finite() || focal_length <= 0.0 {
            return invalid("the focal length must be positive");
        }
        if pixels.is_empty() {
            return invalid("a camera needs at least one pixel");
        }
        Ok(Self {
            focal_length,
            pixels,
            rotation: 0.0,
        })
    }

    /// Synthetic camera of `side` × `side` touching square pixels.
    ///
    /// Pixels go row by row, from the lowest left one.
    ///
    /// # Errors
    /// As [`Self::new`] and [`Pixel::new`].
    pub fn square(focal_length: Meters, side: usize, width: Meters) -> Result<Self> {
        let offset = |i: usize| width * (i as f64 - (side as f64 - 1.0) / 2.0);
        let pixels = (0..side)
            .flat_map(|row| (0..side).map(move |column| (column, row)))
            .map(|(column, row)| Pixel::new(offset(column), offset(row), width, PixelShape::Square))
            .collect::<Result<_>>()?;
        Self::new(focal_length, pixels)
    }

    /// Synthetic camera of touching hexagonal cells: one central pixel and
    /// `rings` rings around it, `1 + 3·rings·(rings + 1)` pixels in total.
    ///
    /// # Errors
    /// As [`Self::new`] and [`Pixel::new`].
    pub fn hexagonal(focal_length: Meters, rings: u16, width: Meters) -> Result<Self> {
        let rings = i32::from(rings);
        let row_height = 0.75_f64.sqrt();
        // Axial coordinates; the third one is `-q - r`.
        let mut cells: Vec<(i32, i32)> = (-rings..=rings)
            .flat_map(|r| (-rings..=rings).map(move |q| (q, r)))
            .filter(|(q, r)| (q + r).abs() <= rings)
            .collect();
        cells.sort_by_key(|(q, r)| q.abs().max(r.abs()).max((q + r).abs()));
        let pixels = cells
            .into_iter()
            .map(|(q, r)| {
                let x = width * (f64::from(q) + f64::from(r) / 2.0);
                let y = width * (f64::from(r) * row_height);
                Pixel::new(x, y, width, PixelShape::Hexagon)
            })
            .collect::<Result<_>>()?;
        Self::new(focal_length, pixels)
    }

    /// Rotate the camera about its axis, from `x` (azimuth) towards `y` (zenith).
    ///
    /// # Errors
    /// Fails when the angle is not finite.
    pub fn with_rotation(mut self, angle: Degrees) -> Result<Self> {
        if !angle.is_finite() {
            return invalid("the camera rotation must be finite");
        }
        self.rotation = angle.value();
        Ok(self)
    }

    /// Focal length.
    pub fn focal_length(&self) -> Meters {
        Meters::new(self.focal_length)
    }

    /// Pixels before rotation.
    pub fn pixels(&self) -> &[Pixel] {
        &self.pixels
    }

    /// Rotation set with [`Self::with_rotation`].
    pub fn rotation(&self) -> Degrees {
        Degrees::new(self.rotation)
    }

    /// Corners of a pixel in tangent-plane coordinates, after rotation.
    ///
    /// Tangent-plane coordinates are focal-plane positions divided by the focal
    /// length: the tangents of the angles from the telescope axis.
    pub fn outline(&self, pixel: &Pixel) -> Vec<[f64; 2]> {
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        pixel
            .shape
            .corners()
            .into_iter()
            .map(|[cx, cy]| {
                let x = (pixel.x + pixel.width * cx) / self.focal_length;
                let y = (pixel.y + pixel.width * cy) / self.focal_length;
                [x * cos - y * sin, x * sin + y * cos]
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn positions(camera: &Camera) -> Vec<[f64; 2]> {
        let of = |pixel: &Pixel| pixel.position().map(|v| v.value());
        camera.pixels().iter().map(of).collect()
    }

    fn closest(points: &[[f64; 2]]) -> f64 {
        let mut least = f64::INFINITY;
        for (i, a) in points.iter().enumerate() {
            for b in &points[..i] {
                least = least.min((a[0] - b[0]).hypot(a[1] - b[1]));
            }
        }
        least
    }

    #[test]
    fn synthetic_cameras_are_centred_and_touching() {
        let width = Meters::new(0.05);
        let square = Camera::square(Meters::new(28.0), 4, width).unwrap();
        let hexagonal = Camera::hexagonal(Meters::new(28.0), 3, width).unwrap();
        assert_eq!(square.pixels().len(), 16);
        assert_eq!(hexagonal.pixels().len(), 37);
        assert_eq!(positions(&hexagonal)[0], [0.0, 0.0]);
        for camera in [square, hexagonal] {
            let points = positions(&camera);
            for axis in 0..2 {
                assert!(points.iter().map(|p| p[axis]).sum::<f64>().abs() < 1e-12);
            }
            assert!((closest(&points) - 0.05).abs() < 1e-12);
        }
    }

    #[test]
    fn neighbouring_hexagons_share_an_edge() {
        let camera = Camera::hexagonal(Meters::new(1.0), 1, Meters::new(1.0)).unwrap();
        let corners = |i: usize| camera.outline(&camera.pixels()[i]);
        for neighbour in 1..7 {
            let shared = corners(0)
                .iter()
                .filter(|a| {
                    let touches = |b: &[f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-12;
                    corners(neighbour).iter().any(touches)
                })
                .count();
            assert_eq!(shared, 2);
        }
    }
}
