//! Arabic contextual letter shaping (Unicode Presentation Forms-B) and lightweight
//! visual RTL reordering for the left-to-right D3D12 overlay grid.
//!
//! When a string contains no Arabic letters (`U+0600..=U+06FF`), [`shape_for_overlay`]
//! returns `Cow::Borrowed` at zero allocation cost.

use std::borrow::Cow;

/// Returns `true` if `c` is an Arabic script character or Presentation Form.
#[inline(always)]
pub(crate) fn is_arabic_char(c: char) -> bool {
    matches!(c as u32, 0x0600..=0x06FF | 0x0750..=0x077F | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF)
}

#[inline(always)]
fn is_tashkeel(c: char) -> bool {
    matches!(c as u32, 0x064B..=0x065F | 0x0670)
}

/// `[isolated, final, initial, medial]` Presentation Forms-B; `0` means no joining form.
fn forms(c: char) -> Option<[u16; 4]> {
    Some(match c {
        '\u{0621}' => [0xFE80, 0x0000, 0x0000, 0x0000], // ء
        '\u{0622}' => [0xFE81, 0xFE82, 0x0000, 0x0000], // آ
        '\u{0623}' => [0xFE83, 0xFE84, 0x0000, 0x0000], // أ
        '\u{0624}' => [0xFE85, 0xFE86, 0x0000, 0x0000], // ؤ
        '\u{0625}' => [0xFE87, 0xFE88, 0x0000, 0x0000], // إ
        '\u{0626}' => [0xFE89, 0xFE8A, 0xFE8B, 0xFE8C], // ئ
        '\u{0627}' => [0xFE8D, 0xFE8E, 0x0000, 0x0000], // ا
        '\u{0628}' => [0xFE8F, 0xFE90, 0xFE91, 0xFE92], // ب
        '\u{0629}' => [0xFE93, 0xFE94, 0x0000, 0x0000], // ة
        '\u{062A}' => [0xFE95, 0xFE96, 0xFE97, 0xFE98], // ت
        '\u{062B}' => [0xFE99, 0xFE9A, 0xFE9B, 0xFE9C], // ث
        '\u{062C}' => [0xFE9D, 0xFE9E, 0xFE9F, 0xFEA0], // ج
        '\u{062D}' => [0xFEA1, 0xFEA2, 0xFEA3, 0xFEA4], // ح
        '\u{062E}' => [0xFEA5, 0xFEA6, 0xFEA7, 0xFEA8], // خ
        '\u{062F}' => [0xFEA9, 0xFEAA, 0x0000, 0x0000], // د
        '\u{0630}' => [0xFEAB, 0xFEAC, 0x0000, 0x0000], // ذ
        '\u{0631}' => [0xFEAD, 0xFEAE, 0x0000, 0x0000], // ر
        '\u{0632}' => [0xFEAF, 0xFEB0, 0x0000, 0x0000], // ز
        '\u{0633}' => [0xFEB1, 0xFEB2, 0xFEB3, 0xFEB4], // س
        '\u{0634}' => [0xFEB5, 0xFEB6, 0xFEB7, 0xFEB8], // ش
        '\u{0635}' => [0xFEB9, 0xFEBA, 0xFEBB, 0xFEBC], // ص
        '\u{0636}' => [0xFEBD, 0xFEBE, 0xFEBF, 0xFEC0], // ض
        '\u{0637}' => [0xFEC1, 0xFEC2, 0xFEC3, 0xFEC4], // ط
        '\u{0638}' => [0xFEC5, 0xFEC6, 0xFEC7, 0xFEC8], // ظ
        '\u{0639}' => [0xFEC9, 0xFECA, 0xFECB, 0xFECC], // ع
        '\u{063A}' => [0xFECD, 0xFECE, 0xFECF, 0xFED0], // غ
        '\u{0640}' => [0x0640, 0x0640, 0x0640, 0x0640], // ـ (tatweel)
        '\u{0641}' => [0xFED1, 0xFED2, 0xFED3, 0xFED4], // ف
        '\u{0642}' => [0xFED5, 0xFED6, 0xFED7, 0xFED8], // ق
        '\u{0643}' => [0xFED9, 0xFEDA, 0xFEDB, 0xFEDC], // ك
        '\u{0644}' => [0xFEDD, 0xFEDE, 0xFEDF, 0xFEE0], // ل
        '\u{0645}' => [0xFEE1, 0xFEE2, 0xFEE3, 0xFEE4], // م
        '\u{0646}' => [0xFEE5, 0xFEE6, 0xFEE7, 0xFEE8], // ن
        '\u{0647}' => [0xFEE9, 0xFEEA, 0xFEEB, 0xFEEC], // ه
        '\u{0648}' => [0xFEED, 0xFEEE, 0x0000, 0x0000], // و
        '\u{0649}' => [0xFEEF, 0xFEF0, 0x0000, 0x0000], // ى
        '\u{064A}' => [0xFEF1, 0xFEF2, 0xFEF3, 0xFEF4], // ي
        _ => return None,
    })
}

/// Lam-Alef mandatory ligatures: `(isolated, final)`.
fn lam_alef(alef: char) -> Option<(u16, u16)> {
    Some(match alef {
        '\u{0622}' => (0xFEF5, 0xFEF6), // لآ
        '\u{0623}' => (0xFEF7, 0xFEF8), // لأ
        '\u{0625}' => (0xFEF9, 0xFEFA), // لإ
        '\u{0627}' => (0xFEFB, 0xFEFC), // لا
        _ => return None,
    })
}

#[inline(always)]
fn joins_left(c: char) -> bool {
    forms(c).is_some_and(|f| f[2] != 0)
}

#[inline(always)]
fn joins_right(c: char) -> bool {
    forms(c).is_some_and(|f| f[1] != 0)
}

fn mirror_bracket(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '<' => '>',
        '>' => '<',
        '{' => '}',
        '}' => '{',
        _ => c,
    }
}

/// Shapes Arabic characters in logical order into contextual Presentation Forms-B
/// (stripping combining tashkeel marks that cannot stack in a fixed-cell grid).
fn shape_logical(input: &str) -> Vec<char> {
    let chars: Vec<char> = input.chars().filter(|&c| !is_tashkeel(c)).collect();
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let prev_joins = i > 0 && joins_left(chars[i - 1]);
        // Mandatory Lam-Alef ligature.
        if c == '\u{0644}' && i + 1 < chars.len()
            && let Some((iso, fin)) = lam_alef(chars[i + 1])
        {
            let code = if prev_joins { fin } else { iso };
            if let Some(ch) = char::from_u32(u32::from(code)) {
                out.push(ch);
            }
            i += 2;
            continue;
        }
        if let Some(f) = forms(c) {
            let next_joins = i + 1 < chars.len() && joins_right(chars[i + 1]);
            let code = match (prev_joins && f[1] != 0, next_joins && f[2] != 0) {
                (true, true) if f[3] != 0 => f[3],
                (true, _) if f[1] != 0 => f[1],
                (_, true) if f[2] != 0 => f[2],
                _ => f[0],
            };
            out.push(char::from_u32(u32::from(code)).unwrap_or(c));
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

/// Shapes and visually reorders strings containing Arabic so they display cleanly
/// right-to-left on the left-to-right overlay grid, while keeping embedded Latin
/// words and numbers (e.g. `60 FPS`, `1440p`, `F10`) readable left-to-right.
pub(crate) fn shape_for_overlay(text: &str) -> Cow<'_, str> {
    if !text.chars().any(is_arabic_char) {
        return Cow::Borrowed(text);
    }
    let shaped = shape_logical(text);
    // Split into visual tokens: LTR segments (ASCII alphanumerics / dots / slashes / +/-)
    // vs RTL segments (Arabic & neutral punctuation/spaces).
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Dir {
        Rtl,
        Ltr,
    }
    let is_ltr_core = |c: char| c.is_ascii_alphanumeric();
    let is_ltr_joiner = |c: char| matches!(c, '.' | ':' | '/' | '-' | '+' | '%' | '_');

    let mut runs: Vec<(Dir, Vec<char>)> = Vec::new();
    let mut i = 0;
    while i < shaped.len() {
        let c = shaped[i];
        if is_ltr_core(c) {
            let mut buf = Vec::new();
            while i < shaped.len()
                && (is_ltr_core(shaped[i])
                    || (is_ltr_joiner(shaped[i])
                        && i + 1 < shaped.len()
                        && is_ltr_core(shaped[i + 1]))
                    || (shaped[i] == ' '
                        && i + 1 < shaped.len()
                        && is_ltr_core(shaped[i + 1])))
            {
                buf.push(shaped[i]);
                i += 1;
            }
            // Trim trailing space back to RTL run if any.
            while buf.last() == Some(&' ') {
                buf.pop();
                i -= 1;
            }
            runs.push((Dir::Ltr, buf));
        } else {
            let mut buf = Vec::new();
            while i < shaped.len() && !is_ltr_core(shaped[i]) {
                buf.push(mirror_bracket(shaped[i]));
                i += 1;
            }
            runs.push((Dir::Rtl, buf));
        }
    }

    let mut visual = String::with_capacity(text.len() + 8);
    for (dir, mut run) in runs.into_iter().rev() {
        if dir == Dir::Rtl {
            run.reverse();
        }
        for ch in run {
            visual.push(ch);
        }
    }
    Cow::Owned(visual)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_text_is_zero_copy_borrowed() {
        let s = "Vice City - 60 FPS (1440p)";
        assert!(matches!(shape_for_overlay(s), Cow::Borrowed(_)));
    }

    #[test]
    fn lam_alef_ligature_and_joining_forms_are_shaped() {
        let shaped = shape_logical("لا");
        assert_eq!(shaped, vec!['\u{FEFB}']);
        let shaped_conn = shape_logical("بلا");
        assert_eq!(shaped_conn, vec!['\u{FE91}', '\u{FEFC}']);
    }

    #[test]
    fn mixed_arabic_and_ltr_tokens_preserve_numbers_and_english() {
        let out = shape_for_overlay("معدل الإطارات 60 FPS (F6)");
        assert!(out.contains("60 FPS"), "LTR token reversed unexpectedly: {out:?}");
        assert!(out.contains("F6"), "hotkey reversed unexpectedly: {out:?}");
        assert!(out.chars().any(|c| (0xFE70..=0xFEFF).contains(&(c as u32))));
    }
}
