# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
"""The atmosphere of a site, from numbers or from the file that the CLI uses."""
import nsb
import pytest

FILE = """
schema_version = 1
name = "coast-clear"
provenance = "Barometer and sun photometer."
surface_pressure_hpa = 1009.5

[aerosol]
optical_depth = 0.12
wavelength_nm = 500.0
angstrom_exponent = 1.3
"""
VALUES = dict(
    provenance="Barometer and sun photometer.",
    surface_pressure_hpa=1009.5,
    aerosol_optical_depth=0.12,
    aerosol_wavelength_nm=500.0,
    angstrom_exponent=1.3,
)


def test_file_and_numbers_give_the_same_profile(observer, direction, point_time):
    profile = nsb.SiteProfile.from_toml(FILE)
    assert profile == nsb.SiteProfile("coast-clear", **VALUES)
    assert profile != nsb.SiteProfile("coast-clear", **{**VALUES, "angstrom_exponent": 1.2})
    assert profile.as_str() == "coast-clear"
    assert repr(profile) == "SiteProfile('coast-clear')"
    assert profile.provenance.startswith("Barometer and sun photometer. [")
    assert "1009.5 hPa" in profile.provenance

    generic = nsb.NsbModelConfig.generic_clear_sky()
    config = generic.with_site_profile(profile)
    assert generic.site_profile == nsb.SiteProfile.GENERIC_CLEAR_SKY
    assert config.site_profile == profile
    query = nsb.PointQuery(
        observer, point_time, direction, components=nsb.ComponentMask.AIRGLOW
    )
    component = nsb.NsbEvaluator(config).evaluate(query).components[0]
    assert "coast-clear" in component.metadata.provenance
    default = nsb.NsbEvaluator(generic).evaluate(query)
    assert component.integrated_photons_cm2_ns_sr != default.integrated_photons_cm2_ns_sr


AEROSOL = ("aerosol_optical_depth", "aerosol_wavelength_nm", "angstrom_exponent")


def test_pressure_and_aerosol_are_optional():
    values = {**VALUES, "surface_pressure_hpa": None}
    assert "height of the observer" in nsb.SiteProfile("coast-clear", **values).provenance

    values = {name: value for name, value in VALUES.items() if name not in AEROSOL}
    profile = nsb.SiteProfile("coast-clear", **values)
    assert "1009.5 hPa; clean continental aerosol" in profile.provenance
    assert profile == nsb.SiteProfile.from_toml(FILE.split("[aerosol]")[0])


@pytest.mark.parametrize("name", AEROSOL)
def test_an_aerosol_needs_its_three_values(name):
    with pytest.raises(TypeError, match="an aerosol takes"):
        nsb.SiteProfile("coast-clear", **{**VALUES, name: None})


@pytest.mark.parametrize(
    "change",
    [
        {"surface_pressure_hpa": 100950.0},
        {"aerosol_optical_depth": -0.1},
        {"aerosol_wavelength_nm": 0.5},
        {"angstrom_exponent": -1.3},
        {"angstrom_exponent": float("nan")},
        {"provenance": " "},
    ],
)
def test_values_that_no_site_has_are_errors(change):
    with pytest.raises(nsb.OutOfRangeError):
        nsb.SiteProfile("coast-clear", **{**VALUES, **change})


@pytest.mark.parametrize("text", ["", FILE + "albedo = 0.2\n", FILE.replace("= 1\n", "= 2\n")])
def test_files_that_are_not_understood_are_errors(text):
    with pytest.raises(nsb.DataParseError):
        nsb.SiteProfile.from_toml(text)


def test_presets():
    assert nsb.SiteProfile.CTA_NORTH.as_str() == "ctao-north-planning"
    assert nsb.SiteProfile.CTA_SOUTH.as_str() == "ctao-south-planning"
    assert nsb.SiteProfile.CTA_NORTH != nsb.SiteProfile.CTA_SOUTH
    assert nsb.SiteProfile.MAGIC.as_str() == "magic-planning"
    assert nsb.SiteProfile.HESS.as_str() == "hess-planning"
