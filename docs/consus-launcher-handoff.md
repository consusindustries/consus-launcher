# Consus Launcher: project notes

First written 2026-09-21 as the build handoff; rewritten 2026-09-24 to describe the app as built. The original wireframe (`docs/consus-launcher.html`, removed 2026-09-26) is in the git history at commit 64753d4; it predates later changes such as the Log tab removal.

Guiding rule: this is the simplest application possible. It stores one key, writes each tool's config, and launches the tool. Anything beyond that is out of scope unless Eric says otherwise.

## 1. What it is

A small open source desktop app. The user pastes a Consus API key once. After that, clicking a tool opens it already configured for the Consus gateway.

It is a front door, not a gateway and not an enforcement agent. It writes configs and launches apps. Nothing else.

How it fits with the rest of Consus: the **gateway** (`api.consus.io`) enforces policy on every request; the **portal** (`portal.consus.io`) is where people get keys and admins set policy; the **launcher** sets up each person's tools.

## 2. Decisions

Original decisions (2026-09-21), still in force:
- **App, not a daemon.** No background service, nothing resident after quit. A tray/menu bar icon was allowed on 2026-12-28 as a companion to the window (never the only way back); autostart and a global hotkey are still not approved.
- **Consus enforces nothing on the machine.** The launcher does not watch, reset, or block configs. Enforcement is the gateway's job.
- **Consus installs nothing third-party.** A tool that is not installed links to its vendor.
- **Paste-a-key onboarding.** The user creates a key at portal.consus.io and pastes it. The launcher validates it with `GET /v1/models`. Superseded as the default on 2026-10-26: sign in with SSO through the portal's CLI-login protocol (`signin.rs`); paste stays as the fallback for orgs without SSO.
- **Key lives in the OS keychain.** Never written to a file by the launcher. Never shown after entry; only the last four characters.
- **Open source**, Apache-2.0, public repo. Releases on GitHub; signed once the Apple enrollment clears (section 9).

Decided since (Eric's calls):
- **Tools** (2026-09-24): Claude Desktop, ChatGPT, Claude Code, Codex CLI, Pi. VS Code was dropped then; Factory was added in 1.5.0 (2026-11-12) and VS Code in 1.7.0 (opt-in, its own instance, the person pastes the key once; docs/vscode.md).
- **Your own setup is left alone** (2026-09-23): terminal tools get their own profile folders (`~/.claude-consus-gateway`, `~/.codex-consus-gateway`, `~/.pi-consus-gateway`, later `~/.factory-consus-gateway`), VS Code its own instance folder (`~/.vscode-consus-gateway`), and start in an empty `~/Consus` folder. The launcher never reads or writes `~/.claude` or `~/.pi`. ChatGPT has no such option: its settings are merged into `~/.codex/config.toml`, which the user's own `codex` also reads, so that `codex` routes to Consus until sign out.
- **Standalone windows** (2026-09-22): a launched app is placed in the launcher's glass area once, then moves freely. Quitting the launcher quits the apps it started, never ones the user opened.
- **Compliance level is ITAR by default** (2026-09-22); an org can set another level through org settings (2026-09-24).
- **One policy document, two renderers** (Eric, 2026-10-27): `policy/launcher-policy.json` is the single source for what a locked-down tool looks like. The launcher embeds it and fills the slots; the portal renders it into the MDM lock files (its spec: `consus-key-portal/specs/launcher-policy.md`). The line: a value belongs in the document if an admin would expect it in the lock or the README table claims it; what only gets a value onto one user's disk (library ids, catalog building, quoting, env scrubs) stays in code. Lock files point at the launcher's keychain helper (option A); `helper.sh` is the explicit alternative; `cat ~/.consus/api_key` is retired.
- **Web access is off by default** (2026-10-26, after the NASA call): web search is never offered to Claude Code or Claude Desktop, and fetching pages from the machine needs the org's `WebAccess` setting. A per-session "I am on ITAR data" switch is what NASA actually asked for; no tool offers that from config, so it stays an org-wide setting. With it off, Claude Code's shell runs in Claude Code's own sandbox with no host (macOS and Linux); Pi has no sandbox by design, so its shell is documented as unrestricted rather than pretended otherwise.
- **Terminal.app only** for terminal tools on macOS; a terminal picker is later.
- **One key.** The per-tool key override and the Log tab placeholder were removed (2026-09-24); org settings and the portal's usage view cover those needs.
- **No auto-update, drafted releases** (2026-09-24). Releases were Mac-only until Windows support landed; they now include a Windows `.msi` (2026-09-25; signed from v1.0.0). See section 9.
- **Line count** (2026-09-24): about 1,500 lines of app code is a guideline, not a limit.
- **Org settings from the portal** (2026-11-11): the launcher reads the org's settings document with the person's key, device management winning field by field; a value it does not know fails closed. Design: [`docs/device-policy.md`](device-policy.md).
- **Connectors from the portal** (2026-11-11, 1.4.0): the org's device policy can name a connector (Slack: the client ID of the org's Slack app); the policy document's `connectors` section is the single source both the launcher and the portal's lock files render. Claude Desktop and Claude Code only. Claude Code's server is added through `claude mcp`, never by writing its state file; write tools are blocked by Desktop's `toolPolicy` and Claude Code deny rules. Under a lock the launcher removes its own and adds nothing. Design: [`docs/device-policy-connectors.md`](device-policy-connectors.md).
- **Model order and custom connectors** (2026-11-16, 1.6.0): the document gains `models` (`list` of base ids and `default`; order and start model only, never hiding a model; one function, `models::ordered`/`start`/`named`, for every tool) and a `custom` connector kind (the org's own MCP server JSON, one blob per Claude tool, checked again in `custom.rs` with the gateway's rules and written as given). Claude Code's owned server names grow by a record (`connectors.json`). Shared fixtures in `policy/` keep the gateway, the portal, and the launcher on one rule. Design: [`docs/device-policy-models-and-custom-connectors.md`](device-policy-models-and-custom-connectors.md).

## 3. Repo

Public, Apache-2.0. Layout:
```
index.html            the UI's page (Vite root)
src/                  main.ts, styles.css, assets/ (fonts, Consus logo)
src-tauri/
  src/                main.rs, lib.rs, keychain.rs, portal.rs, models.rs, tools.rs,
                      config.rs (Claude Desktop), chatgpt.rs, claude_code.rs, codex.rs, pi.rs
  (policy/launcher-policy.json at the repo root holds every lockdown value; the writers embed it)
  assets/             pi.svg
  icons/              app icons
  capabilities/       Tauri permission set
  tauri.conf.json     bundle id io.consus.launcher
  Info.plist, Entitlements.plist
docs/                 these notes, original wireframe, screenshots
.github/workflows/    build.yml (Mac + Windows, every PR), release.yml (compile on merge, sign and draft on release)
README.md  SECURITY.md  CONTRIBUTING.md  NOTICE  LICENSE
```

### Supply chain and network rules (customers review this)
- **Network:** the launcher talks to `api.consus.io` (`GET /v1/models`, `GET /v1/me/device-policy`, `DELETE /v1/me/key`), or the org's endpoint when org settings set one, and to `portal.consus.io` (sign-in exchange, the public `latest.json`), and opens `portal.consus.io` in the browser. No other host. Fonts are bundled.
- **Dependencies:** exact versions pinned, `Cargo.lock` committed, short list a security team can read in a minute. The UI has no runtime packages beyond Tauri's own. Ask before adding one.
- **Actions:** third-party GitHub Actions pinned to commit SHAs.
- **SBOM:** CycloneDX for the Rust crates and the npm packages, attached to every release.
- **Provenance:** release binaries are built only in GitHub Actions, never on a laptop.

## 4. Stack

- **Tauri 2** (Rust core, system webview). A solid window: on macOS the native window buttons over the app's own bar (`titleBarStyle: Overlay`), on Windows the native title bar. Window behaviour (close, quit, reopen, tray, second start) is in `src-tauri/src/window.rs`.
- **Frontend:** plain HTML, CSS, TypeScript.
- **Crates:** `tauri`, `tauri-plugin-opener` (opens links in the browser), `serde`, `serde_json`, `keyring` (keychain), `reqwest` (the one API call), `toml_edit` (merging TOML configs), `base64`.
- **No settings file of its own and no updater.** The launcher keeps its key-helper links, `signin.json`, and the last org settings from the portal (`device-policy.json`) in `~/Library/Application Support/io.consus.launcher/`, and an icon cache in `~/Library/Caches/io.consus.launcher/`; SECURITY.md lists every file it writes.
- **Bundle identifier:** `io.consus.launcher` (Tauri config, keychain service, config directory). Do not change it after the first signed release.

## 5. Screens and behavior

- **Window:** resizable, solid. Left is the stage (sign-in, home, a tool's details, account; on macOS a launched tool is placed over it); right is a 340px dark panel with who is signed in, the organization, and the tool list. Design tokens in `src/consus-tokens.css`, shared with the portal; preview every screen in a browser with `npm run dev` and `/preview.html?s=home` (`src/preview.ts`).
- **First run:** "Connect to Consus": open the portal, create a key, paste it. Connect calls `GET /v1/models`; on success the key goes into the keychain.
- **Open tab:** one tile per tool with its real icon. States: Open, Running, Get it (not installed, links to the vendor).
- **Keys tab:** the key's last four characters, model count, Replace, and "Sign out and remove keys" (deletes the keychain entry and removes the settings the launcher wrote from every tool).
- **Revoked key:** at startup, a 401/403 removes the stored key and returns the user to first run with a plain message. On Connect or Replace, the key is simply not accepted.

## 6. Consus services the launcher depends on

- `GET /v1/models` with `x-api-key`: validates the key and lists the models it can use.
- `DELETE /v1/me/key` with `x-api-key`: sign out revokes a sign-in key (origin `cli-login`); a pasted key gets 403 and the portal is the place.
- `GET /v1/me/device-policy` with `x-api-key` and `If-None-Match`: the org's settings from the portal, at start, on connect, and on window focus (at most once a minute). Contract: `gov_open_router/specs/device-policy.md`; the launcher's half: `docs/device-policy.md`.
- Portal: `GET /cli/login?v=1&challenge=…&device=…&tool=launcher` (browser) and `POST /api/cli/exchange {verifier}` (polled). Contract: `gov_open_router/specs/cli-login/README.md`. The portal must list `launcher` in `CLI_TOOLS` (both copies) before a launcher with sign-in is published.

Org settings (built 2026-09-24): read from the `io.consus.launcher` managed preferences a device-management profile sets (keys in the README): allowed tools, compliance level, endpoint, org name, web access. Since 2026-11-11 also from the portal, fetched with the user's key, device management winning field by field.

## 7. Per-tool behavior

| Tool | Detect | Configure | Key | Launch |
|---|---|---|---|---|
| Claude Desktop | `Claude.app` | Gateway entry in `~/Library/Application Support/Claude-3p/configLibrary/`, with the org's connectors in its `managedMcpServers` | Launcher binary as the credential helper | The app, placed in the glass |
| ChatGPT | `ChatGPT.app` | Compliance template merged key by key into `~/.codex/config.toml` | Environment of the process the launcher starts | The app, placed in the glass |
| Claude Code | `claude` on PATH or the login shell | `~/.claude-consus-gateway/settings.json`; the org's connectors through `claude mcp` (server `slack`, user scope), their write tools in `permissions.deny` | `apiKeyHelper` pointing at the launcher | Terminal, in `~/Consus` |
| Codex CLI | `codex`, or the one inside ChatGPT.app | `~/.codex-consus-gateway/config.toml` + model catalog | Fetched from the keychain helper into Codex's environment | Terminal, in `~/Consus` |
| Pi | `pi` | `~/.pi-consus-gateway/models.json` + default model | Pi runs the launcher's helper per request | Terminal, in `~/Consus` |

Each template, or the module that embeds it, records the doc it was checked against and the date. Configs are merged, never overwritten: the launcher owns only its keys, and sign out removes only those.

## 8. Non-goals
- No local proxy. No TLS interception ever.
- No enforcement, watching, or config repair.
- No autostart or background process. (The tray icon is a companion of the open app; see section 2.)
- No local database.
- No network calls beyond the Consus hosts. No analytics, telemetry, or crash reporting.

## 9. Signing and release
- `release.yml` compiles the app on every merge to `main`. Its Run workflow button signs that build into a universal `.dmg` and `.pkg` and the Windows `.msi` files, attaches SBOMs and checksums, and drafts the GitHub Release for a person to publish. No version bump: the workflow sets the version (README, "Releases and SBOM").
- **Signing and notarization** run when the Apple secrets exist (names at the top of `release.yml`) and are skipped otherwise. Consus Industries, Inc. is enrolled (team K4P2D65BQD, 2026-09-29); from v0.2.3 the app and `.dmg` are signed with Developer ID Application, the `.pkg` with Developer ID Installer, and all three are notarized and stapled. A crash of Apple's `notarytool` on the runner is retried up to three times.
- **Windows:** `.msi` for x64 and ARM64 in each release. From v1.0.0 the app and the `.msi` are signed with Microsoft Artifact Signing (account `consus-signing`, profile `consus-launcher`; the Consus Industries identity validation expires 2029-01-01, renew before then). Window placement in the glass is not planned on Windows (Eric, 2026-09-25).
- **No in-app updater:** it would be a network host beyond the Consus hosts.

## 10. Status and what's next
Done: connect flow, five tools on macOS, glass placement, quit together, sign out, CI with tests, release pipeline, README, Terminal installer, org settings from device management, removing a turned-off tool's settings, model names and limits from the gateway's `/v1/models` (Pi's list, the Codex and ChatGPT catalog, Claude Code's context window), signed and notarized macOS releases (v0.2.3), ChatGPT's key from the helper (v0.2.4), Windows at parity with signed releases and an update notice fed by the portal (v1.0.0), Claude Code and Claude Desktop kept off Anthropic's network (v1.1.0), the model catalog and plugin downloads off too, web access as an org setting with Claude Code's shell sandboxed, and sign-in with the company account through the portal with revoking sign-out (v1.2.0, 2026-10-26).

Org settings from the portal, fetched with the user's key (2026-11-11, `docs/device-policy.md`).

Next:
1. Device-management kit: the portal's Launcher page already builds the settings profile; next is its privacy (PPPC) payload, so employees get no Automation or Accessibility prompts, which the signed app now makes possible.

## 11. Working style
Plan before building. One PR at a time, reviewed, with CI green before merge. Ask before a decision that changes scope; if something is not in these notes, the default answer is no. Short commit messages. No em dashes anywhere in copy or comments.
