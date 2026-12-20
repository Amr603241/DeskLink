use arabic_reshaper::arabic_reshape;
use std::cell::RefCell;
use std::collections::HashMap;
use unicode_bidi::{BidiInfo, Level};

thread_local! {
    static AR_CACHE: RefCell<HashMap<String, String>> = RefCell::new(HashMap::with_capacity(256));
}

/// Reshapes logical Arabic characters into connected contextual glyphs and applies
/// Unicode Bidirectional visual reordering (RTL base level) line-by-line for `egui`.
///
/// - Pure ASCII / numeric strings (such as device IDs or URLs) are returned unchanged.
/// - Already-shaped strings (containing Presentation Forms without logical Arabic)
///   are returned unchanged so calling `ar()` twice is idempotent.
/// - Results are cached per-thread to avoid per-frame allocations.
pub fn ar(text: &str) -> String {
    if !text.chars().any(is_logical_arabic_char) {
        return text.to_string();
    }

    AR_CACHE.with(|cache| {
        if let Some(cached) = cache.borrow().get(text) {
            return cached.clone();
        }

        let out = shape_and_reorder_multiline(text);
        let mut map = cache.borrow_mut();
        if map.len() >= 512 {
            map.clear();
        }
        map.insert(text.to_string(), out.clone());
        out
    })
}

fn shape_and_reorder_multiline(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for (idx, line) in text.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        if !line.chars().any(is_logical_arabic_char) {
            out.push_str(line);
            continue;
        }
        let reshaped = arabic_reshape(line);
        let bidi = BidiInfo::new(&reshaped, Some(Level::rtl()));
        for para in &bidi.paragraphs {
            let (levels, runs) = bidi.visual_runs(para, para.range.clone());
            for run in runs {
                let run_str = &reshaped[run.clone()];
                let is_rtl = levels.get(run.start).is_some_and(|l| l.is_rtl());
                if is_rtl {
                    for ch in run_str.chars().rev() {
                        out.push(mirror_bidi_char(ch));
                    }
                } else {
                    out.push_str(run_str);
                }
            }
        }
    }
    out
}

fn mirror_bidi_char(ch: char) -> char {
    match ch {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        _ => ch,
    }
}

/// Returns `ar(ar_text)` when `lang == "ar"`, or `en_text` when `lang == "en"`.
pub fn tr(lang: &str, ar_text: &str, en_text: &str) -> String {
    if lang == "en" {
        en_text.to_string()
    } else {
        ar(ar_text)
    }
}

fn is_logical_arabic_char(c: char) -> bool {
    matches!(c as u32, 0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF)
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

    #[test]
    fn arabic_shaping_is_idempotent() {
        let once = ar("تم نسخ رقم المعرف إلى الحافظة");
        let twice = ar(&once);
        assert_eq!(once, twice);
    }

    #[test]
    fn parentheses_are_mirrored_in_rtl() {
        let out = ar("حالة (اختبار) الشبكة");
        let open_pos = out.find('(').expect("contains '('");
        let close_pos = out.find(')').expect("contains ')'");
        assert!(open_pos < close_pos, "visual '(' must precede ')' in {out:?}");
    }

    #[test]
    fn lam_alef_ligatures_are_shaped() {
        for word in ["لا", "لأ", "لإ", "لآ", "الاتصال"] {
            let shaped = ar(word);
            assert!(!shaped.is_empty());
            assert_ne!(shaped, word);
        }
    }

    #[test]
    fn mixed_arabic_english_numbers_preserve_ltr_tokens() {
        let out = ar("موارد المضيف: CPU 24% | IP 192.168.1.10");
        assert!(out.contains("CPU 24%"), "expected intact 'CPU 24%' in {out:?}");
        assert!(
            out.contains("192.168.1.10"),
            "expected intact '192.168.1.10' in {out:?}"
        );
    }

    #[test]
    fn multiline_preserves_line_order() {
        let out = ar("السطر الأول\nالسطر الثاني");
        let lines: Vec<&str> = out.split('\n').collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], ar("السطر الأول"));
        assert_eq!(lines[1], ar("السطر الثاني"));
    }
}
