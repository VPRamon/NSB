#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
"""Package a native NSB build and exercise the executable from its archive."""

import argparse
import json
import math
import os
import plistlib
import re
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import uuid
from contextlib import contextmanager
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

from release_assets import (
    NATIVE_PLATFORMS, NATIVE_PROGRAMS, NOTICES, ROOT, native_archive_name,
    native_executable, sha256, verify_native_archive, version_for,
)

STARLIGHT_PATHS = {
    "compact-runtime-map-v1": "starlight_nside128.compact.release.bin",
    "compact-runtime-sidecar-v1": "starlight_nside128.compact.manifest.toml",
}


def runtime_assets():
    data = ROOT / "crates/nsb/data"
    registry = {}
    seen = set()
    for name in ("manifest.toml", "airglow-oxygen-manifest.toml"):
        manifest = tomllib.loads((data / name).read_text(encoding="utf-8"))
        if manifest["schema_version"] != 1:
            raise ValueError(f"unknown scientific asset schema: {name}")
        for asset in manifest["assets"]:
            path = asset["path"]
            if Path(path).name != path or path in seen:
                raise ValueError(f"invalid or duplicated asset path: {path}")
            seen.add(path)
            if asset.get("runtime_embedded"):
                terms = asset["license"].strip().casefold()
                if not terms or any(word in terms for word in ("unresolved", "not recorded", "pending")):
                    raise ValueError(f"unresolved redistribution terms for {path}")
                if sha256(data / path) != asset["sha256"]:
                    raise ValueError(f"scientific asset SHA-256 mismatch: {path}")
                registry[path] = asset["sha256"]
    decision_path = ROOT / (
        "docs/nsb_components/starlight/release-candidate/redistribution-review-decision-v1.json"
    )
    decision = json.loads(decision_path.read_text(encoding="utf-8"))
    if decision["decision"] != "approved_with_conditions" or decision["schema_version"] != 1:
        raise ValueError("unexpected Starlight approval policy")
    pinned = {entry["id"]: entry for entry in decision["pinned_artifacts"]}
    for kind, path in STARLIGHT_PATHS.items():
        artifact = pinned[kind]
        if "github_release" not in artifact["approved_channels"] or registry[path] != artifact["sha256"]:
            raise ValueError(f"Starlight is not approved for GitHub Releases: {path}")
    for condition in decision["conditions"]:
        verifier = condition["verifier"]
        if (verifier["type"] != "repository_file_sha256"
                or sha256(ROOT / verifier["path"]) != verifier["sha256"]):
            raise ValueError(f"unmet Starlight condition: {condition['id']}")
    return registry


def dependency_notices(crate, target):
    packages = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target],
        cwd=ROOT, text=True,
    ))["packages"]
    selected = subprocess.check_output(
        ["cargo", "tree", "--locked", "-p", crate, "--target", target,
         "--edges", "normal", "--prefix", "none", "--format", "{p}"],
        cwd=ROOT, text=True,
    ).splitlines()
    identities = {tuple(line.split()[:2]) for line in selected}
    lines = ["Third-party Cargo dependencies and included attribution files\n"]
    for package in sorted(packages, key=lambda p: (p["name"], p["version"])):
        name, version = package["name"], package["version"]
        if not package["source"] or (name, f"v{version}") not in identities:
            continue
        if name in {"pyo3", "siderust-py", "tempoch-py"}:
            raise ValueError(f"unexpected Python dependency in {crate}: {name}")
        source = Path(package["manifest_path"]).parent
        notices = {
            file for file in source.iterdir() if file.is_file()
            and re.match(r"^(licen[cs]e|copying|copyright|notice|authors)(?:[._-]|$)", file.name, re.I)
        }
        if package["license_file"]:
            notices.add(source / package["license_file"])
        if name == "epaint_default_fonts":
            notices.update((source / "fonts").glob("*.txt"))
        lines.append(f"\n{name} {version} — {package['license'] or package['license_file']}\n"
                     f"https://crates.io/crates/{name}/{version}\n")
        for file in sorted(notices):
            lines.append(f"\n--- {file.relative_to(source).as_posix()} ---\n")
            lines.append(file.read_text(encoding="utf-8-sig", errors="replace"))
            lines.append("\n")
    return "".join(lines)


def package_readme(program, tag, platform, commit):
    url = f"https://github.com/VPRamon/NSB/tree/{tag}"
    windows = platform.startswith("windows-")
    if program == "nsb-cli":
        run = r"`.\nsb-cli.exe --help` in PowerShell" if windows else "`./nsb-cli --help` in a terminal"
        install = f"Extract the complete archive to a directory of your choice. Open that directory and run {run}."
    elif platform.startswith("macos-"):
        install = "Extract the archive and open `NSB.app` in Finder. You can move the app to Applications."
    elif windows:
        install = "Extract the archive and double-click `nsb.exe`. Startup errors are written to `nsb-error-*.log` in your temporary directory."
    else:
        install = "Extract the archive and run `./nsb` from a graphical desktop session with working OpenGL."
    protection = ""
    if windows or platform.startswith("macos-"):
        protection = ("\nWindows SmartScreen may prompt about the unsigned executable."
                      if windows else "\nmacOS Gatekeeper may prompt about the app, which is not notarized.")
    return (
        f"# {program} {tag}\n\n"
        f"{install}\n{protection}\n\n"
        "The application runs offline. Keep the included licence and attribution files with the application. "
        "The MUSL notice, when present, is from musl 1.2.5 as used by the Rust distribution. "
        "See https://musl.libc.org/releases/ for upstream source.\n\n"
        "To uninstall, remove the extracted directory and any copy of the application you installed elsewhere.\n\n"
        f"Corresponding source and build instructions are available at {url} "
        f"(commit `{commit}`). Review the OS requirements in {url}/docs/user-guide/getting-started.md.\n"
    )


def package(args):
    payload = args.binary.read_bytes()
    for path in runtime_assets():
        if (ROOT / "crates/nsb/data" / path).read_bytes() not in payload:
            raise ValueError(f"approved asset bytes absent from {args.binary.name}: {path}")
    archive = args.dist / native_archive_name(args.program, args.tag, args.platform)
    archive.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        folder = root / args.program
        executable = root / native_executable(args.program, args.platform)
        executable.parent.mkdir(parents=True)
        executable.write_bytes(payload)
        executable.chmod(0o755)
        for notice in NOTICES:
            (folder / notice).write_bytes(
                (ROOT / "crates/nsb" / notice).read_bytes().replace(b"\r\n", b"\n")
            )
        commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
        (folder / "README.md").write_text(
            package_readme(args.program, args.tag, args.platform, commit), encoding="utf-8"
        )
        crate = "nsb-cli" if args.program == "nsb-cli" else "nsb-gui"
        (folder / "DEPENDENCY_NOTICES.txt").write_text(dependency_notices(crate, args.target), encoding="utf-8")
        sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
        shutil.copyfile(sysroot / "share/doc/rust/COPYRIGHT-library.html",
                        folder / "RUST_RUNTIME_NOTICES.html")
        if args.target.endswith("-linux-musl"):
            shutil.copyfile(ROOT / "scripts/licenses/musl-1.2.5.COPYRIGHT", folder / "MUSL_COPYRIGHT")
        if "/NSB.app/" in executable.as_posix():
            plist = executable.parent.parent / "Info.plist"
            plist.write_bytes(plistlib.dumps({
                "CFBundleIdentifier": "org.siderust.nsb",
                "CFBundleName": "NSB",
                "CFBundleExecutable": "nsb",
                "CFBundlePackageType": "APPL",
                "CFBundleShortVersionString": version_for(args.tag),
                "CFBundleVersion": version_for(args.tag),
                "LSMinimumSystemVersion": "13.0",
                "NSHighResolutionCapable": True,
            }))
        if archive.suffix == ".zip":
            with ZipFile(archive, "x", compression=ZIP_DEFLATED) as output:
                for file in sorted(folder.rglob("*")):
                    if file.is_file():
                        output.write(file, file.relative_to(root).as_posix())
        else:
            with tarfile.open(archive, "x:gz") as output:
                output.add(folder, arcname=args.program)
    print(archive)


def audit_binary(binary, program, platform):
    def run(*command):
        report = subprocess.check_output(command, text=True, stderr=subprocess.STDOUT)
        print(report, end="")
        return report

    if platform.startswith("linux-"):
        run("file", binary)
        segments = run("readelf", "-lW", binary)
        dynamic = run("readelf", "-dW", binary)
        if program == "nsb-cli":
            report = subprocess.run(["ldd", binary], capture_output=True, text=True)
            print(report.stdout + report.stderr, end="")
            if "INTERP" in segments or "(NEEDED)" in dynamic:
                raise ValueError("the MUSL CLI has dynamic runtime dependencies")
        else:
            if "not found" in run("ldd", binary):
                raise ValueError("the GUI has missing runtime dependencies")
            versions = run("readelf", "--version-info", binary)
            if any(tuple(map(int, v.split("."))) > (2, 39)
                   for v in re.findall(r"Name: GLIBC_(\d+(?:\.\d+)+)", versions)):
                raise ValueError("the GUI requires glibc newer than 2.39")
    elif platform.startswith("macos-"):
        run("otool", "-L", binary)
        build = run("vtool", "-show-build", binary)
        if not re.search(r"^\s*minos\s+13\.0(?:\.0)?\s*$", build, re.MULTILINE):
            raise ValueError("unexpected macOS deployment target")
    else:
        vswhere = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft Visual Studio/Installer/vswhere.exe"
        installation = Path(subprocess.check_output(
            [vswhere, "-latest", "-products", "*", "-property", "installationPath"], text=True
        ).strip())
        dumpbin = sorted(installation.glob("VC/Tools/MSVC/*/bin/Hostx64/x64/dumpbin.exe"))[-1]
        report = run(dumpbin, "/DEPENDENTS", binary)
        if re.search(r"\b(?:vcruntime|msvcp|python)\w*\.dll", report, re.I):
            raise ValueError("unexpected Visual C++ redistributable or Python dependency")


@contextmanager
def windows_offline(binary, enabled):
    if not enabled:
        yield
        return
    environment = dict(os.environ, NSB_SMOKE_FIREWALL_RULE=f"NSB smoke test {uuid.uuid4()}",
                       NSB_SMOKE_BINARY=str(binary))
    powershell = ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command"]
    subprocess.run([
        *powershell,
        "New-NetFirewallRule -DisplayName $env:NSB_SMOKE_FIREWALL_RULE -Direction Outbound "
        "-Action Block -Program $env:NSB_SMOKE_BINARY -ErrorAction Stop | Out-Null",
    ], check=True, env=environment)
    try:
        yield
    finally:
        subprocess.run([
            *powershell,
            "Remove-NetFirewallRule -DisplayName $env:NSB_SMOKE_FIREWALL_RULE -ErrorAction Stop",
        ], check=True, env=environment)


def smoke(args):
    archive = args.dist / native_archive_name(args.program, args.tag, args.platform)
    # The Windows runner's default TEMP can contain an 8.3 username alias.
    # Firewall program filters require the full executable path.
    parent = os.environ.get("RUNNER_TEMP") if args.windows_offline else None
    with tempfile.TemporaryDirectory(prefix="NSB installed package ", dir=parent) as temporary:
        root = Path(temporary).resolve(strict=True)
        verify_native_archive(archive, args.program, args.tag, args.platform, extract_to=root)
        binary = root / native_executable(args.program, args.platform)
        audit_binary(binary, args.program, args.platform)
        env = os.environ.copy()
        env["PATH"] = str(root)
        for variable in ("HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "XDG_DATA_HOME", "XDG_CONFIG_HOME"):
            directory = root / variable
            directory.mkdir()
            env[variable] = str(directory)
        if args.program == "nsb" and args.mesa:
            for file in args.mesa.glob("*.dll"):
                shutil.copyfile(file, binary.parent / file.name)
            env["GALLIUM_DRIVER"] = "llvmpipe"

        with windows_offline(binary, args.windows_offline):
            smoke_executable(args, root, binary, env)


def smoke_executable(args, root, binary, env):
    def run(*options, environment=env):
        result = subprocess.run(
            [binary, *options], cwd=root, env=environment, timeout=180, text=True,
            capture_output=True,
        )
        if result.returncode:
            raise RuntimeError(f"{binary.name} exited {result.returncode}: {result.stderr}")
        return result.stdout.strip()

    headless = {key: value for key, value in env.items() if key not in {"DISPLAY", "WAYLAND_DISPLAY"}}
    if run("--version", environment=headless) != f"{args.program} {version_for(args.tag)}":
        raise ValueError(f"wrong installed version: {binary}")
    if args.program == "nsb":
        run("--smoke-test")
        return
    if "Usage: nsb-cli" not in run("--help"):
        raise ValueError("invalid CLI help")
    result = json.loads(run(
        "--format", "json", "point", "--time", "2026-06-19T03:00:00Z",
        "--site", "CTAO-S", "--site-profile", "cta-south",
        "--ra", "266.41683", "--dec", "-29.00781", "--components", "all",
    ))
    assets = {asset["path"]: asset["sha256"] for asset in result["version"]["data_assets"]}
    values = {row["name"]: row["integrated_ph_cm2_ns_sr"] for row in result["components"]}
    total = result["total"]["integrated_ph_cm2_ns_sr"]
    if (result["schema_version"] != "nsb-cli-point-json-v1"
            or any(assets.get(path) != digest for path, digest in runtime_assets().items())
            or values.keys() != {"airglow", "zodiacal", "moon", "starlight"}
            or any(not math.isfinite(value) or value < 0 for value in values.values())
            or total <= 0 or not math.isclose(total, sum(values.values()), rel_tol=1e-10)):
        raise ValueError("packaged CLI point result violates the scientific regression contract")


    # Use the same frozen composition fixture as the Rust/Python/CLI equivalence gate.
    fixtures = ROOT / "crates/nsb/tests/data/interfaces"
    inputs = json.loads((fixtures / "inputs.json").read_text(encoding="utf-8"))
    case = next(row for row in inputs["cases"] if row["id"] == "composition")
    expected = next(row for row in json.loads((fixtures / "expected.json").read_text(encoding="utf-8"))
                    if row["id"] == case["id"])
    coordinates = [value for flag, number in (inputs["observer"] | inputs["target"]).items()
                   for value in (f"--{flag}", str(number))]
    fixture = json.loads(run(
        "--format", "json", "point", "--time", inputs["time"], *coordinates,
        "--components", ",".join(case["components"]), "--site-profile", inputs["model"]["site_profile"],
        "--airglow-model", inputs["model"]["airglow_model"], "--solar-radio-flux-sfu", str(case["sfu"]),
        "--zodiacal-extinction", inputs["model"]["zodiacal_extinction"],
    ))
    results = {row["name"]: row["integrated_ph_cm2_ns_sr"] for row in fixture["components"]}
    if (results.keys() != expected["components"].keys()
            or any(not math.isclose(results[name], value, rel_tol=2e-12, abs_tol=1e-14)
                   for name, value in expected["components"].items())
            or not math.isclose(fixture["total"]["integrated_ph_cm2_ns_sr"], expected["total"],
                                rel_tol=2e-12, abs_tol=1e-14)):
        raise ValueError(f"packaged CLI does not match the {case['id']} interface fixture")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("package", "smoke"))
    parser.add_argument("--program", required=True, choices=NATIVE_PROGRAMS)
    parser.add_argument("--platform", required=True, choices=NATIVE_PLATFORMS)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--dist", type=Path, default=Path("dist/native"))
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--target")
    parser.add_argument("--mesa", type=Path)
    parser.add_argument("--windows-offline", action="store_true")
    args = parser.parse_args()
    version_for(args.tag)
    if args.command == "package":
        if args.binary is None or args.target is None:
            parser.error("package requires --binary and --target")
        package(args)
    else:
        smoke(args)


if __name__ == "__main__":
    main()
