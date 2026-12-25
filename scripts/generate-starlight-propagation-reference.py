# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
"""Offline independent reference for default Starlight propagation. Requires numpy.

Computes, without importing NSB, the photon-weighted 300-650 nm factors

    T(z) = <exp(-tau X(z))>                                  direct transmission
    S(z) = <first-order radiance of a unit uniform sky>      in-scattering

The scattering integral uses polar coordinates centred on the *viewing*
direction, so the aerosol forward peak sits at the pole of the quadrature. NSB
integrates over incoming zenith and azimuth instead; the two share no nodes.
Optical depths are re-implemented here from Bodhaine et al. (1999) and the
aerosol power law, airmass from Young (1994). The only shared inputs are the
bundled solar spectrum and Mie phase table. Aerosols are non-absorbing, the
ground is black, and orders above the first are not included.

`sub_bands` repeats both factors for parts of the band, relative to the source
light of the whole band: each point lists `[direct, scattered]` for every entry
of the top-level `sub_bands_nm`.

Usage: python scripts/generate-starlight-propagation-reference.py > \
           crates/nsb/tests/data/starlight-propagation-reference.json
"""

import json
from pathlib import Path

import numpy as np

DATA = Path(__file__).resolve().parents[1] / "crates/nsb/data"
SEA_LEVEL_HPA = 1013.25
# Edges are multiples of 10 nm, the panels of the wavelength quadrature.
SUB_BANDS_NM = [[300, 350], [350, 450], [360, 570], [600, 650]]


def rows(name):
    lines = (DATA / name).read_text().splitlines()
    return [line for line in lines if line.strip() and not line.startswith("#")]


def solar_photons(wavelength):
    table = np.array([row.split(",") for row in rows("solar_spectrum.dat")], float)
    return np.interp(wavelength, table[:, 0], table[:, 1]) * wavelength


def mie_phase():
    lines = rows("moonlight_mie_nsb_v1.dat")
    wavelengths = np.array(lines[1].split(), float) * 1000.0
    angles = np.array(lines[2].split(), float)
    table = np.array([line.split() for line in lines[3:]], float)
    return wavelengths, angles, table / (4.0 * np.pi)


def rayleigh_depth(wavelength, pressure):
    um2 = (wavelength / 1000.0) ** 2
    sea = 0.0021520 * (1.0455996 - 341.29061 / um2 - 0.90230850 * um2)
    return pressure / SEA_LEVEL_HPA * sea / (1.0 + 0.0027059889 / um2 - 85.968563 * um2)


def airmass(cosine):
    c = cosine
    top = 1.002432 * c**2 + 0.148386 * c + 0.0096467
    return top / (c**3 + 0.149864 * c**2 + 0.0102963 * c + 0.000303978)


def gauss(order, low, high):
    x, w = np.polynomial.legendre.leggauss(order)
    return low + (high - low) * (x + 1) / 2, w * (high - low) / 2


def polar_nodes(zenith):
    """Visible-sky quadrature centred on the view: (angle, source airmass, weight)."""
    cz, sz = np.cos(zenith), np.sin(zenith)
    # Panels follow the table's angular refinement; the visible arc of each
    # polar ring is integrated between its exact horizon crossings.
    edges = np.radians([0, 0.5, 2, 5, 10, 20, 40, 70, 90, 120, 150, 180])
    horizon = [np.pi / 2 - zenith, np.pi / 2 + zenith]
    edges = np.unique(np.clip(np.concatenate([edges, horizon]), 0, np.pi))
    # Cosine substitutions resolve the grazing arcs at both ends of a panel.
    u, wu = gauss(24, 0.0, np.pi)
    v, wv = gauss(48, 0.0, np.pi)
    angles, airmasses, weights = [], [], []
    for low, high in zip(edges, edges[1:]):
        if high - low < 1e-12:
            continue
        theta = (low + (high - low) * (1 - np.cos(u)) / 2)[:, None]
        wt = (wu * (high - low) * np.sin(u) / 2)[:, None]
        ct, st = np.cos(theta), np.sin(theta)
        ratio = -cz * ct / np.maximum(sz * st, 1e-300)
        limit = np.arccos(np.clip(ratio, -1.0, 1.0))
        psi = limit * (1 - np.cos(v)) / 2
        cosine = np.maximum(cz * ct + sz * st * np.cos(psi), 0.0)
        angles.append(np.broadcast_to(theta, psi.shape).ravel())
        airmasses.append(airmass(cosine).ravel())
        weights.append((2.0 * wt * st * wv * limit * np.sin(v) / 2).ravel())
    return map(np.concatenate, (angles, airmasses, weights))


def scattered(zenith, wavelengths, tau_r, tau_m, phase):
    """First-order radiance at each wavelength for a unit uniform sky."""
    grid_wavelength, grid_angle, table = phase
    angle, source, weight = polar_nodes(zenith)
    view = airmass(np.cos(zenith))
    rayleigh = 3.0 / (16.0 * np.pi) * (1.0 + np.cos(angle) ** 2)
    at_nodes = np.array([np.interp(np.degrees(angle), grid_angle, row) for row in table])
    result = []
    for wavelength, r, m in zip(wavelengths, tau_r, tau_m):
        delta = (r + m) * (source - view)
        small = np.abs(delta) < 1e-9
        path = np.where(small, 1.0, -np.expm1(-delta) / np.where(small, 1.0, delta))
        path = view * np.exp(-(r + m) * view) * path
        upper = np.clip(np.searchsorted(grid_wavelength, wavelength), 1, len(table) - 1)
        low, high = grid_wavelength[upper - 1 : upper + 1]
        t = (wavelength - low) / (high - low)
        mie = (1 - t) * at_nodes[upper - 1] + t * at_nodes[upper]
        result.append(np.sum(weight * path * (r * rayleigh + m * mie)))
    return np.array(result)


def main():
    phase = mie_phase()
    band, weight = [], []
    for low in range(300, 650, 10):
        x, w = gauss(4, low, low + 10)
        band.extend(x)
        weight.extend(w * solar_photons(x))
    band, weight = np.array(band), np.array(weight)
    weight /= weight.sum()
    cases = []
    for name, pressure, tau0 in [
        ("paranal-average", 744.0, 0.05),
        ("sea-level-hazy", 1013.25, 0.2),
        ("rayleigh-only", 780.0, 0.0),
    ]:
        rayleigh = rayleigh_depth(band, pressure)
        aerosol = tau0 * (band / 550.0) ** -1.38
        points = []
        for zenith_deg in [0.0, 20.0, 45.0, 60.0, 75.0, 85.0, 89.0]:
            zenith = np.radians(zenith_deg)
            direct = np.exp(-(rayleigh + aerosol) * airmass(np.cos(zenith)))
            single = scattered(zenith, band, rayleigh, aerosol, phase)
            points.append(
                {
                    "zenith_deg": zenith_deg,
                    "direct": float(np.sum(weight * direct)),
                    "scattered": float(np.sum(weight * single)),
                    "sub_bands": [
                        [float(np.sum((weight * factor)[(band > low) & (band < high)]))
                         for factor in (direct, single)]
                        for low, high in SUB_BANDS_NM
                    ],
                }
            )
        cases.append(
            {"name": name, "pressure_hpa": pressure, "aerosol_tau_550": tau0, "points": points}
        )
    document = {
        "schema": "nsb-starlight-propagation-reference-v2",
        "sub_bands_nm": SUB_BANDS_NM,
        "cases": cases,
    }
    print(json.dumps(document, indent=1))


if __name__ == "__main__":
    main()
