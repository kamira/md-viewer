//! What a command can fail with. The page puts it into words in the reader's
//! language: the backend sends a code and the values the message needs, and
//! what the system said stays as a raw `detail`.

use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "code", rename_all = "camelCase")]
pub enum AppError {
    /// The tab shows no document.
    NoDocument,
    /// The tab was closed before its document arrived.
    TabClosed,
    /// The tab showed another document by the time the save dialog closed.
    ExportOutdated,
    /// The tab showed another document by the time the consent arrived.
    TikzOutdated,
    /// The tab showed another document by the time the user's request for an
    /// image or a diagram arrived.
    Outdated,
    /// The document nests too deeply to render; the page may show its text.
    TooDeep {
        depth: usize,
    },
    /// The document's HTML makes so many elements, mostly copies the parser
    /// makes, that it is not rendered; the page may show its text.
    TooLarge {
        elements: usize,
    },
    SettingsNotSaved {
        detail: String,
    },
    SettingsNotOpened {
        detail: String,
    },
    CannotRead {
        detail: String,
    },
    NotUtf8,
    CannotShow {
        detail: String,
    },
    /// The document has no link to the file.
    NotLinked,
    /// The file is on a network share or behind a device path.
    NotLocal,
    NotFound {
        path: String,
    },
    CannotOpen {
        detail: String,
    },
    CannotReveal {
        detail: String,
    },
    /// Only a `.pdf` file is written.
    PdfOnly,
    PdfFailed,
    PdfTimeout,
    /// No PDF writer here; the page prints instead.
    Unsupported,
}

impl AppError {
    pub fn settings_not_saved(error: impl std::fmt::Display) -> Self {
        AppError::SettingsNotSaved {
            detail: error.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn errors_serialize_as_codes_with_params() {
        let cases = [
            (AppError::PdfOnly, json!({ "code": "pdfOnly" })),
            (
                AppError::NotFound {
                    path: "a.md".into(),
                },
                json!({ "code": "notFound", "path": "a.md" }),
            ),
            (
                AppError::CannotRead {
                    detail: "denied".into(),
                },
                json!({ "code": "cannotRead", "detail": "denied" }),
            ),
            (AppError::TabClosed, json!({ "code": "tabClosed" })),
            (
                AppError::TooDeep { depth: 600 },
                json!({ "code": "tooDeep", "depth": 600 }),
            ),
            (
                AppError::TooLarge { elements: 70_000 },
                json!({ "code": "tooLarge", "elements": 70_000 }),
            ),
            (AppError::Unsupported, json!({ "code": "unsupported" })),
        ];
        for (error, expected) in cases {
            assert_eq!(serde_json::to_value(&error).unwrap(), expected);
        }
    }
}
