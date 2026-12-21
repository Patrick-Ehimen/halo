use std::path::Path;

/// Keys read from `.env.cloud` (repo root) and baked in at build time.
/// Only the public anon key belongs there, never the service-role key. The
/// Google client is a "Desktop app" client, whose secret Google doesn't
/// treat as confidential (it ships in every desktop app).
const CLOUD_KEYS: [&str; 4] = [
    "HALO_SUPABASE_URL",
    "HALO_SUPABASE_ANON_KEY",
    "HALO_GOOGLE_CLIENT_ID",
    "HALO_GOOGLE_CLIENT_SECRET",
];

fn main() {
    cloud_env();
    tauri_build::build()
}

/// Passes the Supabase project to the app as compile-time env vars. Without
/// `.env.cloud`, cloud features are off and the app works fully offline.
fn cloud_env() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.env.cloud");
    println!("cargo:rerun-if-changed={}", file.display());
    for key in CLOUD_KEYS {
        println!("cargo:rerun-if-env-changed={key}");
    }
    let Ok(text) = std::fs::read_to_string(&file) else {
        return;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim().trim_matches('"'));
        // A real environment variable wins over the file.
        if CLOUD_KEYS.contains(&key) && !value.is_empty() && std::env::var(key).is_err() {
            println!("cargo:rustc-env={key}={value}");
        }
    }
}
