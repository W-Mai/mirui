#!/usr/bin/env python3
"""Package prebuilt mircc release archives into PEP 427 binary Python wheels.

Each wheel places the native `mircc` (or `mircc.exe`) binary into
`mircc-<ver>.data/scripts/` so `pip install mircc`, `pipx run mircc`, and
`uvx mircc` expose `mircc` directly on PATH with zero wrapper overhead.
"""

from __future__ import annotations

import argparse
import base64
import csv
import hashlib
import io
import os
import re
import tarfile
import zipfile
from pathlib import Path

PACKAGE_NAME = "mircc"
SUMMARY = "Dual-mode Rust subset compiler, bundler, and typed binding generator for mirui MRVM/.mirx modules"
HOMEPAGE = "https://mirui.rs"
REPO_URL = "https://github.com/W-Mai/mirui"
DOCS_URL = "https://mirui.rs/docs/"

# Map cargo-dist target triples to (archive_ext, bin_name, is_unix, wheel_platform_tags).
# Linux wheels use the static musl binaries so they work across both glibc (any version)
# and musl distros without glibc symbol mismatches.
TARGETS: list[tuple[str, str, str, bool, tuple[str, ...]]] = [
    (
        "aarch64-apple-darwin",
        ".tar.xz",
        "mircc",
        True,
        ("macosx_11_0_arm64",),
    ),
    (
        "x86_64-apple-darwin",
        ".tar.xz",
        "mircc",
        True,
        ("macosx_10_12_x86_64",),
    ),
    (
        "x86_64-unknown-linux-musl",
        ".tar.xz",
        "mircc",
        True,
        (
            "manylinux_2_17_x86_64",
            "manylinux2014_x86_64",
            "musllinux_1_1_x86_64",
        ),
    ),
    (
        "aarch64-unknown-linux-musl",
        ".tar.xz",
        "mircc",
        True,
        (
            "manylinux_2_17_aarch64",
            "manylinux2014_aarch64",
            "musllinux_1_1_aarch64",
        ),
    ),
    (
        "x86_64-pc-windows-msvc",
        ".zip",
        "mircc.exe",
        False,
        ("win_amd64",),
    ),
]


def normalize_pep440(version: str) -> str:
    v = version.lstrip("v")
    if not re.fullmatch(r"\d+\.\d+\.\d+([a-zA-Z0-9.+-]*)", v):
        raise ValueError(f"unsupported version string: {version!r}")
    return v


def extract_binary(archive_path: Path, bin_name: str) -> bytes:
    if archive_path.suffix == ".zip":
        with zipfile.ZipFile(archive_path, "r") as zf:
            for member in zf.namelist():
                if Path(member).name == bin_name and not member.endswith("/"):
                    return zf.read(member)
    else:
        with tarfile.open(archive_path, "r:*") as tf:
            for member in tf.getmembers():
                if member.isfile() and Path(member.name).name == bin_name:
                    extracted = tf.extractfile(member)
                    if extracted is not None:
                        return extracted.read()
    raise FileNotFoundError(f"binary {bin_name!r} not found in {archive_path}")


def record_entry(path: str, data: bytes) -> tuple[str, str, str]:
    digest = hashlib.sha256(data).digest()
    encoded = base64.urlsafe_b64encode(digest).rstrip(b"=").decode("ascii")
    return (path, f"sha256={encoded}", str(len(data)))


def build_metadata(version: str, readme_text: str) -> bytes:
    headers = [
        "Metadata-Version: 2.3",
        f"Name: {PACKAGE_NAME}",
        f"Version: {version}",
        f"Summary: {SUMMARY}",
        f"Home-page: {HOMEPAGE}",
        "Author: Benign X",
        "License: MIT",
        f"Project-URL: Homepage, {HOMEPAGE}",
        f"Project-URL: Documentation, {DOCS_URL}",
        f"Project-URL: Repository, {REPO_URL}",
        "Requires-Python: >=3.8",
        "Classifier: Development Status :: 4 - Beta",
        "Classifier: Environment :: Console",
        "Classifier: Intended Audience :: Developers",
        "Classifier: License :: OSI Approved :: MIT License",
        "Classifier: Programming Language :: Rust",
        "Classifier: Topic :: Software Development :: Compilers",
        "Description-Content-Type: text/markdown",
    ]
    return ("\n".join(headers) + "\n\n" + readme_text.strip() + "\n").encode("utf-8")


def build_wheel(
    out_dir: Path,
    version: str,
    bin_name: str,
    bin_bytes: bytes,
    is_unix: bool,
    platform_tags: tuple[str, ...],
    readme_text: str,
    license_bytes: bytes | None,
) -> Path:
    compressed_plat = ".".join(platform_tags)
    wheel_filename = f"{PACKAGE_NAME}-{version}-py3-none-{compressed_plat}.whl"
    wheel_path = out_dir / wheel_filename

    dist_info = f"{PACKAGE_NAME}-{version}.dist-info"
    data_scripts = f"{PACKAGE_NAME}-{version}.data/scripts/{bin_name}"
    metadata_path = f"{dist_info}/METADATA"
    wheel_meta_path = f"{dist_info}/WHEEL"
    record_path = f"{dist_info}/RECORD"

    metadata_bytes = build_metadata(version, readme_text)
    wheel_lines = [
        "Wheel-Version: 1.0",
        "Generator: mircc-release",
        "Root-Is-Purelib: false",
        *(f"Tag: py3-none-{tag}" for tag in platform_tags),
    ]
    wheel_meta_bytes = ("\n".join(wheel_lines) + "\n").encode("utf-8")

    records: list[tuple[str, str, str]] = []
    with zipfile.ZipFile(wheel_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        def write_entry(arcname: str, payload: bytes, mode: int = 0o644) -> None:
            info = zipfile.ZipInfo(arcname, date_time=(2026, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = ((0o100000 | mode) & 0xFFFF) << 16
            zf.writestr(info, payload)
            records.append(record_entry(arcname, payload))

        write_entry(data_scripts, bin_bytes, mode=0o755 if is_unix else 0o644)
        write_entry(metadata_path, metadata_bytes)
        write_entry(wheel_meta_path, wheel_meta_bytes)
        if license_bytes is not None:
            write_entry(f"{dist_info}/licenses/LICENSE", license_bytes)

        records.append((record_path, "", ""))
        buf = io.StringIO()
        writer = csv.writer(buf, lineterminator="\n")
        writer.writerows(records)
        rec_info = zipfile.ZipInfo(record_path, date_time=(2026, 1, 1, 0, 0, 0))
        rec_info.compress_type = zipfile.ZIP_DEFLATED
        rec_info.external_attr = (0o100644 & 0xFFFF) << 16
        zf.writestr(rec_info, buf.getvalue().encode("utf-8"))

    return wheel_path


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True, help="Release version or tag (e.g. v0.62.0)")
    parser.add_argument("--artifacts-dir", type=Path, required=True, help="Directory with mircc-* archives")
    parser.add_argument("--out-dir", type=Path, required=True, help="Output directory for .whl files")
    parser.add_argument("--readme", type=Path, default=Path("mircc/README.md"), help="README markdown path")
    parser.add_argument("--license", type=Path, default=Path("LICENSE"), help="LICENSE path")
    parser.add_argument(
        "--allow-partial",
        action="store_true",
        help="Skip missing target archives instead of failing (for local smoke tests)",
    )
    args = parser.parse_args()

    version = normalize_pep440(args.version)
    args.out_dir.mkdir(parents=True, exist_ok=True)
    readme_text = args.readme.read_text(encoding="utf-8") if args.readme.is_file() else SUMMARY
    license_bytes = args.license.read_bytes() if args.license.is_file() else None

    built: list[Path] = []
    for triple, ext, bin_name, is_unix, plat_tags in TARGETS:
        archive = args.artifacts_dir / f"{PACKAGE_NAME}-{triple}{ext}"
        if not archive.is_file():
            if args.allow_partial:
                continue
            raise FileNotFoundError(f"missing release archive: {archive}")
        bin_bytes = extract_binary(archive, bin_name)
        whl = build_wheel(
            out_dir=args.out_dir,
            version=version,
            bin_name=bin_name,
            bin_bytes=bin_bytes,
            is_unix=is_unix,
            platform_tags=plat_tags,
            readme_text=readme_text,
            license_bytes=license_bytes,
        )
        print(f"built {whl.name} ({os.path.getsize(whl):,} B)")
        built.append(whl)

    if not built:
        raise RuntimeError("no wheels were produced")


if __name__ == "__main__":
    main()
