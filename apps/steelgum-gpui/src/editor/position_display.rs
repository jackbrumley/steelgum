//! How the editor shows an object's position to a person: to the
//! millimetre. A scene stores positions as f32, so a value moved by the
//! gizmo or summed from offsets reads as `1.9300001`; the display rounds
//! it, while the stored value and the MCP tools keep full precision. Edit
//! fields keep the stored text, so saving an untouched field never rounds
//! the scene.

/// `X, Y, Z` in metres, each rounded to the millimetre without trailing zeros.
pub(in crate::editor) fn position_text([x, y, z]: [f32; 3]) -> String {
    format!("{}, {}, {}", metres(x), metres(y), metres(z))
}

fn metres(value: f32) -> String {
    let text = format!("{value:.3}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    // A value that rounds to zero from below would read as "-0".
    match trimmed {
        "-0" => "0".to_owned(),
        other => other.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_read_to_the_millimetre() {
        assert_eq!(position_text([1.930_000_1, 0.22, -5.]), "1.93, 0.22, -5");
        assert_eq!(position_text([0.123_456, -2.000_49, 10.]), "0.123, -2, 10");
        assert_eq!(position_text([-0.000_4, 0.000_6, 3.999_9]), "0, 0.001, 4");
    }
}
