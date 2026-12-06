//! How a tool call's outcome becomes an MCP tool result: its text, its
//! structured content and any screenshots returned inline.

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use anyhow::Result;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use steelgum_platform::error_chain::ErrorChain;

/// Supported versions whose tool results carry content only. Later
/// versions add the data as `structuredContent`.
const CONTENT_ONLY_PROTOCOL_VERSIONS: [&str; 1] = ["2025-03-26"];
const MAX_IMAGE_BYTES: usize = 1024 * 1024;

pub(super) fn finish(result: Result<Value>, include_image: bool, protocol: Option<&str>) -> Value {
    match result {
        Ok(data) => tool_result(data, include_image, protocol),
        Err(failure) => json!({
            "content": [{"type": "text", "text": ErrorChain(failure.as_ref()).to_string()}],
            "isError": true
        }),
    }
}

fn tool_result(data: Value, include_image: bool, protocol: Option<&str>) -> Value {
    let mut content = vec![json!({"type": "text", "text": data.to_string()})];
    if include_image {
        // A viewport capture has one `png_path`; game captures and renders list several.
        let paths = std::iter::once(&data["png_path"]).chain(
            data["captures"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| &c["png_path"]),
        );
        content.extend(paths.filter_map(|path| screenshot_content(path.as_str()?)));
    }
    let mut result = json!({"content": content});
    let content_only =
        protocol.is_some_and(|version| CONTENT_ONLY_PROTOCOL_VERSIONS.contains(&version));
    if !content_only && data.is_object() {
        result["structuredContent"] = data;
    }
    result
}

fn screenshot_content(path: &str) -> Option<Value> {
    // Only a successful response from the local bridge or a game capture supplies the path.
    let path = Path::new(path);
    if !path.is_absolute()
        || path.extension()? != "png"
        || !std::fs::symlink_metadata(path).ok()?.is_file()
    {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take((MAX_IMAGE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_IMAGE_BYTES || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    Some(json!({
        "type": "image",
        "mimeType": "image/png",
        "data": STANDARD.encode(bytes)
    }))
}
