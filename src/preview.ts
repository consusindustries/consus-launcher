// A design preview: the launcher's page in an ordinary browser, with every
// Tauri command answered by canned data, so each screen and state can be
// looked at without the app, a key, or touching any tool. Never shipped:
// `npm run build` builds index.html only.
//
//   npm run dev, then open http://localhost:1420/preview.html?s=home
//   s = signin | waiting | signin-error | revoked | offline | rejected |
//       home | running | errors | settings-error | update | account |
//       detail | signout | quit | empty | loading
//   os = mac (default) | windows
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";

const q = new URLSearchParams(location.search);
const s = q.get("s") ?? "home";
document.documentElement.dataset.platform = q.get("os") === "windows" ? "windows" : "mac";
// &panel=rail shows the collapsed tool list; &panel=full the open one.
if (q.get("panel")) localStorage.setItem("consus.panel", q.get("panel") === "rail" ? "rail" : "full");
// still=1: no motion, for screenshots.
if (q.get("still")) document.head.insertAdjacentHTML("beforeend", "<style>*,*::before{animation:none!important;transition:none!important}</style>");

const signedIn = !["signin", "waiting", "signin-error", "revoked", "offline", "rejected", "loading"].includes(s);
const KEY = "csk_live_preview_0000000000009fms";

const settings = {
  org_name: "Acme Aerospace",
  error: s === "settings-error" ? "Your IT's launcher settings name a compliance level this launcher does not know (il6). Ask IT to correct ComplianceLevel, or update the launcher." : null,
  header: "Settings from Acme Aerospace's IT and the Consus portal",
  sources: { endpoint: "default", level: "mdm", tools: "portal", org_name: "mdm", label: "portal", web_access: "portal", connectors: "portal", models: "portal" },
  values: {
    endpoint: "https://api.consus.io",
    level: "fedramp-high+itar",
    tools: ["claude-desktop", "chatgpt-desktop", "claude-code", "codex-cli", "pi", "vscode", "opencode"],
    web_access: false,
    label: "ITAR Allowed, No CUI",
    connectors: ["Slack", "issues (mcp.acme-aerospace.example)"],
    tool_connectors: { desktop: ["Slack"], code: ["Slack", "issues (mcp.acme-aerospace.example)"], codex: ["issues (mcp.acme-aerospace.example)"], chatgpt: ["issues (mcp.acme-aerospace.example)"] },
    models: { list: ["claude-sonnet-5-5", "claude-opus-5-5", "gpt-5-4"], default: "claude-sonnet-5-5" },
  },
  portal_updated_at: "2026-12-27T16:20:00Z",
};

const st = (installed: boolean, extra: Partial<{ managed: boolean; no_models: string | null }> = {}) => ({
  allowed: true,
  managed: false,
  installed,
  icon: null,
  no_models: null,
  ...extra,
});
const tools = {
  desktop: st(true),
  chatgpt: st(true),
  code: st(true, { managed: s === "errors" }),
  codex: st(true),
  pi: st(false),
  opencode: st(true, { no_models: "Your key has no models OpenCode can use. Ask your Consus admin." }),
  cline: { ...st(false), allowed: false },
  factory: { ...st(false), allowed: false },
  vscode: st(true),
};

const delay = (ms: number) => new Promise((r) => setTimeout(r, ms));

mockWindows("main");
mockIPC(
  async (cmd, args) => {
    const a = (args ?? {}) as Record<string, unknown>;
    switch (cmd) {
      case "get_settings":
        return settings;
      case "keychain_get_key":
        if (s === "loading") await delay(1e9);
        return signedIn || ["offline", "rejected", "revoked"].includes(s) ? KEY : null;
      case "adopt_helper_key":
        return null;
      case "signin_info":
        return { owner: "jordan@acme-aerospace.example", org_id: "org_1", key_id: "k_1", label: "Jordan's MacBook Pro", expires: "2027-01-26", source: "signin" };
      case "validate_key":
        if (s === "offline") throw { kind: "Network", message: "error sending request for url (https://api.consus.io/v1/models)" };
        if (s === "rejected") throw { kind: "Rejected", message: "502 Bad Gateway" };
        if (s === "revoked") throw { kind: "Revoked" };
        return { models: [], model_count: 7, email: "jordan@acme-aerospace.example" };
      case "detect_tools":
        await delay(300);
        return tools;
      case "sync_device_policy":
        return false;
      case "connector_notices":
        if (s === "note" || s === "note-detail") return [{ tool: "code", message: "Your organization added the connector issues (mcp.example.com)." }];
        return s === "running" ? [{ tool: "desktop", message: "Your organization added the connector issues (mcp.example.com)" }] : [];
      case "consus_command_status":
        return document.documentElement.dataset.platform === "mac" ? { state: "ready" } : null;
      case "check_update":
        return s === "update" ? { version: "1.12.0", url: "https://github.com/consusindustries/consus-launcher/releases" } : null;
      case "start_signin":
        return "https://portal.consus.io/cli/login?v=1";
      case "poll_signin":
        if (s === "signin-error") throw { kind: "Refused", message: "Your organization requires sign-in through Okta, and this account is not assigned to Consus." };
        return { meta: null, retry_ms: 2000 };
      case "launch_tool":
        await delay(900);
        if (s === "errors" && a.tool === "chatgpt") throw "ChatGPT is still running. Close it and try again.";
        return null;
      case "launch_tool_in_folder":
        return false;
      case "revoke_key":
        return { revoked: true, message: "You're signed out." };
      case "plugin:app|version":
        return "1.11.0";
      case "plugin:window|outer_position":
        return { x: 200, y: 100 };
      case "plugin:window|scale_factor":
        return 2;
      default:
        return null;
    }
  },
  { shouldMockEvents: true },
);

await import("./main.ts");

const click = (sel: string) => document.querySelector<HTMLElement>(sel)?.click();
await delay(700);
if (s === "waiting" || s === "signin-error") click("#signinBtn");
if (s === "account" || s === "signout") click("#accountBtn");
if (s === "signout") click("#signOut");
if (s === "detail") click('[data-info="code"]');
if (s === "note-detail") click('[data-info="code"]');
if (s === "running" || s === "errors") {
  click('.tool[data-app="desktop"]');
  await delay(50);
  click('.tool[data-app="chatgpt"]');
  if (s === "running") click('.tool[data-app="code"]');
}
if (s === "quit") {
  click('.tool[data-app="desktop"]');
  await delay(1200);
  void emit("quit-requested", ["Claude Desktop", "Claude Code"]);
}
