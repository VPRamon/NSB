# Source tables of the zodiacal brightness

Status: Current data record.
Audience: Maintainers who check or replace the brightness table.
Scope: Origin of the values in `crates/nsb/src/components/zodiacal/leinert.rs`.

The grid has 37 longitudes from the Sun and 19 ecliptic latitudes, in steps of 5°. It
joins two published tables. Both give S10 units for an observer at 1 au. The first one is
for 502 nm and the second one for 500 nm. Leinert et al. (1998) neglect the difference.

| Table | Steps | Values | Closest to the Sun |
|---|---|---:|---:|
| Levasseur-Regourd & Dumont (1980), Table 2 | 5° | 670 | 30° |
| Leinert et al. (1998), Table 16 and the ecliptic pole | 5° to 15° | 201 | 14° |

The second table updates the first one. Leinert et al. refer to the older table when a
step of 5° is needed.

## How the tables are joined

1. The grid returns every value of the 1998 table.
2. The other steps take the 1980 value plus the change that the update makes around
   them, interpolated linearly. The change is zero over most of the sky. It reaches
   +3 % at 50° from the Sun near the ecliptic and −3 S10 at the pole, where the update
   gives 60 ± 3 S10 and the older table 63.
3. Neither table has values for the eight steps closest to the Sun: up to 5° of latitude
   at 10° of longitude, and up to 10° at 5° and 0°. They repeat the nearest published
   longitude at the same latitude, which is a lower limit. They only affect directions
   within 18° of the Sun, below the horizon during astronomical night.

## Checks

- The 1998 paper prints the map twice, in S10 (Table 16) and in energy units (Table 17).
  A test compares both with the factor of its Eq. 18, 1.28e-8 W m⁻² sr⁻¹ µm⁻¹ per S10.
- The 1980 table was read from the scanned page of the journal. It agrees with 642 values
  of the earlier grid, which was copied separately. The rest are explained below.
- The 1980 table marks six values as extrapolated. The update has its own value for each.

## The grid before this record

Earlier versions used one grid without a recorded origin. Compared with the two tables:

- 642 of its 703 values are those of 1980 and 50 near the Sun are those of 1998. Eight have
  no published value.
- Three were copied wrong: 122 instead of 133 S10 at 65° of longitude and 30° of latitude,
  69 instead of 68 at (85°, 65°) and 153 instead of 152 at (50°, 35°).
- Three constant regions within 30° of the Sun hid published values. For example, it
  returned 3700 S10 at (30°, 10°), where the table gives 955.

## References

- Levasseur-Regourd & Dumont (1980), *A&A* 84, 277–279:
  https://articles.adsabs.harvard.edu/pdf/1980A%26A....84..277L
- Leinert et al. (1998), *A&AS* 127, 1–99, Sect. 8.4, Tables 16 and 17, Eq. 18:
  https://aas.aanda.org/articles/aas/pdf/1998/01/ds1449.pdf
