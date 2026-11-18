# Security

Please report vulnerabilities privately through GitHub's vulnerability-reporting
feature when it is enabled for this repository. Otherwise contact the repository
owner privately using the contact route on their GitHub profile. Do not include
credentials or private device identifiers in public issues.

Include the source revision or release version, Windows and TrafficMonitor
versions, steps to reproduce, and the security impact. A minimal sanitized
protocol capture or configuration is more useful than an entire user profile.

The plugin runs inside TrafficMonitor's process with that user's privileges.
It does not require elevation, install a service, or make Internet requests.
Bluetooth device communication includes BLE and RFCOMM status reads.
The optional HeadsetControl helper is executed directly without a shell and with
bounded output and runtime. Download release assets from this repository, verify
their checksums, and keep TrafficMonitor and the plugin updated together.

CI checks the complete locked dependency graph with cargo-audit/cargo-deny,
unused dependencies with cargo-machete, Git history with Gitleaks, and workflows
with actionlint/zizmor. CodeQL covers Rust, Actions and the MSVC adapter when
GitHub makes the service available to the repository. An unavailable CodeQL scan
is reported as a limitation; it must not be described as a successful scan.

Checksums establish that files match the published release; they are not an
Authenticode signature or proof of physical-device compatibility.
