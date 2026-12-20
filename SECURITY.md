# Security policy

The Rust/Tauri migration is in progress; no production-ready release is currently declared. Please do not use the demo frontend to execute untrusted scripts. Scripts, when implemented, are intended to run as the logged-in user and will not be sandboxed.

Report vulnerabilities through GitHub Security Advisories (private vulnerability reporting) for `r2force/ScriptDeck`; do not disclose exploit details in public issues. Include the affected commit, reproducible steps, impact and any proof of concept. Maintainers should acknowledge reports within three business days when possible.

Until a native runner is implemented, this repository makes no claim that script execution, process isolation, log redaction, installer or release artifact security has been validated. Before shipping, review all Rust dependencies, generate complete third-party notices, test IPC capability boundaries, and perform Windows clean-VM acceptance.
