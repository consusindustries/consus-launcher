// The policy document: every value that says what a locked-down tool looks
// like, in one file, policy/launcher-policy.json at the repository root.
// The launcher embeds it here and renders it into each tool's user-space
// settings; the Consus portal renders the same file into the device-
// management lock files, so the two cannot drift. Values only: how a value
// reaches the disk (merging, helper links, model discovery) is the writers'
// business, and anything only they need (library ids, catalog building)
// stays with them.
//
// Parsed once, strictly: a key this code does not know is a build defect,
// the same posture as a template that fails to parse.

use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub const SOURCE: &str = include_str!("../../policy/launcher-policy.json");

// Fields that describe the document for the portal and the README table
// are read by the tests, not the writers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
pub struct Policy {
    pub schema: u32,
    pub launcher: String,
    pub about: String,
    pub slots: BTreeMap<String, Slot>,
    pub tools: BTreeMap<String, Tool>,
    /// What an org may turn on in its device policy's `connectors`. Absent
    /// is none.
    #[serde(default)]
    pub connectors: BTreeMap<String, Connector>,
}

/// A connector: an MCP server the org's device policy can name (by kind),
/// and the entry each tool gets for it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
pub struct Connector {
    pub name: String,
    pub server: String,
    pub about: String,
    /// The device-policy entry's field -> the slot it fills.
    pub slot_keys: BTreeMap<String, String>,
    /// Tools the client refuses to call, in each tool's own form (a second
    /// layer: the server-side grant is the control).
    pub blocked_tools: Vec<String>,
    pub tools: BTreeMap<String, ConnectorTool>,
    /// The OAuth redirect URLs the connector's app must register; a record
    /// for the portal and the README, read by no writer.
    pub redirect_urls: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
pub struct ConnectorTool {
    /// The server's name in the tool's config, where the tool keys servers
    /// by name (Claude Code).
    pub key: Option<String>,
    /// With `$<slot>` strings and a `"$blocked_tools": v` member, which
    /// becomes one `"<tool>": v` per blocked tool.
    pub entry: Value,
    /// What the portal adds to the lock's server allowlist.
    pub allow: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
pub struct Slot {
    pub kind: String,
    pub note: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
pub struct Tool {
    pub name: String,
    pub file: String,
    #[serde(default)]
    pub settings: Map<String, Value>,
    #[serde(default)]
    pub slot_keys: BTreeMap<String, String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub env_slot_keys: BTreeMap<String, String>,
    #[serde(default)]
    pub by_web_access: BTreeMap<String, Map<String, Value>>,
    /// VS Code: a setting name to the managed-policy name that locks it.
    /// The portal's lock renderer reads it; the launcher's writer does not.
    #[serde(default)]
    pub policy_names: BTreeMap<String, String>,
    #[serde(default)]
    pub lock_only: LockOnly,
    pub lock: Option<Lock>,
    pub toml: Option<String>,
    #[serde(default)]
    pub toml_slot_keys: BTreeMap<String, String>,
    pub extends: Option<String>,
    pub toml_extra: Option<String>,
    pub readme: Readme,
}

/// What only a device-management lock may carry.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
pub struct LockOnly {
    /// Always in the lock.
    #[serde(default)]
    pub required: Map<String, Value>,
    /// A field on the portal's page, with its default.
    #[serde(default)]
    pub admin: Map<String, Value>,
    /// Keys of `settings` an admin may change in the lock (the lock keeps
    /// the document's value otherwise).
    #[serde(default)]
    pub admin_overrides: Vec<String>,
    /// Codex's requirements.toml, verbatim, with `requirements_slots`
    /// placeholders.
    pub requirements_toml: Option<String>,
    #[serde(default)]
    pub requirements_slots: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
pub struct Lock {
    pub kind: String,
    pub domain: Option<String>,
    pub windows_key: Option<String>,
    pub paths: Option<BTreeMap<String, String>>,
    pub note: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
pub struct Readme {
    pub telemetry: String,
    pub web_search: String,
    pub web_fetch: String,
    pub shell: String,
    pub leaves_machine: String,
    pub lock: String,
}

pub fn policy() -> &'static Policy {
    static POLICY: OnceLock<Policy> = OnceLock::new();
    POLICY.get_or_init(|| serde_json::from_str(SOURCE).expect("policy/launcher-policy.json is valid"))
}

impl Policy {
    pub fn tool(&self, id: &str) -> &Tool {
        self.tools.get(id).unwrap_or_else(|| panic!("policy has no tool {id}"))
    }

    /// The tool whose TOML and variants `id` uses: itself, or the one it
    /// extends.
    pub fn base(&self, id: &str) -> &Tool {
        let t = self.tool(id);
        match &t.extends {
            Some(b) => self.tool(b),
            None => t,
        }
    }

    /// A tool that has web-access variants must have both; one that has
    /// none (Pi, which has no web tool and no sandbox) gets an empty map.
    fn web(&self, id: &str, web_access: bool) -> &Map<String, Value> {
        static EMPTY: OnceLock<Map<String, Value>> = OnceLock::new();
        let variants = &self.base(id).by_web_access;
        if variants.is_empty() {
            return EMPTY.get_or_init(Map::new);
        }
        let key = if web_access { "on" } else { "off" };
        variants.get(key).unwrap_or_else(|| panic!("policy: {id} has no {key} web-access variant"))
    }

    /// Claude Desktop's static entry keys, as the writer puts them.
    pub fn claude_desktop_static(&self) -> Map<String, Value> {
        self.tool("claude-desktop").settings.clone()
    }

    /// Claude Desktop's keys that follow the org's web-access setting.
    pub fn claude_desktop_variant(&self, web_access: bool) -> Map<String, Value> {
        self.web("claude-desktop", web_access).clone()
    }

    /// Claude Code's static top-level keys (not the slots).
    pub fn claude_code_static(&self) -> Map<String, Value> {
        self.tool("claude-code").settings.clone()
    }

    /// Claude Code's static env values.
    pub fn claude_code_env_static(&self) -> Map<String, Value> {
        self.tool("claude-code").env.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect()
    }

    /// Claude Code's web-access variant: extra env, the deny rules, and the
    /// sandbox block (None when the variant has none).
    pub fn claude_code_variant(&self, web_access: bool) -> (Map<String, Value>, Vec<String>, Option<Value>) {
        let v = self.web("claude-code", web_access);
        let env = v.get("env").and_then(Value::as_object).cloned().unwrap_or_default();
        let deny = v
            .get("permissions")
            .and_then(|p| p.get("deny"))
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|r| r.as_str().expect("permissions.deny holds rule strings").to_string()).collect())
            .unwrap_or_default();
        (env, deny, v.get("sandbox").cloned())
    }

    /// The ChatGPT / Codex config.toml, verbatim.
    pub fn chatgpt_toml(&self) -> &str {
        self.base("codex-cli").toml.as_deref().expect("chatgpt-desktop carries toml")
    }

    /// The lines only Codex CLI's file carries, verbatim TOML.
    pub fn codex_extra_toml(&self) -> &str {
        self.tool("codex-cli").toml_extra.as_deref().unwrap_or("")
    }

    /// Codex's requirements.toml, the lock, verbatim, with its slot
    /// placeholders ({{endpoint_host}}) still in place. The portal's, not
    /// the launcher's, to render; the tests check it parses.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn codex_requirements_toml(&self) -> &str {
        self.base("codex-cli").lock_only.requirements_toml.as_deref().unwrap_or("")
    }

    /// Pi's environment, sorted by name (the order has no meaning).
    pub fn pi_env(&self) -> Vec<(String, String)> {
        self.env_of("pi")
    }

    /// OpenCode's static top-level keys (the launcher adds the provider and
    /// the models).
    pub fn opencode_static(&self) -> Map<String, Value> {
        self.tool("opencode").settings.clone()
    }

    /// OpenCode's `permission` keys for the org's web-access setting: web
    /// search denied either way, web fetch denied unless the org turns web
    /// access on.
    pub fn opencode_permission(&self, web_access: bool) -> Map<String, Value> {
        self.web("opencode", web_access).get("permission").and_then(Value::as_object).cloned().expect("the OpenCode variant sets permission")
    }

    /// Every `permission` key either OpenCode variant sets: the ones the
    /// launcher owns in opencode.json.
    pub fn opencode_owned_permissions(&self) -> Vec<String> {
        let mut keys: Vec<String> = [false, true].into_iter().flat_map(|on| self.opencode_permission(on).into_iter().map(|(k, _)| k)).collect();
        keys.sort();
        keys.dedup();
        keys
    }

    /// Cline's static global-settings.json keys (telemetryOptOut).
    pub fn cline_static(&self) -> Map<String, Value> {
        self.tool("cline").settings.clone()
    }

    /// Cline's global-settings.json values that follow the org's web-access
    /// setting: the names in `disabledTools` (its web fetch tool, unless web
    /// access is on) and the entries under `tools` (web search off either
    /// way).
    pub fn cline_variant(&self, web_access: bool) -> (Vec<String>, Map<String, Value>) {
        let v = self.web("cline", web_access);
        let disabled = v
            .get("disabledTools")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|n| n.as_str().expect("disabledTools holds tool names").to_string()).collect())
            .unwrap_or_default();
        (disabled, v.get("tools").and_then(Value::as_object).cloned().unwrap_or_default())
    }

    /// The environment of a terminal tool that has one (Pi, OpenCode, Cline),
    /// sorted by name (the order has no meaning).
    pub fn env_of(&self, id: &str) -> Vec<(String, String)> {
        self.tool(id).env.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    /// OpenCode's machine-wide managed config, the lock, for this platform.
    pub fn opencode_lock_path(&self) -> &str {
        let paths = self.tool("opencode").lock.as_ref().and_then(|l| l.paths.as_ref()).expect("opencode has lock paths");
        paths.get(if cfg!(windows) { "win" } else { "mac" }).expect("opencode has a lock path per platform")
    }

    /// Factory's static user-level keys.
    pub fn factory_static(&self) -> Map<String, Value> {
        self.tool("factory").settings.clone()
    }

    /// Factory's keys that follow the org's web-access setting (its sandbox).
    pub fn factory_variant(&self, web_access: bool) -> Map<String, Value> {
        self.web("factory", web_access).clone()
    }

    /// VS Code's fixed settings.json keys, literal setting names.
    pub fn vscode_static(&self) -> Map<String, Value> {
        self.tool("vscode").settings.clone()
    }

    /// VS Code's keys that follow the org's web-access setting.
    pub fn vscode_variant(&self, web_access: bool) -> Map<String, Value> {
        self.web("vscode", web_access).clone()
    }

    /// Where VS Code's managed policies live: the macOS preferences domain
    /// and the Windows registry key. Their presence makes the tile read as
    /// managed; the launcher still writes its own files under them.
    pub fn vscode_lock(&self) -> (&str, &str) {
        let l = self.tool("vscode").lock.as_ref().expect("vscode has a lock");
        (l.domain.as_deref().expect("vscode's lock has a domain"), l.windows_key.as_deref().expect("vscode's lock has a windows_key"))
    }

    /// The keys droid enforces only from org settings, with the endpoint
    /// filled in (`modelPolicy.allowedBaseUrls`).
    pub fn factory_org_keys(&self, t: &crate::models::Target) -> Map<String, Value> {
        let required = Value::Object(self.tool("factory").lock_only.required.clone());
        let v1 = t.v1();
        match fill(&required, &BTreeMap::from([("endpoint", t.endpoint.as_str()), ("endpoint_v1", v1.as_str())]), &[]) {
            Value::Object(o) => o,
            _ => unreachable!("an object fills to an object"),
        }
    }

    /// Factory's machine-wide settings file, the lock (macOS).
    pub fn factory_lock_path(&self) -> &str {
        self.tool("factory").lock.as_ref().and_then(|l| l.paths.as_ref()).and_then(|p| p.get("mac")).expect("factory has a mac lock path")
    }

    /// Codex's sandbox network value for the org's web-access setting.
    pub fn codex_network_access(&self, web_access: bool) -> bool {
        self.web("codex-cli", web_access)
            .get("sandbox_workspace_write")
            .and_then(|s| s.get("network_access"))
            .and_then(Value::as_bool)
            .expect("the Codex variant sets sandbox_workspace_write.network_access")
    }
}

impl Policy {
    /// A device-policy connector entry (`{ "kind": "slack", "client_id": … }`)
    /// as this launcher can use it: a kind this document knows and every
    /// field its slots need, each valid. The error names the kind, never a
    /// value.
    pub fn connector_from(&self, entry: &Value) -> Result<crate::models::Connector, String> {
        let kind = entry.get("kind").and_then(Value::as_str).ok_or("an entry without a kind")?;
        let def = self.connectors.get(kind).ok_or_else(|| format!("{kind}: not a kind this launcher knows"))?;
        let mut fields = BTreeMap::new();
        for (field, slot) in &def.slot_keys {
            let v = entry.get(field).and_then(Value::as_str).map(str::trim).unwrap_or("");
            if !self.valid_slot(slot, v) {
                return Err(format!("{kind}: {field} is missing or not valid"));
            }
            fields.insert(field.clone(), v.to_string());
        }
        Ok(crate::models::Connector { kind: kind.to_string(), fields })
    }

    /// Whether `v` is a valid value for a slot an org fills. A slot kind this
    /// launcher does not check is never valid.
    fn valid_slot(&self, slot: &str, v: &str) -> bool {
        let digits = |p: &str| (6..=20).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
        match self.slots.get(slot).map(|s| s.kind.as_str()) {
            // Slack's client ID: <team>.<app>, as the gateway checks it.
            Some("slack-client-id") => v.split_once('.').is_some_and(|(a, b)| digits(a) && digits(b)),
            _ => false,
        }
    }

    /// The display name of a connector kind.
    pub fn connector_name<'a>(&'a self, kind: &'a str) -> &'a str {
        self.connectors.get(kind).map_or(kind, |c| c.name.as_str())
    }

    /// `tool`'s entry for a connector the org turned on, its slots filled.
    /// None when this document has no entry for that tool.
    pub fn connector_entry(&self, c: &crate::models::Connector, tool: &str) -> Option<Value> {
        let def = self.connectors.get(&c.kind)?;
        let t = def.tools.get(tool)?;
        let mut slots = BTreeMap::new();
        for (field, slot) in &def.slot_keys {
            slots.insert(slot.as_str(), c.fields.get(field)?.as_str());
        }
        Some(fill(&t.entry, &slots, &def.blocked_tools))
    }

    /// `tool`'s server name for a connector kind (Claude Code's key).
    pub fn connector_key(&self, kind: &str, tool: &str) -> Option<&str> {
        self.connectors.get(kind)?.tools.get(tool)?.key.as_deref()
    }

    /// The built-in connector kinds ("slack").
    pub fn connector_kinds(&self) -> impl Iterator<Item = &str> {
        self.connectors.keys().map(String::as_str)
    }

    /// The names Claude Desktop shows the built-in connectors under
    /// ("Slack"), which a custom server may not take.
    pub fn connector_desktop_names(&self) -> Vec<&str> {
        self.connectors.values().filter_map(|c| c.tools.get("claude-desktop")?.entry.get("name")?.as_str()).collect()
    }

    /// Every server name `tool`'s connectors use, turned on or not: the
    /// names the launcher owns in that tool.
    pub fn connector_keys(&self, tool: &str) -> Vec<&str> {
        self.connectors.keys().filter_map(|k| self.connector_key(k, tool)).collect()
    }

    /// Claude Code's deny rules for a connector kind: one per blocked tool,
    /// as Claude Code names MCP tools (`mcp__<server>__<tool>`).
    pub fn connector_deny(&self, kind: &str) -> Vec<String> {
        let (Some(def), Some(key)) = (self.connectors.get(kind), self.connector_key(kind, "claude-code")) else {
            return Vec::new();
        };
        def.blocked_tools.iter().map(|t| format!("mcp__{key}__{t}")).collect()
    }
}

/// A value with its `$<slot>` strings filled and, in a connector entry, its
/// `$blocked_tools` member expanded.
fn fill(v: &Value, slots: &BTreeMap<&str, &str>, blocked: &[String]) -> Value {
    match v {
        Value::String(s) => match s.strip_prefix('$').and_then(|n| slots.get(n)) {
            Some(x) => Value::String(x.to_string()),
            None => v.clone(),
        },
        Value::Array(a) => Value::Array(a.iter().map(|x| fill(x, slots, blocked)).collect()),
        Value::Object(o) => {
            let mut out = Map::new();
            for (k, x) in o {
                if k == "$blocked_tools" {
                    out.extend(blocked.iter().map(|b| (b.clone(), x.clone())));
                } else {
                    out.insert(k.clone(), fill(x, slots, blocked));
                }
            }
            Value::Object(out)
        }
        _ => v.clone(),
    }
}

/// Every leaf path of a JSON object, dotted, in sorted order.
#[cfg_attr(not(test), allow(dead_code))]
pub fn leaf_paths(v: &Value) -> Vec<String> {
    fn walk(v: &Value, prefix: &str, out: &mut Vec<String>) {
        match v.as_object() {
            Some(o) if !o.is_empty() => {
                for (k, child) in o {
                    let p = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                    walk(child, &p, out);
                }
            }
            _ => out.push(prefix.to_string()),
        }
    }
    let mut out = Vec::new();
    walk(v, "", &mut out);
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use toml_edit::DocumentMut;

    #[test]
    fn the_document_parses_and_names_this_launcher() {
        let p = policy();
        assert_eq!(p.schema, 1);
        assert_eq!(p.launcher, env!("CARGO_PKG_VERSION"), "bump policy.launcher with the version");
        let ids: Vec<&str> = p.tools.keys().map(String::as_str).collect();
        assert_eq!(
            ids,
            ["chatgpt-desktop", "claude-code", "claude-desktop", "cline", "codex-cli", "factory", "opencode", "opencode-desktop", "openwork", "pi", "vscode"]
        );
        for (id, t) in &p.tools {
            assert!(!t.name.is_empty(), "{id} has a name");
            if let Some(base) = &t.extends {
                assert!(p.tools.contains_key(base), "{id} extends {base}");
            }
        }
    }

    #[test]
    fn env_values_are_strings_and_variants_are_on_or_off() {
        let p = policy();
        for (id, t) in &p.tools {
            for (name, v) in &t.by_web_access {
                assert!(name == "on" || name == "off", "{id}: variant {name}");
                if let Some(env) = v.get("env").and_then(Value::as_object) {
                    assert!(env.values().all(Value::is_string), "{id}: variant env values are strings");
                }
            }
        }
        // Claude Code's managed settings reject a non-string env value.
        assert!(p.claude_code_env_static().values().all(Value::is_string));
        // Env values travel into a shell line (Pi) and a JSON file: plain text.
        let plain = |v: &str| v.chars().all(|c| c.is_ascii_alphanumeric() || "._-/:".contains(c));
        for (id, t) in &p.tools {
            for (k, v) in &t.env {
                assert!(plain(v), "{id}: {k}={v}");
            }
            for (name, variant) in &t.by_web_access {
                for (k, v) in variant.get("env").and_then(Value::as_object).into_iter().flatten() {
                    assert!(v.as_str().is_some_and(plain), "{id} {name}: {k}={v}");
                }
            }
        }
        for on in [false, true] {
            assert!(!p.claude_desktop_variant(on).is_empty() && !p.claude_code_variant(on).1.is_empty());
        }
    }

    /// Codex's top-level keys. One of these written below a [table] header
    /// is silently read as a key of that table, so the text must keep them
    /// above the first header; toml_edit alone cannot tell.
    const CODEX_TOP_LEVEL: [&str; 10] = [
        "model",
        "model_provider",
        "model_reasoning_effort",
        "model_reasoning_summary",
        "web_search",
        "approval_policy",
        "approvals_reviewer",
        "sandbox_mode",
        "check_for_update_on_startup",
        "model_catalog_json",
    ];

    fn keys_below_first_header(text: &str) -> Vec<String> {
        let mut below = false;
        let mut out = Vec::new();
        for l in text.lines() {
            let l = l.trim();
            if l.starts_with('[') {
                below = true;
                continue;
            }
            if below && !l.is_empty() && !l.starts_with('#') {
                out.push(l.split('=').next().unwrap().trim().trim_matches('"').to_string());
            }
        }
        out
    }

    #[test]
    fn the_toml_texts_parse_and_keep_top_level_keys_first() {
        let p = policy();
        let req = p.codex_requirements_toml().replace("{{endpoint_host}}", "api.consus.io");
        for (what, text) in [("config.toml", p.chatgpt_toml().to_string()), ("requirements.toml", req)] {
            let doc: DocumentMut = text.parse().unwrap_or_else(|e| panic!("{what}: {e}"));
            assert!(!doc.as_table().is_empty(), "{what} has keys");
        }
        for key in keys_below_first_header(p.chatgpt_toml()) {
            assert!(!CODEX_TOP_LEVEL.contains(&key.as_str()), "config.toml: top-level key {key} sits below a table header");
        }
        // The check itself works: a misplaced key is caught.
        let bad = "model = \"x\"\n[sandbox_workspace_write]\nweb_search = \"disabled\"\n";
        assert!(keys_below_first_header(bad).iter().any(|k| CODEX_TOP_LEVEL.contains(&k.as_str())));
        // Every top-level key the file sets is one Codex knows at top level.
        let doc: DocumentMut = p.chatgpt_toml().parse().unwrap();
        for (k, item) in doc.as_table().iter() {
            if item.is_value() {
                assert!(CODEX_TOP_LEVEL.contains(&k), "config.toml: unknown top-level key {k}; add it to CODEX_TOP_LEVEL if Codex reads it there");
            }
        }
        let extra: DocumentMut = p.codex_extra_toml().parse().unwrap();
        assert_eq!(extra["check_for_update_on_startup"].as_bool(), Some(false));
        // codex.rs copies these as plain values; a table or dotted key here
        // would panic at launch.
        assert!(extra.as_table().iter().all(|(_, item)| item.is_value()), "toml_extra holds plain values only");
        let lock = p.base("codex-cli").lock_only.requirements_toml.as_deref().unwrap();
        assert!(lock.contains("allowed_web_search_modes = []"));
        assert!(lock.contains("\"{{endpoint_host}}\" = \"allow\""), "the gateway host is a slot, not api.consus.io");
        assert_eq!(p.base("codex-cli").lock_only.requirements_slots.get("{{endpoint_host}}").map(String::as_str), Some("endpoint_host"));
        assert!(p.slots.contains_key("endpoint_host"));
    }

    /// The README's per-tool table, rendered from the document. Rows in
    /// the order people read them, not the map's.
    fn readme_table() -> String {
        let p = policy();
        let mut out = String::from(
            "| | Inference | Vendor telemetry and updates | Web search | Web fetch, off / on | Agent shell network, off / on | What still leaves the machine | Lock it for the user |\n|---|---|---|---|---|---|---|---|\n",
        );
        for id in ["claude-desktop", "claude-code", "chatgpt-desktop", "codex-cli", "pi", "opencode", "opencode-desktop", "openwork", "cline", "factory", "vscode"] {
            let t = p.tool(id);
            let r = &t.readme;
            out.push_str(&format!(
                "| {} | Gateway only | {} | {} | {} | {} | {} | {} |\n",
                t.name, r.telemetry, r.web_search, r.web_fetch, r.shell, r.leaves_machine, r.lock
            ));
        }
        out
    }

    #[test]
    fn the_readme_table_is_the_document() {
        // A Windows checkout has CRLF line endings; the table is compared as LF.
        let readme = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../README.md")).unwrap().replace("\r\n", "\n");
        let (start_tag, end_tag) = ("<!-- lockdown-table:start", "<!-- lockdown-table:end -->");
        let start = readme.find(start_tag).expect("README has the table's start marker");
        let body_start = start + readme[start..].find("-->\n").expect("start marker closes") + 4;
        let end = readme.find(end_tag).expect("README has the table's end marker");
        let current = &readme[body_start..end];
        let rendered = readme_table();
        assert!(
            current == rendered,
            "README's per-tool table differs from policy/launcher-policy.json. Paste this between the markers:\n\n{rendered}"
        );
    }

    #[test]
    fn lock_only_is_typed_and_does_not_restate_settings() {
        let p = policy();
        let cd = p.tool("claude-desktop");
        for k in cd.lock_only.admin.keys() {
            assert!(!cd.settings.contains_key(k), "claude-desktop: {k} is in settings; list it under admin_overrides instead");
        }
        for k in &cd.lock_only.admin_overrides {
            assert!(cd.settings.contains_key(k), "claude-desktop: admin_overrides names {k}, which settings lacks");
        }
        let cc = p.tool("claude-code");
        assert_eq!(cc.lock_only.required["allowedProviders"], serde_json::json!(["customEndpoint"]));
        assert_eq!(leaf_paths(&Value::Object(cc.lock_only.admin.clone())), ["allowManagedMcpServersOnly", "allowedMcpServers", "sandbox.network.allowManagedDomainsOnly"]);
        assert_eq!(p.tool("codex-cli").extends.as_deref(), Some("chatgpt-desktop"));
        assert!(p.tool("codex-cli").toml.is_none(), "codex-cli takes its TOML from chatgpt-desktop");
    }

    const SLACK_TOOLS: [&str; 13] = [
        "slack_send_message", "slack_schedule_message", "slack_send_message_draft", "slack_add_reaction",
        "slack_create_conversation", "slack_create_list", "slack_update_list", "slack_add_list_record",
        "slack_update_list_record", "slack_create_canvas", "slack_update_canvas", "slack_get_file_upload_url",
        "slack_complete_file_upload",
    ];

    /// Every string anywhere in a value.
    fn strings(v: &Value) -> Vec<&str> {
        match v {
            Value::String(s) => vec![s.as_str()],
            Value::Array(a) => a.iter().flat_map(strings).collect(),
            Value::Object(o) => o.iter().flat_map(|(k, x)| std::iter::once(k.as_str()).chain(strings(x))).collect(),
            _ => vec![],
        }
    }

    #[test]
    fn slack_renders_for_both_claude_tools_from_one_section() {
        let p = policy();
        let slack = crate::models::slack("1234567.7654321");
        let desktop = p.connector_entry(&slack, "claude-desktop").unwrap();
        assert_eq!(desktop["name"], "Slack");
        assert_eq!(desktop["transport"], "http");
        assert_eq!(desktop["url"], "https://mcp.slack.com/mcp");
        assert_eq!(desktop["oauth"], serde_json::json!({ "clientId": "1234567.7654321", "callbackHost": "localhost", "callbackPort": 53280 }));
        let blocked: Vec<&str> = desktop["toolPolicy"].as_object().unwrap().keys().map(String::as_str).collect();
        let mut want = SLACK_TOOLS.to_vec();
        want.sort();
        assert_eq!(blocked, want);
        assert!(desktop["toolPolicy"].as_object().unwrap().values().all(|v| v == "blocked"));

        let code = p.connector_entry(&slack, "claude-code").unwrap();
        assert_eq!(code, serde_json::json!({ "type": "http", "url": "https://mcp.slack.com/mcp", "oauth": { "clientId": "1234567.7654321", "callbackPort": 3118 } }));
        assert_eq!(p.connector_key("slack", "claude-code"), Some("slack"));
        assert_eq!(p.connector_deny("slack"), SLACK_TOOLS.map(|t| format!("mcp__slack__{t}")));

        for e in [&desktop, &code] {
            assert!(strings(e).iter().all(|s| !s.starts_with('$')), "every slot is filled: {e}");
        }
        assert!(p.connector_entry(&crate::models::Connector { kind: "github".into(), fields: Default::default() }, "claude-code").is_none());
        assert!(p.connector_entry(&slack, "codex-cli").is_none(), "no Codex entry: its redirect cannot be registered");
        assert!(p.connector_deny("github").is_empty());
    }

    #[test]
    fn the_connector_section_agrees_with_itself() {
        for (kind, c) in &policy().connectors {
            for (field, slot) in &c.slot_keys {
                assert!(policy().slots.contains_key(slot), "{kind}: {field} fills {slot}, which slots lacks");
            }
            for (tool, t) in &c.tools {
                assert!(policy().tools.contains_key(tool), "{kind}: {tool} is a tool");
                assert_eq!(t.entry["url"], c.server.as_str(), "{kind}/{tool}: one server");
            }
            let ports: Vec<String> = c
                .tools
                .values()
                .filter_map(|t| t.entry["oauth"]["callbackPort"].as_u64())
                .map(|port| format!("http://localhost:{port}/callback"))
                .collect();
            let mut urls = c.redirect_urls.clone();
            let mut ports_sorted = ports.clone();
            urls.sort();
            ports_sorted.sort();
            assert_eq!(urls, ports_sorted, "{kind}: redirect_urls are the callback ports");
            let host = c.server.split('/').nth(2).unwrap();
            assert_eq!(c.tools["claude-code"].allow.as_ref().unwrap()["serverUrl"], format!("https://{host}/*"), "{kind}: allowed by URL");
        }
    }

    #[test]
    fn a_device_policy_entry_is_used_only_when_valid() {
        let p = policy();
        let ok = p.connector_from(&serde_json::json!({ "kind": "slack", "client_id": "8044899004343.12576865136610" })).unwrap();
        assert_eq!(ok, crate::models::slack("8044899004343.12576865136610"));
        let bad = |e: Value| p.connector_from(&e).unwrap_err();
        for id in ["", "A0123456789", "12345.1234567", "1234567.", "1234567.7654321.1", "123456789012345678901.1234567", "1234567 .7654321"] {
            let e = bad(serde_json::json!({ "kind": "slack", "client_id": id }));
            assert!(e.starts_with("slack:"), "{e}");
            if !id.is_empty() {
                assert!(!e.contains(id), "the error never carries the value: {e}");
            }
        }
        assert!(bad(serde_json::json!({ "kind": "slack" })).starts_with("slack:"));
        assert!(bad(serde_json::json!({ "kind": "slack", "client_id": 1234567 })).starts_with("slack:"));
        assert!(bad(serde_json::json!({ "kind": "github", "host": "x" })).contains("not a kind this launcher knows"));
        assert!(bad(serde_json::json!({ "client_id": "1234567.7654321" })).contains("without a kind"));
        // Extra fields from a newer portal are not this launcher's to refuse.
        assert!(p.connector_from(&serde_json::json!({ "kind": "slack", "client_id": "1234567.7654321", "note": "x" })).is_ok());
    }

    #[test]
    fn factorys_org_keys_carry_the_endpoint_and_every_slot_is_known() {
        let p = policy();
        let t = crate::models::Target { endpoint: "https://proxy.acme.example/consus".into(), ..Default::default() };
        let org = Value::Object(p.factory_org_keys(&t));
        assert_eq!(
            org["modelPolicy"]["allowedBaseUrls"],
            serde_json::json!(["https://proxy.acme.example/consus", "https://proxy.acme.example/consus/v1"]),
            "both surfaces, so an endpoint with a path admits its /v1 models however droid matches"
        );
        assert_eq!(org["webSearchDisabled"], true);
        assert_eq!(org["modelPolicy"]["allowAllFactoryModels"], false);
        assert!(strings(&org).iter().all(|s| !s.starts_with('$')), "every slot is filled: {org}");
        for (id, t) in &p.tools {
            for slot in t.slot_keys.values().chain(t.env_slot_keys.values()) {
                assert!(p.slots.contains_key(slot), "{id}: {slot} is not a slot");
            }
        }
        assert_eq!(p.factory_variant(false)["sandbox"]["mode"], "per-command");
        assert_eq!(p.factory_variant(true)["sandbox"], serde_json::json!({ "enabled": false }));
        assert_eq!(p.factory_lock_path(), "/Library/Application Support/Factory/settings.json");
        assert!(p.tool("factory").lock.as_ref().unwrap().paths.as_ref().unwrap().get("win").is_none(), "macOS only until the Windows release");
    }

    #[test]
    fn web_access_variants_say_what_the_writers_write_today() {
        let p = policy();
        assert_eq!(p.claude_desktop_variant(false)["coworkEgressAllowedHosts"], serde_json::json!([]));
        assert_eq!(p.claude_desktop_variant(true)["coworkEgressAllowedHosts"], serde_json::json!(["*"]));
        let (env_off, deny_off, sandbox_off) = p.claude_code_variant(false);
        assert_eq!(env_off["CLAUDE_CODE_DISABLE_WEB_FETCH"], "1");
        assert_eq!(deny_off, ["WebSearch", "WebFetch"]);
        assert_eq!(sandbox_off.unwrap()["network"]["strictAllowlist"], true);
        let (env_on, deny_on, sandbox_on) = p.claude_code_variant(true);
        assert!(env_on.is_empty() && sandbox_on.is_none());
        assert_eq!(deny_on, ["WebSearch"]);
        assert!(!p.codex_network_access(false) && p.codex_network_access(true));
        assert_eq!(p.pi_env(), [("PI_SKIP_VERSION_CHECK".to_string(), "1".to_string()), ("PI_TELEMETRY".to_string(), "0".to_string())], "sorted by name");
        let names = |id: &str| p.env_of(id).into_iter().map(|(k, _)| k).collect::<Vec<_>>();
        assert_eq!(names("cline"), ["CLINE_NO_AUTO_UPDATE", "CLINE_SANDBOX", "CLINE_SESSION_BACKEND_MODE", "CLINE_TELEMETRY_DISABLED", "DO_NOT_TRACK", "E2E_TEST"]);
        assert_eq!(p.cline_static()["telemetryOptOut"], true);
        let search_off = serde_json::json!({ "web_search": { "enabled": false } });
        assert_eq!(p.cline_variant(false), (vec!["fetch_web_content".to_string()], search_off.as_object().unwrap().clone()));
        assert_eq!(p.cline_variant(true), (vec![], search_off.as_object().unwrap().clone()), "web search stays off either way");
        assert_eq!(Value::Object(p.opencode_permission(false)), serde_json::json!({ "webfetch": "deny", "websearch": "deny" }));
        assert_eq!(Value::Object(p.opencode_permission(true)), serde_json::json!({ "websearch": "deny" }), "web search stays denied either way");
        assert_eq!(p.opencode_owned_permissions(), ["webfetch", "websearch"]);
        assert_eq!(
            names("opencode"),
            ["OPENCODE_DISABLE_AUTOUPDATE", "OPENCODE_DISABLE_DEFAULT_PLUGINS", "OPENCODE_DISABLE_FREE_MODELS", "OPENCODE_DISABLE_LSP_DOWNLOAD", "OPENCODE_DISABLE_MODELS_FETCH"]
        );
        assert_eq!(p.opencode_static()["enabled_providers"], serde_json::json!(["consus"]));
        assert_eq!(p.opencode_static()["share"], "disabled");
        assert!(p.opencode_lock_path().ends_with("opencode.json"));
        // OpenCode Desktop: OpenCode's file and web-access keys (one writer),
        // and only the switches its 2.x engine reads.
        assert_eq!(p.base("opencode-desktop").name, "OpenCode");
        assert_eq!(names("opencode-desktop"), ["OPENCODE_DISABLE_FREE_MODELS", "OPENCODE_DISABLE_MODELS_FETCH"]);
        let desktop_lock = p.tool("opencode-desktop").lock.as_ref().unwrap().paths.as_ref().unwrap();
        assert_eq!(desktop_lock, p.tool("opencode").lock.as_ref().unwrap().paths.as_ref().unwrap(), "the same managed file");
        // OpenWork's engine takes a fixed list of variables, none of these.
        assert!(names("openwork").is_empty() && p.tool("openwork").lock.is_none());
        assert_eq!(leaf_paths(&serde_json::json!({ "a": { "b": 1, "c": {} }, "d": [] })), ["a.b", "a.c", "d"]);
    }

    #[test]
    fn vscodes_keys_are_literal_setting_names() {
        let p = policy();
        let t = p.tool("vscode");
        assert!(t.slot_keys.is_empty(), "no slots in v1.7.0: the model settings are computed in code");
        assert_eq!(p.vscode_lock(), ("com.microsoft.VSCode", "HKLM\\SOFTWARE\\Policies\\Microsoft\\VSCode"));
        assert_eq!(t.lock.as_ref().unwrap().kind, "mdm-profile");
        // Every mapped setting is one the launcher writes, under a policy
        // name (PascalCase, no dots); lock_only is already in policy names.
        let written: Vec<String> = p.vscode_static().into_iter().chain(p.vscode_variant(false)).chain(p.vscode_variant(true)).map(|(k, _)| k).collect();
        let pascal = |n: &str| n.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && n.chars().all(|c| c.is_ascii_alphanumeric());
        for (setting, name) in &t.policy_names {
            assert!(written.contains(setting), "policy_names maps {setting}, which the launcher never writes");
            assert!(pascal(name), "{setting}: {name} is a policy name");
        }
        assert!(t.lock_only.required.keys().all(|k| pascal(k)));
        for left_out in ["UpdateMode", "ExtensionsAutoUpdate", "AllowedExtensions"] {
            assert!(!t.policy_names.values().any(|n| n == left_out) && !t.lock_only.required.contains_key(left_out), "{left_out} would reach the person's own VS Code");
        }
        assert!(policy().tools.iter().filter(|(id, _)| *id != "vscode").all(|(_, t)| t.policy_names.is_empty()));
        let all = p.vscode_static().into_iter().chain(p.vscode_variant(false)).chain(p.vscode_variant(true));
        for (k, v) in all {
            assert!(k.contains('.'), "{k}: a VS Code setting name");
            assert!(!v.is_object(), "{k}: flat, never nested");
        }
        assert_eq!(p.vscode_static()["telemetry.telemetryLevel"], "off");
        assert_eq!(p.vscode_variant(false)["chat.agent.networkFilter"], true);
        assert_eq!(p.vscode_variant(true)["chat.agent.networkFilter"], false);
        assert_eq!(p.vscode_variant(false)["chat.agent.sandbox.enabled"], "on");
        assert_eq!(p.vscode_variant(false)["chat.agent.sandbox.network.allowNetwork"], false);
        assert_eq!(p.vscode_variant(true)["chat.agent.sandbox.enabled"], "off");
    }
}
