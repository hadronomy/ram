//! From ram's offsets and types to the protocol's.
//!
//! `ram_ide` speaks byte offsets. The client speaks lines and columns in the
//! encoding the two agreed on at start-up. This module and `from_proto` are
//! the only code that converts.

use line_index::{TextRange, TextSize, WideEncoding};
use lsp_types as lsp;
use ram_diagnostics::{Diagnostic, DiagnosticKind};
use ram_ide::{CompletionItem, CompletionKind, Highlight, HighlightTag, NavigationTarget};

use crate::line_index::{LineIndex, PositionEncoding};

/// The `file:` URI of `path`. A path that is not absolute came from a URI
/// of another scheme, such as `untitled:`, and is that URI's text.
pub(crate) fn uri(path: &std::path::Path) -> lsp::Uri {
    url::Url::from_file_path(path)
        .map_or_else(|()| lsp::Uri(path.display().to_string()), |url| lsp::Uri(url.to_string()))
}

pub(crate) fn position(line_index: LineIndex<'_>, offset: TextSize) -> lsp::Position {
    let line_col = line_index.index.line_col(offset);
    match line_index.encoding {
        PositionEncoding::Utf8 => lsp::Position { line: line_col.line, character: line_col.col },
        PositionEncoding::Utf16 => {
            let wide = line_index
                .index
                .to_wide(WideEncoding::Utf16, line_col)
                .expect("an offset of the text has a column");
            lsp::Position { line: wide.line, character: wide.col }
        }
    }
}

pub(crate) fn range(line_index: LineIndex<'_>, range: TextRange) -> lsp::Range {
    lsp::Range {
        start: position(line_index, range.start()),
        end: position(line_index, range.end()),
    }
}

/// The token types, in the order their indices refer to.
pub(crate) const TOKEN_TYPES: &[lsp::SemanticTokenTypes] = &[
    lsp::SemanticTokenTypes::Keyword,
    lsp::SemanticTokenTypes::Function,
    lsp::SemanticTokenTypes::Namespace,
    lsp::SemanticTokenTypes::Number,
    lsp::SemanticTokenTypes::Operator,
    lsp::SemanticTokenTypes::Comment,
];

fn token_type(tag: HighlightTag) -> u32 {
    // Indices into `TOKEN_TYPES`.
    match tag {
        HighlightTag::Instruction | HighlightTag::Keyword => 0,
        HighlightTag::Label => 1,
        HighlightTag::Module => 2,
        HighlightTag::Number => 3,
        HighlightTag::Operator => 4,
        HighlightTag::Comment => 5,
    }
}

/// Highlights as the protocol packs them: each token relative to the one
/// before it.
pub(crate) fn semantic_tokens(
    line_index: LineIndex<'_>,
    highlights: &[Highlight],
) -> lsp::SemanticTokens {
    let mut previous = lsp::Position { line: 0, character: 0 };
    let data = highlights
        .iter()
        .map(|highlight| {
            let start = position(line_index, highlight.range.start());
            let delta_line = start.line - previous.line;
            let delta_start = if delta_line == 0 {
                start.character - previous.character
            } else {
                start.character
            };
            previous = start;
            lsp::SemanticToken {
                delta_line,
                delta_start,
                length: line_index.encoding.len(&line_index.text[highlight.range]),
                token_type: token_type(highlight.tag),
                token_modifiers_bitset: 0,
            }
        })
        .collect();
    lsp::SemanticTokens { result_id: None, data }
}

/// A diagnostic at its first span. The protocol has no help field, so the
/// help text follows the message.
pub(crate) fn diagnostic(line_index: LineIndex<'_>, diagnostic: &Diagnostic) -> lsp::Diagnostic {
    let span = diagnostic.labeled_spans.first().map_or(0..0, |(span, _)| span.clone());
    let span = TextRange::new(offset(span.start), offset(span.end));
    let severity = match diagnostic.kind {
        DiagnosticKind::Error | DiagnosticKind::Custom(_) => lsp::DiagnosticSeverity::Error,
        DiagnosticKind::Warning => lsp::DiagnosticSeverity::Warning,
        DiagnosticKind::Advice => lsp::DiagnosticSeverity::Information,
    };
    let message = if diagnostic.help.is_empty() {
        diagnostic.message.clone()
    } else {
        format!("{}\nhelp: {}", diagnostic.message, diagnostic.help)
    };
    lsp::Diagnostic {
        range: range(line_index, span),
        severity: Some(severity),
        code: diagnostic.code.clone().map(lsp::Code::String),
        source: Some("ram".to_owned()),
        message: message.into(),
        ..lsp::Diagnostic::default()
    }
}

fn offset(byte: usize) -> TextSize {
    TextSize::try_from(byte).expect("a document is shorter than 4 GiB")
}

pub(crate) fn completion_item(item: CompletionItem) -> lsp::CompletionItem {
    let kind = match item.kind {
        CompletionKind::Instruction => lsp::CompletionItemKind::Keyword,
        CompletionKind::Label => lsp::CompletionItemKind::Reference,
        CompletionKind::Register => lsp::CompletionItemKind::Variable,
        CompletionKind::Constant => lsp::CompletionItemKind::Constant,
        CompletionKind::Module => lsp::CompletionItemKind::Module,
    };
    lsp::CompletionItem {
        label: item.label,
        detail: Some(item.detail),
        kind: Some(kind),
        ..lsp::CompletionItem::default()
    }
}

pub(crate) fn document_symbol(
    line_index: LineIndex<'_>,
    target: NavigationTarget,
) -> lsp::DocumentSymbol {
    #[expect(deprecated, reason = "the protocol keeps `deprecated` for old clients")]
    lsp::DocumentSymbol {
        name: target.name,
        detail: None,
        // Labels are colored as functions too, so the outline agrees.
        kind: lsp::SymbolKind::Function,
        tags: None,
        deprecated: None,
        range: range(line_index, target.full_range),
        selection_range: range(line_index, target.focus_range),
        children: None,
    }
}
