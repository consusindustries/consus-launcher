# End-to-end harness

Runs each terminal tool the Launcher sets up, for real, against a fake gateway, from the files and environment the Launcher's own Rust code writes. A change to a tool's config, its environment or the tool's own behaviour shows up as a failed check.

```
e2e/run.sh opencode            # whichever OpenCode is on PATH (1.x or 2.x)
e2e/run.sh cline
e2e/run.sh opencode-desktop    # check-only: a GUI app, never launched
e2e\run.ps1 opencode           # Windows, the same harness
```

Options: `--net-sample` lists the tool's connections (no sudo), `--capture` adds a packet capture (CI only, below), `--keep` keeps the temp folder, `--timeout N` (default 180 s). The tool comes from `PATH`, or from `CONSUS_E2E_OPENCODE_BIN` / `CONSUS_E2E_CLINE_BIN`. It needs Python 3 and Rust; nothing else is installed.

## What a run does

1. Makes a temp folder with its own home, `TMPDIR` and output.
2. Starts `fake_gateway.py` on a free port on 127.0.0.1. It answers `GET /v1/models`, the OpenAI chat format and the Anthropic messages format, and every answer carries the marker `CONSUS-E2E-REPLY-7f3a9c`. When Cline offers its `submit_and_exit` tool, the answer calls it, because a non-interactive Cline run ends only on that call and otherwise repeats the request without pause. A request cap stops a loop. The log keeps, per request, the path, the model, the tool names and which credential header came (and whether its value was the fake key), never a header value or a body.
3. Runs the entry point `src-tauri/src/tools/e2e_profile.rs` (an ignored test, so never in the app): `cargo test --lib e2e_profile -- --ignored`. It calls the Launcher's own `write_config` for the tool in the temp home and writes `launch.json`: the profile, the working folder (`~/Consus`), the scrub, the name of the variable the API key goes in, and the environment. For OpenCode and Cline the environment is read back from the Terminal script the Launcher builds (`key_env`, `key_env_script`); for OpenCode Desktop it is `opencode_desktop_env`. The API key never passes through it.
4. Runs the tool non-interactively, from that environment only (no inherited variables): `opencode run "Reply with one short line."` or `cline "Reply with one short line."`, in `~/Consus`, with the fake API key `sk-fake-consus-TESTONLY-12345`.
5. Prints a PASS/FAIL table and exits non-zero if any check fails.

## What each check proves

| Check | Proves |
|---|---|
| config | The files say what the Launcher promises: the gateway URL, the provider allowlist, web fetch and web search denied, telemetry and update switches, no API key in any file, a Consus model; the environment names the profile, its database and state folders. Fails if the machine has OpenCode's managed config (then the Launcher writes none) |
| exit | The tool ended by itself, with code 0, within the timeout |
| reply (a) | The marker came back: the request went to the gateway and the answer reached the person |
| gateway (b) | Every chat request carried the API key in the header the tool must use (`x-api-key` for OpenCode, `Authorization: Bearer` for Cline) and not the other, asked the configured model (OpenCode also asks its small model for a title), and did not loop |
| key on disk (c) | The fake API key is in no file under the temp folder: home, profile, `TMPDIR`, gateway log, tool output (searched as UTF-8 and UTF-16) |
| processes (d) | No process the tool started is left running: the tool's process tree, sampled during the run, and anything whose command line names the temp folder; and no Cline hub record in the profile. Only those processes are ended |
| files in profile (e) | Every file the tool created in the home is inside its profile, apart from the known exceptions below |
| own folders (f) | The person's own tool folders (`~/.config/opencode`, `~/.local/share/opencode`, `~/.cline`, the Launcher profiles and others) are unchanged, by modification time and size. The person's own OpenCode running meanwhile (for example the desktop app's engine, which writes its database every few minutes) makes this fail without the harness being at fault; the row names the folder |
| network | Optional. Every host the tool reached is the gateway on loopback or on the allowlist: `github.com`, `raw.githubusercontent.com`, `release-assets.githubusercontent.com`, `objects.githubusercontent.com` (ripgrep, grammars), `models.dev`, `api.cline.bot` (interactive Cline), `registry.npmjs.org` (OpenCode 1.x's plugin) |

Known exceptions to (e), each documented in the VM runs or found by this harness:

- `.local/share/opentui/`: tree-sitter grammars of the TUI library (OpenCode 2.x, Cline), downloaded the first time a language is highlighted.
- `.cache/opencode/`: OpenCode's cache, with ripgrep when `rg` is missing.
- `.config/opencode/`: OpenCode 1.x also reads the person's own config folder and npm-installs its plugin package there.
- `.npm/`: npm's cache, from that same OpenCode 1.x install (first seen by this harness on a fresh home).
- `Consus/`: the working folder.

## Network check

`--net-sample` samples the tool's process tree's TCP connections (`lsof` on macOS, `Get-NetTCPConnection` on Windows) and names them by resolving the allowlisted hosts itself (so the harness makes those DNS lookups). It needs no sudo and can miss a short connection; a CDN that answers the tool and the harness with different addresses shows as an unknown address and fails. The gateway log is the authority for gateway traffic.

`--capture` adds a packet capture and refuses to run unless `CI=true`. On macOS it runs `sudo -n tcpdump -k NP -i pktap,lo0,en0` for DNS and TCP SYNs, attributed per process, as the VM runs did; GitHub's runners have passwordless sudo. A "capture works" row fails unless the capture saw the tool's own connection to the gateway, so an empty capture cannot pass. On Windows it adds the DNS client cache before and after (any process's lookups, listed for information). Never use it on a person's Mac.

## In CI

`.github/workflows/e2e.yml` runs on pull requests and by hand, on `macos-latest` and `windows-latest`, for OpenCode 1.19.6 (`opencode-ai`), OpenCode 2.5.1 (`@opencode/cli`) and Cline 3.0.76 (`cline`), each installed by pinned version with npm into its own prefix without install scripts, plus OpenCode Desktop's check-only mode on macOS. It builds the entry point once, runs the harness with `--capture`, and keeps the temp folder as an artifact for a week. Fake API key only; no repository secrets.

On Windows the environment comes from the same entry point, which reads it from the macOS Terminal script; the Launcher's Windows launch (`tools/win.rs`) builds the same variables from the same functions in its own code, so a change only there is not caught.

What CI cannot check: the interactive TUIs (start screens, model pickers and what they fetch), OpenCode Desktop and the other GUI apps, the Launcher binary itself (its keychain helper, Terminal window, sign out), the real gateway, and Windows ARM64 (the runners are x64).

## In the VM snapshots

The same scripts run in the test VMs, which already hold the tools:

- Tart `portal-test-tools` (macOS): clone it, boot it, copy the repo's `e2e/` and `src-tauri/` folders in (or share them read-only with `--dir`), install Rust if the image lacks it, and run `e2e/run.sh <tool>`. `sudo` is passwordless there, so `CI=true e2e/run.sh <tool> --capture` gives the packet capture. Delete the clone afterwards.
- Parallels `launcher-tools` (Windows 11 ARM64): copy the same folders in and run `e2e\run.ps1 <tool> --net-sample`. The OpenCode versions sit in their own prefixes (`C:\oc-v1`, `C:\oc-v2`); point `CONSUS_E2E_OPENCODE_BIN` at the one to test. Revert to the snapshot afterwards.

## The real gateway

This harness never talks to the real gateway and never uses a real API key. The run against the real gateway, with a real key from the keychain and the Launcher itself, stays a manual final step before a release.
