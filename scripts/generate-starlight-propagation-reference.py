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

`real_sky` replaces the uniform sky with the bundled star map, in the air of the
first case. It adds up every pixel above the horizon and lists the scattered
radiance as `[altitude_deg, azimuth_deg, radiance]`. The rotations are written
here from the Hipparcos definition of the Galactic frame, the IAU 2006 precession
and the Earth rotation angle.

Usage: python scripts/generate-starlight-propagation-reference.py > \
           crates/nsb/tests/data/starlight-propagation-reference.json
"""

import json
from datetime import datetime, timezone
from pathlib import Path

import numpy as np

DATA = Path(__file__).resolve().parents[1] / "crates/nsb/data"
SEA_LEVEL_HPA = 1013.25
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
    return tuple(map(np.concatenate, (angles, airmasses, weights)))


def scattered(zenith, sky, wavelengths, tau_r, tau_m, phase):
    """First-order radiance at each wavelength for a sky of (angle, airmass, weight)."""
    grid_wavelength, grid_angle, table = phase
    angle, source, weight = sky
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


def turn(axis, degrees):
    """Coordinates in axes turned about x, y or z."""
    c, s = np.cos(np.radians(degrees)), np.sin(np.radians(degrees))
    i, j = (axis + 1) % 3, (axis + 2) % 3
    matrix = np.eye(3)
    matrix[i, i], matrix[i, j], matrix[j, i], matrix[j, j] = c, s, -s, c
    return matrix


def star_map():
    """Unit vectors in ICRS axes and radiance times solid angle of each pixel."""
    table = np.array([row.split(",") for row in rows("starlight_nside128.release.csv")[1:]], float)
    radiance = table[np.argsort(table[:, 0]), 1]
    nside = round((len(radiance) / 12) ** 0.5)
    # Ring order of Gorski et al. (2005), equations 4 to 9.
    heights, azimuths = [], []
    for ring in range(1, 4 * nside):
        edge = min(ring, 4 * nside - ring, nside)
        if edge < nside:
            height, shift = 1 - edge**2 / (3 * nside**2), 0.5
            height = height if ring < 2 * nside else -height
        else:
            height, shift = 4 / 3 - 2 * ring / (3 * nside), 0.5 * ((ring - nside + 1) % 2)
        azimuths.append(np.pi / (2 * edge) * (np.arange(1, 4 * edge + 1) - shift))
        heights.append(np.full(4 * edge, height))
    z, azimuth = np.concatenate(heights), np.concatenate(azimuths)
    radius = np.sqrt(1 - z * z)
    galactic = np.stack([radius * np.cos(azimuth), radius * np.sin(azimuth), z])
    # Galactic pole at RA 192.85948, Dec 27.12825; celestial pole at longitude 122.93192.
    to_galactic = turn(2, 180 - 122.93192) @ turn(1, 90 - 27.12825) @ turn(2, 192.85948)
    return to_galactic.T @ galactic, radiance * 4 * np.pi / len(radiance)


def horizon_axes(longitude, latitude, utc):
    """Rotation from ICRS to axes with x to the south, y to the east and z to the zenith."""
    moment = datetime.fromisoformat(utc)
    days = (moment - datetime(2000, 1, 1, 12, tzinfo=timezone.utc)).total_seconds() / 86400
    century = days / 36525
    zeta = (2.650545 + 2306.083227 * century) / 3600
    z = (-2.650545 + 2306.077181 * century) / 3600
    theta = 2004.191903 * century / 3600
    precession = turn(2, -z) @ turn(1, theta) @ turn(2, -zeta)
    rotation = 360 * (0.7790572732640 + 1.00273781191135448 * days)
    sidereal = rotation + (0.014506 + 4612.156534 * century) / 3600
    return turn(1, 90 - latitude) @ turn(2, sidereal + longitude) @ precession


def real_sky(band, weight, rayleigh, aerosol, phase):
    pixels, light = star_map()
    skies = []
    for longitude, latitude in [(-70.3163, -24.6834), (-17.892, 28.762)]:
        for utc in ["2026-01-18T04:00:00+00:00", "2026-05-20T04:00:00+00:00",
                    "2026-09-15T04:00:00+00:00"]:
            x, y, z = horizon_axes(longitude, latitude, utc) @ pixels
            above = z > 0
            source, views = airmass(z[above]), []
            for altitude in [90, 60, 45, 30, 15]:
                for azimuth in [0] if altitude == 90 else [0, 90, 180, 270]:
                    a, zenith = np.radians(azimuth), np.radians(90 - altitude)
                    across, up = np.sin(zenith), np.cos(zenith)
                    cosine = across * (np.sin(a) * y - np.cos(a) * x) + up * z
                    angle = np.arccos(np.clip(cosine[above], -1, 1))
                    sky = angle, source, light[above]
                    single = scattered(zenith, sky, band, rayleigh, aerosol, phase)
                    views.append([altitude, azimuth, float(np.sum(weight * single))])
            skies.append({"longitude_deg": longitude, "latitude_deg": latitude, "utc": utc,
                          "views": views})
    return skies


def main():
    phase = mie_phase()
    band, weight = [], []
    for low in range(300, 650):  # The solar table has one sample per nanometre.
        x, w = gauss(2, low, low + 1)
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
            single = scattered(zenith, polar_nodes(zenith), band, rayleigh, aerosol, phase)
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
    first = cases[0]
    rayleigh = rayleigh_depth(band, first["pressure_hpa"])
    aerosol = first["aerosol_tau_550"] * (band / 550.0) ** -1.38
    document = {
        "schema": "nsb-starlight-propagation-reference-v3",
        "sub_bands_nm": SUB_BANDS_NM,
        "cases": cases,
        "real_sky": real_sky(band, weight, rayleigh, aerosol, phase),
    }
    print(json.dumps(document, indent=1))


if __name__ == "__main__":
    main()
