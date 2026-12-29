// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use nsb::transport::{AirmassModel, DirectPathGeometry, DirectTransmission, ExtinctionIngredients};
use nsb::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian;
use nsb::units::unit;
use serde_json::{json, Value};
use siderust::qtty::{Degrees, Nanometers};

fn check(family: &str, input: Value, actual: f64, reference: f64, atol: f64, units: &str) {
    assert!(
        actual.is_finite() && (actual - reference).abs() <= atol,
        "{family} {input}: {actual} vs {reference} {units}; absolute tolerance {atol}"
    );
}

#[test]
fn radiance_unit_conversion() {
    // 1 ph cm^-2 ns^-1 sr^-1 = 10^4 * 10^9 ph m^-2 s^-1 sr^-1.
    let si = PhotonsPerSquareCentimeterNanosecondSteradian::new(1.0)
        .to::<unit::PhotonPerSquareMeterSecondSteradian>()
        .value();
    check(
        "radiance_units",
        json!({"input":1.0,"input_units":"ph cm^-2 ns^-1 sr^-1"}),
        si,
        1e13,
        0.01,
        "ph m^-2 s^-1 sr^-1",
    );
}

#[test]
fn beer_lambert_composition() {
    let atmosphere = nsb::site::AtmosphericConditions::paranal_average();
    let direct = DirectTransmission::new(
        ExtinctionIngredients::RAYLEIGH_MIE,
        AirmassModel::PlaneParallel,
    );
    for wavelength in [360.0, 500.0, 650.0] {
        let wavelength = Nanometers::new(wavelength);
        // Tau is deliberately treated as the input to the algebraic contract.
        // This is not an independent oracle for the empirical optical depths.
        let tau = direct
            .optical_depth(wavelength, atmosphere)
            .unwrap()
            .total
            .value();
        for zenith in [0.0_f64, 30.0, 60.0, 80.0] {
            let reference = (-tau / zenith.to_radians().cos()).exp();
            let actual = direct
                .transmission(
                    wavelength,
                    DirectPathGeometry::new(Degrees::new(zenith)).unwrap(),
                    atmosphere,
                )
                .unwrap()
                .value();
            check(
                "beer_lambert_composition",
                json!({"wavelength_nm":wavelength.value(),"zenith_deg":zenith,"vertical_tau":tau}),
                actual,
                reference,
                2e-14,
                "dimensionless transmission",
            );
        }
    }
}
