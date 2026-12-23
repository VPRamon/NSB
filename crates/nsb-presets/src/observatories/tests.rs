// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::*;

#[test]
fn effective_catalog_includes_siderust_and_nsb_extensions() {
    let catalog = bundled_catalog().unwrap();
    assert!(catalog.get("El Paranal Observatory").is_some());
    assert!(catalog.get("Roque de los Muchachos Observatory").is_some());
    assert!(catalog.get("CTAO North").is_some());
    assert!(catalog.get("CTAO South").is_some());
    assert!(catalog.get("H.E.S.S.").is_some());
    assert!(catalog.get("MAGIC Telescopes").is_some());
    assert!(catalog.get("First G-APD Cherenkov Telescope").is_some());
    assert!(catalog.get("VERITAS").is_some());
    assert!(catalog
        .get("Five-hundred-meter Aperture Spherical Telescope")
        .is_some());
    assert!(catalog.get("Gran Telescopio Canarias").is_some());
}

#[test]
fn bundled_alias_resolves_to_catalog_record() {
    let catalog = bundled_catalog().unwrap();
    assert_eq!(
        resolve_site(&catalog, "paranal").map(|site| site.name.as_ref()),
        Some("El Paranal Observatory")
    );
}

#[test]
fn ctao_aliases_resolve_to_distinct_records() {
    let catalog = bundled_catalog().unwrap();
    let ctao_n = resolve_site(&catalog, "CTAO-N").unwrap();
    let ctao_s = resolve_site(&catalog, "CTAO-S").unwrap();
    let orm = catalog.get("Roque de los Muchachos Observatory").unwrap();
    let paranal = catalog.get("El Paranal Observatory").unwrap();

    assert_eq!(ctao_n.name.as_ref(), "CTAO North");
    assert_eq!(ctao_s.name.as_ref(), "CTAO South");
    assert_ne!(ctao_n.geodetic(), orm.geodetic());
    assert_ne!(ctao_s.geodetic(), paranal.geodetic());
    assert!((ctao_n.geodetic().lon.value() - (-17.892005)).abs() < 1.0e-12);
    assert!((ctao_n.geodetic().lat.value() - 28.762164).abs() < 1.0e-12);
    assert!((ctao_n.geodetic().height.value() - 2240.2).abs() < 1.0e-9);
    assert!((ctao_s.geodetic().lon.value() - (-70.31634444444444)).abs() < 1.0e-12);
    assert!((ctao_s.geodetic().lat.value() - (-24.683427777777776)).abs() < 1.0e-12);
    assert!((ctao_s.geodetic().height.value() - 2184.6).abs() < 1.0e-9);
}

#[test]
fn nsb_extension_aliases_resolve() {
    let catalog = bundled_catalog().unwrap();
    for (alias, name) in [
        ("HESS", "H.E.S.S."),
        ("MAGIC", "MAGIC Telescopes"),
        ("FACT", "First G-APD Cherenkov Telescope"),
        ("VERITAS", "VERITAS"),
        ("FAST", "Five-hundred-meter Aperture Spherical Telescope"),
        ("GTC", "Gran Telescopio Canarias"),
    ] {
        assert_eq!(
            resolve_site(&catalog, alias).map(|site| site.name.as_ref()),
            Some(name),
            "alias {alias}"
        );
    }
}
