import { getCurrentWindow } from "@tauri-apps/api/window";
import { invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { openUrl } from "@tauri-apps/plugin-opener";
import { listen } from "@tauri-apps/api/event";

const PORTAL_URL = "https://portal.consus.io";

// macOS draws its own window buttons over the bar; Windows has its own
// title bar. A preview page may set the platform before this runs.
const PLATFORM: "mac" | "windows" =
  (document.documentElement.dataset.platform as "mac" | "windows" | undefined) ??
  (navigator.userAgent.includes("Windows") ? "windows" : "mac");
document.documentElement.dataset.platform = PLATFORM;

// Tools the launcher detects, configures, and launches.
type Tool = "desktop" | "chatgpt" | "code" | "codex" | "pi" | "opencode" | "cline" | "factory" | "vscode";
const TOOLS: Tool[] = ["desktop", "chatgpt", "code", "codex", "pi", "opencode", "cline", "factory", "vscode"];

const META: Record<Tool, { name: string; glyph: string; desc: string; site: string; url: string }> = {
  desktop: { name: "Claude Desktop", glyph: "C", desc: "Chat, docs, analysis", site: "claude.ai/download", url: "https://claude.ai/download" },
  chatgpt: { name: "ChatGPT", glyph: "G", desc: "Chat, docs, analysis", site: "openai.com", url: "https://openai.com/chatgpt/download/" },
  code: { name: "Claude Code", glyph: ">_", desc: "Terminal agent", site: "claude.com/claude-code", url: "https://claude.com/claude-code" },
  codex: { name: "Codex", glyph: ">_", desc: "Terminal agent", site: "developers.openai.com/codex", url: "https://developers.openai.com/codex" },
  pi: { name: "Pi", glyph: "π", desc: "Terminal agent", site: "pi.dev", url: "https://pi.dev" },
  opencode: { name: "OpenCode", glyph: "O", desc: "Terminal agent", site: "opencode.ai", url: "https://opencode.ai" },
  cline: { name: "Cline", glyph: "C", desc: "Terminal agent", site: "cline.bot", url: "https://cline.bot/cli" },
  factory: { name: "Factory", glyph: "F", desc: "Terminal agent", site: "factory.ai", url: "https://factory.ai" },
  vscode: { name: "VS Code", glyph: "VS", desc: "Its own VS Code. Do not sign in to GitHub there.", site: "code.visualstudio.com", url: "https://code.visualstudio.com/download" },
};
// What the launcher sets up for each tool, from the README: where it opens,
// where its settings go, whether the person's own setup is touched, and
// what is turned off. "~/" reads as the user folder on Windows.
const DETAILS: Record<Tool, { opens: string; writes: string; yours: string; off: string; outside?: string }> = {
  desktop: { opens: "The Claude app, in gateway mode", writes: "Claude's gateway settings", yours: "Your Claude.ai account is not used. In dual mode a separate Consus copy opens and your own app is left exactly as it is.", off: "Claude.ai sign-in, web search, crash reports, analytics, auto-update" },
  chatgpt: { opens: "The ChatGPT app, in Codex mode", writes: "~/.codex/config.toml, merged key by key", yours: "Your own codex reads the same file until you sign out. In dual mode a separate Consus copy opens and your own app is left exactly as it is.", off: "Web search, analytics, feedback upload" },
  code: { opens: "Terminal, in an empty Consus folder", writes: "Its own profile, ~/.claude-consus-gateway", yours: "Your ~/.claude is never touched.", off: "Claude.ai sign-in, web search, analytics, error reports, update checks", outside: "The claude command you run yourself is not set up. Use this tile, or consus claude in any terminal." },
  codex: { opens: "Terminal, in an empty Consus folder", writes: "Its own profile, ~/.codex-consus-gateway", yours: "Your ~/.codex is not used.", off: "Web search, analytics, feedback, update check", outside: "The codex command you run yourself is not set up. Use this tile, or consus codex in any terminal." },
  pi: { opens: "Terminal, in an empty Consus folder", writes: "Its own profile, ~/.pi-consus-gateway", yours: "Your ~/.pi is never touched.", off: "Install telemetry, update check", outside: "The pi command you run yourself is not set up. Open Pi from this tile." },
  opencode: { opens: "Terminal, in an empty Consus folder", writes: "Its own folder, ~/.opencode-consus-gateway", yours: "Your own OpenCode settings are read beneath the launcher's, never written.", off: "Web search, session sharing, update check, free models", outside: "The opencode command you run yourself is not set up. Open OpenCode from this tile." },
  cline: { opens: "Terminal, in an empty Consus folder", writes: "Its own folder, ~/.cline-consus-gateway", yours: "Your ~/.cline is never touched.", off: "Telemetry, auto-update, feature flags", outside: "The cline command you run yourself is not set up. Open Cline from this tile." },
  factory: { opens: "Terminal, in an empty Consus folder", writes: "Its own home, ~/.factory-consus-gateway", yours: "Your ~/.factory is never touched. Factory asks you to sign in to Factory once.", off: "Web search, telemetry, cloud sync, auto-update", outside: "The droid command you run yourself is not set up. Open Factory from this tile." },
  vscode: { opens: "A separate VS Code window", writes: "Its own instance, ~/.vscode-consus-gateway", yours: "Your own VS Code, its settings and extensions are never touched.", off: "Telemetry, feedback, updates" },
};
const home = (p: string) => (PLATFORM === "windows" ? p.replace(/~\//g, "%USERPROFILE%\\").replace(/\//g, "\\") : p);

const isTool = (k: string): k is Tool => (TOOLS as string[]).includes(k);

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
// The approval page of the attempt in progress, to open it again.
let signinUrl: string | null = null;
// How long one attempt waits for the approval, as the helper script does.
const SIGNIN_BUDGET_MS = 10 * 60 * 1000;

let K: { def: KeyInfo | null } = { def: null };
let version = "";
// The last problem shown, for "Copy diagnostics". Never holds the key.
let lastProblem = "";

function $<T extends HTMLElement = HTMLElement>(id: string): T {
  const el = document.getElementById(id);
  if (!el) throw new Error(`missing #${id}`);
  return el as T;
}

function svg(name: string): string {
  return `<svg class="i" aria-hidden="true"><use href="#i-${name}"/></svg>`;
}

function esc(x: string): string {
  return String(x).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c] ?? c);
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

// ---------- Views ----------

type View = "loading" | "signin" | "problem" | "home" | "account" | "tool";

function setView(v: View): void {
  $("app").dataset.view = v;
  // A note is gone once its tool's page, where it was shown, is left.
  if (v !== "tool") retireNote();
  syncBar();
}

function view(): View {
  return $("app").dataset.view as View;
}

// Keeps the tray in step with the screen.
function syncBar(): void {
  // The panel shows who and how; the bar only names the app.
  syncTray();
}

let toastTimer = 0;
function toast(message: string): void {
  const t = $("toast");
  t.textContent = message;
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (t.hidden = true), 3200);
}

// ---------- Errors people can read ----------

// Shown in place: the first sentence, short. The whole text is kept for
// "Copy details".
function shortError(err: unknown): string {
  const full = typeof err === "string" ? err : err && typeof err === "object" && "message" in err ? String((err as { message: unknown }).message) : String(err);
  if (full.length <= 140) return full;
  const first = full.split(/(?<=\.)\s/)[0] ?? full;
  return first.length > 140 ? first.slice(0, 137) + "…" : first;
}

function diagnostics(): string {
  return [
    `Consus Launcher ${version || "(version unknown)"}`,
    `Platform: ${PLATFORM} (${navigator.userAgent})`,
    `Time: ${new Date().toISOString()}`,
    `Screen: ${view()}`,
    `Signed in: ${K.def ? "yes" : "no"}${signinMeta?.source ? ` (${signinMeta.source})` : ""}`,
    `Settings: ${settingsHeader ?? "none"}${settingsError ? `; error: ${settingsError}` : ""}`,
    `Problem: ${lastProblem || "none"}`,
  ].join("\n");
}

async function copyDiagnostics(): Promise<void> {
  try {
    await navigator.clipboard.writeText(diagnostics());
    toast("Diagnostics copied. They hold no key.");
  } catch {
    toast("Could not copy. Select the text on screen instead.");
  }
}

const REVOKED_MESSAGE = "Your session ended: this computer's key was revoked or has expired. Sign in again.";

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
let settingsHeader: string | null = null;

type Source = "mdm" | "portal" | "local" | "default";
type Field = "endpoint" | "level" | "tools" | "org_name" | "label" | "web_access" | "connectors" | "models";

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
    // The org's label, which the tools show in place of "Consus Gateway"
    // (Claude Desktop's banner, ChatGPT's, Codex's, OpenCode's and Cline's
    // provider) or add (VS Code's title, Claude Code's status line, Pi's footer).
    label: string | null;
    // Connector names ("Slack").
    connectors: string[];
    // The same, for each tool the launcher adds them to, by tool key.
    tool_connectors: Partial<Record<Tool, string[]>>;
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

// The org settings name tools as the README does ("claude-desktop").
const SETTING_ID: Record<string, Tool> = {
  "claude-desktop": "desktop",
  "chatgpt-desktop": "chatgpt",
  "claude-code": "code",
  "codex-cli": "codex",
  pi: "pi",
  opencode: "opencode",
  cline: "cline",
  factory: "factory",
  vscode: "vscode",
};

function toolName(id: string): string {
  const k = SETTING_ID[id] ?? id;
  return isTool(k) ? META[k].name : id;
}

// "claude-sonnet-5-5 (start), claude-opus-5-5", or each tool's own order.
function modelOrder(m: { list: string[]; default: string | null } | null): string {
  if (!m) return "Each tool's own";
  return m.list.map((id) => (id === m.default ? id + " (start)" : id)).join(", ");
}

// Compliance levels in plain words: what each lets the tools use.
function levelWords(level: string): string {
  const words: Record<string, string> = {
    itar: "ITAR: models cleared for export-controlled data",
    "fedramp-low": "FedRAMP Low",
    "fedramp-moderate": "FedRAMP Moderate",
    "fedramp-high": "FedRAMP High: models cleared for CUI",
    il2: "DoD IL2",
    il4: "DoD IL4",
    il5: "DoD IL5",
  };
  const [base, extra] = level.split("+");
  const w = words[base] ?? level;
  return extra === "itar" ? `${w}, and ITAR` : w;
}

// The Account view's Settings: each value and where it came from. What the
// organization set is shown locked, not hidden.
function renderSettings(s: SettingsView): void {
  const v = s.values;
  const rows: [Field, string, string][] = v
    ? [
        ["tools", "Tools", v.tools ? v.tools.map(toolName).join(", ") || "None" : "All but OpenCode, Cline, Factory and VS Code"],
        ["level", "Compliance", levelWords(v.level)],
        ["web_access", "Web access", v.web_access ? "On" : "Off"],
        ["connectors", "Connectors", v.connectors.join(", ") || "None"],
        ["models", "Model order", modelOrder(v.models)],
        ["endpoint", "Endpoint", v.endpoint],
        ["org_name", "Organization", s.org_name ?? "Not set"],
        ["label", "Label", v.label ?? "Not set"],
      ]
    : [];
  $("settingsRows").innerHTML = rows
    .map(([f, name, value]) => {
      const src = s.sources[f];
      const locked = src === "mdm" || src === "portal";
      const how = locked
        ? `<span class="src locked">${svg("lock")}Managed by your organization · ${SOURCE_LABEL[src]}</span>`
        : `<span class="src">${SOURCE_LABEL[src]}</span>`;
      // Connectors and the model order are only ever set in the portal.
      const portal = f === "connectors" || f === "models" ? `<button class="btn is-ghost sm portal-link" data-portal>Managed in the portal ${svg("out")}</button>` : "";
      const mono = f === "endpoint" || f === "models" ? ' class="mono selectable"' : ' class="selectable"';
      return `<div><dt>${esc(name)}</dt><dd><span${mono}>${esc(value)}</span>${how}${portal}</dd></div>`;
    })
    .join("");
  $("settingsRows").hidden = rows.length === 0;
  const updated = s.portal_updated_at ? new Date(s.portal_updated_at) : null;
  $("settingsNote").textContent =
    updated && !isNaN(updated.getTime()) ? "The Consus portal's settings were last changed " + updated.toLocaleString() + "." : "";
}

let settingsNow: SettingsView | null = null;

async function loadSettings(): Promise<void> {
  const s = await invoke<SettingsView>("get_settings");
  settingsNow = s;
  $("orgName").textContent = s.org_name ?? "Consus";
  settingsHeader = s.header;
  settingsError = s.error;
  if (settingsError) lastProblem = settingsError;
  renderHomeProblem();
  renderSettings(s);
  syncBar();
}

// When the org's settings in the Consus portal were last asked for.
let lastSync = 0;

// Asks the gateway for the org's settings from the portal, with the key in
// use; at most once a minute unless `now`. When they changed, the header,
// the Account view, and the tiles follow.
// Resolves false when the read failed: the saved settings stay in use, and
// "Last synced" keeps the time of the last read that worked.
let lastAsked = 0;
async function syncPolicy(now: boolean): Promise<boolean> {
  const key = K.def?.key;
  if (!key) return false;
  if (!now && Date.now() - lastAsked < 60_000) return true;
  lastAsked = Date.now();
  const changed = await invoke<boolean>("sync_device_policy", { key }).catch(() => null);
  if (changed === null) return false;
  lastSync = Date.now();
  showSynced();
  if (!changed || K.def?.key !== key) return true;
  await loadSettings().catch(() => undefined);
  await refreshTools();
  return true;
}

function showSynced(): void {
  $("syncedAt").textContent = lastSync ? "Last synced " + new Date(lastSync).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }) : "";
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

// The settings problem, on the home view, in place of "pick a tool".
function renderHomeProblem(): void {
  $("homeProblem").hidden = !settingsError;
  $("keysHint").classList.toggle("muted", !!settingsError);
  renderConn();
  $("homeProblemT").textContent = settingsError ?? "";
  $("homeTitle").textContent = settingsError ? "Settings need attention" : "Pick a tool";
  $("homeSub").textContent = settingsError
    ? "The launcher sets nothing up until your organization's settings can be used."
    : PLATFORM === "mac"
      ? "It opens here, already set up for Consus."
      : "It opens already set up for Consus.";
}

// The panel footer's status, next to the version. All well: a green dot,
// named only for screen readers and in its tooltip. Anything else: the
// problem in words above it, which opens the home view, where the whole
// message and "Copy details" are. (Offline, a gateway error and a dead key
// have their own full screens, where the panel is not shown.)
function renderConn(): void {
  const label = !K.def ? "Not connected" : settingsError ? "Settings need attention" : "Connected";
  const ok = label === "Connected";
  const dot = $("conn");
  dot.classList.toggle("off", !ok);
  dot.setAttribute("aria-label", label);
  // Where the settings came from was once a line under the org name.
  dot.title = ok && settingsHeader ? `${label}. ${settingsHeader}.` : label;
  const warn = $<HTMLButtonElement>("connWarn");
  warn.hidden = !K.def || ok;
  warn.title = settingsError ?? "";
  warn.setAttribute("aria-label", label + ". Show details");
  $("connWarnT").textContent = label;
  // The words say it; the dot need not say it again to a screen reader.
  dot.setAttribute("aria-hidden", warn.hidden ? "false" : "true");
}

function setConnected(on: boolean): void {
  if (on && K.def) {
    renderKeys();
    renderHomeProblem();
    setView("home");
    void Promise.allSettled([refreshTools(), syncPolicy(true)]).then(showConnectorNotices).then(refreshCommandNote);
  } else {
    renderConn();
    $("commandNote").hidden = true;
    notices.clear();
    errors.clear();
    ($("keyIn") as HTMLInputElement).value = "";
    $("keyErr").textContent = "";
    document.querySelectorAll("#pasteAlt .steps li").forEach((li) => li.classList.remove("done"));
    setView("signin");
  }
  syncBar();
}

function renderKeys(): void {
  if (!K.def) return;
  const m = signinMeta;
  const how = m?.source === "signin" ? "Signed in with Consus" : m?.source === "helper" ? "Signed in (credential helper)" : "Pasted key";
  const rows: [string, string, boolean][] = [
    ["Person", K.def.user, false],
    ["Key", K.def.mask, true],
    ["How", how, false],
    ["Models", String(K.def.models), false],
  ];
  if (m?.expires) rows.push(["Expires", m.expires, false]);
  $("whoRows").innerHTML = rows
    .map(([k, v, mono]) => `<span class="k">${esc(k)}</span><span class="v${mono ? " mono" : ""} selectable">${esc(v)}</span>`)
    .join("");
  const signedIn = m?.source === "signin" || m?.source === "helper";
  $("keyNote").textContent = signedIn
    ? "Every tool uses this key. It lives in your system keychain, is yours alone, and expires on its own."
    : "Every tool uses this key. It lives in your system keychain. A pasted key can only be revoked in the portal.";
  $("signOutNote").textContent = signedIn
    ? "Revokes this computer's key in Consus, so it stops working in every tool, and removes the launcher's settings from each tool. Your history stays."
    : "Removes the key from this computer and the launcher's settings from each tool. Your history stays. A pasted key keeps working until you revoke it in the portal.";
}

// ---------- Confirmations ----------

interface Ask {
  title: string;
  text: string;
  list?: string[];
  note?: string;
  ok: string;
  danger?: boolean;
  alt?: string;
}

let confirmSeq = 0;
let confirmSettle: ((v: "ok" | "alt" | "cancel") => void) | null = null;

// Resolves "ok", "alt", or "cancel" (Escape included).
function confirmWith(a: Ask): Promise<"ok" | "alt" | "cancel"> {
  const dlg = $<HTMLDialogElement>("confirmDlg");
  $("confirmTitle").textContent = a.title;
  $("confirmText").textContent = a.text;
  $("confirmList").innerHTML = (a.list ?? []).map((x) => `<li>${esc(x)}</li>`).join("");
  $("confirmNote").textContent = a.note ?? "";
  const ok = $<HTMLButtonElement>("confirmOk");
  ok.textContent = a.ok;
  ok.className = a.danger ? "btn is-danger" : "btn";
  $("confirmAlt").hidden = !a.alt;
  $("confirmAlt").textContent = a.alt ?? "";
  // A question asked while another is open replaces it: the earlier one
  // answers "cancel" now. Its close event arrives later, after this one is
  // showing, so the answer is tied to the question, not to the next event.
  const mine = ++confirmSeq;
  confirmSettle?.("cancel");
  if (dlg.open) dlg.close("cancel");
  dlg.returnValue = "cancel";
  dlg.showModal();
  $("confirmCancel").focus();
  return new Promise((resolve) => {
    confirmSettle = resolve;
    const onClose = (): void => {
      // Replaced by a later question: that one owns the dialog now.
      if (mine !== confirmSeq) return dlg.removeEventListener("close", onClose);
      // The close of the question this one replaced, arriving late.
      if (dlg.open) return;
      dlg.removeEventListener("close", onClose);
      confirmSettle = null;
      resolve((dlg.returnValue as "ok" | "alt") || "cancel");
    };
    dlg.addEventListener("close", onClose);
  });
}

async function confirmSignOut(): Promise<void> {
  const signedIn = signinMeta?.source === "signin" || signinMeta?.source === "helper";
  const openApps = TOOLS.filter((t) => running.has(t)).map((t) => META[t].name);
  const choice = await confirmWith({
    title: "Sign out of Consus?",
    text: signedIn
      ? "This revokes this computer's key in Consus, so it stops working in every tool. The launcher's settings are removed from each tool; your history stays."
      : "The key is removed from this computer and the launcher's settings from each tool; your history stays. A pasted key keeps working until you revoke it in the portal.",
    list: openApps,
    note: openApps.length
      ? "Claude and ChatGPT close first if they are open with the launcher's settings. Terminal sessions stay open but stop working once the key is revoked."
      : "",
    ok: "Sign out",
    danger: true,
  });
  if (choice === "ok") await resetAll();
}

async function resetAll(): Promise<void> {
  const btn = $<HTMLButtonElement>("signOut");
  btn.disabled = true;
  btn.textContent = "Signing out…";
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
  running.clear();
  opening.clear();
  $("vscodeSteps").hidden = true;
  btn.disabled = false;
  btn.textContent = "Sign out of Consus";
  setConnected(false);
  showSigninNotice(r.message + removal, r.revoked ? "info" : "warn");
}

// ---------- Sign in ----------

function showSigninNotice(message: string, tone: "warn" | "info" = "warn"): void {
  const n = $("signinNotice");
  n.className = "notice " + tone;
  n.querySelector("use")!.setAttribute("href", tone === "info" ? "#i-check" : "#i-alert");
  $("signinNoticeT").textContent = message;
  n.hidden = !message;
}

function signinErrorMessage(err: unknown): string {
  const e = err as SigninError;
  if (e?.kind === "Expired") return "That sign-in expired or was already used. Start again.";
  if (e?.kind === "Refused") return "The portal could not sign you in: " + e.message;
  if (e?.kind === "Network") return "Could not reach the portal. Check your connection. (" + e.message + ")";
  if (e?.kind === "NotStarted") return "";
  return String(err);
}

function signinState(s: "idle" | "waiting" | "error", message = ""): void {
  $("signinIdle").hidden = s !== "idle";
  $("signinWait").hidden = s !== "waiting";
  $("signinErr").hidden = s !== "error";
  $("signinErrT").textContent = message;
  if (s === "error") lastProblem = message;
}

// Sign in through the portal: open the approval page, then ask (at the pace
// the portal allows) whether it was approved, until it was, failed, was
// cancelled, or ten minutes passed.
async function signIn(): Promise<void> {
  const attempt = ++signinAttempt;
  const mine = () => signinAttempt === attempt;
  showSigninNotice("");
  signinState("waiting");
  $("signinWaitT").textContent = "Waiting for you to approve in the browser";
  $("signinWaitD").textContent = "A Consus page opened in your browser. Approve there, then come back.";
  $("signinReopen").hidden = false;
  const deadline = Date.now() + SIGNIN_BUDGET_MS;
  try {
    signinUrl = await invoke<string>("start_signin");
    await openUrl(signinUrl);
    for (;;) {
      if (!mine()) return;
      if (Date.now() > deadline) {
        void invoke("cancel_signin");
        signinState("error", "No approval arrived in ten minutes. Start again when you are ready.");
        return;
      }
      const p = await invoke<{ meta: SigninMeta | null; retry_ms: number }>("poll_signin");
      if (!mine()) return;
      if (p.meta) {
        signinMeta = p.meta;
        // The key is issued; the gateway takes a few seconds to accept it.
        $("signinWaitT").textContent = "Approved. Preparing your key";
        $("signinWaitD").textContent = "This takes about 15 seconds.";
        $("signinReopen").hidden = true;
        break;
      }
      await new Promise((r) => setTimeout(r, Math.max(1000, p.retry_ms)));
    }
    userConnected = true;
    const key = (await invoke<string | null>("keychain_get_key")) ?? "";
    const result = await validateWithPatience(key);
    K.def = applyConnectResult(key, result);
    signinState("idle");
    setConnected(true);
  } catch (err) {
    if (mine()) signinState("error", signinErrorMessage(err) || connectErrorMessage(err));
  }
}

function cancelSignIn(): void {
  signinAttempt++;
  signinUrl = null;
  void invoke("cancel_signin");
  signinState("idle");
}

function wireSignin(): void {
  $("signinBtn").addEventListener("click", () => void signIn());
  $("signinRetry").addEventListener("click", () => void signIn());
  $("signinCancel").addEventListener("click", cancelSignIn);
  $("signinReopen").addEventListener("click", () => {
    if (signinUrl) void openUrl(signinUrl);
  });
  $("openPortal").addEventListener("click", () => {
    void openUrl(PORTAL_URL);
    const steps = document.querySelectorAll("#pasteAlt .steps li");
    steps[0]?.classList.add("done");
    ($("keyIn") as HTMLInputElement).focus();
  });
  $("keyIn").addEventListener("input", () => ($("keyErr").textContent = ""));
  $("connectBtn").addEventListener("click", () => void connectPasted());
  $("keyIn").addEventListener("keydown", (e) => {
    if (e.key === "Enter") void connectPasted();
  });
}

async function connectPasted(): Promise<void> {
  const v = ($("keyIn") as HTMLInputElement).value;
  const e = validate(v);
  if (e) {
    $("keyErr").textContent = e;
    return;
  }
  const rawKey = v.trim();
  const btn = $<HTMLButtonElement>("connectBtn");
  btn.textContent = "Checking…";
  btn.disabled = true;
  userConnected = true;
  try {
    const result = await invoke<ConnectResult>("validate_key", { key: rawKey });
    signinMeta = await invoke<SigninMeta>("store_pasted_key", { key: rawKey, owner: result.email });
    K.def = applyConnectResult(rawKey, result);
    setConnected(true);
  } catch (err) {
    $("keyErr").textContent = connectErrorMessage(err);
    lastProblem = $("keyErr").textContent ?? "";
  } finally {
    btn.disabled = false;
    btn.textContent = "Connect";
  }
}

// ---------- Account ----------

function wireAccount(): void {
  $("accountBtn").addEventListener("click", () => setView(view() === "account" ? "home" : "account"));
  // The tool list collapses to a rail of icons; the choice is remembered on this device.
  const setPanel = (rail: boolean): void => {
    const app = $("app");
    if (rail) app.dataset.panel = "rail";
    else delete app.dataset.panel;
    const t = $("panelToggle");
    const label = rail ? "Expand the tool list" : "Collapse the tool list";
    t.setAttribute("aria-expanded", String(!rail));
    t.setAttribute("aria-label", label);
    t.title = label;
    try { localStorage.setItem("consus.panel", rail ? "rail" : "full"); } catch { /* storage unavailable: not remembered */ }
  };
  let railSaved = false;
  try { railSaved = localStorage.getItem("consus.panel") === "rail"; } catch { /* default to the full panel */ }
  setPanel(railSaved);
  $("panelToggle").addEventListener("click", () => setPanel($("app").dataset.panel !== "rail"));
  $("accountBack").addEventListener("click", () => setView("home"));
  $("connWarn").addEventListener("click", () => setView("home"));
  $("replaceKey").addEventListener("click", () => {
    $("replaceBox").hidden = false;
    $("keyActions").hidden = true;
    $("replaceIn").focus();
  });
  const closeReplace = () => {
    $("replaceBox").hidden = true;
    $("keyActions").hidden = false;
    ($("replaceIn") as HTMLInputElement).value = "";
    $("replaceErr").textContent = "";
  };
  $("replaceCancel").addEventListener("click", closeReplace);
  $("replacePortal").addEventListener("click", () => void openUrl(PORTAL_URL));
  $("replaceIn").addEventListener("input", () => ($("replaceErr").textContent = ""));
  const save = async () => {
    const v = ($("replaceIn") as HTMLInputElement).value;
    const er = validate(v);
    if (er) {
      $("replaceErr").textContent = er;
      return;
    }
    const rawKey = v.trim();
    const btn = $<HTMLButtonElement>("replaceSave");
    btn.textContent = "Saving…";
    btn.disabled = true;
    try {
      const result = await invoke<ConnectResult>("validate_key", { key: rawKey });
      signinMeta = await invoke<SigninMeta>("store_pasted_key", { key: rawKey, owner: result.email });
      K.def = applyConnectResult(rawKey, result);
      closeReplace();
      setConnected(true);
      setView("account");
      toast("Key replaced. Every tool uses the new key from its next start.");
    } catch (err) {
      $("replaceErr").textContent = connectErrorMessage(err);
    } finally {
      btn.disabled = false;
      btn.textContent = "Save";
    }
  };
  $("replaceSave").addEventListener("click", () => void save());
  $("replaceIn").addEventListener("keydown", (e) => {
    if (e.key === "Enter") void save();
  });
  $("signOut").addEventListener("click", () => void confirmSignOut());
}

// ---------- Tools ----------

interface ToolStatus {
  allowed: boolean;
  managed: boolean;
  installed: boolean;
  icon: string | null;
  // Why the key cannot use this tool: the tile is greyed out with it.
  no_models: string | null;
}

type TileState = "checking" | "ready" | "missing" | "nomodels" | "opening" | "running" | "error";

let statuses: Record<string, ToolStatus> | null = null;
// Tools the launcher has running right now; more than one can be up.
const running = new Set<Tool>();
const opening = new Set<Tool>();
// A launch that failed: the short message on the tile, the whole for Copy.
const errors = new Map<Tool, string>();
// A tile's notice (a connector that could not be set, or one the org added),
// kept through refreshes and launches until the tool's page, where the whole
// note is shown, has been opened and left. The backend tells each only once.
const notices = new Map<Tool, string>();
// The tool whose page is showing its note now.
let noteShown: Tool | null = null;
// Tools waiting on the folder dialog of "New window in a folder…".
const folderAsking = new Set<Tool>();
// Set after a "Get it" click: the download opened in the browser.
const downloading = new Set<Tool>();
// The tools the launcher sets up, at the last refresh: allowed, installed,
// and not managed by the org's lock.
let setUp: Tool[] = [];
// Whether this is a Mac with the `consus` command: the Rust side says null
// elsewhere.
let commandShown = false;

function stateOf(k: Tool): TileState {
  const st = statuses?.[k];
  if (!st) return "checking";
  if (opening.has(k)) return "opening";
  if (running.has(k)) return "running";
  if (!st.installed) return "missing";
  if (st.no_models) return "nomodels";
  if (errors.has(k)) return "error";
  return "ready";
}

// Whether the launcher can bring a running tool's window forward. On
// Windows only VS Code's: a second launch of any other tool leaves its
// window where it is.
function canShow(k: Tool): boolean {
  return PLATFORM === "mac" || k === "vscode";
}

function retireNote(): void {
  if (!noteShown) return;
  notices.delete(noteShown);
  noteShown = null;
  renderTools();
}

// Running first, then ready, then what cannot open now.
const RANK: Record<TileState, number> = { running: 0, opening: 0, error: 1, ready: 1, checking: 1, nomodels: 2, missing: 3 };

function shownTools(): Tool[] {
  const q = ($("filterIn") as HTMLInputElement).value.trim().toLowerCase();
  return TOOLS.filter((k) => statuses?.[k]?.allowed)
    .filter((k) => !q || META[k].name.toLowerCase().includes(q))
    .sort((a, b) => RANK[stateOf(a)] - RANK[stateOf(b)] || TOOLS.indexOf(a) - TOOLS.indexOf(b));
}

function iconHtml(k: Tool): string {
  const icon = statuses?.[k]?.icon;
  return icon ? `<span class="ic real"><img src="${esc(icon)}" alt=""></span>` : `<span class="ic">${esc(META[k].glyph)}</span>`;
}

function tileHtml(k: Tool): string {
  const st = statuses![k];
  const s = stateOf(k);
  const m = META[k];
  let sub = esc(m.desc);
  let go = "Open";
  let subClass = "sb";
  // A failed launch is shown while the tool runs too ("New window in a
  // folder…" fails while a session is open).
  const err = errors.get(k);
  const note = notices.get(k);
  if (s === "missing") {
    sub = downloading.has(k) ? "Download opened in your browser. Install it, then come back." : `Not installed. Get it from ${esc(m.site)}.`;
    go = `Get it ${svg("out")}`;
  } else if (s === "nomodels") {
    sub = esc(st.no_models ?? "");
  } else if (s === "opening") {
    sub = "Setting it up for Consus…";
    go = `<span class="spinner" aria-hidden="true"></span>Opening`;
  } else if (err && (s === "error" || s === "running")) {
    subClass += " err";
    sub = svg("alert") + "<span>" + esc(shortError(err)) + "</span>";
    go = s === "running" ? (canShow(k) ? "Show" : "Running") : "Try again";
  } else if (note && (s === "ready" || s === "running")) {
    // The note itself, so it is read here or on the tool's page.
    sub = svg("info") + "<span>" + esc(note) + "</span>";
    if (s === "running") go = canShow(k) ? "Show" : "Running";
  } else if (s === "running") {
    sub = "Running";
    go = canShow(k) ? "Show" : "Running";
  } else if (st.managed) {
    subClass += " managed";
    sub = svg("lock") + "<span>Managed by your organization</span>";
  }
  // With the list collapsed to icons, the icon carries the mark and the
  // tooltip the words.
  const flag = err && (s === "error" || s === "running") ? "error" : note && s !== "opening" ? "note" : "";
  const tip = flag === "error" ? `${m.name}: ${shortError(err)}` : flag === "note" ? `${m.name}: ${note}` : m.name;
  const label = `${m.name}: ${s === "missing" ? "not installed, get it" : s === "running" ? (canShow(k) ? "running, show it" : "running") : s === "nomodels" ? "unavailable" : s === "opening" ? "opening" : "open"}${flag === "error" ? ". The last try failed" : flag === "note" ? ". New note" : ""}`;
  const disabled = s === "nomodels" || s === "opening" ? ' aria-disabled="true"' : "";
  let more = "";
  if (err && (s === "error" || s === "running")) more += `<button class="btn is-ghost sm" data-copy-err="${k}">Copy details</button>`;
  if ((k === "code" || k === "codex") && commandShown && (s === "ready" || s === "running")) {
    more += `<button class="btn is-ghost sm" data-new="${k}"${folderAsking.has(k) ? " disabled" : ""}>New window in a folder…</button>`;
  }
  return (
    `<li data-app="${k}"><button class="tool" data-app="${k}" data-state="${s}"${flag ? ` data-flag="${flag}"` : ""} aria-label="${esc(label)}" title="${esc(tip)}"${disabled}>` +
    iconHtml(k) +
    `<span class="txt"><span class="nm">${esc(m.name)}</span><span class="${subClass}">${sub}</span></span>` +
    `<span class="go">${go}</span></button>` +
    `<button class="info-btn${notices.has(k) ? " has-note" : ""}" data-info="${k}" aria-label="${notices.has(k) ? "A new note, and details" : "Details"} for ${esc(m.name)}" title="${notices.has(k) ? "New note" : "Details"}">${svg("info")}</button>` +
    (more ? `<div class="tool-more">${more}</div>` : "") +
    `</li>`
  );
}

// The tiles as last drawn, and whether a press on them is under way: a
// redraw then (the window's focus refreshes the tools) would remove the
// pressed button and lose its click, so it waits for the press to end.
let toolsHtml = "";
let pressing = false;
let redrawLater = false;

function renderTools(): void {
  const list = $("tools");
  const shown = shownTools();
  const html = shown.map(tileHtml).join("");
  if (html !== toolsHtml && pressing) {
    redrawLater = true;
  } else if (html !== toolsHtml) {
    toolsHtml = html;
    const focused = (document.activeElement as HTMLElement | null)?.closest<HTMLElement>(".tool")?.dataset.app;
    list.innerHTML = html;
    list.querySelectorAll<HTMLImageElement>(".ic img").forEach((img) => {
      img.onerror = () => {
        const ic = img.parentElement!;
        const k = ic.closest<HTMLElement>("[data-app]")?.dataset.app ?? "";
        ic.classList.remove("real");
        ic.textContent = isTool(k) ? META[k].glyph : "";
      };
    });
    if (focused) list.querySelector<HTMLElement>(`.tool[data-app="${focused}"]`)?.focus();
  }
  $("toolsWait").hidden = statuses !== null;
  const anyAllowed = TOOLS.some((k) => statuses?.[k]?.allowed);
  const empty = $("toolsEmpty");
  empty.hidden = statuses === null || shown.length > 0;
  empty.textContent = !anyAllowed ? "Your organization has not enabled any tools in the launcher." : "No tool matches that name.";
  renderRunning();
  syncTray();
}

// The home view lists what is open, each with a way to bring it forward.
function renderRunning(): void {
  const open = TOOLS.filter((k) => running.has(k));
  $("runningList").innerHTML = open
    .map((k) => {
      return (
        `<li>${iconHtml(k)}<span class="nm">${esc(META[k].name)}</span>` +
        `<span class="state"><i class="dot" aria-hidden="true"></i>Running</span>` +
        (canShow(k) ? `<button class="btn is-outline sm" data-show="${k}">Bring forward</button>` : "") +
        `</li>`
      );
    })
    .join("");
  $("keysHint").hidden = open.length > 0;
}

async function refreshTools(): Promise<void> {
  statuses = await invoke<Record<string, ToolStatus>>("detect_tools", { models: currentModels });
  setUp = TOOLS.filter((k) => statuses![k]?.allowed && statuses![k]?.installed && !statuses![k]?.managed);
  for (const k of TOOLS) if (statuses[k]?.installed) downloading.delete(k);
  renderTools();
}

type CommandStatus =
  | { state: "ready" }
  | { state: "not_on_path"; line: string; file: string | null }
  | { state: "taken"; path: string }
  | { state: "failed"; message: string };

// The note about the `consus` command: how to use it, or the one line that
// puts it on PATH, shown and never written for the person.
async function refreshCommandNote(): Promise<void> {
  const st = await invoke<CommandStatus | null>("consus_command_status").catch(() => null);
  commandShown = st !== null;
  renderTools();
  const note = $("commandNote");
  const terminalTools = (["code", "codex"] as Tool[]).filter((k) => statuses?.[k]?.allowed);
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
  renderTools();
  if (view() === "tool" && detailTool === key) showToolDetail(key);
}

// The org's own MCP servers that are new or changed since this person was
// last told, each on the tiles it is written to. Once per change.
async function showConnectorNotices(): Promise<void> {
  if (!K.def) return;
  const due = await invoke<{ tool: string; message: string }[]>("connector_notices", { setUp }).catch(() => []);
  for (const n of due) if (isTool(n.tool)) showNotice(n.tool, n.message);
}

// The stage rect in screen points, where a launched app's window goes
// (macOS; Windows does not place windows).
async function stageRect(): Promise<{ x: number; y: number; w: number; h: number }> {
  const win = getCurrentWindow();
  const [pos, scale] = await Promise.all([win.outerPosition(), win.scaleFactor()]);
  const r = $("stage").getBoundingClientRect();
  const inset = 16;
  return {
    x: pos.x / scale + r.left + inset,
    y: pos.y / scale + r.top + inset,
    w: r.width - 2 * inset,
    h: r.height - 2 * inset,
  };
}

async function launchTool(key: Tool): Promise<void> {
  const s = stateOf(key);
  if (s === "opening" || s === "checking") return;
  // Greyed out: the page says why, never a dead click.
  if (s === "nomodels") return showToolDetail(key);
  if (s === "missing") {
    void openUrl(META[key].url);
    downloading.add(key);
    renderTools();
    return;
  }
  const wasRunning = running.has(key);
  opening.add(key);
  errors.delete(key);
  if (view() === "account") setView("home");
  renderTools();
  if (view() === "tool" && detailTool === key) showToolDetail(key);
  let failed = false;
  try {
    await invoke("launch_tool", { tool: key, rect: await stageRect(), models: currentModels ?? [] });
    running.add(key);
    // The steps belong to VS Code, on the home view; another tool's window
    // takes the stage.
    if (key === "vscode") {
      setView("home");
      showVsCodeSteps();
    } else if (!wasRunning) $("vscodeSteps").hidden = true;
  } catch (err) {
    errors.set(key, String(err));
    lastProblem = `${META[key].name}: ${String(err)}`;
    failed = true;
  } finally {
    opening.delete(key);
    renderTools();
    if (view() === "tool" && detailTool === key) showToolDetail(key);
    else if (failed) showFailureWhenCollapsed(key);
  }
}

// The collapsed list has no room for the error: the tool's page, which
// shows it in full, opens instead.
function showFailureWhenCollapsed(key: Tool): void {
  if ($("app").dataset.panel === "rail" && K.def) showToolDetail(key);
}

async function launchInFolder(key: Tool): Promise<void> {
  // One folder dialog at a time for each tool: a double click asks once.
  if (folderAsking.has(key)) return;
  folderAsking.add(key);
  errors.delete(key);
  renderTools();
  let failed = false;
  try {
    // False: the person closed the folder dialog; nothing opened.
    const opened = await invoke<boolean>("launch_tool_in_folder", { tool: key, rect: await stageRect(), models: currentModels ?? [] });
    if (opened) {
      running.add(key);
      $("vscodeSteps").hidden = true;
    }
  } catch (err) {
    errors.set(key, String(err));
    lastProblem = `${META[key].name}: ${String(err)}`;
    failed = true;
  } finally {
    folderAsking.delete(key);
  }
  renderTools();
  if (view() === "tool" && detailTool === key) showToolDetail(key);
  else if (failed) showFailureWhenCollapsed(key);
}

// VS Code cannot take the key from the launcher, so every time it opens the
// steps to paste it are shown, with the key one click away. Copied from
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
  $("vscodeDone").addEventListener("click", () => ($("vscodeSteps").hidden = true));
}

function wireTools(): void {
  $("tools").addEventListener("click", (e) => {
    const t = e.target as HTMLElement;
    const nw = t.closest<HTMLElement>("[data-new]");
    if (nw) {
      const k = nw.dataset.new ?? "";
      if (isTool(k)) void launchInFolder(k);
      return;
    }
    const ce = t.closest<HTMLElement>("[data-copy-err]");
    if (ce) {
      const k = ce.dataset.copyErr ?? "";
      if (isTool(k)) void copyError(k);
      return;
    }
    const info = t.closest<HTMLElement>("[data-info]");
    if (info) {
      const k = info.dataset.info ?? "";
      if (isTool(k)) showToolDetail(k);
      return;
    }
    const tile = t.closest<HTMLElement>(".tool");
    const k = tile?.dataset.app ?? "";
    if (isTool(k)) void launchTool(k);
  });
  // A redraw asked for during a press waits until after its click.
  // (A release the page never hears of ends the wait after five seconds.)
  let pressTimer = 0;
  $("tools").addEventListener("pointerdown", () => {
    pressing = true;
    clearTimeout(pressTimer);
    pressTimer = window.setTimeout(released, 5000);
  });
  const released = (): void => {
    clearTimeout(pressTimer);
    if (!pressing) return;
    pressing = false;
    setTimeout(() => {
      if (redrawLater && !pressing) {
        redrawLater = false;
        renderTools();
      }
    }, 0);
  };
  window.addEventListener("pointerup", released);
  window.addEventListener("pointercancel", released);
  window.addEventListener("blur", released);
  $("runningList").addEventListener("click", (e) => {
    const k = (e.target as HTMLElement).closest<HTMLElement>("[data-show]")?.dataset.show ?? "";
    if (isTool(k)) void launchTool(k);
  });
  $("filterIn").addEventListener("input", renderTools);
  $("filterIn").addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      document.querySelector<HTMLElement>("#tools .tool")?.focus();
    } else if (e.key === "Enter") {
      const first = document.querySelector<HTMLElement>("#tools .tool");
      if (first) first.click();
    } else if (e.key === "Escape") {
      ($("filterIn") as HTMLInputElement).value = "";
      renderTools();
    }
  });
  // Arrow keys move between tools; typing anywhere finds one.
  document.addEventListener("keydown", (e) => {
    if ($<HTMLDialogElement>("confirmDlg").open || view() === "signin" || !K.def) return;
    const target = e.target as HTMLElement;
    const tile = target.closest?.(".tool");
    if (tile && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
      e.preventDefault();
      const all = [...document.querySelectorAll<HTMLElement>("#tools .tool")];
      const i = all.indexOf(tile as HTMLElement);
      const next = e.key === "ArrowDown" ? all[i + 1] : i === 0 ? $("filterIn") : all[i - 1];
      next?.focus();
      return;
    }
    if (target.matches("input, textarea") || e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key.length === 1 && /\S/.test(e.key)) {
      if (view() === "account" || view() === "tool") setView("home");
      // Typing looks for a tool, so a collapsed list opens first.
      if ($("app").dataset.panel === "rail") $("panelToggle").click();
      const f = $<HTMLInputElement>("filterIn");
      f.focus();
      f.value += e.key;
      renderTools();
      e.preventDefault();
    } else if (e.key === "Escape" && (view() === "account" || view() === "tool")) {
      setView("home");
    }
  });
}

// The tool's own page: what the launcher sets up, and an error in full.
let detailTool: Tool | null = null;

function showToolDetail(k: Tool): void {
  // Another tool's page replaces this one: its note has been seen.
  if (noteShown && noteShown !== k) retireNote();
  detailTool = k;
  const m = META[k];
  const d = DETAILS[k];
  const st = statuses?.[k];
  const s = stateOf(k);
  $("toolTitle").textContent = m.name;
  $("toolIcon").innerHTML = iconHtml(k);
  const web = settingsNow?.values?.web_access;
  const rows: [string, string][] = st?.managed
    ? [
        ["Set up by", "Your organization's lock on this computer. The launcher only opens it."],
        ["Your setup", d.yours],
      ]
    : [
        ["Opens", d.opens],
        ["Settings", home(d.writes)],
        ["Your setup", home(d.yours)],
        ["Models", K.def ? `The ${K.def.models} your key can use, through the Consus gateway` : "The ones your key can use"],
        ["Turned off", d.off],
        ["Web access", web === undefined ? "Your organization's setting" : web ? "On: the agent may reach the web from this computer" : "Off: the agent cannot reach the web from this computer"],
      ];
  // The MCP servers the org turned on that this tool gets. A tool the org's
  // lock manages is not the launcher's to say.
  const servers = settingsNow?.values?.tool_connectors?.[k] ?? [];
  if (!st?.managed) rows.splice(rows.length - 2, 0, ["MCP servers", servers.length ? `Connected: ${servers.join(", ")}` : "None connected"]);
  if (d.outside) rows.push(["Outside the launcher", d.outside]);
  rows.push(["Sign out", "Removes these settings and keeps your history."]);
  $("toolRows").innerHTML = rows.map(([a, b]) => `<div><dt>${esc(a)}</dt><dd>${esc(b)}</dd></div>`).join("");
  const note = notices.get(k);
  $("toolNote").hidden = !note;
  $("toolNoteT").textContent = note ?? "";
  if (note) noteShown = k;
  const err = errors.get(k);
  $("toolErr").hidden = !err;
  if (err) {
    $("toolErrT").textContent = shortError(err);
    $("toolErrNext").textContent = "Nothing was changed by this attempt that sign out would not undo. Try again; if it happens again, copy the details for your IT team.";
  }
  const open = $<HTMLButtonElement>("toolOpen");
  // A running tool whose window the launcher cannot bring forward gets no button.
  open.hidden = s === "nomodels" || s === "checking" || (s === "running" && !canShow(k));
  open.innerHTML = s === "missing" ? `Get ${esc(m.name)} ${svg("out")}` : s === "running" ? "Bring forward" : `Open ${esc(m.name)}`;
  if (s === "nomodels") $("toolRows").insertAdjacentHTML("afterbegin", `<div><dt>Unavailable</dt><dd>${esc(st?.no_models ?? "")}</dd></div>`);
  setView("tool");
}

function wireToolDetail(): void {
  $("toolOpen").addEventListener("click", () => {
    if (detailTool) void launchTool(detailTool);
  });
  $("toolRetry").addEventListener("click", () => {
    if (detailTool) void launchTool(detailTool);
  });
  $("toolCopy").addEventListener("click", () => {
    if (detailTool) void copyError(detailTool);
  });
  document.addEventListener("click", (e) => {
    const t = e.target as HTMLElement;
    if (t.closest("[data-back]")) setView("home");
    if (t.closest("[data-portal]")) void openUrl(PORTAL_URL);
  });
  $("syncNow").addEventListener("click", async () => {
    const b = $<HTMLButtonElement>("syncNow");
    b.disabled = true;
    const ok = await syncPolicy(true);
    b.disabled = false;
    toast(ok ? "Settings are up to date with the Consus portal." : "Could not reach the Consus portal. Your saved settings are still in use.");
  });
}

function copyError(k: Tool): Promise<void> {
  return navigator.clipboard
    .writeText(`${META[k].name}: ${errors.get(k) ?? ""}\n\n${diagnostics()}`)
    .then(() => toast("Details copied. They hold no key."), () => toast("Could not copy."));
}

// ---------- Tray ----------

// The tray menu follows the window: who is signed in, and the tools that
// can open now. Ignored where there is no tray.
function syncTray(): void {
  const status = !K.def
    ? view() === "problem"
      ? "Cannot reach Consus"
      : "Not signed in"
    : settingsError
      ? "Settings need attention"
      : `Signed in as ${K.def.user}`;
  const tools = K.def && !settingsError
    ? TOOLS.filter((k) => ["ready", "running", "error"].includes(stateOf(k)) && statuses?.[k]?.allowed)
        // "Show" only where the launcher can bring the window forward.
        .filter((k) => !running.has(k) || canShow(k))
        .sort((a, b) => RANK[stateOf(a)] - RANK[stateOf(b)])
        .map((k) => ({ key: k, label: (running.has(k) ? "Show " : "Open ") + META[k].name }))
    : [];
  void invoke("set_tray", { status, tools }).catch(() => undefined);
}

// ---------- Startup and problems ----------

function showProblem(kind: "offline" | "rejected", detail: string): void {
  lastProblem = detail;
  $("problemBadgeT").textContent = kind === "offline" ? "Offline" : "Consus did not answer";
  $("problemBadge").className = "badge" + (kind === "rejected" ? " danger" : "");
  $("problemTitle").textContent = kind === "offline" ? "Cannot reach Consus" : "Consus could not check your key";
  $("problemText").textContent =
    kind === "offline"
      ? "The launcher could not reach the Consus gateway. Check your network or VPN, then retry."
      : "The Consus gateway answered with an error. This is usually brief.";
  $("problemStill").textContent =
    "Your key is still in your keychain and nothing on this computer was changed. Tools need the gateway to answer, so they will not work until it does." +
    (detail ? " Details: " + detail : "");
  $("problemSignin").hidden = kind !== "rejected";
  $("problemCopied").textContent = "";
  setView("problem");
}

async function restoreSession(): Promise<void> {
  // A key the credential helper script already obtained on this machine
  // is adopted, so nobody signs in twice.
  let storedKey = await invoke<string | null>("keychain_get_key");
  if (!storedKey) storedKey = await invoke<string | null>("adopt_helper_key").catch(() => null);
  if (userConnected) return;
  if (!storedKey) {
    setConnected(false);
    if (settingsError) showSigninNotice(settingsError);
    return;
  }
  signinMeta = await invoke<SigninMeta | null>("signin_info").catch(() => null);
  let result: ConnectResult;
  try {
    result = await invoke<ConnectResult>("validate_key", { key: storedKey });
  } catch (err) {
    // If the user connected with a new key while this was in flight, the
    // stored key is no longer the one we validated, so leave it alone.
    if (userConnected) return;
    const e = err as ConnectError;
    if (e.kind === "Revoked") {
      // Forgotten for good, the helper script's copy included, so it is
      // not adopted again at the next start.
      await invoke("discard_dead_key").catch(() => undefined);
      await loadSettings().catch(() => undefined);
      signinMeta = null;
      setConnected(false);
      showSigninNotice(REVOKED_MESSAGE);
    } else if (settingsError) {
      setConnected(false);
      showSigninNotice(settingsError);
    } else {
      // Network or a gateway error: the stored key is left alone, and the
      // person is told what happened, with Retry.
      showProblem(e.kind === "Network" ? "offline" : "rejected", "message" in e ? e.message : "");
    }
    return;
  }
  if (userConnected) return;
  K.def = applyConnectResult(storedKey, result);
  setConnected(true);
}

function wireProblem(): void {
  $("problemRetry").addEventListener("click", async () => {
    const b = $<HTMLButtonElement>("problemRetry");
    b.disabled = true;
    b.textContent = "Retrying…";
    await restoreSession().catch(() => undefined);
    b.disabled = false;
    b.textContent = "Retry";
  });
  $("problemSignin").addEventListener("click", () => {
    setConnected(false);
    void signIn();
  });
  document.addEventListener("click", (e) => {
    if ((e.target as HTMLElement).closest("[data-copy-diag]")) void copyDiagnostics();
  });
}

interface Update {
  version: string;
  url: string;
}

// The portal's note of the newest launcher, read at start and twice a day.
// The launcher never updates itself: this only points at the download, as
// a quiet line in the panel, never a dialog. The sign-in and problem screens,
// which have no panel, show the same line, and the collapsed panel keeps its
// dot.
async function checkUpdate(): Promise<void> {
  const u = await invoke<Update | null>("check_update").catch(() => null);
  for (const b of document.querySelectorAll<HTMLButtonElement>("[data-update]")) {
    if (!u) {
      b.hidden = true;
      continue;
    }
    const have = `You have ${version || "an older version"}. Download and install it; the launcher does not update itself.`;
    b.innerHTML =
      `<i class="dot" aria-hidden="true"></i><span><b>Update available: ${esc(u.version)}</b><br>${esc(have)}</span>` +
      `<span class="go">Download ${svg("out")}</span>`;
    // The collapsed panel shows only the dot: the words go in the tooltip.
    b.title = `Update available: ${u.version}. ${have}`;
    b.setAttribute("aria-label", b.title);
    b.onclick = () => void openUrl(u.url);
    b.hidden = false;
  }
}

// ---------- Window ----------

function wireWindow(): void {
  const win = getCurrentWindow();
  // macOS: a double click on the bar zooms, as on any title bar.
  document.querySelector(".bar")!.addEventListener("dblclick", () => {
    if (PLATFORM === "mac") void win.toggleMaximize();
  });
  // Closing or quitting would close tools the launcher started: ask first.
  void listen<string[]>("quit-requested", async (e) => {
    const n = e.payload.length;
    const choice = await confirmWith({
      title: "Quit Consus Launcher?",
      text: `${n === 1 ? "This tool was" : `These ${n} tools were`} opened by the launcher and will close with it:`,
      list: e.payload,
      note: "Unsaved work in them may be lost. Tools you opened yourself stay open.",
      ok: n === 1 ? "Quit and close 1 tool" : `Quit and close ${n} tools`,
      danger: true,
      alt: PLATFORM === "windows" ? "Minimize instead" : undefined,
    });
    if (choice === "ok") void invoke("quit_launcher");
    else if (choice === "alt") void win.minimize();
  });
  // A tool chosen in the tray menu opens as if its tile were clicked.
  void listen<string>("tray-open-tool", (e) => {
    if (isTool(e.payload) && K.def) void launchTool(e.payload);
  });
}

function init(): void {
  wireWindow();
  wireSignin();
  wireAccount();
  wireTools();
  wireVsCodeSteps();
  wireProblem();
  wireToolDetail();
  void getVersion()
    .then((v) => {
      version = v;
      $("version").textContent = "Version " + v;
      $("aboutLine").textContent = "Consus Launcher " + v + ". Open source, Apache-2.0.";
    })
    .catch(() => undefined);
  void listen<string>("tool-exited", (e) => {
    if (!isTool(e.payload)) return;
    running.delete(e.payload);
    if (e.payload === "vscode") $("vscodeSteps").hidden = true;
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
    .then(restoreSession)
    .catch((err) => showProblem("offline", String(err)));
}

init();
