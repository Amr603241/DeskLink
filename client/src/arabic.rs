use arabic_reshaper::arabic_reshape;
use unicode_bidi::{BidiInfo, Level};

/// Reshapes Arabic characters into connected contextual glyphs and applies
/// Unicode Bidirectional visual reordering (RTL base level) for `egui` rendering.
///
/// Pure ASCII / numeric strings (such as device IDs or URLs) are returned unchanged.
pub fn ar(text: &str) -> String {
    if !text.chars().any(is_arabic_char) {
        return text.to_string();
    }

    let reshaped = arabic_reshape(text);
    let bidi = BidiInfo::new(&reshaped, Some(Level::rtl()));
    let mut out = String::with_capacity(reshaped.len());

    for (idx, para) in bidi.paragraphs.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let line = bidi.reorder_line(para, para.range.clone());
        out.push_str(&line);
    }
    out
}

/// Returns `ar(ar_text)` when `lang == "ar"`, or `en_text` when `lang == "en"`.
pub fn tr(lang: &str, ar_text: &str, en_text: &str) -> String {
    if lang == "en" {
        en_text.to_string()
    } else {
        ar(ar_text)
    }
}

fn is_arabic_char(c: char) -> bool {
    matches!(c as u32, 0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_and_ids_unchanged() {
        assert_eq!(ar("123 456 789"), "123 456 789");
        assert_eq!(ar("ws://127.0.0.1:9000"), "ws://127.0.0.1:9000");
    }

    #[test]
    fn arabic_text_is_reshaped_and_reordered() {
        let out = ar("اتصال");
        assert_ne!(out, "اتصال");
        assert!(!out.is_empty());
    }
}
