# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
"""Write coastlines.txt, the coastlines of the site map.

Usage: python3 coastlines.py > coastlines.txt

Each line of the output is one coastline: pairs of longitude and latitude in tenths
of a degree. The simplification moves no coast by more than 0.1 degrees.
"""

import hashlib
import json
import math
import urllib.request

VERSION = "v5.1.2"
SOURCE = (
    "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/"
    f"{VERSION}/geojson/ne_50m_coastline.geojson"
)
SHA256 = "271f1c4c1908312bac6b29d158ea1356544beafc129f260005300913aa5ea283"
TOLERANCE = 0.1


def simplify(points):
    """Douglas-Peucker: drop the points closer than TOLERANCE to the line drawn."""
    kept = {0, len(points) - 1}
    pending = [(0, len(points) - 1)]
    while pending:
        first, last = pending.pop()
        (ax, ay), (bx, by) = points[first], points[last]
        length = math.hypot(bx - ax, by - ay)

        def distance(index):
            x, y = points[index]
            if length == 0:
                return math.hypot(x - ax, y - ay)
            return abs((bx - ax) * (ay - y) - (ax - x) * (by - ay)) / length

        farthest = max(range(first + 1, last), key=distance, default=None)
        if farthest is not None and distance(farthest) > TOLERANCE:
            kept.add(farthest)
            pending += [(first, farthest), (farthest, last)]
    return [points[index] for index in sorted(kept)]


def main():
    with urllib.request.urlopen(SOURCE) as response:
        data = response.read()
    if hashlib.sha256(data).hexdigest() != SHA256:
        raise SystemExit("the source is not the expected file")
    print(f"# Natural Earth {VERSION}, 1:50m coastline, public domain. See coastlines.py.")
    for feature in json.loads(data)["features"]:
        shape = feature["geometry"]
        single = shape["type"] == "LineString"
        for line in [shape["coordinates"]] if single else shape["coordinates"]:
            tenths = [(round(10 * lon), round(10 * lat)) for lon, lat in simplify(line)]
            distinct = [p for i, p in enumerate(tenths) if i == 0 or p != tenths[i - 1]]
            if len(distinct) > 1:
                print(*(f"{lon},{lat}" for lon, lat in distinct))


if __name__ == "__main__":
    main()
