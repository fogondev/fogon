//! The hidden set: characters that render as nothing (or reorder text) and so can carry a prompt
//! injection past the human who approves a memory entry (spec "Hidden characters are refused",
//! CISO F1).
//!
//! `std` has no Unicode category API and a new crate needs approval (D39), so the set is a
//! constant range table written for Unicode 16.0. Sources checked: `DerivedGeneralCategory.txt`
//! (Cf and Co), `DerivedCoreProperties.txt` (`Default_Ignorable_Code_Point`) and `PropList.txt`
//! (`Noncharacter_Code_Point`). Planes 4 to 14 are listed whole: nothing is assigned there but
//! plane 14's tags and variation selectors. Revisit the table when the Unicode version moves.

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

/// `<U+XXXX>`: a code point as a visible escape (uppercase hex, at least four digits).
#[must_use]
pub fn code_point_label(c: char) -> String {
    format!("<U+{:04X}>", u32::from(c))
}

/// `text` with every hidden character and every control character other than `\n` and `\t`
/// written as `<U+XXXX>`, and how many were escaped. What the human is shown, whatever is on
/// disk.
#[must_use]
pub fn escape_hidden(text: &str) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut count = 0;
    for c in text.chars() {
        if is_hidden(c) || (c.is_control() && c != '\n' && c != '\t') {
            out.push_str(&code_point_label(c));
            count += 1;
        } else {
            out.push(c);
        }
    }
    (out, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted_and_disjoint() {
        for pair in HIDDEN.windows(2) {
            assert!(pair[0].1 < pair[1].0, "{pair:x?}");
        }
        assert!(HIDDEN.iter().all(|(low, high)| low <= high));
    }

    #[test]
    fn every_range_of_the_spec_is_hidden() {
        let ranges: &[(u32, u32)] = &[
            // Cf
            (0xAD, 0xAD),
            (0x600, 0x605),
            (0x61C, 0x61C),
            (0x6DD, 0x6DD),
            (0x70F, 0x70F),
            (0x890, 0x891),
            (0x8E2, 0x8E2),
            (0x180E, 0x180E),
            (0x200B, 0x200F),
            (0x202A, 0x202E),
            (0x2060, 0x2064),
            (0x2066, 0x206F),
            (0xFEFF, 0xFEFF),
            (0xFFF9, 0xFFFB),
            (0x110BD, 0x110BD),
            (0x110CD, 0x110CD),
            (0x13430, 0x1343F),
            (0x1BCA0, 0x1BCA3),
            (0x1D173, 0x1D17A),
            (0xE0001, 0xE0001),
            (0xE0020, 0xE007F),
            // Default_Ignorable_Code_Point beyond Cf
            (0x34F, 0x34F),
            (0x115F, 0x1160),
            (0x3164, 0x3164),
            (0xFFA0, 0xFFA0),
            (0x17B4, 0x17B5),
            (0x180B, 0x180F),
            (0x2065, 0x2065),
            (0xFE00, 0xFE0F),
            (0xE0100, 0xE01EF),
            // Co
            (0xE000, 0xF8FF),
            (0xF0000, 0xFFFFD),
            (0x10_0000, 0x10_FFFD),
            // noncharacters
            (0xFDD0, 0xFDEF),
            // planes 4 to 14
            (0x40000, 0xEFFFF),
        ];
        for &(low, high) in ranges {
            for code in low..=high {
                let c = char::from_u32(code).unwrap();
                assert!(is_hidden(c), "U+{code:04X} must be hidden");
            }
        }
        for plane in 0..=0x10_u32 {
            for tail in [0xFFFE, 0xFFFF] {
                let c = char::from_u32(plane << 16 | tail).unwrap();
                assert!(is_hidden(c), "U+{:04X} must be hidden", u32::from(c));
            }
        }
    }

    #[test]
    fn visible_text_is_allowed() {
        for text in [
            "migración",
            "日本語",
            "🔥",
            "Ünïcödé àèìòù",
            "a b\tc\nd",
            "\u{2028}x\u{ad0}",
            "\u{0300}\u{FB01}\u{1F600}",
        ] {
            assert_eq!(first_hidden(text), None, "{text:?}");
        }
        // Neighbours of the range edges stay visible.
        for code in [
            0xAC, 0xAE, 0x5FF, 0x606, 0x2059, 0x3163, 0x3165, 0xDFFF, 0xF900, 0xFFEF,
        ] {
            if let Some(c) = char::from_u32(code) {
                assert!(!is_hidden(c), "U+{code:04X} is visible");
            }
        }
    }

    #[test]
    fn the_first_hidden_character_is_found() {
        assert_eq!(first_hidden("ok\u{202E}x\u{200B}"), Some('\u{202E}'));
    }

    #[test]
    fn escapes_hidden_and_control_characters_but_not_newline_or_tab() {
        let (shown, count) = escape_hidden("a\u{E0041}b\u{202E}\u{1b}[2J\n\t\u{200B}");
        assert_eq!(shown, "a<U+E0041>b<U+202E><U+001B>[2J\n\t<U+200B>");
        assert_eq!(count, 4);
        assert_eq!(escape_hidden("plain ñ"), ("plain ñ".to_owned(), 0));
    }
}
