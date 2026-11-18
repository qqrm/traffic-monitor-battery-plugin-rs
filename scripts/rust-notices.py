#!/usr/bin/env python3
"""Generate exact dependency notices from the offline, locked Cargo cache.

Run ``cargo fetch --locked`` first, then ``python scripts/rust-notices.py --write``.
CI uses ``--check``. This script performs no downloads or dependency updates.
Python 3.11 or newer is required for tomllib.
"""

import argparse
import hashlib
import io
import json
import os
from pathlib import Path, PurePosixPath
import re
import subprocess
import tarfile
import tempfile
import tomllib


NOTICE_NAME = re.compile(
    r"^(licen[cs]e|copying|copyright|notice|unlicense|authors)(\b|[._-])", re.I
)


class NoticeError(Exception):
    """A locked dependency's original notices could not be verified."""


def sha256(body):
    return hashlib.sha256(body).hexdigest()


def git_blob_sha(body):
    return hashlib.sha1(b"blob " + str(len(body)).encode() + b"\0" + body).hexdigest()


def archive_body(archive, member):
    source = archive.extractfile(member)
    if source is None:
        raise NoticeError(f"Expected a regular crate archive file: {member}")
    return source.read()


def is_notice(path, manifest):
    relative = PurePosixPath(path)
    return (
        NOTICE_NAME.match(relative.name)
        or any(part.lower() in ("licenses", "licences") for part in relative.parts[:-1])
        or path == manifest.get("license-file")
    )


def package_record(package, metadata, cargo_home, supplements):
    name, version = package["name"], package["version"]
    label = f"{name} {version}"
    # cargo metadata supplies the cache identifier, including custom Cargo homes.
    source_directory = Path(metadata["manifest_path"]).parent
    archive_path = (
        cargo_home / "registry" / "cache" / source_directory.parent.name
        / f"{name}-{version}.crate"
    )
    if not archive_path.is_file():
        raise NoticeError(f"Missing cached archive for {label}; run cargo fetch --locked first")
    body = archive_path.read_bytes()
    if sha256(body) != package["checksum"]:
        raise NoticeError(f"Crate archive checksum mismatch for {label}: {archive_path}")

    prefix = f"{name}-{version}/"
    with tarfile.open(fileobj=io.BytesIO(body), mode="r:gz") as archive:
        manifest = tomllib.loads(archive_body(archive, prefix + "Cargo.toml").decode("utf-8"))["package"]
        if (manifest["name"], manifest["version"]) != (name, version):
            raise NoticeError(f"Crate archive identity does not match Cargo.lock: {label}")
        members = {member.name: member for member in archive.getmembers() if member.isfile()}
        vcs = (
            json.loads(archive_body(archive, members[prefix + ".cargo_vcs_info.json"]))
            if prefix + ".cargo_vcs_info.json" in members else None
        )
        files = []
        for member_name, member in sorted(members.items()):
            if not member_name.startswith(prefix):
                continue
            relative = member_name[len(prefix):]
            if is_notice(relative, manifest):
                files.append({
                    "path": relative,
                    "body": archive_body(archive, member),
                    "upstream_url": None,
                })

    supplement = supplements.get((name, version))
    if not files and supplement:
        revision = (vcs or {}).get("git", {}).get("sha1")
        if revision != supplement["revision"]:
            raise NoticeError(f"Pinned upstream source revision does not match {label}")
        for item in supplement["files"]:
            content = item["text"].encode("utf-8")
            if git_blob_sha(content) != item["sha"]:
                raise NoticeError(f"Pinned upstream Git blob mismatch: {label} {item['path']}")
            expected_url = f"{supplement['repository'].rstrip('/')}/blob/{revision}/{item['path']}"
            if item["url"] != expected_url:
                raise NoticeError(f"Upstream notice URL is not pinned to the packaged revision: {label}")
            files.append({
                "path": item["path"], "body": content,
                "upstream_url": item["url"], "git_blob": item["sha"],
            })
    if not files:
        raise NoticeError(
            f"No original license/notice files in {label}; add explicitly pinned upstream "
            "metadata and verbatim files to scripts/rust-notices-upstream.json"
        )
    return {"package": package, "manifest": manifest, "vcs": vcs, "files": files}


def generate_bundle(lock_bytes, metadata, cargo_home, upstream):
    packages = sorted(
        (package for package in tomllib.loads(lock_bytes.decode("utf-8"))["package"]
         if package.get("source")),
        key=lambda package: (package["name"], package["version"], package["source"]),
    )
    resolved = {
        (package["name"], package["version"], package.get("source")): package
        for package in metadata["packages"]
    }
    supplements = {(item["name"], item["version"]): item for item in upstream["packages"]}
    records, texts = [], {}
    file_count = 0
    for package in packages:
        label = f"{package['name']} {package['version']}"
        if not package["source"].startswith("registry+") or "checksum" not in package:
            raise NoticeError(f"Unsupported unverified dependency source for {label}: {package['source']}")
        key = (package["name"], package["version"], package["source"])
        if key not in resolved:
            raise NoticeError(f"Locked dependency {label} is absent from cargo metadata")
        record = package_record(package, resolved[key], cargo_home, supplements)
        for item in record["files"]:
            content = item["body"]
            content.decode("utf-8")
            item["digest"] = sha256(content)
            source = item["upstream_url"] or f"crate archive/{item['path']}"
            entry = texts.setdefault(item["digest"], {"bytes": content, "sources": []})
            entry["sources"].append(f"{label} :: {source}")
            file_count += 1
        records.append(record)

    lock_sha = sha256(lock_bytes)
    header = f"""THIRD-PARTY RUST DEPENDENCY LICENSES AND NOTICES
TrafficMonitor Battery Plugin (Rust)

Cargo.lock SHA-256: {lock_sha}
External registry packages: {len(records)}
License/notice/attribution files: {file_count}
Distinct verbatim file bodies: {len(texts)}

SCOPE AND PROVENANCE

This bundle covers every external registry package in the committed Cargo.lock,
including Windows, other target-specific, build and development
packages. Inclusion here does not mean that a package is linked into every
binary. The application license and upstream/HeadsetControl attribution are
provided separately in LICENSE and THIRD_PARTY_NOTICES.md.

Package names, versions, registry source identifiers and archive checksums are
copied from Cargo.lock. Declared license expressions and repository URLs are
copied from each exact package's Cargo.toml. Registry file bodies are read
directly from the original .crate archives after verifying each complete
archive against its SHA-256 checksum in Cargo.lock. Source revisions come
from the packaged .cargo_vcs_info.json, when present.

Packages whose archives contain no notice files require explicit supplemental
metadata in scripts/rust-notices-upstream.json. Each supplemental original file
is pinned to the source revision recorded in that exact crate archive and
verified against its Git blob identifier. Pinned URLs and blob identifiers
are recorded below. AUTHORS files are included because some packages carry
their copyright attribution or license grant in those files.

Part I maps every package and source file to its SHA-256 text identifier.
Part II contains the complete original file bodies. Identical bodies are
included once and explicitly referenced by every package that supplies them.
The byte counts and SHA-256 identifiers describe the original UTF-8 file
bytes, excluding the surrounding BEGIN/END markers and separator linefeeds.
No license text was synthesized from an SPDX identifier or substituted with
a generic license template. Preserve this bundle with binary distributions.
After Cargo.lock changes, run cargo fetch --locked and then
python scripts/rust-notices.py --write. CI uses --check without modifying files.

===============================================================================
PART I - PACKAGE AND SOURCE FILE INDEX
===============================================================================
"""
    chunks = [header.encode("utf-8")]
    for record in records:
        package, manifest = record["package"], record["manifest"]
        lines = [
            f"\nPACKAGE: {package['name']} {package['version']}",
            f"Declared license: {manifest.get('license', '(see license-file)')}",
            f"Registry source: {package['source']}",
            f"Crate archive SHA-256: {package['checksum']}",
            f"Crate release: https://crates.io/crates/{package['name']}/{package['version']}",
        ]
        if manifest.get("repository"):
            lines.append(f"Upstream repository: {manifest['repository']}")
        if record["vcs"]:
            lines.append(f"Packaged source revision: {record['vcs']['git']['sha1']}")
            lines.append(f"Path in source repository: {record['vcs'].get('path_in_vcs') or '(root)'}")
        for item in record["files"]:
            prefix = "Pinned upstream source file" if item["upstream_url"] else "Crate archive file"
            lines += [
                f"  {prefix}: {item['path']}", f"    Text SHA-256: {item['digest']}",
                f"    Original byte count: {len(item['body'])}",
            ]
            if item["upstream_url"]:
                lines += [f"    URL: {item['upstream_url']}", f"    Git blob SHA-1: {item['git_blob']}"]
        chunks.append(("\n".join(lines) + "\n").encode("utf-8"))
    chunks.append(b"\n===============================================================================\n"
                  b"PART II - VERBATIM LICENSE, NOTICE AND ATTRIBUTION FILE BODIES\n"
                  b"===============================================================================\n")
    for digest, entry in sorted(texts.items()):
        lines = [f"\nTEXT SHA-256: {digest}", f"Original byte count: {len(entry['bytes'])}", "Supplied by:"]
        lines.extend("  " + source for source in entry["sources"])
        chunks.append(("\n".join(lines) + "\n----- BEGIN ORIGINAL FILE -----\n").encode("utf-8"))
        chunks.append(entry["bytes"])
        if not entry["bytes"].endswith(b"\n"):
            chunks.append(b"\n")
        chunks.append(b"----- END ORIGINAL FILE -----\n")
    bundle = b"".join(chunks)
    return bundle, {
        "packages": len(records), "notice_files": file_count, "verbatim_texts": len(texts),
        "output_bytes": len(bundle), "output_sha256": sha256(bundle), "lock_sha256": lock_sha,
    }


def check_or_write(output, bundle, write):
    if not write:
        if not output.is_file() or output.read_bytes() != bundle:
            raise NoticeError(
                f"Stale or missing notice bundle: {output}; "
                "run cargo fetch --locked and python scripts/rust-notices.py --write"
            )
        return
    # Preserve the old complete bundle if generation or writing is interrupted.
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(dir=output.parent, prefix=output.name + ".", delete=False) as stream:
            temporary = Path(stream.name)
            stream.write(bundle)
        os.replace(temporary, output)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true", help="Verify the bundle without changing it")
    mode.add_argument("--write", action="store_true", help="Regenerate the complete notice bundle")
    parser.add_argument("--repo", type=Path, default=Path(__file__).resolve().parent.parent)
    parser.add_argument("--cargo-home", type=Path, default=Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")))
    parser.add_argument("--cargo", default="cargo", help="Cargo executable (defaults to PATH)")
    parser.add_argument("--output", type=Path, help="Bundle path; defaults to THIRD_PARTY_RUST_LICENSES.txt")
    args = parser.parse_args()
    repo, cargo_home = args.repo.resolve(), args.cargo_home.expanduser().resolve()
    output = args.output.resolve() if args.output else repo / "THIRD_PARTY_RUST_LICENSES.txt"
    try:
        lock_path = repo / "Cargo.lock"
        lock_bytes = lock_path.read_bytes()
        environment = os.environ.copy()
        environment["CARGO_HOME"] = str(cargo_home)
        result = subprocess.run(
            [args.cargo, "metadata", "--locked", "--offline", "--all-features", "--format-version", "1",
             "--manifest-path", str(repo / "Cargo.toml")],
            cwd=repo, env=environment, capture_output=True, text=True, check=True, timeout=120,
        )
        metadata = json.loads(result.stdout)
        upstream = json.loads((repo / "scripts/rust-notices-upstream.json").read_text(encoding="utf-8"))
        bundle, summary = generate_bundle(lock_bytes, metadata, cargo_home, upstream)
        if lock_path.read_bytes() != lock_bytes:
            raise NoticeError("Cargo.lock changed during notice generation; rerun after dependency resolution")
        check_or_write(output, bundle, args.write)
        print(json.dumps({"mode": "write" if args.write else "check", **summary}, indent=2))
    except subprocess.CalledProcessError as error:
        parser.exit(1, f"cargo metadata failed; run cargo fetch --locked first:\n{error.stderr}")
    except (NoticeError, OSError, UnicodeError, ValueError, KeyError, tarfile.TarError, subprocess.TimeoutExpired) as error:
        parser.exit(1, f"Notice verification failed: {error}\n")


if __name__ == "__main__":
    main()
