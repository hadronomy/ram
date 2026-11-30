//! A document's lines, and the encoding its columns count in.

use line_index::WideEncoding;
use lsp_types as lsp;

/// How columns are counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PositionEncoding {
    /// Bytes, which is what ram's offsets are already.
    Utf8,
    /// UTF-16 code units, which every client supports.
    Utf16,
}

impl PositionEncoding {
    /// UTF-8 when the client offers it, since then nothing converts, and
    /// UTF-16 otherwise, which every client must support.
    pub(crate) fn negotiate(params: &lsp::InitializeParams) -> Self {
        let offered = params
            .capabilities
            .general
            .as_ref()
            .and_then(|general| general.position_encodings.as_ref());
        if offered.is_some_and(|offered| offered.contains(&lsp::PositionEncodingKind::UTF8)) {
            Self::Utf8
        } else {
            Self::Utf16
        }
    }

    pub(crate) fn kind(self) -> lsp::PositionEncodingKind {
        match self {
            Self::Utf8 => lsp::PositionEncodingKind::UTF8,
            Self::Utf16 => lsp::PositionEncodingKind::UTF16,
        }
    }

    /// How long `text` is in this encoding.
    pub(crate) fn len(self, text: &str) -> u32 {
        let len = match self {
            Self::Utf8 => text.len(),
            Self::Utf16 => WideEncoding::Utf16.measure(text),
        };
        u32::try_from(len).expect("a document is shorter than 4 GiB")
    }
}

/// A document's text and line index, with the encoding to count columns in.
#[derive(Clone, Copy)]
pub(crate) struct LineIndex<'a> {
    pub(crate) text: &'a str,
    pub(crate) index: &'a line_index::LineIndex,
    pub(crate) encoding: PositionEncoding,
}
