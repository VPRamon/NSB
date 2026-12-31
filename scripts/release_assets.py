#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
"""Verify NSB release artifacts, checksums, and publication state."""

import argparse
import gzip
import hashlib
import json
import plistlib
import re
import shutil
import stat
import struct
import tarfile
from contextlib import contextmanager
from email.parser import BytesParser
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen
from zipfile import BadZipFile, ZipFile

TAG_PATTERN = re.compile(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\Z")
SECTION_PATTERN = re.compile(r"^## \[([^\]]+)\](?:[ \t]+[^\n]*)?$", re.MULTILINE)
TARGETS = {"linux-x86_64", "linux-aarch64", "macos-x86_64", "macos-arm64", "windows-amd64"}

ROOT = Path(__file__).resolve().parents[1]
NATIVE_PLATFORMS = (
    "linux-x86_64", "linux-aarch64", "windows-x86_64", "macos-x86_64", "macos-aarch64",
)
NATIVE_PROGRAMS = ("nsb-cli", "nsb")
NOTICES = ("LICENSE", "THIRD_PARTY_NOTICES.md", "AIRGLOW_DATA_NOTICES.md", "STARLIGHT_DATA_NOTICES.md")
NATIVE_DOCS = (*NOTICES, "README.md", "DEPENDENCY_NOTICES.txt", "RUST_RUNTIME_NOTICES.html")


def native_archive_name(program, tag, platform):
    version_for(tag)
    extension = "zip" if platform.startswith("windows-") else "tar.gz"
    return f"{program}-{tag}-{platform}.{extension}"


def native_executable(program, platform):
    if program == "nsb" and platform.startswith("macos-"):
        return "nsb/NSB.app/Contents/MacOS/nsb"
    suffix = ".exe" if platform.startswith("windows-") else ""
    return f"{program}/{program}{suffix}"


def _check_member(name, kind, seen):
    components = name.split("/")
    if ("\\" in name or ":" in name or any(ord(char) < 32 for char in name)
            or any(part in {"", ".", ".."} for part in components)):
        raise ValueError(f"unsafe archive path: {name!r}")
    if name.casefold() in seen:
        raise ValueError(f"duplicate archive path: {name}")
    seen.add(name.casefold())
    if kind not in {stat.S_IFREG, stat.S_IFDIR, 0}:
        raise ValueError(f"unsafe archive member type: {name}")


@contextmanager
def archive_contents(path):
    """Yield named regular files and their modes without extracting any paths."""
    seen = set()
    files = {}
    directories = set()
    if path.suffix in {".zip", ".whl"}:
        with ZipFile(path) as archive:
            for entry in archive.infolist():
                name = entry.filename.removesuffix("/")
                mode = entry.external_attr >> 16
                _check_member(name, stat.S_IFMT(mode), seen)
                if entry.is_dir():
                    directories.add(name)
                else:
                    files[name] = (entry, mode)
            if (bad := archive.testzip()) is not None:
                raise ValueError(f"invalid ZIP CRC: {bad}")
            yield files, directories, lambda name: archive.read(files[name][0])
    else:
        # tarfile can stop at the end-of-archive marker without checking the gzip trailer.
        with gzip.open(path, "rb") as stream:
            while stream.read(1024 * 1024):
                pass
        with tarfile.open(path, "r:gz") as archive:
            for entry in archive:
                if not (entry.isfile() or entry.isdir()):
                    raise ValueError(f"unsafe archive member type: {entry.name}")
                _check_member(entry.name, 0, seen)
                if entry.isdir():
                    directories.add(entry.name)
                else:
                    files[entry.name] = (entry, entry.mode)

            def read(name):
                with archive.extractfile(files[name][0]) as stream:
                    return stream.read()

            yield files, directories, read


def verify_binary_platform(binary, platform, program):
    system, arch = platform.split("-")
    if system == "linux":
        machine = 62 if arch == "x86_64" else 183
        valid = binary.startswith(b"\x7fELF\x02\x01") and binary[18:20] == struct.pack("<H", machine)
    elif system == "macos":
        cpu = 0x01000007 if arch == "x86_64" else 0x0100000C
        valid = binary.startswith(struct.pack("<II", 0xFEEDFACF, cpu))
    else:
        offset = int.from_bytes(binary[60:64], "little")
        subsystem = 2 if program == "nsb" else 3
        valid = (binary.startswith(b"MZ") and offset >= 64
                 and binary[offset:offset + 6] == b"PE\0\0\x64\x86"
                 and binary[offset + 24:offset + 26] == b"\x0b\x02"
                 and binary[offset + 92:offset + 94] == struct.pack("<H", subsystem))
    if not valid:
        raise ValueError(f"wrong executable format, architecture or subsystem: {program} ({platform})")


def verify_native_archive(path, program, tag, platform, source=ROOT, extract_to=None, *, commit=None):
    if path.name != native_archive_name(program, tag, platform):
        raise ValueError(f"unexpected native archive: {path.name}")
    executable = native_executable(program, platform)
    docs = {f"{program}/{file}" for file in NATIVE_DOCS}
    expected = docs | {executable}
    musl = program == "nsb-cli" and platform.startswith("linux-")
    if musl:
        expected.add(f"{program}/MUSL_COPYRIGHT")
    if "/NSB.app/" in executable:
        expected.add("nsb/NSB.app/Contents/Info.plist")
    allowed_dirs = {parent.as_posix() for name in expected for parent in Path(name).parents} - {"."}
    with archive_contents(path) as (files, directories, read):
        if files.keys() != expected or not directories <= allowed_dirs:
            raise ValueError(f"{path.name}: unexpected or missing archive members: "
                             f"{sorted(files.keys() ^ expected | (directories - allowed_dirs))}")
        if not platform.startswith("windows-") and files[executable][1] & 0o111 != 0o111:
            raise ValueError(f"{path.name}: missing executable permissions")
        for notice in NOTICES:
            if read(f"{program}/{notice}") != (source / "crates/nsb" / notice).read_bytes().replace(b"\r\n", b"\n"):
                raise ValueError(f"{path.name}: wrong notice contents: {notice}")
        if musl and read(f"{program}/MUSL_COPYRIGHT") != (
            source / "scripts/licenses/musl-1.2.5.COPYRIGHT"
        ).read_bytes():
            raise ValueError(f"{path.name}: wrong MUSL notice")
        readme = read(f"{program}/README.md")
        if commit and f"(commit `{commit}`)".encode() not in readme:
            raise ValueError(f"{path.name}: wrong source commit")
        if (f"/tree/{tag}".encode() not in readme
                or not read(f"{program}/DEPENDENCY_NOTICES.txt").strip()
                or b"Copyright notices for The Rust Standard Library" not in read(f"{program}/RUST_RUNTIME_NOTICES.html")):
            raise ValueError(f"{path.name}: missing release documentation")
        if "/NSB.app/" in executable:
            plist = plistlib.loads(read("nsb/NSB.app/Contents/Info.plist"))
            if (plist.get("CFBundleExecutable") != program or plist.get("CFBundlePackageType") != "APPL"
                    or plist.get("CFBundleShortVersionString") != version_for(tag)
                    or plist.get("CFBundleVersion") != version_for(tag)
                    or plist.get("LSMinimumSystemVersion") != "13.0"):
                raise ValueError(f"{path.name}: wrong macOS bundle metadata")
        verify_binary_platform(read(executable), platform, program)
        if extract_to is not None:
            for name in sorted(expected):
                target = extract_to / name
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(read(name))
                target.chmod(0o755 if name == executable else 0o644)
    return path


def native_inventory(tag):
    return {native_archive_name(program, tag, platform): (program, platform)
            for program in NATIVE_PROGRAMS for platform in NATIVE_PLATFORMS}


def verify_native_artifacts(directory, tag, source=ROOT, *, commit=None):
    files = {path.name: path for path in directory.iterdir()}
    expected = native_inventory(tag)
    if files.keys() != expected.keys() or any(not p.is_file() or p.is_symlink() for p in files.values()):
        raise ValueError(f"native inventory mismatch: {sorted(files.keys() ^ expected.keys())}")
    return [verify_native_archive(files[name], program, tag, platform, source, commit=commit)
            for name, (program, platform) in sorted(expected.items())]


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def checksum_bytes(files):
    return "".join(f"{sha256(path)}  {path.name}\n"
                   for path in sorted(files, key=lambda p: p.name)).encode("ascii")


def collect_workflow_artifacts(downloads, output, tag, *, native):
    groups = ({f"native-{program}-{platform}" for program in NATIVE_PROGRAMS
               for platform in NATIVE_PLATFORMS} if native else
              {f"wheels-{platform}" for platform in NATIVE_PLATFORMS} | {"sdist"})
    entries = {path.name: path for path in downloads.iterdir()}
    if entries.keys() != groups:
        raise ValueError(f"unexpected Actions artifact groups: {sorted(entries.keys() ^ groups)}")
    output.mkdir(parents=True, exist_ok=False)
    for group, directory in sorted(entries.items()):
        members = list(directory.iterdir())
        if len(members) != 1 or not members[0].is_file() or members[0].is_symlink():
            raise ValueError(f"expected exactly one file in {group}")
        file = members[0]
        if native:
            expected = next((name for name, (program, platform) in native_inventory(tag).items()
                             if group == f"native-{program}-{platform}"))
            if file.name != expected:
                raise ValueError(f"unexpected file in {group}: {file.name}")
        target = output / file.name
        with file.open("rb") as source, target.open("xb") as destination:
            shutil.copyfileobj(source, destination)


def assemble_release(python_dir, native_dir, output, tag, *, commit=None):
    files = verify_artifacts(python_dir, tag) + verify_native_artifacts(native_dir, tag, commit=commit)
    output.mkdir(parents=True, exist_ok=False)
    for artifact in files:
        shutil.copyfile(artifact, output / artifact.name)
    (output / "SHA256SUMS").write_bytes(checksum_bytes(files))


def verify_release(directory, tag, source=ROOT, *, published=False, missing_sdist=False, commit=None):
    inventory = {path.name: path for path in directory.iterdir()}
    if len(inventory) != 17 or any(not p.is_file() or p.is_symlink() for p in inventory.values()):
        raise ValueError("expected exactly 17 regular release assets")
    checksums = inventory.pop("SHA256SUMS", None)
    if checksums is None or checksums.read_bytes() != checksum_bytes(inventory.values()):
        raise ValueError("release SHA256SUMS mismatch")
    for name, (program, platform) in native_inventory(tag).items():
        if name not in inventory:
            raise ValueError(f"missing native release asset: {name}")
        verify_native_archive(inventory.pop(name), program, tag, platform, source, commit=commit)
    files = verify_python_files(sorted(inventory.values()), tag)
    if published or missing_sdist:
        verify_published(files, tag, missing_sdist=missing_sdist)
    return files


def version_for(tag):
    match = TAG_PATTERN.fullmatch(tag)
    if match is None:
        raise ValueError(f"invalid release tag: {tag!r}")
    return ".".join(match.groups())


def extract_notes(changelog, tag):
    version = version_for(tag)
    sections = list(SECTION_PATTERN.finditer(changelog))
    matches = [i for i, match in enumerate(sections) if match.group(1) == version]
    if len(matches) != 1:
        raise ValueError(f"expected exactly one changelog section for {version}; found {len(matches)}")
    idx = matches[0]
    start = sections[idx].end()
    end = sections[idx + 1].start() if idx + 1 < len(sections) else len(changelog)
    text = changelog[start:end].strip()
    if not any(line.strip() and not line.lstrip().startswith("#") for line in text.splitlines()):
        raise ValueError(f"empty changelog section for {version}")
    return text + "\n"


def _platform(filename):
    suffix = filename.rsplit("-", 1)[-1]
    if not suffix.endswith(".whl"):
        raise ValueError(f"invalid wheel extension: {filename}")
    part = suffix[:-4]
    if part.startswith("manylinux_") and part.endswith("_x86_64"):
        return "linux-x86_64"
    if part.startswith("manylinux_") and part.endswith("_aarch64"):
        return "linux-aarch64"
    if part.startswith("macosx_") and part.endswith("_x86_64"):
        return "macos-x86_64"
    if part.startswith("macosx_") and part.endswith("_arm64"):
        return "macos-arm64"
    if part == "win_amd64":
        return "windows-amd64"
    raise ValueError(f"unrecognized platform: {filename}")


def verify_artifacts(directory, tag):
    return verify_python_files(sorted(Path(directory).iterdir()), tag)


def verify_python_files(files, tag):
    version = version_for(tag)
    wheels = [p for p in files if p.suffix == ".whl"]
    sdists = [p for p in files if p.name.endswith(".tar.gz")]
    if len(files) != 6 or len(wheels) != 5 or len(sdists) != 1 or any(not p.is_file() or p.is_symlink() for p in files):
        raise ValueError("expected exactly five wheels and one sdist, without extra files")
    targets = set()
    for wheel in wheels:
        if not wheel.name.startswith(f"nsb_py-{version}-cp310-abi3-"):
            raise ValueError(f"unexpected wheel tag/version: {wheel.name}")
        target = _platform(wheel.name)
        if target in targets:
            raise ValueError(f"duplicate wheel target: {target}")
        targets.add(target)
        with archive_contents(wheel) as (entries, _, read):
            members = [n for n in entries if n.endswith(".dist-info/METADATA")]
            if len(members) != 1 or not members[0].startswith(f"nsb_py-{version}.dist-info/"):
                raise ValueError(f"missing/ambiguous wheel metadata: {wheel.name}")
            metadata = BytesParser().parsebytes(read(members[0]))
            if metadata.get("Name") != "nsb-py" or metadata.get("Version") != version:
                raise ValueError(f"incorrect wheel metadata: {wheel.name}")
    if targets != TARGETS:
        raise ValueError(f"missing wheel target(s): {sorted(TARGETS - targets)}")
    sdist = sdists[0]
    if sdist.name != f"nsb_py-{version}.tar.gz":
        raise ValueError(f"unexpected sdist name: {sdist.name}")
    with archive_contents(sdist) as (entries, _, read):
        member = f"nsb_py-{version}/PKG-INFO"
        if member not in entries:
            raise ValueError("missing sdist PKG-INFO")
        metadata = BytesParser().parsebytes(read(member))
        if metadata.get("Name") != "nsb-py" or metadata.get("Version") != version:
            raise ValueError("incorrect sdist metadata")
    return files


def verify_github_release(release, files, tag, notes):
    expected = {(path.name, path.stat().st_size, f"sha256:{sha256(path)}") for path in files}
    assets = release["assets"]
    actual = {(item["name"], item["size"], item["digest"]) for item in assets if item["state"] == "uploaded"}
    if (actual != expected or len(assets) != len(expected)
            or release["name"] != f"NSB {tag}" or release["tag_name"] != tag
            or release["draft"] or release["prerelease"]
            or release["body"].strip() != notes.strip()):
        raise ValueError("Existing GitHub Release differs from verified notes/assets; refusing overwrite")


def verify_ci_run(data, sha):
    """Require completed CI on the exact main-branch commit before tagging."""
    if re.fullmatch(r"[0-9a-f]{40}", sha) is None:
        raise ValueError("invalid release commit SHA")
    for run in data.get("workflow_runs", []):
        if (run.get("head_sha") == sha and run.get("head_branch") == "main"
                and run.get("event") == "push" and run.get("status") == "completed"
                and run.get("conclusion") == "success"):
            return run["html_url"]
    raise ValueError(f"no successful main-branch CI for release commit {sha}")


def verify_initial_sources(run, tag_sha, main_runs, main_sha):
    """Bind the native download to a successful push of the tagged commit."""
    if run.get("path") != ".github/workflows/ci.yml":
        raise ValueError("native artifacts must come from ci.yml")
    verify_ci_run({"workflow_runs": [run]}, tag_sha)
    main_ci = [item for item in main_runs["workflow_runs"] if item.get("path") == ".github/workflows/ci.yml"]
    verify_ci_run({"workflow_runs": main_ci}, main_sha)


def require_unpublished(tag, repository, get_json):
    version = version_for(tag)
    for endpoint in (
        f"https://crates.io/api/v1/crates/nsb/{version}",
        f"https://pypi.org/pypi/nsb-py/{version}/json",
        f"https://api.github.com/repos/{repository}/releases/tags/{tag}",
    ):
        try:
            get_json(endpoint)
        except HTTPError as error:
            error.close()
            if error.code == 404:
                continue
            raise
        raise ValueError(f"{tag} already exists at {endpoint}")


def verify_initial_origin(run, tag, sha, receipt, jobs=None):
    """A dispatch runs on main, so its head SHA identifies the workflow, not the tag."""
    if (run.get("event") != "workflow_dispatch" or run.get("head_branch") != "main"
            or run.get("path") != ".github/workflows/publish.yml"
            or run.get("status") != "completed"
            or receipt != {"mode": "initial-release", "tag": tag, "sha": sha}):
        raise ValueError("initial release receipt does not match the tagged commit")
    if jobs is not None:
        required = {"Validate release", "Verify the full release before publishing"}
        for name in required:
            results = [job["conclusion"] for job in jobs["jobs"] if job["name"] == name]
            if results != ["success"]:
                raise ValueError(f"unverified original release job: {name}")


def _get_json(url):
    request = Request(url, headers={"User-Agent": "NSB-release-verifier (https://github.com/VPRamon/NSB)"})
    with urlopen(request, timeout=30) as response:
        return json.load(response)


def verify_published(files, tag, get_json=_get_json, *, missing_sdist=False):
    """Require matching registry version and the exact six already-published bytes."""
    version = version_for(tag)
    crate = get_json(f"https://crates.io/api/v1/crates/nsb/{version}")
    if crate.get("version", {}).get("num") != version or crate["version"].get("yanked"):
        raise ValueError(f"nsb {version} is absent or yanked on crates.io")
    data = get_json(f"https://pypi.org/pypi/nsb-py/{version}/json")
    published = data["urls"]
    if missing_sdist:
        files = [path for path in files if path.suffix == ".whl"]
    expected = {p.name for p in files}
    names = [entry["filename"] for entry in published]
    if len(names) != len(set(names)) or set(names) != expected:
        raise ValueError(f"PyPI artifact inventory mismatch: {set(names) ^ expected}")
    by_name = {entry["filename"]: entry for entry in published}
    for file in files:
        digest = sha256(file)
        if digest != by_name[file.name]["digests"]["sha256"]:
            raise ValueError(f"PyPI SHA-256 mismatch: {file.name}")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    notes = commands.add_parser("notes")
    notes.add_argument("--tag", required=True)
    notes.add_argument("--changelog", type=Path, required=True)
    notes.add_argument("--output", type=Path, required=True)
    verify = commands.add_parser("verify")
    verify.add_argument("--tag", required=True)
    verify.add_argument("--dist", type=Path, required=True)
    verify.add_argument("--published", action="store_true")
    native = commands.add_parser("verify-native")
    native.add_argument("--tag", required=True)
    native.add_argument("--dist", type=Path, required=True)
    native.add_argument("--commit")
    collect = commands.add_parser("collect")
    collect.add_argument("--tag", required=True)
    collect.add_argument("--downloads", type=Path, required=True)
    collect.add_argument("--output", type=Path, required=True)
    collect.add_argument("--native", action="store_true")
    assemble = commands.add_parser("assemble")
    assemble.add_argument("--tag", required=True)
    assemble.add_argument("--python", type=Path, required=True)
    assemble.add_argument("--native", type=Path, required=True)
    assemble.add_argument("--output", type=Path, required=True)
    assemble.add_argument("--commit")
    release = commands.add_parser("verify-release")
    release.add_argument("--tag", required=True)
    release.add_argument("--dist", type=Path, required=True)
    release.add_argument("--source", type=Path, default=ROOT)
    release.add_argument("--commit")
    release.add_argument("--python-out", type=Path)
    state = release.add_mutually_exclusive_group()
    state.add_argument("--published", action="store_true")
    state.add_argument("--missing-sdist", action="store_true")
    github = commands.add_parser("verify-github")
    github.add_argument("--tag", required=True)
    github.add_argument("--dist", type=Path, required=True)
    github.add_argument("--notes", type=Path, required=True)
    github.add_argument("--release", type=Path, required=True)
    ci = commands.add_parser("ci")
    ci.add_argument("--sha", required=True)
    ci.add_argument("--runs", type=Path, required=True)
    initial = commands.add_parser("initial")
    initial.add_argument("--tag", required=True)
    initial.add_argument("--sha", required=True)
    initial.add_argument("--main-sha", required=True)
    initial.add_argument("--run", type=Path, required=True)
    initial.add_argument("--main-runs", type=Path, required=True)
    initial.add_argument("--repository", required=True)
    origin = commands.add_parser("initial-origin")
    origin.add_argument("--tag", required=True)
    origin.add_argument("--sha", required=True)
    origin.add_argument("--run", type=Path, required=True)
    origin.add_argument("--receipt", type=Path, required=True)
    origin.add_argument("--jobs", type=Path)
    args = parser.parse_args(argv)
    if args.command == "initial":
        verify_initial_sources(json.loads(args.run.read_text()), args.sha,
                               json.loads(args.main_runs.read_text()), args.main_sha)
        require_unpublished(args.tag, args.repository, _get_json)
    elif args.command == "initial-origin":
        verify_initial_origin(json.loads(args.run.read_text()), args.tag, args.sha,
                              json.loads(args.receipt.read_text()),
                              json.loads(args.jobs.read_text()) if args.jobs else None)
    elif args.command == "ci":
        print(verify_ci_run(json.loads(args.runs.read_text()), args.sha))
    elif args.command == "notes":
        args.output.write_text(extract_notes(args.changelog.read_text(encoding="utf-8"), args.tag), encoding="utf-8")
    elif args.command == "collect":
        collect_workflow_artifacts(args.downloads, args.output, args.tag, native=args.native)
    elif args.command == "assemble":
        assemble_release(args.python, args.native, args.output, args.tag, commit=args.commit)
    elif args.command == "verify-github":
        verify_github_release(json.loads(args.release.read_text(encoding="utf-8")),
                              list(args.dist.iterdir()), args.tag, args.notes.read_text(encoding="utf-8"))
    elif args.command == "verify-native":
        verify_native_artifacts(args.dist, args.tag, commit=args.commit)
    elif args.command == "verify-release":
        files = verify_release(args.dist, args.tag, args.source, published=args.published,
                               missing_sdist=args.missing_sdist, commit=args.commit)
        if args.python_out:
            args.python_out.mkdir(parents=True, exist_ok=False)
            for artifact in files:
                shutil.copyfile(artifact, args.python_out / artifact.name)
    else:
        files = verify_artifacts(args.dist, args.tag)
        if args.published:
            verify_published(files, args.tag)
        print(f"Verified {len(files)} distribution artifacts for {args.tag}")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, EOFError, KeyError, BadZipFile, tarfile.TarError, plistlib.InvalidFileException) as error:
        raise SystemExit(f"release validation failed: {error}") from error
