# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Vallés Puig, Ramon
"""No-network release automation regressions."""
import hashlib
import importlib.util
import io
import plistlib
import struct
import tarfile
import tempfile
import unittest
from pathlib import Path
from urllib.error import HTTPError
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("release_assets", ROOT / "scripts/release_assets.py")
release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.dist = Path(temp.name)

    def artifacts(self, version="0.2.0"):
        platforms = ["manylinux_2_28_x86_64", "manylinux_2_28_aarch64",
                     "macosx_10_12_x86_64", "macosx_11_0_arm64", "win_amd64"]
        for platform in platforms:
            name = f"nsb_py-{version}-cp310-abi3-{platform}.whl"
            with ZipFile(self.dist / name, "w") as z:
                z.writestr(f"nsb_py-{version}.dist-info/METADATA",
                           f"Name: nsb-py\nVersion: {version}\n")
        with tarfile.open(self.dist / f"nsb_py-{version}.tar.gz", "w:gz") as z:
            data = f"Name: nsb-py\nVersion: {version}\n".encode()
            entry = tarfile.TarInfo(f"nsb_py-{version}/PKG-INFO")
            entry.size = len(data)
            z.addfile(entry, io.BytesIO(data))
        return release.verify_artifacts(self.dist, f"v{version}")


    def native_archive(self, program, platform, *, extra=None, omit=None, mode=0o755):
        tag = "v0.4.0"
        output = self.dist / release.native_archive_name(program, tag, platform)
        output.unlink(missing_ok=True)
        executable = release.native_executable(program, platform)
        system, arch = platform.split("-")
        if system == "linux":
            binary = b"\x7fELF\x02\x01" + bytes(12) + struct.pack("<H", 62 if arch == "x86_64" else 183)
        elif system == "macos":
            binary = struct.pack("<II", 0xFEEDFACF, 0x01000007 if arch == "x86_64" else 0x0100000C)
        else:
            binary = bytearray(160)
            struct.pack_into("<2s", binary, 0, b"MZ")
            struct.pack_into("<I", binary, 60, 64)
            struct.pack_into("<4sH", binary, 64, b"PE\0\0", 0x8664)
            struct.pack_into("<H", binary, 88, 0x020B)
            struct.pack_into("<H", binary, 156, 2 if program == "nsb" else 3)
        members = {executable: binary, f"{program}/README.md": b"https://github.com/VPRamon/NSB/tree/v0.4.0",
                   f"{program}/DEPENDENCY_NOTICES.txt": b"Dependency licences"}
        for name in release.NOTICES:
            members[f"{program}/{name}"] = (ROOT / "crates/nsb" / name).read_bytes()
        members[f"{program}/RUST_RUNTIME_NOTICES.html"] = b"Copyright notices for The Rust Standard Library"
        if program == "nsb-cli" and system == "linux":
            members[f"{program}/MUSL_COPYRIGHT"] = (ROOT / "scripts/licenses/musl-1.2.5.COPYRIGHT").read_bytes()
        if "/NSB.app/" in executable:
            members["nsb/NSB.app/Contents/Info.plist"] = plistlib.dumps({
                "CFBundleExecutable": "nsb", "CFBundlePackageType": "APPL",
                "CFBundleShortVersionString": "0.4.0", "CFBundleVersion": "0.4.0",
                "LSMinimumSystemVersion": "13.0",
            })
        if extra:
            members[extra] = b"unexpected"
        if omit:
            del members[omit]
        if output.suffix == ".zip":
            with ZipFile(output, "w") as archive:
                for name, payload in members.items():
                    archive.writestr(name, payload)
        else:
            with tarfile.open(output, "w:gz") as archive:
                for name, payload in members.items():
                    entry = tarfile.TarInfo(name)
                    entry.mode = mode if name == executable else 0o644
                    entry.size = len(payload)
                    archive.addfile(entry, io.BytesIO(payload))
        return output

    def test_native_archives_reject_invalid_entries(self):
        verify = lambda path: release.verify_native_archive(path, "nsb-cli", "v0.4.0", "linux-x86_64")
        for options, message in [
            ({"extra": "../bad"}, "unsafe archive path"),
            ({"extra": "nsb-cli/another-executable"}, "unexpected or missing"),
            ({"extra": "nsb-cli/license"}, "duplicate archive path"),
            ({"omit": "nsb-cli/STARLIGHT_DATA_NOTICES.md"}, "unexpected or missing"),
            ({"mode": 0o644}, "missing executable permissions"),
        ]:
            with self.subTest(options=options), self.assertRaisesRegex(ValueError, message):
                verify(self.native_archive("nsb-cli", "linux-x86_64", **options))
        path = self.native_archive("nsb-cli", "linux-x86_64")
        path.write_bytes(path.read_bytes()[:-6])
        with self.assertRaises(EOFError):
            verify(path)

    def test_native_archive_must_identify_the_tagged_commit(self):
        path = self.native_archive("nsb-cli", "linux-x86_64")
        with self.assertRaisesRegex(ValueError, "wrong source commit"):
            release.verify_native_archive(path, "nsb-cli", "v0.4.0", "linux-x86_64", commit="a" * 40)

    def test_complete_native_release_and_checksums(self):
        files = self.artifacts("0.4.0")
        for program in release.NATIVE_PROGRAMS:
            for platform in release.NATIVE_PLATFORMS:
                self.native_archive(program, platform)
        python = self.dist / "python"
        python.mkdir()
        for file in files:
            file.rename(python / file.name)
        native = self.dist / "native"
        native.mkdir()
        for file in self.dist.iterdir():
            if file.is_file():
                file.rename(native / file.name)
        output = self.dist / "release"
        tag = "v0.4.0"
        release.assemble_release(python, native, output, tag)
        self.assertEqual(len(release.verify_release(output, tag)), 6)
        checksums = output / "SHA256SUMS"
        names = [line.split("  ")[1] for line in checksums.read_text().splitlines()]
        self.assertEqual(names, sorted(names))
        self.assertEqual(len(names), 16)
        checksums.write_text(checksums.read_text().replace(names[-1], "replaced-name"))
        with self.assertRaisesRegex(ValueError, "SHA256SUMS mismatch"):
            release.verify_release(output, tag)
        next(native.iterdir()).unlink()
        with self.assertRaisesRegex(ValueError, "native inventory mismatch"):
            release.verify_native_artifacts(native, tag)

    def test_github_release_requires_exact_uploaded_digests(self):
        files = self.artifacts()
        data = {"name": "NSB v0.2.0", "tag_name": "v0.2.0", "draft": False,
                "prerelease": False, "body": "Release notes",
                "assets": [{"name": p.name, "size": p.stat().st_size,
                            "digest": f"sha256:{release.sha256(p)}", "state": "uploaded"} for p in files]}
        release.verify_github_release(data, files, "v0.2.0", "Release notes")
        data["assets"][0]["digest"] = "sha256:" + "0" * 64
        with self.assertRaisesRegex(ValueError, "refusing overwrite"):
            release.verify_github_release(data, files, "v0.2.0", "Release notes")

    def test_tags_and_versions(self):
        self.assertEqual(release.version_for("v0.2.0"), "0.2.0")
        for tag in ("v0.2", "0.2.0", "v01.0.0", "v1.2.3-rc1", "v1.2.3foo"):
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                release.version_for(tag)

    def test_notes_extract_only_exact_section(self):
        doc = "# Changelog\n## [Unreleased]\nWIP\n## [0.2.0]\n\n### Added\n\n- New\n\n## [0.1.1] 15/10/2026\nOld\n"
        self.assertEqual(release.extract_notes(doc, "v0.2.0"), "### Added\n\n- New\n")
        for broken in (doc + "## [0.2.0]\nRepeated\n", "## [0.2.0]\n### Added\n## [0.1.1]\nOld\n",
                       "## [0.2.0\nMalformed\n"):
            with self.subTest(broken=broken), self.assertRaises(ValueError):
                release.extract_notes(broken, "v0.2.0")
        with self.assertRaises(ValueError):
            release.extract_notes(doc, "v0.3.0")

    def test_six_wheels_and_sdist_and_missing_file(self):
        files = self.artifacts()
        self.assertEqual(len(files), 6)
        files[0].unlink()
        with self.assertRaisesRegex(ValueError, "five wheels"):
            release.verify_artifacts(self.dist, "v0.2.0")

    def test_extra_file_rejected(self):
        self.artifacts()
        (self.dist / "unexpected.txt").write_text("unexpected")
        with self.assertRaisesRegex(ValueError, "extra files"):
            release.verify_artifacts(self.dist, "v0.2.0")

    def test_version_mismatch_and_duplicate_platform(self):
        self.artifacts()
        wheel = next(self.dist.glob("*win_amd64.whl"))
        wheel.rename(self.dist / "nsb_py-0.1.1-cp310-abi3-win_amd64.whl")
        with self.assertRaisesRegex(ValueError, "unexpected wheel"):
            release.verify_artifacts(self.dist, "v0.2.0")
        (self.dist / "nsb_py-0.1.1-cp310-abi3-win_amd64.whl").rename(
            self.dist / "nsb_py-0.2.0-cp310-abi3-manylinux_2_35_x86_64.whl")
        with self.assertRaisesRegex(ValueError, "duplicate wheel"):
            release.verify_artifacts(self.dist, "v0.2.0")

    def test_embedded_wheel_and_sdist_metadata(self):
        self.artifacts()
        wheel = next(self.dist.glob("*win_amd64.whl"))
        with ZipFile(wheel, "w") as z:
            z.writestr("nsb_py-0.2.0.dist-info/METADATA", "Name: wrong\nVersion: 0.2.0\n")
        with self.assertRaisesRegex(ValueError, "incorrect wheel metadata"):
            release.verify_artifacts(self.dist, "v0.2.0")
        wheel.unlink()
        self.artifacts()
        sdist = self.dist / "nsb_py-0.2.0.tar.gz"
        with tarfile.open(sdist, "w:gz") as z:
            payload = b"Name: wrong\nVersion: 0.2.0\n"
            entry = tarfile.TarInfo("nsb_py-0.2.0/PKG-INFO")
            entry.size = len(payload)
            z.addfile(entry, io.BytesIO(payload))
        with self.assertRaisesRegex(ValueError, "incorrect sdist metadata"):
            release.verify_artifacts(self.dist, "v0.2.0")

    def test_registry_completion_and_sha256(self):
        files = self.artifacts()
        urls = [{"filename": p.name, "digests": {"sha256": hashlib.sha256(p.read_bytes()).hexdigest()}} for p in files]
        def fetch(url):
            return {"version": {"num": "0.2.0", "yanked": False}} if "crates.io" in url else {"urls": urls}
        release.verify_published(files, "v0.2.0", fetch)
        urls[0]["digests"]["sha256"] = "0" * 64
        with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
            release.verify_published(files, "v0.2.0", fetch)
        urls.pop()
        with self.assertRaisesRegex(ValueError, "inventory mismatch"):
            release.verify_published(files, "v0.2.0", fetch)
        with self.assertRaisesRegex(ValueError, "absent or yanked"):
            release.verify_published(files, "v0.2.0", lambda _: {"version": {"num": "0.2.0", "yanked": True}})

    def test_skipped_jobs_failure_paths_and_release_only(self):
        def ready(event, mode, r, cancelled=False):
            if cancelled or r["scientific"] != "success":
                return False
            if event == "push" or mode == "initial-release":
                return r["crates"] == "success" and r["pypi"] == "success"
            return (event == "workflow_dispatch" and r["validate"] == "success" and
                    (r["sdist"] == "success" or (mode == "github-release" and r["sdist"] == "skipped")))
        base = dict(scientific="success", crates="success", pypi="success", validate="skipped", sdist="skipped")
        self.assertTrue(ready("push", "pypi-sdist", base))
        self.assertTrue(ready("workflow_dispatch", "initial-release", base))
        self.assertFalse(ready("workflow_dispatch", "initial-release", {**base, "pypi": "failure"}))
        for key in ("scientific", "crates", "pypi"):
            with self.subTest(key=key):
                self.assertFalse(ready("push", "pypi-sdist", {**base, key: "failure"}))
        recovery = {**base, "validate": "success", "crates": "skipped", "pypi": "skipped"}
        self.assertTrue(ready("workflow_dispatch", "pypi-sdist", {**recovery, "sdist": "success"}))
        self.assertTrue(ready("workflow_dispatch", "github-release", recovery))
        self.assertFalse(ready("workflow_dispatch", "pypi-sdist", recovery))
        self.assertFalse(ready("workflow_dispatch", "github-release", {**recovery, "validate": "failure"}))
        self.assertFalse(ready("push", "pypi-sdist", base, cancelled=True))

    def test_release_requires_successful_ci_on_exact_main_commit(self):
        sha = "a" * 40
        run = dict(head_sha=sha, head_branch="main", event="push", status="completed",
                   conclusion="success", html_url="https://example.invalid/verified-ci")
        self.assertEqual(release.verify_ci_run({"workflow_runs": [run]}, sha), run["html_url"])
        for field, value in [("head_sha", "b" * 40), ("head_branch", "feature"),
                             ("event", "pull_request"), ("status", "in_progress"),
                             ("conclusion", "failure"), ("conclusion", "cancelled")]:
            with self.subTest(field=field, value=value), self.assertRaisesRegex(ValueError, "no successful"):
                release.verify_ci_run({"workflow_runs": [{**run, field: value}]}, sha)
        with self.assertRaisesRegex(ValueError, "no successful"):
            release.verify_ci_run({"workflow_runs": []}, sha)
        with self.assertRaisesRegex(ValueError, "invalid release commit"):
            release.verify_ci_run({"workflow_runs": [run]}, "main")

    def test_initial_release_requires_two_successful_main_ci_runs(self):
        tag_sha, main_sha = "a" * 40, "b" * 40
        ci = dict(path=".github/workflows/ci.yml", head_sha=tag_sha, head_branch="main",
                  event="push", status="completed", conclusion="success", html_url="https://example.invalid")
        current = {"workflow_runs": [dict(ci, head_sha=main_sha)]}
        release.verify_initial_sources(ci, tag_sha, current, main_sha)
        for changes in ({"head_sha": main_sha}, {"path": ".github/workflows/publish.yml"},
                        {"event": "pull_request"}, {"conclusion": "failure"}):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                release.verify_initial_sources(dict(ci, **changes), tag_sha, current, main_sha)
        with self.assertRaises(ValueError):
            release.verify_initial_sources(ci, tag_sha, {"workflow_runs": [ci]}, main_sha)

    def test_initial_release_requires_absence_on_all_channels(self):
        def query(url):
            if existing and existing in url:
                return {}
            raise HTTPError(url, 404, "absent", None, None)

        existing = None
        release.require_unpublished("v0.4.0", "VPRamon/NSB", query)
        for existing in ("crates.io", "pypi.org", "api.github.com"):
            with self.subTest(existing=existing), self.assertRaisesRegex(ValueError, "already exists"):
                release.require_unpublished("v0.4.0", "VPRamon/NSB", query)
        with self.assertRaises(HTTPError):
            release.require_unpublished("v0.4.0", "VPRamon/NSB",
                                        self.fail_query)

    @staticmethod
    def fail_query(url):
        raise HTTPError(url, 503, "unavailable", None, None)

    def test_partial_recovery_binds_dispatch_to_tag_and_commit(self):
        run = dict(event="workflow_dispatch", head_branch="main",
                   path=".github/workflows/publish.yml", status="completed", conclusion="failure")
        receipt = dict(mode="initial-release", tag="v0.4.0", sha="a" * 40)
        release.verify_initial_origin(run, "v0.4.0", "a" * 40, receipt)
        jobs = {"jobs": [
            {"name": "Validate release", "conclusion": "success"},
            {"name": "Verify the full release before publishing", "conclusion": "success"},
            {"name": "Publish to crates.io", "conclusion": "skipped"},
        ]}
        release.verify_initial_origin(run, "v0.4.0", "a" * 40, receipt, jobs)
        for job in jobs["jobs"][:2]:
            job["conclusion"] = "skipped"
            with self.assertRaisesRegex(ValueError, "unverified original release job"):
                release.verify_initial_origin(run, "v0.4.0", "a" * 40, receipt, jobs)
            job["conclusion"] = "success"
        for changes in ({"sha": "b" * 40}, {"tag": "v0.5.0"}, {"mode": "github-release"}):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                release.verify_initial_origin(run, "v0.4.0", "a" * 40, dict(receipt, **changes))
        with self.assertRaises(ValueError):
            release.verify_initial_origin(dict(run, head_branch="feature"), "v0.4.0", "a" * 40, receipt)

    def test_publication_requires_explicit_success_after_skipped_builds(self):
        workflow = (ROOT / ".github/workflows/publish.yml").read_text()
        for job, prerequisite in (("publish-crates-io", "verify-native-artifacts"),
                                  ("publish-pypi", "publish-crates-io")):
            with self.subTest(job=job):
                job_block = workflow.split(f"\n  {job}:\n", 1)[1].split("    runs-on:", 1)[0]
                self.assertIn("if: ${{ !cancelled()", job_block)
                self.assertIn("needs.validate.result == 'success'", job_block)
                self.assertIn(f"needs.{prerequisite}.result == 'success'", job_block)

    def test_workflow_has_explicit_success_gate_and_no_generated_notes(self):
        workflow = (ROOT / ".github/workflows/publish.yml").read_text()
        self.assertIn('gh run watch "$ci_run_id" --exit-status', workflow)
        self.assertIn('python scripts/release_assets.py ci --sha "$GITHUB_SHA"', workflow)
        self.assertIn('checks: read', workflow)
        for fragment in ("!cancelled()", "needs.record-publication.result == 'success'",
                         "needs.publish-crates-io.result == 'success'",
                         "needs.publish-pypi.result == 'success'",
                         "needs.recovery-validate.result == 'success'",
                         "needs.recover-pypi-sdist.result == 'success'",
                         "inputs.recovery_mode == 'github-release'",
                         "name: crates.io", "name: pypi", "id-token: write",
                         "--published", "--notes-file"):
            self.assertIn(fragment, workflow)
        self.assertNotIn("name: crates-io", workflow)
        self.assertNotIn("--generate-notes", workflow)
        self.assertIn('if ! gh api --include "$release_api"', workflow)
        self.assertIn('needs: [validate, verify-native-artifacts]', workflow)
        self.assertIn("needs.build-native-cli.result == 'skipped'", workflow)
        self.assertIn("needs.build-native-gui.result == 'skipped'", workflow)
        self.assertIn('inputs.ci_run_id || github.run_id', workflow)
        self.assertIn('name: initial-release-source', workflow)
        self.assertIn('packages-dir: dist/python/', workflow)
        self.assertIn('verify-github --tag "$RELEASE_TAG"', workflow)
        self.assertIn('"$wheels_sha" == "$current_tag_sha"', workflow)
        self.assertNotIn("gh release edit", workflow)
        self.assertIn('[[ "$RECOVERY_MODE" == "pypi-sdist" ]]', workflow)


if __name__ == "__main__":
    unittest.main()
