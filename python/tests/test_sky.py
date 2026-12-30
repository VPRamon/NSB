# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
"""Many directions of one sky, alone and in NumPy arrays."""

from datetime import datetime, timezone

import nsb
import numpy as np
import pytest
from siderust.direction import ICRS, Horizontal

MOONLIT = datetime(2023, 9, 29, 4, tzinfo=timezone.utc)
MASK = nsb.ComponentMask
SOLAR = nsb.NsbModelConfig.generic_clear_sky().with_starlight_spectrum(
    nsb.StarlightSpectrum.SOLAR_SHAPE
)


@pytest.fixture(scope="module")
def solar_evaluator():
    return nsb.NsbEvaluator(SOLAR)


def values(result):
    return [(part.name, part.integrated_photons_cm2_ns_sr) for part in result.components]


@pytest.mark.parametrize("target", [ICRS(10, -20), Horizontal(60, 130)])
def test_a_sky_repeats_separate_evaluations(solar_evaluator, observer, target):
    for components in [MASK.DEFAULT, MASK.ZODIACAL | MASK.MOON]:
        sky = solar_evaluator.sky(observer, MOONLIT, components=components)
        query = nsb.PointQuery(observer, MOONLIT, target, components=components)
        alone = solar_evaluator.evaluate(query)
        assert values(sky.evaluate(target)) == values(alone)
        assert sky.radiance(target) == alone.integrated_photons_cm2_ns_sr
        part = solar_evaluator.integrate_band_components(query, 401.5, 480)
        assert values(sky.integrate_band_components(target, 401.5, 480)) == values(part)
        assert sky.integrate_band(target, 401.5, 480) == part.integrated_photons_cm2_ns_sr


def test_the_default_components_are_those_of_a_point_query(evaluator, observer):
    target = Horizontal(60, 130)
    default = evaluator.sky(observer, MOONLIT).radiance(target)
    query = nsb.PointQuery(observer, MOONLIT, target)
    assert default == evaluator.evaluate(query).integrated_photons_cm2_ns_sr


@pytest.mark.parametrize("band", [None, (401.5, 480)])
def test_arrays_repeat_single_directions_in_their_order(solar_evaluator, observer, band):
    def alone(target):
        if band is None:
            return sky.radiance(target)
        return sky.integrate_band(target, *band)

    sky = solar_evaluator.sky(observer, MOONLIT)
    first, second = np.linspace(31, 89, 5), np.arange(0, 360, 50)
    horizontal = sky.radiance_horizontal(first[:, None], second, band_nm=band)
    assert horizontal.dtype == np.float64
    assert horizontal.tolist() == [[alone(Horizontal(a, z)) for z in second] for a in first]
    ra, dec = np.array([[350.0, 10], [25, 40]]), np.array([[-50.0, -20], [-35, -10]])
    icrs = sky.radiance_icrs(ra, dec, band_nm=band)
    assert icrs.ravel().tolist() == [alone(ICRS(*it)) for it in zip(ra.flat, dec.flat)]


def test_arrays_follow_the_rules_of_numpy(evaluator, observer):
    sky = evaluator.sky(observer, MOONLIT, components=MASK.ZODIACAL)
    altitude, azimuth = np.array([[40.0, 50, 60], [70, 80, 89]]), np.array([0.0, 120, 240])
    expected = sky.radiance_horizontal(altitude, azimuth)
    assert expected.shape == (2, 3)
    for other in [
        altitude.astype(">f8"),
        altitude.astype("f4"),
        altitude.astype(int),
        np.asfortranarray(altitude),
        np.repeat(altitude, 2, axis=1)[:, ::2],
        altitude.tolist(),
    ]:
        np.testing.assert_array_equal(sky.radiance_horizontal(other, azimuth), expected)
    single = sky.radiance_horizontal(40, 0)
    assert single.shape == () and float(single) == sky.radiance(Horizontal(40, 0))
    assert sky.radiance_horizontal([], []).shape == (0,)
    expected[0, 0] = 0  # The result belongs to the caller.
    with pytest.raises(ValueError, match="broadcast"):
        sky.radiance_horizontal([40, 50], [0, 120, 240])
    for no_number in [["zenith"], [1j]]:
        with pytest.raises(TypeError):
            sky.radiance_horizontal(no_number, 0)


def test_a_direction_without_a_value_is_nan_and_a_wrong_one_an_error(evaluator, observer):
    sky = evaluator.sky(observer, MOONLIT)
    # The default airglow model ends 60 degrees from the zenith.
    radiance = sky.radiance_horizontal([60, 20, -5], 250)
    assert np.isnan(radiance).tolist() == [False, True, True]
    with pytest.raises(nsb.OutOfRangeError, match="zenith"):
        sky.evaluate(Horizontal(20, 250))
    for direction in [(np.nan, 0), (60, np.inf)]:
        with pytest.raises(nsb.OutOfRangeError, match="finite"):
            sky.radiance_horizontal(*direction)
        with pytest.raises(nsb.OutOfRangeError, match="finite"):
            sky.radiance_icrs(*direction)


def test_a_band_without_a_model_is_an_error(evaluator, observer):
    sky = evaluator.sky(observer, MOONLIT)
    with pytest.raises(nsb.OutOfRangeError):
        sky.radiance_horizontal(60, 0, band_nm=(299, 400))
    with pytest.raises(nsb.UnsupportedError, match="starlight"):
        sky.radiance_horizontal(60, 0, band_nm=(400, 500))


def test_units_are_not_dropped(evaluator, observer):
    class Radians(float):
        """Like an angle of astropy, which NumPy reads as a plain number."""

        unit = "rad"

    sky = evaluator.sky(observer, MOONLIT)
    with pytest.raises(TypeError, match="degrees"):
        sky.radiance_horizontal(Radians(1), 0)


def test_a_sky_needs_a_date(evaluator, observer):
    with pytest.raises(nsb.OutOfRangeError, match="time"):
        evaluator.sky(observer, datetime(2023, 9, 29, 4))
    with pytest.raises(nsb.OutOfRangeError):
        evaluator.sky(observer, datetime(2040, 1, 1, tzinfo=timezone.utc))
