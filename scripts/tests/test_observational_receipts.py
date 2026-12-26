# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
"""Exercise the standalone export code, without installing models or downloading data."""

import ast
import copy
import csv
import hashlib
import json
from pathlib import Path
from types import SimpleNamespace

import numpy as np
import pytest
from test_observational_statistics import NOTEBOOK
from test_observational_statistics import namespace as statistics

FUNCTIONS = {
    "align",
    "cohort_identity",
    "condition_masks",
    "paired_interpretation",
    "validate_receipt_metrics",
    "baseline",
    "receipt_json",
    "receipt_provenance",
    "export_receipts",
}
notebook = json.loads(NOTEBOOK.read_text())
nodes = [
    node
    for cell in notebook["cells"]
    if cell["cell_type"] == "code"
    for node in ast.parse("".join(cell["source"])).body
    if isinstance(node, ast.FunctionDef) and node.name in FUNCTIONS
]
assert {node.name for node in nodes} == FUNCTIONS
namespace = {
    **statistics,
    "Path": Path,
    "json": json,
    "hashlib": hashlib,
    "MODELS": ("NSB continuum", "NSB Automatic"),
    "SEED": 182,
    "REPETITIONS": 2000,
    "PRACTICAL_MARGIN": 0.1,
}
# Execute only named helper definitions from the repository-owned notebook, as in the statistics tests.
exec(compile(ast.Module(body=nodes, type_ignores=[]), str(NOTEBOOK), "exec"), namespace)  # noqa: S102
export_receipts = namespace["export_receipts"]


@pytest.fixture
def campaign():
    rows = [
        {
            "id": f"spectrum-{i}",
            "night": night,
            "split": split,
            "observed": (8.0, 12.0)[i] if i < 2 else 10.0,
            "airmass": 1.4 if i == 2 else 1.1,
            "f27": 100.0 if i % 2 else 180.0,
            "header_sfu": 110.0,
        }
        for i, (night, split) in enumerate(
            [
                (0, "calibration"),
                (0, "calibration"),
                (1, "evaluation"),
                (1, "evaluation"),
                (2, "evaluation"),
                (3, "evaluation"),
            ]
        )
    ]
    models = namespace["MODELS"]
    predictions, metrics, conditional = {}, {}, {}
    for scenario, offset in [("native", 0), ("matched", 1)]:
        vectors = {
            model: np.array([10.0, 10.0, 12.0, 12.0, 14.0, 2.0]) + j + offset
            for j, model in enumerate(models)
        }
        predictions[scenario] = {
            model: [{"id": r["id"], "total": p} for r, p in zip(rows, values)]
            for model, values in vectors.items()
        }
        vectors["baseline"] = np.full(6, 10.0)
        evaluation = {model: values[2:] for model, values in vectors.items()}
        metrics[scenario] = namespace["scores"](
            np.full(4, 10.0), evaluation, [1, 1, 2, 3]
        )
        conditional[scenario] = {
            name: namespace["condition_scores"](
                np.full(4, 10.0),
                {k: v for k, v in evaluation.items() if k != "baseline"},
                [1, 1, 2, 3],
                mask,
            )
            for name, mask in namespace["condition_masks"](rows[2:]).items()
        }
    return {
        "rows": rows,
        "predictions": predictions,
        "metrics": metrics,
        "conditional_metrics": conditional,
        "availability": {"native": "available", "matched": "available"},
        "failures": [],
        "provenance": {
            "cohort": {"identity_sha256": namespace["cohort_identity"](rows)},
            "revisions": {"nsb-py": None},
            "unavailable": {"nsb-py_revision": "not exposed"},
        },
    }


def read_receipts(path):
    with (path / "predictions.csv").open(newline="") as stream:
        records = list(csv.DictReader(stream))
    return (
        json.loads((path / "manifest.json").read_bytes()),
        json.loads((path / "metrics.json").read_bytes()),
        records,
    )


def test_schema_determinism_and_roundtrip(tmp_path, campaign):
    export_receipts(tmp_path, **campaign)
    before = {p.name: p.read_bytes() for p in tmp_path.iterdir()}
    # Prediction-list/dictionary order is not scientific identity; align by IDs.
    shuffled = copy.deepcopy(campaign)
    for model_predictions in shuffled["predictions"].values():
        for values in model_predictions.values():
            values.reverse()
    shuffled["metrics"] = dict(reversed(list(shuffled["metrics"].items())))
    export_receipts(tmp_path, **shuffled)
    assert before == {p.name: p.read_bytes() for p in tmp_path.iterdir()}
    manifest, metrics, records = read_receipts(tmp_path)
    assert manifest["schema_version"] == metrics["schema_version"] == 1
    assert metrics["aggregate"] == json.loads(
        namespace["receipt_json"](campaign["metrics"])
    )
    assert metrics["conditional"] == json.loads(
        namespace["receipt_json"](campaign["conditional_metrics"])
    )
    assert manifest["status"] == "complete"
    assert manifest["prediction_records"] == len(records) == 36
    assert manifest["partitions"] == {
        "calibration": {"spectra": 2, "nights": 1},
        "evaluation": {"spectra": 4, "nights": 3},
    }
    assert list(records[0]) == manifest["prediction_columns"]
    assert manifest["observation_order"] == [r["id"] for r in campaign["rows"]]
    for name, identity in manifest["files"].items():
        assert hashlib.sha256(before[name]).hexdigest() == identity["sha256"]
    assert manifest["provenance"]["revisions"]["nsb-py"] is None
    assert all(b"\r" not in b and b.endswith(b"\n") for b in before.values())
    assert metrics["aggregate"]["native"]["per_night"]["1"]["NSB continuum"]["n"] == 2
    assert {r["scenario"] for r in records} == {"native", "matched"}
    assert {r["model"] for r in records} == set(manifest["model_order"])
    assert all(
        r["unit"] == namespace["UNIT"]
        and r["wavelength_lower_nm"] == "365.0"
        and r["wavelength_upper_nm"] == "650.0"
        for r in records
    )


def test_independent_metrics_and_paired_cluster_intervals(tmp_path, campaign):
    export_receipts(tmp_path, **campaign)
    manifest, metrics, records = read_receipts(tmp_path)
    for scenario in manifest["scenario_order"]:
        draws, points = {}, {}
        for model in manifest["model_order"]:
            selected = [
                r
                for r in records
                if r["scenario"] == scenario
                and r["model"] == model
                and r["subset"] == "evaluation"
            ]
            observed = np.array([float(r["observed"]) for r in selected])
            predicted = np.array([float(r["predicted"]) for r in selected])
            nights = np.array([int(r["night_id"]) for r in selected])
            delta = predicted - observed
            np.testing.assert_array_equal(
                delta, [float(r["residual"]) for r in selected]
            )
            np.testing.assert_array_equal(
                abs(delta), [float(r["absolute_residual"]) for r in selected]
            )
            np.testing.assert_array_equal(
                delta / observed, [float(r["relative_residual"]) for r in selected]
            )
            points[model] = np.array(
                [abs(delta).mean(), (abs(delta) / observed).mean(), delta.mean()]
            )
            m = metrics["aggregate"][scenario]["models"][model]
            np.testing.assert_allclose(
                points[model],
                [m["mae"], m["mean_absolute_relative_error"], m["mean_signed_error"]],
            )
            assert m["night_weighted_mae"] == pytest.approx(
                np.mean([np.mean(abs(delta[nights == n])) for n in np.unique(nights)])
            )
            # Independent materialization of complete night clusters, including duplicates.
            bootstrap = np.random.default_rng(182).integers(0, 3, size=(2000, 3))
            values = []
            for sampled in bootstrap:
                indices = np.concatenate(
                    [np.flatnonzero(nights == np.unique(nights)[j]) for j in sampled]
                )
                d = delta[indices]
                values.append(
                    [abs(d).mean(), (abs(d) / observed[indices]).mean(), d.mean()]
                )
            draws[model] = np.array(values)
            for column, key in enumerate(("mae", "relative_mae", "bias")):
                np.testing.assert_allclose(
                    np.percentile(draws[model][:, column], [2.5, 97.5]),
                    m[f"{key}_ci95"],
                )
        for pair, result in metrics["aggregate"][scenario]["paired"].items():
            left, right = pair.split("_minus_")
            for column, key in enumerate(("mae", "relative_mae", "bias")):
                assert result[f"{key}_difference"] == pytest.approx(
                    (points[left] - points[right])[column]
                )
                np.testing.assert_allclose(
                    np.percentile((draws[left] - draws[right])[:, column], [2.5, 97.5]),
                    result[f"{key}_ci95"],
                )
    assert metrics["aggregate"]["native"]["models"]["NSB continuum"]["mae"] == 4
    assert (
        metrics["aggregate"]["native"]["models"]["NSB continuum"]["mean_signed_error"]
        == 0
    )
    assert metrics["aggregate"]["native"]["models"]["NSB continuum"][
        "night_weighted_mae"
    ] == pytest.approx(14 / 3)
    assert all(float(r["predicted"]) == 10 for r in records if r["model"] == "baseline")


@pytest.mark.parametrize(
    "problem",
    [
        "failure",
        "unavailable",
        "missing_scenario",
        "missing_model",
        "missing_id",
        "duplicate_id",
        "extra_id",
        "negative",
        "nan",
        "zero_observation",
        "invalid_split",
        "shared_night",
        "missing_f27",
        "nonfinite_provenance",
        "stale_metric_count",
        "wrong_seed",
        "missing_conditions",
        "infinite",
        "negative_observation",
        "duplicate_observation",
        "nonfinite_metric",
    ],
)
def test_invalid_campaign_never_publishes_manifest(tmp_path, campaign, problem):
    export_receipts(
        tmp_path, **campaign
    )  # Also ensure a failed rerun invalidates the old manifest.
    records = campaign["predictions"]["native"]["NSB Automatic"]
    if problem == "failure":
        campaign["failures"].append(
            {"reason": "/private/local/path must not be serialized"}
        )
    elif problem == "unavailable":
        campaign["availability"]["matched"] = "UNAVAILABLE: /private/path"
    elif problem == "missing_scenario":
        del campaign["metrics"]["matched"]
    elif problem == "missing_model":
        del campaign["predictions"]["native"]["NSB Automatic"]
    elif problem == "missing_id":
        records.pop()
    elif problem == "duplicate_id":
        records.append(records[0])
    elif problem == "extra_id":
        records.append({"id": "extra", "total": 1})
    elif problem in ("negative", "nan", "infinite"):
        records[0]["total"] = {"negative": -1, "nan": np.nan, "infinite": np.inf}[
            problem
        ]
    elif problem in ("zero_observation", "negative_observation"):
        campaign["rows"][0]["observed"] = 0 if problem == "zero_observation" else -1
    elif problem == "duplicate_observation":
        campaign["rows"][1]["id"] = campaign["rows"][0]["id"]
    elif problem == "missing_conditions":
        campaign["conditional_metrics"]["matched"].clear()
    elif problem == "invalid_split":
        campaign["rows"][0]["split"] = "holdout"
    elif problem == "shared_night":
        campaign["rows"][0]["night"] = 1
    elif problem == "missing_f27":
        del campaign["rows"][0]["f27"]
    elif problem == "nonfinite_metric":
        campaign["metrics"]["native"]["models"]["NSB Automatic"]["mae"] = np.nan
    elif problem == "nonfinite_provenance":
        campaign["provenance"]["value"] = np.inf
    elif problem == "stale_metric_count":
        campaign["metrics"]["native"]["models"]["NSB Automatic"]["n"] = 3
    elif problem == "wrong_seed":
        campaign["metrics"]["native"]["seed"] = 42
    with pytest.raises(ValueError):
        export_receipts(tmp_path, **campaign)
    assert not (tmp_path / "manifest.json").exists()
    assert b"/private/" not in b"".join(p.read_bytes() for p in tmp_path.iterdir())


def test_float_roundtrip_and_explicit_missing_json_values(tmp_path, campaign):
    value = np.nextafter(10.0, 11.0)
    campaign["predictions"]["native"]["NSB Automatic"][0]["total"] = value
    export_receipts(tmp_path, **campaign)
    _, _, records = read_receipts(tmp_path)
    row = next(r for r in records if r["scenario"] == "native" and r["model"] == "NSB Automatic")
    assert float(row["predicted"]) == value
    assert float(row["residual"]) == value - 8
    assert (
        namespace["receipt_json"]({"value": None, np.int64(2): np.float64(-0.0)})
        == b'{\n  "2": -0.0,\n  "value": null\n}\n'
    )


def test_provenance_explicit_missing_fields_and_no_local_install_details(monkeypatch):
    ns = namespace
    values = {
        "versions": {"nsb-py": "0.2.0"},
        "LABEL": "development",
        "sys": SimpleNamespace(version="3.12.13 (private machine details)"),
        "PATAT_URLS": ("https://example.org/patat",),
        "PATAT_SHA": "a" * 64,
        "SOLAR_URL": "https://example.org/solar",
        "SOLAR_SHA": "b" * 64,
        "RIEKE_URL": "https://example.org/rieke",
        "RIEKE_SHA": "e" * 64,
        "models": SimpleNamespace(fraction=0.8),
        "selection": {"identity_sha256": "c" * 64},
        "CALIBRATION_NIGHTS": {0},
        "SITE": {},
        "COMPONENTS": ("airglow",),
        "PRACTICAL_MARGIN": 0.1,
        "nsb": SimpleNamespace(MODEL_VERSION="nsb-model-v1"),
        "metadata": SimpleNamespace(
            version=lambda _: "test-version",
            distribution=lambda _: SimpleNamespace(
                read_text=lambda _: json.dumps(
                    {
                        "url": "file:///private/checkout",
                        "vcs_info": {"commit_id": "d" * 40},
                    }
                )
            ),
        ),
    }
    for key, value in values.items():
        monkeypatch.setitem(ns, key, value)
    result = ns["receipt_provenance"]()
    assert result["revisions"] == {"nsb-py": None}
    assert [asset["sha256"] for asset in result["assets"]] == [
        "a" * 64,
        "b" * 64,
        "e" * 64,
    ]
    assert result["notebook_revision"] is None
    assert set(result) >= {
        "software",
        "revisions",
        "unavailable",
        "assets",
        "cohort",
        "configuration",
        "solar",
        "bootstrap",
        "metric_definitions",
        "limitations",
    }
    assert "nsb_bundled_asset_checksums" in result["unavailable"]
    assert result["bootstrap"]["seed"] == 182
    assert result["bootstrap"]["repetitions"] == 2000
    assert "/private/" not in json.dumps(result)
    assert "d" * 40 not in json.dumps(result)
    assert "private machine" not in json.dumps(result)
    monkeypatch.setitem(ns, "selection", {})
    assert ns["receipt_provenance"]()["cohort"]["identity_sha256"] is None


@pytest.mark.parametrize(
    "problem",
    [
        "evaluation_prediction",
        "observed",
        "calibration_baseline",
        "aggregate_mae",
        "boolean_metric",
        "boolean_count",
        "per_night",
        "night_weighted",
        "paired_difference",
        "paired_interval",
        "individual_interval",
        "conditional",
        "conditional_interval",
        "condition_metadata",
        "solar_metadata",
        "missing_metric_field",
        "extra_metric_field",
        "interpretation",
    ],
)
@pytest.mark.parametrize("scenario", ["native", "matched"])
def test_stale_scientific_results_invalidate_manifest(
    tmp_path, campaign, problem, scenario
):
    export_receipts(tmp_path, **campaign)
    aggregate = campaign["metrics"][scenario]
    first_pair = next(iter(aggregate["paired"].values()))
    populated = campaign["conditional_metrics"][scenario]["Airmass [1, 1.25]"]
    if problem == "evaluation_prediction":
        campaign["predictions"][scenario]["NSB Automatic"][2]["total"] += 1
    elif problem == "observed":
        campaign["rows"][2]["observed"] += 1
    elif problem == "calibration_baseline":
        campaign["rows"][0]["observed"] += 1
    elif problem == "boolean_metric":
        aggregate["models"]["baseline"]["mae"] = False
    elif problem == "boolean_count":
        aggregate["per_night"][2]["NSB Automatic"]["n"] = True
    elif problem == "aggregate_mae":
        aggregate["models"]["NSB Automatic"]["mae"] += 0.01
    elif problem == "per_night":
        aggregate["per_night"][1]["NSB Automatic"]["mean_signed_error"] += 0.01
    elif problem == "night_weighted":
        aggregate["models"]["NSB Automatic"]["night_weighted_mae"] += 0.01
    elif problem == "paired_difference":
        first_pair["bias_difference"] += 0.01
    elif problem == "paired_interval":
        first_pair["relative_mae_ci95"][0] += 0.01
    elif problem == "individual_interval":
        aggregate["models"]["NSB Automatic"]["bias_ci95"][1] += 0.01
    elif problem == "conditional":
        populated["models"]["NSB Automatic"]["mae"] += 0.01
    elif problem == "conditional_interval":
        next(iter(populated["paired"].values()))["bias_ci95"][0] += 0.01
    elif problem == "condition_metadata":
        # Export must rebuild masks from current rows, not use cached notebook masks.
        campaign["rows"][2]["airmass"] = 1.1
    elif problem == "solar_metadata":
        campaign["rows"][2]["f27"] = 100.0
    elif problem == "missing_metric_field":
        del aggregate["models"]["NSB Automatic"]["mae"]
    elif problem == "extra_metric_field":
        aggregate["models"]["NSB Automatic"]["invented_metric"] = 1.0
    elif problem == "interpretation":
        first_pair["interpretation"] = "unjustified scientific claim"
    before = namespace["receipt_json"](campaign)
    with pytest.raises(ValueError, match="Inconsistent receipt metrics"):
        export_receipts(tmp_path, **campaign)
    assert not (tmp_path / "manifest.json").exists()
    assert namespace["receipt_json"](campaign) == before


@pytest.mark.parametrize(
    "problem",
    [
        "night",
        "partition",
        "id",
        "order",
        "wrong_hash",
        "missing_hash",
        "missing_cohort",
        "null_cohort",
        "null_hash",
        "short_hash",
        "nonhex_hash",
        "nonstring_hash",
        "null_provenance",
    ],
)
def test_cohort_identity_rechecked_on_every_export(tmp_path, campaign, problem):
    export_receipts(tmp_path, **campaign)
    cohort = campaign["provenance"]["cohort"]
    if problem == "night":
        campaign["rows"][2]["night"] = 100
    elif problem == "partition":
        # Change a whole night: it remains disjoint and preserves evaluation count.
        campaign["rows"][0]["split"] = campaign["rows"][1]["split"] = "evaluation"
        campaign["rows"][2]["split"] = campaign["rows"][3]["split"] = "calibration"
    elif problem == "id":
        campaign["rows"][2]["id"] = "changed-id"
        for scenario in campaign["predictions"].values():
            for records in scenario.values():
                records[2]["id"] = "changed-id"
    elif problem == "order":
        campaign["rows"][2:4] = reversed(campaign["rows"][2:4])
    elif problem == "wrong_hash":
        cohort["identity_sha256"] = "0" * 64
    elif problem == "missing_hash":
        del cohort["identity_sha256"]
    elif problem == "missing_cohort":
        del campaign["provenance"]["cohort"]
    elif problem == "null_cohort":
        campaign["provenance"]["cohort"] = None
    elif problem == "null_hash":
        cohort["identity_sha256"] = None
    elif problem == "short_hash":
        cohort["identity_sha256"] = "0" * 63
    elif problem == "nonhex_hash":
        cohort["identity_sha256"] = "z" * 64
    elif problem == "nonstring_hash":
        cohort["identity_sha256"] = 1
    elif problem == "null_provenance":
        campaign["provenance"] = None
    with pytest.raises(ValueError, match="cohort identity|cohort identity_sha256"):
        export_receipts(tmp_path, **campaign)
    assert not (tmp_path / "manifest.json").exists()


def test_registered_identity_encoding_and_nonmutating_validation(tmp_path, campaign):
    # Independent encoding oracle (not the shared identity helper).
    encoded = "\n".join(
        f"{r['id']}:{r['night']}:{r['split']}" for r in campaign["rows"]
    ).encode("utf-8")
    assert (
        campaign["provenance"]["cohort"]["identity_sha256"]
        == hashlib.sha256(encoded).hexdigest()
    )
    for result in campaign["metrics"].values():
        for pair in result["paired"].values():
            pair["interpretation"] = namespace["paired_interpretation"](
                pair["relative_mae_ci95"]
            )
    before = namespace["receipt_json"](campaign)
    export_receipts(tmp_path, **campaign)
    assert namespace["receipt_json"](campaign) == before


def test_roundoff_tolerance_is_relative_and_tight(tmp_path, campaign):
    metric = campaign["metrics"]["native"]["models"]["NSB Automatic"]
    metric["mae"] = np.nextafter(metric["mae"], np.inf)
    export_receipts(
        tmp_path, **campaign
    )  # One representational rounding step is accepted.
    metric["mae"] *= 1 + 1e-12
    with pytest.raises(ValueError, match="Inconsistent receipt metrics"):
        export_receipts(tmp_path, **campaign)
    assert not (tmp_path / "manifest.json").exists()
    with pytest.raises(ValueError):
        namespace["validate_receipt_metrics"](1e-30, 0.0, "zero bias")


@pytest.mark.parametrize(
    "problem", ["duplicate_id", "invalid_partition", "overlapping_nights"]
)
def test_existing_cohort_checks_retained_with_matching_hash(
    tmp_path, campaign, problem
):
    export_receipts(tmp_path, **campaign)
    if problem == "duplicate_id":
        campaign["rows"][1]["id"] = campaign["rows"][0]["id"]
    elif problem == "invalid_partition":
        campaign["rows"][0]["split"] = "holdout"
    else:
        campaign["rows"][0]["night"] = 1
    campaign["provenance"]["cohort"]["identity_sha256"] = namespace["cohort_identity"](
        campaign["rows"]
    )
    with pytest.raises(
        ValueError, match="Unique nonempty|Invalid cohort partition|Disjoint nonempty"
    ):
        export_receipts(tmp_path, **campaign)
    assert not (tmp_path / "manifest.json").exists()
