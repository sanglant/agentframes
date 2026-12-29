use anyhow::{bail, Result};
use skia_safe::Color;

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
pub fn parse(s: &str) -> Result<Color> {
    let hex = s.strip_prefix('#').unwrap_or_default();
    // `from_str_radix` alone would take a leading `+`.
    if matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        let v = u32::from_str_radix(hex, 16)?;
        let short = hex.len() < 6;
        let bits = if short { 4 } else { 8 };
        let count = hex.len() / if short { 1 } else { 2 };
        let channel = |i: usize| {
            let c = (v >> (bits * (count - 1 - i))) & ((1 << bits) - 1);
            (if short { c * 17 } else { c }) as u8
        };
        let alpha = if count == 4 { channel(3) } else { 255 };
        return Ok(Color::from_argb(alpha, channel(0), channel(1), channel(2)));
    }
    bail!("bad colour \"{s}\": write #rgb, #rgba, #rrggbb or #rrggbbaa")
}
