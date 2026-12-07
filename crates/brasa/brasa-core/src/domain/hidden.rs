//! The hidden set: characters that render as nothing (or reorder text) and so can smuggle an
//! instruction into memory past the person who reads it.
//!
//! `std` has no Unicode category API, so the set is a constant range table written for Unicode
//! 16.0. Sources: `DerivedGeneralCategory.txt` (Cf and Co), `DerivedCoreProperties.txt`
//! (`Default_Ignorable_Code_Point`) and `PropList.txt` (`Noncharacter_Code_Point`). Planes 4 to
//! 14 are listed whole: nothing is assigned there but plane 14's tags and variation selectors.
/// Inclusive code point ranges, sorted and not overlapping.
const HIDDEN: &[(u32, u32)] = &[
    (0x00AD, 0x00AD),      // Cf soft hyphen
    (0x034F, 0x034F),      // DICP combining grapheme joiner
    (0x0600, 0x0605),      // Cf Arabic number signs
    (0x061C, 0x061C),      // Cf Arabic letter mark
    (0x06DD, 0x06DD),      // Cf
    (0x070F, 0x070F),      // Cf
    (0x0890, 0x0891),      // Cf
    (0x08E2, 0x08E2),      // Cf
    (0x115F, 0x1160),      // DICP Hangul fillers
    (0x17B4, 0x17B5),      // DICP Khmer vowel inherent
    (0x180B, 0x180F),      // DICP Mongolian selectors (180E is Cf)
    (0x200B, 0x200F),      // Cf zero width and direction marks
    (0x202A, 0x202E),      // Cf bidi embeddings and overrides
    (0x2060, 0x206F),      // Cf word joiner, invisible operators, bidi isolates (2065 is DICP)
    (0x3164, 0x3164),      // DICP Hangul filler
    (0xE000, 0xF8FF),      // Co private use
    (0xFDD0, 0xFDEF),      // noncharacters
    (0xFE00, 0xFE0F),      // DICP variation selectors
    (0xFEFF, 0xFEFF),      // Cf byte order mark
    (0xFFA0, 0xFFA0),      // DICP halfwidth Hangul filler
    (0xFFF0, 0xFFFB),      // DICP FFF0-FFF8, Cf interlinear annotation FFF9-FFFB
    (0xFFFE, 0xFFFF),      // noncharacters
    (0x110BD, 0x110BD),    // Cf
    (0x110CD, 0x110CD),    // Cf
    (0x13430, 0x1343F),    // Cf Egyptian hieroglyph format controls
    (0x1BCA0, 0x1BCA3),    // Cf shorthand format controls
    (0x1D173, 0x1D17A),    // Cf musical symbol format controls
    (0x1FFFE, 0x1FFFF),    // noncharacters
    (0x2FFFE, 0x2FFFF),    // noncharacters
    (0x3FFFE, 0x3FFFF),    // noncharacters
    (0x40000, 0xEFFFF),    // planes 4 to 14, tags and variation selectors included
    (0xF_0000, 0x10_FFFF), // Co planes 15 and 16, with their noncharacters
];

/// Whether `c` is in the hidden set.
#[must_use]
pub fn is_hidden(c: char) -> bool {
    let code = u32::from(c);
    HIDDEN
        .binary_search_by(|&(low, high)| {
            if code < low {
                std::cmp::Ordering::Greater
            } else if code > high {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// The first character of `text` that is in the hidden set.
#[must_use]
pub fn first_hidden(text: &str) -> Option<char> {
    text.chars().find(|c| is_hidden(*c))
}

#[cfg(test)]
mod tests {
    use super::{first_hidden, is_hidden};

    #[test]
    fn the_table_is_sorted_and_disjoint() {
        for pair in super::HIDDEN.windows(2) {
            assert!(pair[0].0 <= pair[0].1 && pair[0].1 < pair[1].0, "{pair:?}");
        }
    }

    #[test]
    fn invisible_and_bidi_characters_are_hidden() {
        for c in [
            '\u{200B}',
            '\u{202E}',
            '\u{2066}',
            '\u{FEFF}',
            '\u{E0041}',
            '\u{E000}',
        ] {
            assert!(is_hidden(c), "{c:?}");
        }
        for c in ['a', ' ', 'ñ', '€', '\u{1F525}'] {
            assert!(!is_hidden(c), "{c:?}");
        }
        assert_eq!(first_hidden("ok\u{200B}x"), Some('\u{200B}'));
        assert_eq!(first_hidden("plain"), None);
    }
}
