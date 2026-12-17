fn main() {
    // See src/build_kind.rs. Checked here so a test build can neither be made
    // without naming its servers nor be pointed at Consus's own.
    if std::env::var_os("CARGO_FEATURE_TEST_BUILD").is_some() {
        for name in ["CONSUS_TEST_PORTAL_URL", "CONSUS_TEST_GATEWAY_URL"] {
            println!("cargo:rerun-if-env-changed={name}");
            let url = std::env::var(name).unwrap_or_default();
            if let Err(why) = test_server(&url) {
                panic!("a test build needs {name}, an address like http://127.0.0.1:8080: {why}");
            }
        }
    }
    tauri_build::build()
}

/// A bare http(s) origin that is not Consus's own.
fn test_server(url: &str) -> Result<(), String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or_else(|| format!("{url:?} is not an http or https address"))?;
    let (host, port) = rest.split_once(':').unwrap_or((rest, "443"));
    let plain = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if !plain(host) || port.parse::<u16>().is_err() {
        return Err(format!("{url:?} must be only a host and an optional port"));
    }
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host == "consus.io" || host.ends_with(".consus.io") {
        return Err(format!("{host} is a real Consus server"));
    }
    Ok(())
}
