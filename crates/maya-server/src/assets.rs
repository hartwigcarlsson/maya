//! Webbfilerna från `target/site`: inbäddade i release, lästa från disk i utveckling.

use axum::{
    body::Body,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use rust_embed::{EmbeddedFile, RustEmbed};

#[derive(RustEmbed)]
#[folder = "../../target/site"]
#[allow_missing = true]
struct Site;

/// Förkomprimerade varianter som `--precompress` skapar, i den ordning de föredras.
const ENCODINGS: [(&str, &str); 2] = [("br", "br"), ("gzip", "gz")];

/// Svaret för en fil under `target/site`, eller `None` om den inte finns.
pub fn response(path: &str, request_headers: &HeaderMap) -> Option<Response> {
    let path = path.trim_start_matches('/');
    let content_type = content_type(path)?;

    let accepted = request_headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let compressed = ENCODINGS
        .into_iter()
        .filter(|(name, _)| accepts(accepted, name))
        .find_map(|(name, suffix)| Some((Site::get(&format!("{path}.{suffix}"))?, Some(name))));
    let (file, encoding) = match compressed {
        Some(found) => found,
        None => (Site::get(path)?, None),
    };

    // Filnamnen är desamma mellan versioner, så webbläsaren frågar varje gång om filen har ändrats.
    let etag = etag(&file);
    let mut response = if request_headers
        .get(header::IF_NONE_MATCH)
        .is_some_and(|value| value.as_bytes() == etag.as_bytes())
    {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        Body::from(file.data).into_response()
    };
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, content_type.parse().ok()?);
    headers.insert(header::ETAG, etag.parse().ok()?);
    // I debug är WASM-filen över 100 MB och sparas ändå inte i Chromiums cache. Avbryts hämtningen
    // av ett klick kan nästa sida vänta 20 s på cachens lås. Utan lagring tas inget lås.
    let cache = if cfg!(debug_assertions) && path.ends_with(".wasm") {
        "no-store"
    } else {
        "no-cache"
    };
    headers.insert(header::CACHE_CONTROL, cache.parse().ok()?);
    headers.insert(header::VARY, "accept-encoding".parse().ok()?);
    if let Some(encoding) = encoding {
        headers.insert(header::CONTENT_ENCODING, encoding.parse().ok()?);
    }
    Some(response)
}

/// Filtyperna som finns i webbplatsen. Andra filer levereras inte.
fn content_type(path: &str) -> Option<&'static str> {
    match path.rsplit_once('.')?.1 {
        "css" => Some("text/css; charset=utf-8"),
        "js" => Some("text/javascript; charset=utf-8"),
        "txt" => Some("text/plain; charset=utf-8"),
        "wasm" => Some("application/wasm"),
        "woff2" => Some("font/woff2"),
        _ => None,
    }
}

fn accepts(accept_encoding: &str, name: &str) -> bool {
    accept_encoding.split(',').any(|entry| {
        let mut parts = entry.split(';').map(str::trim);
        let matches = parts.next() == Some(name);
        let refused = parts.any(|parameter| {
            parameter
                .strip_prefix("q=")
                .and_then(|quality| quality.parse::<f32>().ok())
                == Some(0.0)
        });
        matches && !refused
    })
}

fn etag(file: &EmbeddedFile) -> String {
    let hash = file.metadata.sha256_hash();
    let hex: String = hash[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("\"{hex}\"")
}

#[cfg(test)]
mod tests {
    use super::accepts;

    #[test]
    fn accept_encoding_is_parsed() {
        assert!(accepts("gzip, deflate, br;q=0.9", "br"));
        assert!(!accepts("gzip, br;q=0", "br"));
        assert!(!accepts("", "gzip"));
    }
}
