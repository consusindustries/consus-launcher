// Which Consus this build talks to, fixed when it is compiled.
//
// A released build talks to the real portal and gateway, and nothing on the
// machine (a setting, a variable, a command-line option) can change the
// portal. A test build (the `test-build` feature) is a separate program: its
// portal and gateway come from CONSUS_TEST_PORTAL_URL and
// CONSUS_TEST_GATEWAY_URL in the environment of the build, build.rs refuses
// Consus's own hosts there, and it keeps its key, its settings and its folder
// under another id, so it never touches an installed launcher's.

#[cfg(not(feature = "test-build"))]
mod values {
    pub const PORTAL_URL: &str = "https://portal.consus.io";
    pub const DEFAULT_ENDPOINT: &str = "https://api.consus.io";
    pub const APP_ID: &str = "io.consus.launcher";
    pub const TEST: bool = false;
}

#[cfg(feature = "test-build")]
mod values {
    pub const PORTAL_URL: &str = env!("CONSUS_TEST_PORTAL_URL");
    pub const DEFAULT_ENDPOINT: &str = env!("CONSUS_TEST_GATEWAY_URL");
    pub const APP_ID: &str = "io.consus.launcher.test";
    pub const TEST: bool = true;
}

pub use values::*;

/// "1.9.0", or for a test build also where it points.
pub fn version() -> String {
    let v = env!("CARGO_PKG_VERSION");
    if TEST {
        format!("{v} (test build: portal {PORTAL_URL}, gateway {DEFAULT_ENDPOINT})")
    } else {
        v.to_string()
    }
}

/// For the page: the portal its links open.
#[tauri::command]
pub fn portal_url() -> &'static str {
    PORTAL_URL
}

#[cfg(all(test, not(feature = "test-build")))]
mod tests {
    use super::*;

    #[test]
    fn a_released_build_talks_to_consus_under_the_bundles_own_id() {
        assert_eq!(PORTAL_URL, "https://portal.consus.io");
        assert_eq!(DEFAULT_ENDPOINT, "https://api.consus.io");
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], APP_ID);
        assert_eq!(version(), env!("CARGO_PKG_VERSION"));
    }
}
