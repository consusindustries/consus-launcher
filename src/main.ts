import { getCurrentWindow } from "@tauri-apps/api/window";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { listen } from "@tauri-apps/api/event";

const PORTAL_URL = "https://portal.consus.io";
// Tools the launcher detects, configures, and launches.
type Tool = "desktop" | "chatgpt" | "code" | "codex" | "pi" | "opencode" | "cline" | "factory" | "vscode";
const TOOLS: Tool[] = ["desktop", "chatgpt", "code", "codex", "pi", "opencode", "cline", "factory", "vscode"];
const DOWNLOAD: Record<Tool, string> = {
  desktop: "https://claude.ai/download",
  chatgpt: "https://openai.com/chatgpt/download/",
  code: "https://claude.com/claude-code",
  codex: "https://developers.openai.com/codex",
  pi: "https://pi.dev",
  opencode: "https://opencode.ai",
  cline: "https://cline.bot/cli",
  factory: "https://factory.ai",
  vscode: "https://code.visualstudio.com/download",
};
const NOT_INSTALLED: Record<Tool, string> = {
  desktop: "Not installed · get it from claude.ai/download",
  chatgpt: "Not installed · get it from openai.com",
  code: "Not installed · get it from claude.com/claude-code",
  codex: "Not installed · get it from developers.openai.com/codex",
  pi: "Not installed · get it from pi.dev",
  opencode: "Not installed · get it from opencode.ai",
  cline: "Not installed · get it from cline.bot",
  factory: "Not installed · get it from factory.ai",
  vscode: "Not installed · get it from code.visualstudio.com",
};
const isTool = (k: string): k is Tool => (TOOLS as string[]).includes(k);
// Tools the launcher has running right now; more than one can be up.
const running = new Set<Tool>();

interface ConnectResult {
  models: unknown;
  model_count: number;
  email: string | null;
}

type ConnectError =
  | { kind: "Revoked" }
  | { kind: "Network"; message: string }
  | { kind: "Rejected"; message: string };

interface KeyInfo {
  key: string;
  mask: string;
  user: string;
  models: number;
  added: string;
}

// Who signed in, from the launcher's signin.json (no secret in it).
interface SigninMeta {
  owner: string;
  org_id: string;
  key_id: string;
  label: string;
  expires: string;
  source: "signin" | "helper" | "pasted" | "";
}

type SigninError =
  | { kind: "NotStarted" }
  | { kind: "Expired" }
  | { kind: "Refused"; message: string }
  | { kind: "Network"; message: string };

let signinMeta: SigninMeta | null = null;
// The sign-in attempt in progress, if any; a new attempt or Cancel retires
// the old one, whose loop then stops at its next turn.
let signinAttempt = 0;
// How long one attempt waits for the approval, as the helper script does.
const SIGNIN_BUDGET_MS = 10 * 60 * 1000;

interface KeyStore {
  def: KeyInfo | null;
}

let cur: Tool | null = null;
let K: KeyStore = { def: null };

function $<T extends HTMLElement = HTMLElement>(id: string): T {
  const el = document.getElementById(id);
  if (!el) throw new Error(`missing #${id}`);
  return el as T;
}

function esc(x: string): string {
  return String(x).replace(/[&<>"]/g, (c) =>
    ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c] ?? c,
  );
}

function mask(k: string): string {
  return "••••" + k.slice(-4);
}

function validate(k: string): string | null {
  k = (k || "").trim();
  if (!k) return "Paste a key first.";
  if (k.length < 16) return "That key looks cut off. Copy it again from the portal.";
  return null;
}

const REVOKED_MESSAGE = "This key was revoked. Sign in again.";

// Portal commands reject with a ConnectError object; keychain commands reject with a string.
function connectErrorMessage(err: unknown): string {
  if (typeof err === "string") return "The portal accepted the key, but it could not be saved to your keychain. (" + err + ")";
  if ((err as ConnectError).kind === "Network") {
    const detail = (err as { message?: string }).message;
    return "Could not reach the portal. Check your connection." + (detail ? " (" + detail + ")" : "");
  }
  if (settingsError) return settingsError;
  return "That key was not accepted by the portal.";
}

let userConnected = false;
let currentModels: unknown = null;
// Set when the org's launcher settings are invalid, or carry a value this
// launcher cannot use: the launcher then shows why instead of configuring
// anything.
let settingsError: string | null = null;

type Source = "mdm" | "portal" | "local" | "default";
type Field = "endpoint" | "level" | "tools" | "org_name" | "web_access" | "connectors" | "models";

interface SettingsView {
  org_name: string | null;
  // Complete, including who can fix it.
  error: string | null;
  header: string | null;
  sources: Record<Field, Source>;
  values: {
    endpoint: string;
    level: string;
    tools: string[] | null;
    web_access: boolean;
    // Connector names ("Slack").
    connectors: string[];
    // The org's model order (base ids) and start model; null is each tool's own.
    models: { list: string[]; default: string | null } | null;
  } | null;
  portal_updated_at: string | null;
}

const SOURCE_LABEL: Record<Source, string> = {
  mdm: "Set by your IT",
  portal: "From the Consus portal",
  local: "Set on this computer",
  default: "Default",
};

function toolName(key: string): string {
  return isTool(key) ? (toolTile(key).querySelector(".nm")?.textContent ?? key) : key;
}

// "claude-sonnet-5-5 (start), claude-opus-5-5", or each tool's own order.
function modelOrder(m: { list: string[]; default: string | null } | null): string {
  if (!m) return "Each tool's own";
  return m.list.map((id) => (id === m.default ? id + " (start)" : id)).join(", ");
}

// The Keys tab's Settings block: each value and where it came from.
function renderSettings(s: SettingsView): void {
  const v = s.values;
  const rows: [Field, string, string][] = v
    ? [
        ["tools", "Tools", v.tools ? v.tools.map(toolName).join(", ") || "None" : "All but OpenCode, Cline, Factory and VS Code"],
        ["level", "Compliance", v.level],
        ["web_access", "Web access", v.web_access ? "On" : "Off"],
        ["connectors", "Connectors", v.connectors.join(", ") || "None"],
        ["models", "Model order", modelOrder(v.models)],
        ["endpoint", "Endpoint", v.endpoint],
        ["org_name", "Organization", s.org_name ?? "Not set"],
      ]
    : [];
  $("settingsRow").innerHTML = rows
    .map(([f, name, value]) => '<div class="m">' + esc(name) + ": " + esc(value) + " · " + SOURCE_LABEL[s.sources[f]] + "</div>")
    .join("");
  $("settingsRow").style.display = rows.length ? "" : "none";
  const updated = s.portal_updated_at ? new Date(s.portal_updated_at) : null;
  $("settingsNote").textContent =
    updated && !isNaN(updated.getTime()) ? "The Consus portal's settings were last changed " + updated.toLocaleString() + "." : "";
}

async function loadSettings(): Promise<void> {
  const s = await invoke<SettingsView>("get_settings");
  $("orgName").textContent = s.org_name ?? "Consus";
  $("settingsFrom").textContent = s.header ?? "";
  settingsError = s.error;
  if (settingsError) {
    $("empty").querySelector("b")!.textContent = "Launcher settings need attention.";
    $("empty").querySelector("span")!.textContent = settingsError;
  } else if (K.def) {
    // Settings can change while the launcher runs: a fixed error clears.
    showPickATool();
  }
  renderSettings(s);
}

// When the org's settings in the Consus portal were last asked for.
let lastSync = 0;

// Asks the gateway for the org's settings from the portal, with the key in
// use; at most once a minute unless `now`. When they changed, the header,
// the Keys tab, and the tiles follow.
async function syncPolicy(now: boolean): Promise<void> {
  const key = K.def?.key;
  if (!key || (!now && Date.now() - lastSync < 60_000)) return;
  lastSync = Date.now();
  const changed = await invoke<boolean>("sync_device_policy", { key }).catch(() => false);
  if (!changed || K.def?.key !== key) return;
  await loadSettings().catch(() => undefined);
  await refreshTools();
}

function applyConnectResult(rawKey: string, result: ConnectResult): KeyInfo {
  currentModels = result.models;
  const owner = signinMeta?.owner || result.email || null;
  return {
    key: rawKey,
    mask: mask(rawKey),
    user: owner ?? mask(rawKey),
    models: result.model_count,
    added: new Date().toLocaleDateString(),
  };
}

// A freshly minted key takes a few seconds to be accepted at the gateway.
// Ask until it is, for up to half a minute, then report whatever came back.
async function validateWithPatience(key: string): Promise<ConnectResult> {
  const until = Date.now() + 30_000;
  for (;;) {
    try {
      return await invoke<ConnectResult>("validate_key", { key });
    } catch (err) {
      if ((err as ConnectError).kind !== "Revoked" || Date.now() > until) throw err;
      await new Promise((r) => setTimeout(r, 2000));
    }
  }
}

// What the empty glass says once connected.
function showPickATool(): void {
  $("empty").querySelector("b")!.textContent = "Pick a tool.";
  $("empty").querySelector("span")!.textContent = "It opens here, set up for Consus.";
}

function signedInNote(): string {
  return K.def
    ? "Signed in as " + K.def.user + ". Every tool here uses Consus. Anything not installed links to the vendor; Consus never installs software."
    : "";
}

function setConnected(on: boolean): void {
  $("connect").style.display = on ? "none" : "block";
  $("main").style.display = on ? "flex" : "none";
  $("status").classList.toggle("off", !on);
  $("statusT").textContent = on ? "CONNECTED" : "NOT CONNECTED";
  if (on && K.def) {
    showPickATool();
    $("whoNote").textContent = signedInNote();
    renderKeys();
    void Promise.allSettled([refreshTools(), syncPolicy(true)]).then(showConnectorNotices).then(refreshCommandNote);
  } else {
    $("commandNote").hidden = true;
    notices.clear();
    ($("keyIn") as HTMLInputElement).value = "";
    $("keyErr").textContent = "";
    (["c1", "c2", "c3"] as const).forEach((c) => ($(c).className = "cn"));
    $("c1").textContent = "1";
    $("c2").textContent = "2";
    $("c3").textContent = "3";
  }
}

function renderKeys(): void {
  if (!K.def) return;
  const m = signinMeta;
  const how =
    m?.source === "signin" ? "signed in" :
    m?.source === "helper" ? "signed in (credential helper)" :
    "pasted";
  const expiry = m?.expires ? " · expires " + esc(m.expires) : "";
  $("defRow").innerHTML =
    '<div class="t"><span>' + esc(K.def.mask) + "</span></div>" +
    '<div class="m">' + esc(K.def.user) + " · " + K.def.models + " models · " + how + expiry + "</div>" +
    '<div class="acts"><button class="mini" data-change="def">REPLACE</button></div><div id="edit-def"></div>';
  $("keyNote").textContent =
    m?.source === "signin" || m?.source === "helper"
      ? "Every tool uses this key. It lives in your system keychain, is yours alone, and expires on its own. Sign out revokes it."
      : "Every tool uses this key. It lives in your system keychain. A pasted key can only be revoked in the portal.";
}

function editor(slot: string): void {
  const box = $("edit-" + slot);
  if (box.innerHTML) {
    box.innerHTML = "";
    return;
  }
  box.innerHTML =
    '<input class="keyin" type="password" placeholder="Paste a key from portal.consus.io" id="in-' + slot + '" aria-label="New key">' +
    '<div style="display:flex;gap:6px;margin-top:8px">' +
    '<button class="mini" data-save="' + slot + '" style="border-color:var(--orange);color:#F3EBD6">SAVE</button>' +
    '<button class="mini" data-cancel="' + slot + '">CANCEL</button>' +
    '<button class="mini" data-portal="1">OPEN PORTAL ↗</button></div>' +
    '<div class="err" id="err-' + slot + '" role="alert"></div>';
  $("in-" + slot).focus();
}

async function resetAll(): Promise<void> {
  // Revokes the key and forgets it (keychain, record, an adopted helper copy).
  const r = await invoke<{ revoked: boolean; message: string }>("revoke_key").catch((err) => ({
    revoked: false,
    message: "Signed out on this computer. " + String(err),
  }));
  // Best effort; the UI resets below either way. What could not be done
  // (an app that would not close) is shown with the sign-out message.
  let removal = "";
  try {
    await invoke("remove_tool_configs");
  } catch (err) {
    removal = " " + String(err);
  }
  signinMeta = null;
  K = { def: null };
  // Sign out also dropped the org's settings from the portal.
  await loadSettings().catch(() => undefined);
  $("signinErr").textContent = r.message + removal;
  cur = null;
  $("empty").style.display = "";
  $("vscodeSteps").hidden = true;
  document.querySelectorAll<HTMLElement>(".tool").forEach((x) => {
    x.classList.remove("on");
    x.querySelector(".go")!.textContent = "OPEN";
  });
  $("empty").querySelector("b")!.textContent = "Sign in, then pick a tool.";
  $("empty").querySelector("span")!.textContent = "One time, with your company account.";
  setConnected(false);
}

function signinErrorMessage(err: unknown): string {
  const e = err as SigninError;
  if (e?.kind === "Expired") return "That sign-in expired or was already used. Start again.";
  if (e?.kind === "Refused") return "The portal could not sign you in: " + e.message;
  if (e?.kind === "Network") return "Could not reach the portal. Check your connection. (" + e.message + ")";
  if (e?.kind === "NotStarted") return "";
  return String(err);
}

// Sign in through the portal: open the approval page, then ask (at the pace
// the portal allows) whether it was approved, until it was, failed, was
// cancelled, or ten minutes passed.
async function signIn(): Promise<void> {
  const attempt = ++signinAttempt;
  const mine = () => signinAttempt === attempt;
  const btn = $<HTMLButtonElement>("signinBtn");
  btn.disabled = true;
  $("signinErr").textContent = "";
  $("signinWait").querySelector("span")!.textContent = "Waiting for you to approve in the browser\u2026";
  $("signinWait").style.display = "";
  const deadline = Date.now() + SIGNIN_BUDGET_MS;
  try {
    const url = await invoke<string>("start_signin");
    await openUrl(url);
    for (;;) {
      if (!mine()) return;
      if (Date.now() > deadline) {
        void invoke("cancel_signin");
        $("signinErr").textContent = "No approval arrived in ten minutes. Start again when you are ready.";
        return;
      }
      const p = await invoke<{ meta: SigninMeta | null; retry_ms: number }>("poll_signin");
      if (!mine()) return;
      if (p.meta) {
        signinMeta = p.meta;
        // The key is issued; the gateway takes a few seconds to accept it.
        $("signinWait").querySelector("span")!.textContent = "Approved. Preparing your key, about 15 seconds\u2026";
        break;
      }
      await new Promise((r) => setTimeout(r, Math.max(1000, p.retry_ms)));
    }
    userConnected = true;
    const key = (await invoke<string | null>("keychain_get_key")) ?? "";
    const result = await validateWithPatience(key);
    K.def = applyConnectResult(key, result);
    setConnected(true);
  } catch (err) {
    if (mine()) $("signinErr").textContent = signinErrorMessage(err) || connectErrorMessage(err);
  } finally {
    if (mine()) {
      btn.disabled = false;
      $("signinWait").style.display = "none";
    }
  }
}

function cancelSignIn(): void {
  signinAttempt++;
  void invoke("cancel_signin");
  $("signinWait").style.display = "none";
  $<HTMLButtonElement>("signinBtn").disabled = false;
}

function wireWindowControls(): void {
  const win = getCurrentWindow();
  document.querySelectorAll<HTMLElement>(".chrome .lights i[data-action]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const action = btn.dataset.action;
      if (action === "close") void win.close();
      else if (action === "minimize") void win.minimize();
      else if (action === "maximize") void win.toggleMaximize();
    });
  });
  $("chrome").addEventListener("dblclick", (e) => {
    if ((e.target as HTMLElement).closest(".lights")) return;
    void win.toggleMaximize();
  });
}

function wireConnect(): void {
  $("signinBtn").addEventListener("click", () => void signIn());
  $("signinCancel").addEventListener("click", cancelSignIn);
  $("openPortal").addEventListener("click", () => {
    void openUrl(PORTAL_URL);
    $("c1").className = "cn done";
    $("c1").textContent = "✓";
    $("c2").className = "cn done";
    $("c2").textContent = "✓";
    ($("keyIn") as HTMLInputElement).focus();
  });
  $("keyIn").addEventListener("input", () => {
    $("keyErr").textContent = "";
  });
  $("connectBtn").addEventListener("click", () => {
    const v = ($("keyIn") as HTMLInputElement).value;
    const e = validate(v);
    if (e) {
      $("keyErr").textContent = e;
      return;
    }
    const rawKey = v.trim();
    $("connectBtn").textContent = "CHECKING…";
    (async () => {
      const btn = $<HTMLButtonElement>("connectBtn");
      btn.disabled = true;
      userConnected = true;
      try {
        const result = await invoke<ConnectResult>("validate_key", { key: rawKey });
        signinMeta = await invoke<SigninMeta>("store_pasted_key", { key: rawKey, owner: result.email });
        K.def = applyConnectResult(rawKey, result);
        setConnected(true);
      } catch (err) {
        $("keyErr").textContent = connectErrorMessage(err);
      } finally {
        btn.disabled = false;
        btn.textContent = "CONNECT";
      }
    })();
  });
  $("keyIn").addEventListener("keydown", (e) => {
    if ((e as KeyboardEvent).key === "Enter") $("connectBtn").click();
  });
}

function wireKeysTab(): void {
  $("p-keys").addEventListener("click", (e) => {
    const t = e.target as HTMLElement;
    if (t.dataset.change) {
      editor(t.dataset.change);
      return;
    }
    if (t.dataset.cancel) {
      $("edit-" + t.dataset.cancel).innerHTML = "";
      return;
    }
    if (t.dataset.portal) {
      void openUrl(PORTAL_URL);
      return;
    }
    if (t.dataset.save) {
      const slot = t.dataset.save;
      const v = ($("in-" + slot) as HTMLInputElement).value;
      const er = validate(v);
      if (er) {
        $("err-" + slot).textContent = er;
        return;
      }
      const rawKey = v.trim();
      const btn = t as HTMLButtonElement;
      btn.textContent = "SAVING…";
      (async () => {
        btn.disabled = true;
        try {
          const result = await invoke<ConnectResult>("validate_key", { key: rawKey });
          signinMeta = await invoke<SigninMeta>("store_pasted_key", { key: rawKey, owner: result.email });
          K.def = applyConnectResult(rawKey, result);
          setConnected(true);
        } catch (err) {
          $("err-" + slot).textContent = connectErrorMessage(err);
          btn.disabled = false;
          btn.textContent = "SAVE";
        }
      })();
      return;
    }
    if (t.id === "signOut") void resetAll();
  });
  $("p-keys").addEventListener("input", (e) => {
    const id = (e.target as HTMLElement).id || "";
    if (id.indexOf("in-") === 0) $("err-" + id.slice(3)).textContent = "";
  });
}

function toolTile(key: Tool): HTMLButtonElement {
  return document.querySelector<HTMLButtonElement>(`.tool[data-app="${key}"]`)!;
}

interface ToolStatus {
  allowed: boolean;
  managed: boolean;
  installed: boolean;
  icon: string | null;
  // Why the key cannot use this tool: the tile is greyed out with it.
  no_models: string | null;
}

// A tile's notice (a connector that could not be set, or one the org added),
// kept through refreshes and cleared when that tool is next opened.
const notices = new Map<Tool, string>();
// The tools the launcher sets up, at the last refresh: allowed, installed,
// and not managed by the org's lock.
let setUp: Tool[] = [];

async function refreshTools(): Promise<void> {
  const status = await invoke<Record<string, ToolStatus>>("detect_tools", { models: currentModels });
  setUp = TOOLS.filter((k) => status[k]?.allowed && status[k]?.installed && !status[k]?.managed);
  // Until the first answer, the list stays hidden: the org's settings and
  // what is installed decide which tiles show and how they look.
  $("p-open").classList.remove("pending");
  // Set every time: the settings, and so this note, can change while the
  // launcher runs.
  $("whoNote").textContent =
    settingsError ??
    (TOOLS.some((k) => status[k]?.allowed) ? signedInNote() : "Your organization has not enabled any tools in the launcher.");
  for (const key of TOOLS) {
    const st = status[key] ?? { allowed: false, managed: false, installed: false, icon: null, no_models: null };
    const b = toolTile(key);
    // Tools the org's settings leave out are not shown at all.
    b.style.display = st.allowed ? "" : "none";
    if (!st.allowed) continue;
    const go = b.querySelector<HTMLElement>(".go")!;
    const sb = b.querySelector<HTMLElement>("[data-sb]")!;
    const ic = b.querySelector<HTMLElement>(".ic")!;
    if (st.icon) {
      if (ic.querySelector("img")?.src !== st.icon) {
        const img = document.createElement("img");
        img.src = st.icon;
        img.alt = "";
        img.onerror = () => {
          ic.classList.remove("real");
          ic.textContent = ic.dataset.glyph ?? "";
        };
        ic.replaceChildren(img);
      }
      ic.classList.add("real");
    } else {
      ic.classList.remove("real");
      ic.textContent = ic.dataset.glyph ?? "";
    }
    if (st.installed) {
      delete b.dataset.missing;
      b.classList.remove("missing");
      if (go.textContent !== "RUNNING") go.textContent = "OPEN";
      // Greyed, not hidden: the reason is what a person, or IT on a call,
      // can act on. A tool already running stays usable until it exits.
      const greyed = running.has(key) ? null : st.no_models;
      b.classList.toggle("nomodels", greyed !== null);
      // A machine-wide policy sets this tool up; the launcher just opens it.
      sb.textContent = greyed ?? notices.get(key) ?? (st.managed ? "Managed by your organization" : (sb.dataset.d ?? ""));
    } else {
      b.dataset.missing = "1";
      b.classList.remove("nomodels");
      b.classList.add("missing");
      go.textContent = "GET IT ↗";
      sb.textContent = NOT_INSTALLED[key];
    }
  }
  showNewWindow();
}

// The second action on the Claude Code and Codex tiles (macOS, where the
// `consus` command is): another window, in a folder the person picks.
function newWindowButton(key: Tool): HTMLButtonElement | null {
  return document.querySelector<HTMLButtonElement>(`.newwin[data-new="${key}"]`);
}

function showNewWindow(): void {
  for (const key of ["code", "codex"] as Tool[]) {
    const b = toolTile(key);
    const nw = newWindowButton(key);
    if (!nw) continue;
    nw.hidden = !commandShown || b.style.display === "none" || !!b.dataset.missing || b.classList.contains("nomodels");
  }
}

async function launchInFolder(key: Tool): Promise<void> {
  const b = toolTile(key);
  const nw = newWindowButton(key)!;
  const sb = b.querySelector<HTMLElement>("[data-sb]")!;
  nw.disabled = true;
  notices.delete(key);
  sb.textContent = sb.dataset.d ?? "";
  try {
    // False: the person closed the folder dialog; nothing opened.
    const opened = await invoke<boolean>("launch_tool_in_folder", { tool: key, rect: await glassRect(), models: currentModels ?? [] });
    if (opened) {
      running.add(key);
      activateTile(b, key);
      $("vscodeSteps").hidden = true;
    }
  } catch (err) {
    sb.textContent = String(err);
  } finally {
    nw.disabled = false;
  }
}

type CommandStatus =
  | { state: "ready" }
  | { state: "not_on_path"; line: string; file: string | null }
  | { state: "taken"; path: string }
  | { state: "failed"; message: string };

// Whether this is a Mac with the `consus` command: the Rust side says null
// elsewhere.
let commandShown = false;

// The note under the tiles about the `consus` command: how to use it, or the
// one line that puts it on PATH, shown and never written for the person.
async function refreshCommandNote(): Promise<void> {
  const st = await invoke<CommandStatus | null>("consus_command_status").catch(() => null);
  commandShown = st !== null;
  showNewWindow();
  const note = $("commandNote");
  const terminalTools = (["code", "codex"] as Tool[]).filter((k) => toolTile(k).style.display !== "none");
  if (!st || terminalTools.length === 0 || !K.def) {
    note.hidden = true;
    return;
  }
  const cmds = terminalTools.map((k) => (k === "code" ? "consus claude" : "consus codex")).join(" or ");
  note.replaceChildren();
  if (st.state === "ready") {
    note.textContent = `In any terminal, ${cmds} starts it in that folder, set up like the tile.`;
  } else if (st.state === "not_on_path") {
    const where = st.file ? `add this line to ${st.file}, then open a new terminal` : "run this once, then open a new terminal";
    note.textContent = `To start ${cmds} from any terminal, ${where}:`;
    const code = document.createElement("code");
    code.textContent = st.line;
    note.appendChild(code);
  } else if (st.state === "taken") {
    note.textContent = `The consus command is not set up: ${st.path} is another program, and the launcher leaves it alone.`;
  } else {
    note.textContent = st.message;
  }
  note.hidden = false;
}

function showNotice(key: Tool, message: string): void {
  notices.set(key, message);
  toolTile(key).querySelector<HTMLElement>("[data-sb]")!.textContent = message;
}

// The org's own MCP servers that are new or changed since this person was
// last told, each on the tiles it is written to. Once per change.
async function showConnectorNotices(): Promise<void> {
  if (!K.def) return;
  const due = await invoke<{ tool: string; message: string }[]>("connector_notices", { setUp }).catch(() => []);
  for (const n of due) if (isTool(n.tool)) showNotice(n.tool, n.message);
}

// The glass rect in screen points, where a launched app's window goes.
async function glassRect(): Promise<{ x: number; y: number; w: number; h: number }> {
  const win = getCurrentWindow();
  const [pos, scale] = await Promise.all([win.outerPosition(), win.scaleFactor()]);
  const r = $("glass").getBoundingClientRect();
  const inset = 16;
  return {
    x: pos.x / scale + r.left + inset,
    y: pos.y / scale + r.top + inset,
    w: r.width - 2 * inset,
    h: r.height - 2 * inset,
  };
}

function activateTile(b: HTMLButtonElement, key: Tool): void {
  document.querySelectorAll<HTMLButtonElement>(".tool").forEach((x) => {
    x.classList.remove("on");
    const k = x.dataset.app ?? "";
    const other = isTool(k) && x !== b && !running.has(k) && !x.dataset.missing;
    if (other) x.querySelector(".go")!.textContent = "OPEN";
  });
  b.classList.add("on");
  b.querySelector(".go")!.textContent = "RUNNING";
  cur = key;
  $("empty").style.display = "none";
}

async function launchTool(b: HTMLButtonElement, key: Tool): Promise<void> {
  if (b.disabled || b.classList.contains("nomodels")) return;
  const go = b.querySelector<HTMLElement>(".go")!;
  const sb = b.querySelector<HTMLElement>("[data-sb]")!;
  b.disabled = true;
  go.textContent = "OPENING…";
  // Cleared before the launch, not after: a notice sent during it must stay.
  notices.delete(key);
  sb.textContent = sb.dataset.d ?? "";
  try {
    await invoke("launch_tool", { tool: key, rect: await glassRect(), models: currentModels ?? [] });
    running.add(key);
    activateTile(b, key);
    // The steps belong to VS Code; another tool's window takes the glass.
    $("vscodeSteps").hidden = key !== "vscode";
    if (key === "vscode") showVsCodeSteps();
  } catch (err) {
    go.textContent = "OPEN";
    sb.textContent = String(err);
  } finally {
    b.disabled = false;
  }
}

// VS Code cannot take the key from the launcher, so every time it opens the
// steps to paste it are shown, with the key one click away. In the side
// panel, under the tiles: a window in the glass would cover them there. Copied from
// Rust, never through this page; cleared from the clipboard after two
// minutes.
function showVsCodeSteps(): void {
  $("vscodeCopied").textContent = "";
  $("vscodeSteps").hidden = false;
}

function wireVsCodeSteps(): void {
  $("vscodeCopy").addEventListener("click", () => {
    const note = $("vscodeCopied");
    invoke("vscode_copy_key").then(
      () => (note.textContent = "Copied. It is cleared from the clipboard in two minutes."),
      (err) => (note.textContent = String(err)),
    );
  });
  $("vscodeDone").addEventListener("click", () => {
    $("vscodeSteps").hidden = true;
  });
}

function wireTools(): void {
  document.querySelectorAll<HTMLButtonElement>(".newwin").forEach((nw) => {
    nw.addEventListener("click", () => {
      const a = nw.dataset.new ?? "";
      if (isTool(a)) void launchInFolder(a);
    });
  });
  document.querySelectorAll<HTMLButtonElement>(".tool").forEach((b) => {
    b.addEventListener("click", () => {
      const a = b.dataset.app ?? "";
      if (!isTool(a)) return;
      if (b.dataset.missing) {
        void openUrl(DOWNLOAD[a]);
        b.querySelector("[data-sb]")!.textContent = "Download opened in your browser. Install it, then come back.";
        return;
      }
      void launchTool(b, a);
    });
  });
}

function wireTabs(): void {
  document.querySelectorAll<HTMLButtonElement>(".tabs button").forEach((b) => {
    b.addEventListener("click", () => {
      document.querySelectorAll<HTMLButtonElement>(".tabs button").forEach((x) => {
        x.classList.toggle("on", x === b);
        x.setAttribute("aria-selected", x === b ? "true" : "false");
      });
      (["open", "keys"] as const).forEach((n) => $("p-" + n).classList.toggle("on", b.dataset.tab === n));
    });
  });
}

async function restoreSession(): Promise<void> {
  // A key the credential helper script already obtained on this machine
  // is adopted, so nobody signs in twice.
  const storedKey = await invoke<string | null>("keychain_get_key");
  if (storedKey) return restoreKey(storedKey, true);
  const adopted = await invoke<string | null>("adopt_helper_key").catch(() => null);
  if (adopted) await restoreKey(adopted, false);
}

// `mayBeReplaced`: the helper script may have signed in again since this key
// was stored, so if the gateway refuses it, the helper's newer one is tried.
async function restoreKey(storedKey: string, mayBeReplaced: boolean, takenOver = false): Promise<void> {
  if (userConnected) return;
  signinMeta = await invoke<SigninMeta | null>("signin_info").catch(() => null);
  let result: ConnectResult;
  try {
    result = await invoke<ConnectResult>("validate_key", { key: storedKey });
  } catch (err) {
    // If the user connected with a new key while this was in flight, the
    // stored key is no longer the one we validated, so leave it alone.
    if (userConnected) return;
    if ((err as ConnectError).kind === "Revoked") {
      if (takenOver) {
        // A key the helper got seconds ago can be refused until the gateway
        // knows it. It stays stored: the next start tries it again, and
        // forgets it then if it is refused.
        $("signinErr").textContent = REVOKED_MESSAGE;
        return;
      }
      // Forgotten for good, the helper script's copy included, so it is
      // not adopted again at the next start.
      await invoke("discard_dead_key").catch(() => undefined);
      if (mayBeReplaced && !userConnected) {
        const newer = await invoke<string | null>("adopt_helper_key").catch(() => null);
        if (newer) return restoreKey(newer, false, true);
      }
      await loadSettings().catch(() => undefined);
      signinMeta = null;
      $("signinErr").textContent = REVOKED_MESSAGE;
    } else if (settingsError) {
      $("signinErr").textContent = settingsError;
    }
    // Network/Rejected failures at startup: leave the stored key alone and
    // stay on first-run rather than guess at a transient-vs-permanent error.
    return;
  }
  if (userConnected) return;
  K.def = applyConnectResult(storedKey, result);
  setConnected(true);
}

interface Update {
  version: string;
  url: string;
}

// The portal's note of the newest launcher, read at start and twice a day.
// The launcher never updates itself: this only points at the download.
async function checkUpdate(): Promise<void> {
  const u = await invoke<Update | null>("check_update").catch(() => null);
  const b = $("update");
  if (!u) {
    b.style.display = "none";
    return;
  }
  b.textContent = `Consus Launcher ${u.version} is available. Download ↗`;
  b.onclick = () => void openUrl(u.url);
  b.style.display = "";
}

function init(): void {
  document.querySelectorAll<HTMLElement>(".tool [data-sb]").forEach((el) => {
    el.dataset.d = el.textContent ?? "";
  });
  document.querySelectorAll<HTMLElement>(".tool .ic").forEach((ic) => {
    ic.dataset.glyph = ic.textContent ?? "";
  });
  wireWindowControls();
  wireConnect();
  wireKeysTab();
  wireTools();
  wireVsCodeSteps();
  wireTabs();
  void listen<string>("tool-exited", (e) => {
    if (!isTool(e.payload)) return;
    running.delete(e.payload);
    if (e.payload === "vscode") $("vscodeSteps").hidden = true;
    const b = toolTile(e.payload);
    b.classList.remove("on");
    b.querySelector(".go")!.textContent = "OPEN";
    if (cur === e.payload) {
      const next = [...running][0] ?? null;
      cur = next;
      if (next) toolTile(next).classList.add("on");
    }
    if (running.size === 0) $("empty").style.display = "";
    void refreshTools();
  });
  void listen<{ tool: string; message: string }>("tool-notice", (e) => {
    if (isTool(e.payload.tool)) showNotice(e.payload.tool, e.payload.message);
  });
  void getCurrentWindow().onFocusChanged(({ payload: focused }) => {
    if (!focused || !K.def) return;
    void Promise.allSettled([refreshTools(), syncPolicy(false)]).then(showConnectorNotices).then(refreshCommandNote);
  });
  void checkUpdate();
  setInterval(() => void checkUpdate(), 12 * 60 * 60 * 1000);
  void loadSettings()
    .catch(() => undefined)
    .then(restoreSession);
}

init();
