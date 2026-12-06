/// Whether `c` hides or reorders text: the Unicode general category Cf (format: bidi controls,
/// zero-width characters, the BOM, tag characters), plus the characters that Cf does not cover
/// but that are invisible or break a line the same way (line and paragraph separators, variation
/// selectors, blank letters). The one list every printer and sanitizer of untrusted text uses.
///
/// There is no Unicode category API in `std` and a new crate needs approval (D39), so the Cf
/// ranges are a table committed here, taken from Unicode 16.0 (`DerivedGeneralCategory.txt`).
/// Revisit it when the toolchain's Unicode version moves.
#[must_use]
pub fn is_cf(c: char) -> bool {
    matches!(
        c,
        // Not Cf, but invisible or line-breaking.
        '\u{2028}'
            | '\u{2029}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{3164}'
            | '\u{ffa0}'
            | '\u{2800}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{e0100}'..='\u{e01ef}'
        // Cf.
            |
        '\u{00ad}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061c}'
            | '\u{06dd}'
            | '\u{070f}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08e2}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{110bd}'
            | '\u{110cd}'
            | '\u{13430}'..='\u{1343f}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0001}'
            | '\u{e0020}'..='\u{e007f}'
    )
}

#[cfg(test)]
mod tests {
    use super::is_cf;

    #[test]
    fn covers_the_known_format_characters() {
        for c in [
            '\u{ad}',
            '\u{600}',
            '\u{605}',
            '\u{61c}',
            '\u{6dd}',
            '\u{70f}',
            '\u{200b}',
            '\u{202e}',
            '\u{2067}',
            '\u{feff}',
            '\u{fff9}',
            '\u{fffb}',
            '\u{e0001}',
            '\u{e0041}',
            '\u{e007f}',
        ] {
            assert!(is_cf(c), "{:x}", u32::from(c));
        }
    }

    #[test]
    fn covers_separators_variation_selectors_and_blank_letters() {
        for c in [
            '\u{2028}',
            '\u{2029}',
            '\u{115f}',
            '\u{1160}',
            '\u{3164}',
            '\u{ffa0}',
            '\u{2800}',
            '\u{fe00}',
            '\u{fe0f}',
            '\u{e0100}',
            '\u{e01ef}',
        ] {
            assert!(is_cf(c), "{:x}", u32::from(c));
        }
    }

    #[test]
    fn range_edges_are_exact() {
        for (inside, outside) in [
            ('\u{fe0f}', '\u{fe10}'),
            ('\u{fe00}', '\u{fdff}'),
            ('\u{e01ef}', '\u{e01f0}'),
            ('\u{e0100}', '\u{e00ff}'),
            ('\u{e007f}', '\u{e0080}'),
            ('\u{e0020}', '\u{e001f}'),
            ('\u{202e}', '\u{202f}'),
        ] {
            assert!(is_cf(inside), "{:x}", u32::from(inside));
            assert!(!is_cf(outside), "{:x}", u32::from(outside));
        }
    }

    #[test]
    fn leaves_ordinary_text_alone() {
        for c in ['a', 'ñ', ' ', '\n', '\u{85}', '\u{e000}', '\u{fe10}', '😀'] {
            assert!(!is_cf(c), "{:x}", u32::from(c));
        }
    }
}
