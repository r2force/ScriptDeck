# Security policy

ScriptDeck runs commands the user saved on their own machine. Nothing is
sandboxed, virtualised or filtered: a saved command can do anything the account
that runs it can do. Treat every button as a shortcut you would have typed in a
terminal yourself.

## Who runs what

| Actor | Account | Executes |
|---|---|---|
| Panel (`ScriptDeck.exe`, manual run) | the logged-in user, no elevation | the saved command through PowerShell or `cmd` |
| Service (`ScriptDeck.exe --service`, cron) | virtual account `NT SERVICE\ScriptDeck` | the same command, from the same `deck.json` |
| Installer / uninstaller (`--install-service`, `--uninstall-service`) | the administrator after UAC | `sc.exe`, `icacls` and a copy of the binary |
| Button marked "run as administrator" | the administrator token after the UAC prompt (credentials are asked when the user is not an administrator) | the saved command, outside any job object |
| Journal (password, change, reset) | the user who knows the journal password | the journal database and the sealed service key |

Consequences worth spelling out:

- A command that works manually may fail under the service (different profile,
  no mapped drives, no user environment). Fix the command, do not grant the
  service more rights.
- The service token is restricted to `SeChangeNotifyPrivilege` and
  `SeCreateGlobalPrivilege`: no `SeImpersonatePrivilege`, no interactive logon,
  so a compromised script cannot escalate to `SYSTEM` through the usual token
  tricks.
- The panel and the service read the same panel file. Whoever can write
  `config/deck.json` decides what the *service* will execute on its next
  schedule. Directory permissions are the real boundary here, not the app.

## What is *not* protected

- The journal stores the command, the working folder, stdout and stderr of every
  run, encrypted with AES-256-GCM. The data key is wrapped with a key derived
  from the user's journal password (PBKDF2-HMAC-SHA256, 600 000 iterations, random
  salt); the password
  itself is never stored. A wrong password is rejected, and a copy of the folder
  taken to another computer cannot be read without it.
- The scheduler service cannot type the password, so the application seals the
  same data key with DPAPI (machine scope) into `data/service/journal.secret`.
  That blob is readable by any process on this machine that can read the file,
  which includes an administrator and the owner of a portable folder — the
  password protects other machines, other accounts without folder access and
  database copies, not a local writer of the folder. Deleting the blob disables
  scheduled-run records only.
- Service installation is refused until the journal password is set: a service
  without the sealed key would run the schedule and record nothing.
  (`journal_secret`, `service_ops::install`, `journal::unlock`.)
- The WebView2 UI trusts the Rust commands, which trust `deck.json`. Validation
  re-runs in Rust (size limits, cron syntax, button ids), but there is no
  signature and no provenance: a modified panel file is not detected.
- An elevated button cannot be scheduled: the service has no interactive session
  to answer UAC, and the panel refuses to save that combination. Its output is
  collected from `tmp/*.out|.err` files, and its child processes are not part of
  a job object, so they can outlive the run.
- `deck.json` and `tmp/` are user-writable by design. A local attacker with the
  same account does not need ScriptDeck to run code.
- Release artifacts are not signed; there is no code-signing certificate and no
  reproducible build. Verify `SHA256SUMS` from the workflow artifact and the
  git tag before running a build.
- Fixed-version WebView2 runtime bundling and clean-VM acceptance are not
  finished. See `plan/rust/SERVICE-SECURITY.md` for the accepted model and the
  remaining checklist.

## Reporting a vulnerability

Report through GitHub Security Advisories (private vulnerability reporting) for
`r2force/ScriptDeck`; do not disclose exploit details in public issues. Include
the affected commit, reproducible steps, impact and a proof of concept.
Maintainers should acknowledge reports within three business days when possible.

Out of scope: scripts the user wrote or imported, damage caused by running them,
and anything that requires an attacker to already control the user's account or
the panel directory.
