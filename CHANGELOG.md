# Changelog

What changed in each release. Each release's GitHub page shows its section.

## v1.13.0 (2026-12-30)

- Your organization's label (`Label`, or set in the Consus portal; for example "ITAR Allowed, No CUI") is shown in the tools the launcher sets up: as Claude Desktop's banner, as the provider's name in ChatGPT and Codex and under each model in their model picker, as OpenCode's and Cline's provider name, as a status line under Claude Code's prompt, as a line in Pi's footer, and at the start of the window title in the launcher's VS Code (re-applied at each launch, not a lock; a title of your own that it replaces comes back when the label goes). 1 to 60 letters, digits, spaces and `. , : _ / -`, starting with a letter or a digit. From device management an invalid label is an error, as any invalid setting there; from the portal it is ignored. VS Code's model group keeps the name "Consus Gateway". A new, changed or removed label shows the next time each app is opened from the launcher, since that is when the launcher rewrites the app's settings; sign out and turning a tool off also take out what the label added. Without a label every tool's settings and command line are exactly as before. The Account view lists it with the other settings.

## v1.12.0 (2026-12-29)

- The launcher's window can always be found. It is no longer pinned behind other windows while a tool runs: the Dock or taskbar icon, Cmd-Tab or Alt-Tab, and opening the app again each bring it back, and on Windows a second start brings the running launcher forward. A launched tool still comes to the front once; on macOS, click its tile to bring it forward again (on Windows, only VS Code's).
- A menu bar (macOS) or notification area (Windows) icon: who is signed in, open the window, open a ready tool, quit.
- Quitting asks first when it would close tools the launcher started, and names them. On macOS the close button hides the window and keeps the tools running; on Windows it offers to minimize instead.
- A new look that matches consus.io: a solid window in every state, IBM Plex and Neutral Face, keyboard navigation (type to find a tool, arrow keys, Enter).
- Each tool has a page saying what the launcher sets up, what it turns off, and that your own setup is left alone. Errors say what happened and offer one next step, with details to copy. Offline and gateway errors at start no longer drop you on the sign-in screen.
- Sign out asks first and says what it removes. Settings your organization manages are shown with a lock and where they came from; Sync now reads the portal's settings at once.

## v1.11.0 (2026-12-21)

- Windows, dual mode (`Mode` `dual`, or chosen in the Consus portal): the Claude and ChatGPT tiles open a Consus copy of the installed app beside the person's own, with its own folders under `%USERPROFILE%\.consus-launcher\homes`. The launcher never closes, counts or writes to the person's own app while it runs. With IT's own settings for an app on the computer, its tile says so and opens nothing. What the two still share is in SECURITY.md. Without `Mode`, nothing changes.
- Windows: `consus claude` and `consus codex` start Claude Code or Codex in your own terminal and folder, set up as the tiles set them up, through `consus.cmd`, which the installer puts in a `bin` folder beside the launcher and adds to the computer's PATH. Uninstalling takes both away again. Open a new terminal after installing.
- ChatGPT and Codex on Windows: commands run in OpenAI's newer sandbox (`prefer_mxc = true` under `[features]`). On some PCs the older one could not start Codex's helper from ChatGPT's Microsoft Store folder, so every command failed. Codex calls the setting "under development" and says so each time it starts, on macOS too. The launcher writes it at each launch; for the Consus portal's ChatGPT and Codex scripts, download them again once the portal carries this version.

## v1.10.0 (2026-12-17)

- macOS: `consus claude` and `consus codex` start Claude Code or Codex in your own terminal, in the folder you are in, set up as the tiles set them up. `claude` and `codex` stay yours. Each start reads your organization's settings and models fresh, with the last ones as a fallback offline; when something is missing it says so in one sentence and starts nothing. The launcher puts the command at `~/.local/bin/consus` without a password, never replaces another `consus`, and never edits your shell's startup files: the Open tab shows the line to add when that folder is not on your `PATH`. Sessions keep running when the launcher quits.
- macOS: the Claude Code and Codex tiles have **New window in a folder…**, another window in a folder you pick. The tile itself still opens `~/Consus`.
- Claude Code's `/model` menu lists the Consus models by name, in your organization's order, with the level beside each (Claude Code 2.1.242 or later; older versions ignore it). On macOS and Windows.
- A folder's own settings can no longer send a Claude Code or Codex session elsewhere: Claude Code starts with the launcher's settings file, which outranks the folder's and fixes the variables that change its provider, address, key, headers, proxy and trusted certificates; on macOS Codex gets the key from the launcher's helper instead of `CONSUS_API_KEY`, so a folder's MCP server cannot ask for it. Codex on Windows is unchanged.
- Settings files are written whole (to a temp file, then renamed), so sessions starting together never read half of one.
- macOS, dual mode (`Mode` `dual`, or chosen in the Consus portal): the Claude and ChatGPT tiles open a separate Consus copy of the app beside the person's own, which the launcher then never closes, moves, changes or reads. Each copy is an unmodified clone of the installed app, signature-checked before every start and refreshed when the app updates, with its own home folder for its chats, logs, caches, sign-ins and connector tokens; its updater is off and Claude's copy does not claim `claude://`. Connectors go to the copies only. Moving to dual mode removes what an earlier launcher wrote into the person's own apps; moving back, turning a tool off or signing out removes the copy's Consus settings and clone and keeps its chats. With IT's own settings for an app on the Mac, its tile says so and opens nothing. What the two copies still share is in SECURITY.md. Without `Mode`, or with any other value, nothing changes; on Windows nothing changes.

## v1.9.0 (2026-12-14)

- OpenCode, the eighth tool, on macOS and Windows, off unless your organization turns it on (`opencode` in `Tools`, or in the Consus portal). One tile covers OpenCode 1.x and 2.x. The launcher opens it in its own folder, `~/.opencode-consus-gateway`, with its own database and state, set up with the Consus models your key can use; your own `~/.config/opencode` is never written. The key comes from the launcher's helper into `CONSUS_API_KEY` in the session only, never a file. Session sharing, the update check, the model catalog fetch and OpenCode's free models are off; web fetch follows `WebAccess` and web search is always off. OpenCode 2.x's shared background server is turned off for the launcher's folder, so each session gets a private one that ends with it. Under your organization's managed `opencode.json`, the launcher writes nothing.
- Cline CLI, the ninth tool, on macOS and Windows, off unless your organization turns it on (`cline` in `Tools`). The launcher opens it in its own folder, `~/.cline-consus-gateway`; your own `~/.cline` is never touched. The key comes from the launcher's helper into `OPENAI_API_KEY` in the session only, and the launcher also sets `OPENAI_BASE_URL` to your Consus endpoint, so an OpenAI SDK call in a command Cline's agent runs reaches Consus, not OpenAI. Telemetry, auto-update and feature flags are off; web fetch follows `WebAccess` and web search is always off. Cline is started so that it leaves no background process holding the key, and the launcher stops one it finds in its own folder at each launch and at sign out.
- For both: the commands their agent runs can read the key from their environment, and neither has a shell sandbox. That is why both are off unless your organization lists them; SECURITY.md has the details, and the README lists the connections each still makes.
- Dependencies: six RustSec advisories fixed and two yanked crates replaced (patch releases only).

## v1.8.1 (2026-12-02)

- Windows: ChatGPT lists the Consus models again with ChatGPT 26.1123 and later. That version runs its Codex engine from inside its install folder and no longer copies it to `%LOCALAPPDATA%\OpenAI\Codex\bin`, where the launcher looked for it. On a PC that never had an older ChatGPT, the launcher found no engine, could not build the model list, and ChatGPT showed OpenAI's own models, which the gateway refuses ("missing a compliance level"). The launcher now uses the engine in ChatGPT's install folder, and the old copy only for a ChatGPT before 26.1123. On a PC upgraded from an older ChatGPT, the list was built from the old copy, so it could miss newer models; it now comes from the current one.
- Codex on Windows without Codex CLI installed, which runs ChatGPT's engine instead, finds that engine the same way. With ChatGPT 26.1123 it also opens again: run outside the app, that engine stopped at once with "this CLI has no complete local package", and the launcher now starts it in the mode that works without the app (`--no-daemon`). When Codex cannot list its models, its tile now says so, as it already did on macOS.
- For IT: Codex's lock (`requirements.toml`) no longer denies reading any path (`[permissions.filesystem] deny_read`: `.env` files, `~/.ssh`, `~/.aws`, `~/.azure`, `~/.config/gcloud`, `~/.kube`). On Windows the rule stopped both tools on a locked PC: ChatGPT 26.1123 would not start a chat ("unreadable glob `C:\**\*.env` cannot be safely expanded from a filesystem root"), and Codex CLI 0.171 refuses any read-deny rule without its administrator sandbox ("cannot enforce deny-read restrictions directly; refusing to run unsandboxed"). The lock is one text for macOS and Windows, so the rule is gone on macOS too. Everything else in the lock stays: the agent's network reaches only your Consus endpoint, sandbox modes and approvals are still restricted, and web search, browser and computer use stay off. Download the Codex lock from the Consus portal again and push it; a lock already on a machine keeps the old rule until then.
- When the launcher cannot update ChatGPT's model list, the tile now says why: the engine was not found, it did not list its models, none of its models is one the key can use, or the launcher could not write to its folder. It no longer says to keep the model ChatGPT opened on: without the list, ChatGPT opens on one of OpenAI's models, so that advice did not help.

## v1.8.0 (2026-11-24)

- Your organization's own connectors can now be one of Claude Desktop's own servers, such as Microsoft 365, set once by an admin in the Consus portal. The launcher writes it into Claude Desktop at every launch, so it no longer has to be typed in again after each one. Such a connector has no URL: it names the server (`"server": "microsoft365"`) and is written exactly as saved. It is for Claude Desktop only.
- A connector that goes only to Claude Desktop may have single spaces in its name ("Microsoft 365"). A connector that also goes to Claude Code keeps the old rule: letters, digits, `-` and `_`.
- The tile's one-time notice and the Keys tab show the server a connector names where it has no URL: "Microsoft 365 (microsoft365)".
- The checks are otherwise unchanged: no command to run, no headers or secrets, no variable references. The launcher keeps no list of Claude Desktop's servers; which ones can be chosen is decided in the portal.
- A launcher before 1.8.0 skips a connector of this kind, and one with a space in its name, and writes the rest. Nothing is shown; update the launcher to get it.

## v1.7.0 (2026-11-21)

- VS Code, the seventh tool, on macOS and Windows, off unless your organization turns it on (`vscode` in `Tools`, or in the Consus portal). The launcher opens VS Code as a separate instance with its own folder, `~/.vscode-consus-gateway`, set up with the Consus models your key can use and your organization's default model; your own VS Code settings, extensions and sign-ins are never touched. Nothing is downloaded: VS Code's chat ships inside VS Code (1.147 or later).
- VS Code cannot take a key from another program, so each time it opens the launcher shows the steps to give it the key once, and a Copy key button. The key goes on the clipboard only when you click it, is hidden from clipboard history, and is cleared after two minutes. This is the one tool where the key crosses the clipboard.
- Web access off holds in VS Code too: its fetch tool is refused, and the commands its agent runs go through VS Code's agent sandbox with no network.
- For IT: the policy document has VS Code's managed policies (telemetry, the agent's network filter and sandbox), which the Consus portal renders into a lock. The lock is machine-wide, so it also applies to people's own VS Code; it leaves updates and extensions alone. Under it the launcher still writes its own instance's files, because policies cannot carry the model list.
- A launcher before 1.7.0 skips `vscode`, so a tool list naming only `vscode` shows no tool there.

## v1.6.0 (2026-11-18)

- Model order: your organization's admin can set, in the Consus portal, the order every tool lists models in and the model it starts on. It never hides a model or adds one; a model the admin did not place comes after the ordered ones, and a tool none of whose models are in the order stays as it was. In Claude Code it also decides what `opus` and `sonnet` mean; in Pi, a start model the admin names replaces your own pick. The Keys tab shows the order.
- Your organization's own connectors: an admin can add MCP servers as JSON in the Consus portal, and the launcher writes them into Claude Desktop and Claude Code as saved, after checking each again (remote servers only, no commands, no headers or secrets, no variable references). The tile tells you once when one is added or changed. Removed in the portal, a server is removed at each app's next launch; sign out removes them. On Windows with an npm install of Claude Code, such a server needs `node` to be found and is skipped with a notice when it is not.
- Claude Desktop starts on the first model in the order (it has no start-model setting of its own).
- For IT: on a machine with a Claude lock file, the model order and connectors for Claude come from the lock; push the lock files again after changing either in the portal.
- A tile's notice now stays until that tool is next opened, instead of being cleared when the launcher refreshes.

## v1.5.1 (2026-11-13)

- Locked machines: signing in now puts the launcher's key helpers in place for every tool, and so does each start while signed in. A lock file your device management pushes (Claude Code's `managed-settings.json`, Claude Desktop's profile, Factory's settings file) names one of these helpers, but until now the launcher made a helper only when it set a tool up itself, which it never does under a lock, so the locked tool could not get a key.
- Sign out returns Claude Desktop to its normal mode. The launcher records that it switched Claude into gateway mode, and sign out uses that record to switch it back, even after Claude has added its own preferences to the file. Before, sign out left Claude in gateway mode with no configuration. A machine that signed in on an earlier launcher and has opened Claude since has no record, so there sign out still leaves Claude in gateway mode: delete `claude_desktop_config.json` in `~/Library/Application Support/Claude-3p` (`%LOCALAPPDATA%\Claude-3p` on Windows) with Claude closed.
- Sign out first closes Claude Desktop and ChatGPT if they hold the launcher's settings, because both write their settings back as they quit, which undid the sign out. An app the launcher never set up is left open. If one will not close, sign out still removes the settings and says which app to close.
- macOS: with two people logged in at once (fast user switching), the launcher no longer takes the other person's Claude Desktop or ChatGPT for yours. Before, the tile showed Running, and clicking it tried to close the other person's app, failed, and did not open yours.

## v1.5.0 (2026-11-12)

- Factory: Factory's `droid` agent is a sixth tool, on macOS, for organizations that turn it on (it is not in the default set: `factory` in `Tools`, or on in the Consus portal). The launcher opens `droid` in Terminal with its own home and an organization settings file that removes web search and image generation, refuses Factory's own models, and admits models only at your endpoint; prompts and responses go only to Consus. If a `droid` version stops reading that file, the tile refuses to open. Factory still receives your sign-in, its feature flags, and token counts for each turn, and its Automations and `/bug` upload content with no setting to stop them (README, "Tools"). The first launch asks you to sign in to Factory.
- With no `Tools` set, every tool shows but Factory; the Keys tab says "All but Factory".

## v1.4.0 (2026-11-11)

- Connectors: when your organization's admin sets a Slack app's client ID in the Consus portal, the launcher sets Slack up in Claude Desktop and Claude Code, so each person clicks Connect once in each. Slack's write tools are blocked in both apps; the Slack app's read-only scopes are the control. Cleared in the portal, Slack is gone at each app's next launch; sign out removes it. On a machine with a Claude lock file, the lock carries Slack and the launcher adds none (README, "Tools" and "Troubleshooting").
- The Keys tab lists the connectors your organization turned on.

## v1.3.1 (2026-11-11)

- Codex CLI starts again with the launcher's settings. The newest ChatGPT's built-in Codex leaves out a field in its model list that Codex CLI 0.147 requires, so a model list the launcher built from it stopped `codex` with "missing field `supports_parallel_tool_calls`". The launcher now fills the field in. ChatGPT was not affected.

## v1.3.0 (2026-11-11)

- The launcher reads your organization's settings from the Consus portal. An admin chooses the tools, compliance level, web access, and organization name on the portal's Launcher page, and every signed-in launcher picks them up when it starts or its window comes forward, with no file to push. Device management still wins wherever it sets a value. The launcher keeps the last settings it read, so it works offline, and removes them when you sign out.
- If you pushed the Consus Launcher settings profile, remove it to get settings from the portal.
- If your organization's endpoint is a logging proxy, it must forward `GET /v1/me/device-policy` and pass the `If-None-Match` and `ETag` headers through (README, "For IT admins").
- A setting this launcher version does not know, such as a newer compliance level or tool, hides the tools and asks you to update the launcher, instead of falling back to a default.
- A tool your key has no models for shows greyed out with the reason, instead of failing when you open it.
- The Keys tab lists each setting and where it came from: your IT, the Consus portal, this computer, or the default.

## v1.2.4 (2026-11-05)

- The app the Windows installer installs now passes signature verification. Since v1.0.0 the bundler rewrote the signed app to stamp the bundle type into it before packaging, so the installed `consus-launcher.exe` reported a hash mismatch while the `.msi` itself verified. Every release build now installs the x64 `.msi` on the build machine and checks the installed app's signature.
- The Windows installers are named `-windows-x64.msi` and `-windows-arm64.msi`, so the x64 one that most PCs need is listed first on the release page, and the release notes and README say which to pick. The ARM64 installer was listed first, and on an Intel PC it stops with "not supported by this processor type".

## v1.2.3 (2026-11-04)

- The ChatGPT tile shows RUNNING while ChatGPT is open. ChatGPT 26.930 restarts itself in a new process a few seconds after it opens; the launcher took that for the app closing, so the tile went back to OPEN, quitting the launcher left ChatGPT open, and clicking the tile again restarted it. The launcher now follows ChatGPT to the new process.

## v1.2.2 (2026-11-02)

- ChatGPT lists the Consus models again. ChatGPT 26.930 moved a program the launcher uses to build that list, and dropped a model it was built from, so the picker showed OpenAI's models and the gateway refused them.
- If the launcher cannot update ChatGPT's model list, it now says so on the ChatGPT tile. Notices sent while a tool opens stay on the tile instead of being cleared.
- Dependency updates: rustls, sha2, getrandom, Vite, the Tauri CLI, and the rust-cache build action.

## v1.2.1 (2026-10-27)

- While you sign in, the launcher says when your approval has landed and the key is being prepared, instead of still asking you to approve.
- One policy document. Every setting the launcher writes into a tool, and every setting only a device-management lock may carry, now lives in `policy/launcher-policy.json`; the launcher embeds it, the README's per-tool table is generated from it, and each release attaches it so the Consus portal renders the lock files from the same values. What the launcher writes is unchanged.

## v1.2.0 (2026-10-26)

- Sign in with your company account instead of pasting a key. The launcher opens the Consus portal, you approve in the browser, and a key that is yours alone, named after this computer and expiring after 30 days, goes straight to the keychain. Pasting a key stays for organizations without SSO. A key the Consus credential helper already obtained on the machine is used as is.
- Sign out revokes the key in Consus, not just on this computer. The Keys tab shows who is signed in and when the key expires.

- Claude Desktop no longer polls Anthropic's model catalog, checks fetched hostnames with Anthropic in Code sessions, or lets users add plugin marketplaces and uploads. Its remaining Anthropic connection, the sandbox VM bundle downloaded at the first Cowork or Code session, is now stated in the README.
- Claude Code also gets the documented telemetry, error-report, and feedback switches, and the sign-in a desktop launcher can offer is off.
- Web access is a policy. Web search is never offered in Claude Code or Claude Desktop (the gateway refuses it). What the agent reaches from the machine (Claude Code's WebFetch and, on macOS and Linux, its shell through Claude Code's own sandbox; Claude Desktop's Web Fetch and sandbox; the sandbox network of ChatGPT and Codex) is off by default; the new `WebAccess` org setting turns it on. Pi has no sandbox and Windows has none for Claude Code, so their shells are not restricted; the README says so, tool by tool.
- README: which settings the launcher cannot lock (and which managed files from the portal do), CUI means `fedramp-high`, and Codex's `requirements.toml` lock.

## v1.1.0 (2026-10-18)

- Claude Code and Claude Desktop no longer contact Anthropic on their own; only the gateway's calls leave the machine. The launcher turns off their analytics, crash and error reports, feature flags, update checks, Claude Code's plugin marketplace download and WebFetch domain check, and Claude Desktop's connector icons, connector directory, and artifact preview.
- In Claude Desktop, artifacts no longer render, and the app no longer updates itself: install new versions yourself. Claude Code doesn't update itself either; run `claude update`.
- Signing in to a Claude.ai account is turned off, since it would bypass the gateway: `/login` in Claude Code, and the Claude.ai option on Claude Desktop's start screen.

## v1.0.0 (2026-10-03)

- Windows is no longer a preview: the `.msi` and the app are signed by Consus Industries, Inc. (Microsoft Artifact Signing), so Windows shows the publisher instead of "Unknown publisher".
- Says when a newer launcher is out: it reads a public file on `portal.consus.io` and links to the release. It never updates itself. Off by default on machines IT manages; the `UpdateNotice` setting turns it on or off.
- README: how to update and uninstall, and the signing identity IT needs to pre-approve the macOS permissions.
- Tauri 2.12.

## v0.2.4 (2026-10-02)

- ChatGPT gets the Consus key from the launcher's key helper, the way Claude does. On Windows, ChatGPT 26.924 and later opens again: the launcher starts it through its Store package, which the new version requires.
- On macOS, ChatGPT also works when opened from the Dock, once the launcher has set it up.

## v0.2.3 (2026-09-29)

- macOS releases are signed by Consus Industries, Inc. (Apple Developer ID, team K4P2D65BQD) and notarized by Apple, so the `.dmg` and `.pkg` open without a warning.
- The release build retries Apple's notarization upload if it fails.

## v0.2.2 (2026-09-26)

- After connecting, the tool list stays hidden until the launcher has checked which tools are allowed and installed, instead of showing all five for a moment.
- The Windows installer uses Consus artwork.

## v0.2.1 (2026-09-26)

First public release.

- Windows (x64 and ARM64): all five tools, org settings from the registry, and `.msi` installers.
- Org settings from device management on macOS: `EndpointURL`, `ComplianceLevel`, `Tools`, `OrgName`.
- Leaves a tool alone, and labels it "Managed by your organization", when a machine-wide policy already sets how Claude Code or Claude Desktop connects.
- Removes its settings from a tool the organization turns off.
- Model names, limits, reasoning levels, and pricing come from the gateway's `/v1/models` for Pi, Codex, ChatGPT, and Claude Code.

## v0.2.0 (2026-09-25)

Not published; replaced by v0.2.1.

## v0.1.0 (2026-09-24)

Not published. The first build: connect with a Consus key kept in the macOS Keychain, then open Claude Desktop, ChatGPT, Claude Code, Codex, or Pi already set up for Consus.
