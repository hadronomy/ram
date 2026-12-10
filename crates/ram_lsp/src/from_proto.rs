//! From the protocol's lines and columns to ram's offsets.

use std::path::PathBuf;

use line_index::{TextRange, TextSize, WideEncoding, WideLineCol};
use lsp_types as lsp;

use crate::error::{Error, Result};
use crate::line_index::{LineIndex, PositionEncoding};

/// The path a `file:` URI names. Any other URI, such as an editor's
/// `untitled:` buffer, becomes a path of its whole text: it names no file on
/// disk, but stays apart from every other document.
pub(crate) fn path(uri: &lsp::Uri) -> PathBuf {
    url::Url::parse(&uri.0)
        .ok()
        .filter(|url| url.scheme() == "file")
        .and_then(|url| url.to_file_path().ok())
        .unwrap_or_else(|| PathBuf::from(&uri.0))
}

/// The offset of `position`. A column past the end of its line means the
/// end of the line, as the protocol says. A line past the end of the
/// text, or a column inside a character, is an error.
pub(crate) fn offset(line_index: LineIndex<'_>, position: lsp::Position) -> Result<TextSize> {
    let bad = || Error::BadPosition(position);
    let line = line_index.index.line(position.line).ok_or_else(bad)?;
    let content = line_index.text[line].trim_end_matches(['\n', '\r']);
    let col = match line_index.encoding {
        PositionEncoding::Utf8 => position.character,
        PositionEncoding::Utf16 => {
            let wide = WideLineCol { line: position.line, col: position.character };
            line_index.index.to_utf8(WideEncoding::Utf16, wide).ok_or_else(bad)?.col
        }
    };
    let col = col.min(u32::try_from(content.len()).expect("a line is shorter than 4 GiB"));
    let offset = line.start() + TextSize::from(col);
    line_index.text.is_char_boundary(offset.into()).then_some(offset).ok_or_else(bad)
}

pub(crate) fn text_range(line_index: LineIndex<'_>, range: lsp::Range) -> Result<TextRange> {
    let (start, end) = (offset(line_index, range.start)?, offset(line_index, range.end)?);
    if start > end {
        return Err(Error::BadPosition(range.start));
    }
    Ok(TextRange::new(start, end))
}

/// Applies one change from `textDocument/didChange` to `text`.
pub(crate) fn apply_change(
    text: &mut String,
    encoding: PositionEncoding,
    change: lsp::TextDocumentContentChangeEvent,
) -> Result<()> {
    match change {
        lsp::TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(change) => {
            *text = change.text;
        }
        lsp::TextDocumentContentChangeEvent::TextDocumentContentChangePartial(change) => {
            // Each change counts from the text the one before it left.
            let index = line_index::LineIndex::new(text);
            let line_index = LineIndex { text, index: &index, encoding };
            let range = text_range(line_index, change.range)?;
            text.replace_range(std::ops::Range::<usize>::from(range), &change.text);
        }
    }
    Ok(())
}
