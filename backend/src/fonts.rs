//! Písmo Fira Sans (licence OFL, `backend/assets/fonts/OFL.txt`) pro PDF
//! i uživatelské rozhraní.

use std::sync::OnceLock;

pub const REGULAR: &[u8] = include_bytes!("../assets/fonts/FiraSans-Regular.ttf");
pub const SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/FiraSans-SemiBold.ttf");
pub const BOLD: &[u8] = include_bytes!("../assets/fonts/FiraSans-Bold.ttf");

/// Znaky, které má písmo, jako seřazené rozsahy `(od, do)` včetně.
type Coverage = Vec<(u32, u32)>;

/// Má znak všechny řezy Fira Sans? Typst na chybějící znak nevaruje, jen ho
/// vysází jako prázdný čtvereček, proto se to kontroluje tady.
pub fn has_char(c: char) -> bool {
    static COVERAGE: OnceLock<[Coverage; 3]> = OnceLock::new();
    let all = COVERAGE.get_or_init(|| {
        [REGULAR, SEMIBOLD, BOLD]
            .map(|font| coverage(font).expect("embedded Fira Sans has a readable cmap table"))
    });
    let code = u32::from(c);
    all.iter().all(|ranges| {
        // Rozsahy jsou seřazené a nepřekrývají se.
        let index = ranges.partition_point(|&(_, end)| end < code);
        ranges.get(index).is_some_and(|&(start, _)| start <= code)
    })
}

fn u16_at(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset + 2)?;
    Some(u32::from(u16::from_be_bytes([bytes[0], bytes[1]])))
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset + 4)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Znaky písma z tabulky `cmap` (podtabulka formátu 12, nebo 4 pro znaky
/// do U+FFFF). Znak, který vede na glyf 0 (`.notdef`), písmo nemá.
fn coverage(font: &[u8]) -> Option<Coverage> {
    // Adresář tabulek: počet tabulek, pak záznamy po 16 bajtech.
    let num_tables = u16_at(font, 4)? as usize;
    let cmap = (0..num_tables).find_map(|i| {
        let record = 12 + i * 16;
        (font.get(record..record + 4)? == b"cmap").then(|| u32_at(font, record + 8))?
    })? as usize;

    // Podtabulky: Unicode celý rozsah (formát 12) má přednost před BMP (formát 4).
    let num_subtables = u16_at(font, cmap + 2)? as usize;
    let mut best: Option<(u32, usize)> = None;
    for i in 0..num_subtables {
        let record = cmap + 4 + i * 8;
        let offset = cmap + u32_at(font, record + 4)? as usize;
        let format = u16_at(font, offset)?;
        if (format == 12 || format == 4) && best.is_none_or(|(f, _)| format > f) {
            best = Some((format, offset));
        }
    }
    let (format, table) = best?;

    let mut ranges: Coverage = Vec::new();
    let mut push = |code: u32| match ranges.last_mut() {
        Some((_, end)) if *end + 1 == code => *end = code,
        _ => ranges.push((code, code)),
    };
    if format == 12 {
        let groups = u32_at(font, table + 12)? as usize;
        for i in 0..groups {
            let group = table + 16 + i * 12;
            let (start, end, glyph) = (
                u32_at(font, group)?,
                u32_at(font, group + 4)?,
                u32_at(font, group + 8)?,
            );
            for code in start..=end {
                if glyph + (code - start) != 0 {
                    push(code);
                }
            }
        }
    } else {
        let segments = u16_at(font, table + 6)? as usize / 2;
        let ends = table + 14;
        let starts = ends + segments * 2 + 2;
        let deltas = starts + segments * 2;
        let range_offsets = deltas + segments * 2;
        for i in 0..segments {
            let (start, end) = (u16_at(font, starts + i * 2)?, u16_at(font, ends + i * 2)?);
            let delta = u16_at(font, deltas + i * 2)?;
            let range_offset_at = range_offsets + i * 2;
            let range_offset = u16_at(font, range_offset_at)?;
            for code in start..=end.min(0xFFFE) {
                let glyph = if range_offset == 0 {
                    (code + delta) & 0xFFFF
                } else {
                    let at = range_offset_at + range_offset as usize + 2 * (code - start) as usize;
                    match u16_at(font, at)? {
                        0 => 0,
                        glyph => (glyph + delta) & 0xFFFF,
                    }
                };
                if glyph != 0 {
                    push(code);
                }
            }
        }
    }
    ranges.sort_unstable();
    Some(ranges)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_which_characters_fira_sans_has() {
        for c in "aZ09 čřžůÁÉŘ€–„“…×\u{a0}ÄÖÜßąłńőűΩμПривет".chars()
        {
            assert!(has_char(c), "{c:?} should be in Fira Sans");
        }
        for c in ['中', '🍵', '✕', '\u{10FFFF}'] {
            assert!(!has_char(c), "{c:?} should not be in Fira Sans");
        }
    }

    #[test]
    fn all_cuts_have_readable_coverage() {
        for font in [REGULAR, SEMIBOLD, BOLD] {
            let ranges = coverage(font).unwrap();
            assert!(ranges.len() > 10);
            assert!(ranges.windows(2).all(|w| w[0].1 < w[1].0));
        }
        assert_eq!(coverage(b"not a font"), None);
    }
}
