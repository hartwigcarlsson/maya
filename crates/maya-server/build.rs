//! Stoppar ett release-bygge där webbfilerna saknas, eftersom de bäddas in i programmet.

use std::path::Path;

const SITE: &str = "../../target/site";
const REQUIRED: [&str; 5] = [
    "pkg/maya.css",
    "pkg/maya.js",
    "pkg/maya.wasm",
    "fonts/inter-latin.woff2",
    "fonts/space-grotesk-latin.woff2",
];

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={SITE}");

    // I utveckling läses filerna från disk när programmet körs.
    if std::env::var("PROFILE").as_deref() != Ok("release") {
        return;
    }
    let missing: Vec<_> = REQUIRED
        .into_iter()
        .filter(|file| !Path::new(SITE).join(file).is_file())
        .collect();
    if !missing.is_empty() {
        println!(
            "cargo::error=Webbfilerna saknas i target/site: {}. Bygg med `cargo leptos build --release --precompress`.",
            missing.join(", ")
        );
    }
}
