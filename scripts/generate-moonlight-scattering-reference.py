# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
"""Offline independent reference for scattered moonlight. Requires numpy and PythonicDISORT.

Computes, without importing NSB, the light that the air above a place scatters from a
distant source into a line of sight from the ground, for a unit irradiance of the source.

Every order of scattering and the reflection of the ground come from PythonicDISORT, an
implementation of the discrete-ordinates method of Stamnes et al. (1988) by D. J. X. Ho
(https://github.com/LDEO-CREW/Pythonic-DISORT, MIT licence). NSB doubles and adds layers
instead. DISORT sees the phase function as a series of 400 terms. Its first order is
replaced here by the same path integral with the tabulated phase function.

Molecules thin out with a scale height of 8 km and aerosols with 1.2 km, in 56 layers.
Optical depths are re-implemented here from Bodhaine et al. (1999) and the aerosol power
law. The only shared input is the bundled aerosol phase table. Directions stay within 60
degrees of the zenith, where the airmass of a flat atmosphere is right to 0.3 %.

Usage: python scripts/generate-moonlight-scattering-reference.py > \
           crates/nsb/tests/data/moonlight-scattering-reference.json
"""

import json
import warnings
from pathlib import Path

import numpy as np
from numpy.polynomial.legendre import leggauss, legval
from PythonicDISORT.pydisort import pydisort

DATA = Path(__file__).resolve().parents[1] / "crates/nsb/data"
SEA_LEVEL_HPA = 1013.25
AEROSOL_ALBEDO = 0.97
SCALE_HEIGHTS_KM = [8.0, 1.2]
LAYERS = 56
STREAMS = 32
TERMS = 400

CASES = [
    # pressure, aerosol depth at 550 nm, Angstrom exponent, ground albedo
    (744.0, 0.027322, 1.38, 0.0),
    (744.0, 0.027322, 1.38, 0.3),
    (1013.25, 0.3, 1.2, 0.05),
]
WAVELENGTHS_NM = [305.0, 385.0, 475.0, 640.0]
SOURCE_ZENITHS = [15.0, 40.0, 60.0]
VIEW_ZENITHS = [5.0, 35.0, 55.0]
AZIMUTHS = [0.0, 40.0, 110.0, 180.0]


def phase_table():
    lines = (DATA / "moonlight_mie_nsb_v1.dat").read_text().splitlines()
    lines = [line for line in lines if line.strip() and not line.startswith("#")]
    wavelengths = np.array(lines[1].split(), float) * 1000.0
    angles = np.array(lines[2].split(), float)
    return wavelengths, angles, np.array([line.split() for line in lines[3:]], float)


def aerosol_phase(table, wavelength):
    """Phase function at the angles of the table, with a mean of one over the sphere."""
    wavelengths, angles, values = table
    upper = np.clip(np.searchsorted(wavelengths, wavelength), 1, len(wavelengths) - 1)
    low, high = wavelengths[upper - 1 : upper + 1]
    t = (wavelength - low) / (high - low)
    return angles, (1 - t) * values[upper - 1] + t * values[upper]


def moments(phase):
    """Half the integral of the phase function times each Legendre polynomial."""
    angles, values = phase
    x, w = leggauss(6)
    half = np.diff(angles)[:, None] / 2
    theta = (angles[:-1, None] + half * (1 + x)).ravel()
    weight = np.radians(half * w).ravel() * np.sin(np.radians(theta)) / 2
    weight *= np.interp(theta, angles, values)
    cosine = np.cos(np.radians(theta))
    result, now, following = [], np.ones_like(cosine), cosine
    for l in range(TERMS):
        result.append(np.sum(weight * now))
        now, following = following, ((2 * l + 3) * cosine * following - (l + 1) * now) / (l + 2)
    return np.array(result) / result[0]


def depths(case, wavelength):
    pressure, aerosol, exponent, _ = case
    um2 = (wavelength / 1000.0) ** 2
    sea = 0.0021520 * (1.0455996 - 341.29061 / um2 - 0.90230850 * um2)
    sea /= 1.0 + 0.0027059889 / um2 - 85.968563 * um2
    return pressure / SEA_LEVEL_HPA * sea, aerosol * (wavelength / 550.0) ** -exponent


def scattered(case, wavelength, table):
    """Radiance per unit irradiance: [source zenith][view zenith][azimuth]."""
    phase = aerosol_phase(table, wavelength)
    aerosol_moments = moments(phase)
    rayleigh_moments = np.zeros(TERMS)
    rayleigh_moments[[0, 2]] = 1.0, 0.1
    # Layers from the top down with equal shares of the mean of both profiles.
    heights = np.concatenate([[1000.0], np.geomspace(60.0, 0.01, 4000), [0.0]])
    left = np.array([np.exp(-heights / scale) for scale in SCALE_HEIGHTS_KM])
    share = left.mean(axis=0)
    edges = [np.interp(np.linspace(0, 1, LAYERS + 1), share, part) for part in left]
    rayleigh, aerosol = (
        depth * np.diff(edge) for depth, edge in zip(depths(case, wavelength), edges)
    )
    both = rayleigh + AEROSOL_ALBEDO * aerosol
    albedo = np.minimum(both / (rayleigh + aerosol), 1 - 1e-9)
    series = np.outer(rayleigh, rayleigh_moments)
    series = (series + AEROSOL_ALBEDO * np.outer(aerosol, aerosol_moments)) / both[:, None]
    peak = series[:, STREAMS]
    # The optical depths that DISORT uses in the first order that it corrects.
    scaled = (1 - albedo * peak) * (rayleigh + aerosol)
    above = np.concatenate([[0], np.cumsum(scaled)])
    down_to = np.cumsum(rayleigh + aerosol)
    view = np.cos(np.radians(VIEW_ZENITHS))
    azimuths = np.radians(AZIMUTHS)
    result = []
    for source in np.cos(np.radians(SOURCE_ZENITHS)):
        solution = pydisort(
            down_to, albedo, series, source, 1.0, 0.0, STREAMS,
            NLeg=STREAMS, NFourier=STREAMS, f_arr=peak, NT_cor=True, interpolate_mu=True,
            BDRF=[case[3]] if case[3] else [],
        )
        total = solution[-1](-view, down_to[-1], azimuths)
        total = total.reshape(len(view), len(azimuths))
        cosine = view[:, None] * source + np.sqrt(
            (1 - view[:, None] ** 2) * (1 - source**2)
        ) * np.cos(azimuths)
        exact = np.interp(np.degrees(np.arccos(np.clip(cosine, -1, 1))), *phase)
        exact -= legval(cosine, (2 * np.arange(TERMS) + 1) * aerosol_moments)
        slope = 1 / source - 1 / view
        path = [
            np.exp(-top / source - (above[-1] - top - part) / view - part / view)
            * -np.expm1(-slope * part) / slope / part
            for top, part in zip(above, scaled)
        ]
        first = AEROSOL_ALBEDO * (aerosol @ np.array(path)) / view / (4 * np.pi)
        result.append(total + first[:, None] * exact)
    return np.array(result)


def main():
    warnings.filterwarnings("ignore")
    table = phase_table()
    cases = []
    for case in CASES:
        pressure, aerosol, exponent, ground = case
        cases.append(
            {
                "surface_pressure_hpa": pressure,
                "aerosol_optical_depth_550nm": aerosol,
                "angstrom_exponent": exponent,
                "ground_albedo": ground,
                "radiance_per_irradiance_sr": [
                    [[[float(f"{v:.6g}") for v in row] for row in rows] for rows in light]
                    for light in (scattered(case, w, table) for w in WAVELENGTHS_NM)
                ],
            }
        )
    document = {
        "generator": "scripts/generate-moonlight-scattering-reference.py",
        "solver": "PythonicDISORT 2.0.4, MIT licence",
        "wavelengths_nm": WAVELENGTHS_NM,
        "source_zeniths_deg": SOURCE_ZENITHS,
        "view_zeniths_deg": VIEW_ZENITHS,
        "azimuths_deg": AZIMUTHS,
        "cases": cases,
    }
    print(json.dumps(document))


if __name__ == "__main__":
    main()
