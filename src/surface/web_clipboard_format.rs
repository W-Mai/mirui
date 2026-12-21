use alloc::string::String;

pub(super) fn encode(mime: &str) -> String {
    let mime = mime.to_ascii_lowercase();
    match mime.as_str() {
        "text/plain" | "text/html" | "image/png" => mime,
        _ => alloc::format!("web {mime}"),
    }
}

pub(super) fn decode(mime: &str) -> &str {
    mime.strip_prefix("web ").unwrap_or(mime)
}

#[cfg(test)]
#[path = "../../tests/unit/surface/web_clipboard_format.rs"]
mod tests;
