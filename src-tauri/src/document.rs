//! Reading a document from disk.

use std::path::Path;

use crate::error::AppError;

/// The text of the file, without a UTF-8 BOM.
pub fn read_markdown(path: &Path) -> Result<String, AppError> {
    let mut bytes = std::fs::read(path).map_err(|e| AppError::CannotRead {
        detail: e.to_string(),
    })?;
    if bytes.starts_with(b"\xEF\xBB\xBF") {
        bytes.drain(..3);
    }
    String::from_utf8(bytes).map_err(|_| AppError::NotUtf8)
}

/// Chinese, Japanese and Korean characters count one each; other text counts by
/// its whitespace-separated words. Punctuation and markup alone do not count.
pub fn word_count(text: &str) -> usize {
    let mut count = 0;
    let mut in_word = false;
    for c in text.chars() {
        if is_cjk(c) {
            count += 1;
            in_word = false;
        } else if c.is_whitespace() || is_cjk_punctuation(c) {
            in_word = false;
        } else if c.is_alphanumeric() && !in_word {
            count += 1;
            in_word = true;
        }
    }
    count
}

fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{3041}'..='\u{30FA}' | '\u{30FC}'..='\u{30FF}' // kana
        | '\u{3100}'..='\u{312F}' // bopomofo
        | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' // ideographs
        | '\u{AC00}'..='\u{D7A3}' // hangul
        | '\u{F900}'..='\u{FAFF}'
        | '\u{20000}'..='\u{3FFFF}')
}

/// CJK and full-width punctuation, which separates words without spaces.
fn is_cjk_punctuation(c: char) -> bool {
    matches!(c, '\u{3000}'..='\u{303F}' | '\u{30FB}' | '\u{FF00}'..='\u{FF0F}'
        | '\u{FF1A}'..='\u{FF20}' | '\u{FF3B}'..='\u{FF40}' | '\u{FF5B}'..='\u{FF65}')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{RenderCtx, render};
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn open_reports_non_utf8() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("big5.md");
        // "中文" in Big5.
        fs::write(&path, b"\xA4\xA4\xA4\xE5").unwrap();
        assert_eq!(read_markdown(&path), Err(AppError::NotUtf8));
    }

    #[test]
    fn open_reports_a_missing_file_as_something_else() {
        let dir = tempdir().unwrap();
        let error = read_markdown(&dir.path().join("gone.md")).unwrap_err();
        assert!(matches!(error, AppError::CannotRead { .. }), "{error:?}");
    }

    #[test]
    fn strips_bom_and_handles_crlf() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, "\u{feff}# T\r\n\r\ntext").unwrap();
        let text = read_markdown(&path).unwrap();
        assert!(!text.starts_with('\u{feff}'));
        let ctx = RenderCtx {
            doc_dir: dir.path().to_path_buf(),
            image_url_base: String::new(),
        };
        assert_eq!(render(&text, &ctx).unwrap().toc[0].text, "T");
    }

    #[test]
    fn word_count_mixes_cjk_and_latin() {
        assert_eq!(word_count("中文字 hello world"), 5);
    }

    #[test]
    fn word_count_ignores_punctuation_and_markup() {
        assert_eq!(word_count("# 標題。\n\n- 好，的\n\n| - |"), 4);
        assert_eq!(word_count("don't stop-me 中hello文"), 5);
        assert_eq!(word_count("かな 한글"), 4);
        assert_eq!(word_count(""), 0);
    }
}
