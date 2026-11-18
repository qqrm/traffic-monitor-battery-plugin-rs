# Releasing

## Prerequisites

The version in the root Cargo package must be a three-part numeric version and
the tag must be `v<version>`. Merge the reviewed change to `main` through a pull
request after its current `ci-gate` and `workflow-security-gate` pass. The exact
main commit must also have successful CI and Workflow Security runs.

Required evidence includes production MSVC DLL tests, a successful load in the
official TrafficMonitor 1.86 x64 host, native display/settings checks, and the
same host acceptance after extracting the release ZIP. Preserve the reports and
screenshots. A DLL ABI harness alone does not establish host integration.

## Build and create a draft

Run the **Release** workflow on `main`, enter the full expected main SHA, optionally
enter its exact version tag, and enable **Create a GitHub draft release after
verification**. The workflow refuses a different selected SHA, an unrelated
source commit, absent/failed latest main gates, or a tag/version mismatch.

The build runs on a fresh `windows-2025` runner without a dependency/build cache.
It builds the production DLL, runs native ABI and actual-host acceptance, packages
the plugin, and runs acceptance on the extracted copy. The optional HeadsetControl
helper and matching source are downloaded only after their pinned checksums pass.

The read-only build job creates an asset manifest with exact names, sizes and
SHA-256 values, bound to the source revision, version and workflow run. The writer
downloads that immutable artifact ID and verifies its complete contents. It has
no checkout, build step or restored cache. Only that writer has `contents: write`.

The writer creates a draft release and matching tag. It refuses to move an
existing tag, overwrite a published release, accept a different source revision,
or replace an asset with different bytes. Changing repository visibility is not
part of the workflow. A draft in a private repository remains accessible only to
authorized repository users.

## Review and publish

Review the draft's Windows ZIP, corresponding source, HeadsetControl source,
host/package acceptance reports, CI gate evidence, manifest and `SHA256SUMS`.
Confirm that the DLL hash in the native reports matches the extracted release
DLL, and that all source/run identifiers agree. Publish the existing verified
draft after review; do not rebuild binaries locally or retag a different commit.

The release's validation statement must distinguish hosted Windows integration
from physical-peripheral testing. Report unavailable CodeQL or unenforced branch
protection truthfully if the current GitHub account plan does not provide them.
Do not call an unavailable scan a successful scan.

## Local package command

After a successful native-host run on the exact clean checkout:

```powershell
./scripts/package.ps1 `
  -Dll target/release/traffic_monitor_battery_plugin.dll `
  -EvidenceDir artifacts/release `
  -VerifyPackage
```

The hosted smoke suite deliberately requires a disposable GitHub-hosted Windows
runner. Do not spoof its environment guard or use it to change a user's live
TrafficMonitor configuration. Manual installation uses the documented ZIP merge
into the host directory and does not require a separate installer executable.
