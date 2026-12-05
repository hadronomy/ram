//! The errors the command line tool reports, and the report it draws for a
//! file's diagnostics.

use miette::{LabeledSpan, NamedSource};
use ram_diagnostics::{Diagnostic, DiagnosticKind};
use thiserror::Error;

/// Why a command failed.
#[derive(Error, miette::Diagnostic, Debug)]
pub enum Error {
    #[error("Setup error: {0}")]
    #[diagnostic(code(ram::setup_error))]
    SetupError(miette::Report),

    #[error("LSP error: {0}")]
    #[diagnostic(code(ram::lsp_error))]
    LspError(miette::Report),

    #[error("Run error: {0}")]
    #[diagnostic(code(ram::run_error))]
    RunError(miette::Report),
}

/// One diagnostic of a [`Report`].
#[derive(Error, Debug, Clone, Eq, PartialEq)]
#[error("{message}")]
pub struct SingleReport {
    pub message: String,
    pub labels: Vec<LabeledSpan>,
    pub severity: Option<miette::Severity>,
    pub code: Option<String>,
}

impl miette::Diagnostic for SingleReport {
    fn labels(&self) -> Option<Box<dyn Iterator<Item = LabeledSpan> + '_>> {
        Some(Box::new(self.labels.iter().cloned()))
    }

    fn severity(&self) -> Option<miette::Severity> {
        self.severity
    }

    fn code<'a>(&'a self) -> Option<Box<dyn std::fmt::Display + 'a>> {
        self.code.as_ref().map(|c| Box::new(c) as Box<dyn std::fmt::Display>)
    }
}

/// Every diagnostic of one file, drawn against its text.
#[derive(Error, miette::Diagnostic, Debug, Clone, Eq, PartialEq)]
#[error("Multiple parser errors")]
pub struct Report {
    #[source_code]
    pub src: NamedSource<String>,

    #[related]
    pub errors: Vec<SingleReport>,
}

/// The report for `diagnostics`, found in `source`.
pub fn convert_errors(source: &str, diagnostics: Vec<Diagnostic>) -> Report {
    let errors = diagnostics
        .into_iter()
        .map(|diagnostic| {
            let labels = diagnostic
                .labeled_spans
                .iter()
                .map(|(span, label)| {
                    LabeledSpan::new(Some(label.clone()), span.start, span.end - span.start)
                })
                .collect();
            let (prefix, severity) = match diagnostic.kind {
                DiagnosticKind::Error => ("Error", miette::Severity::Error),
                DiagnosticKind::Warning => ("Warning", miette::Severity::Warning),
                DiagnosticKind::Advice => ("Advice", miette::Severity::Advice),
                DiagnosticKind::Custom(name) => (name, miette::Severity::Error),
            };
            SingleReport {
                message: format!("{prefix}: {}", diagnostic.message),
                labels,
                severity: Some(severity),
                code: diagnostic.code,
            }
        })
        .collect();
    Report { src: NamedSource::new("input.ram", source.to_owned()), errors }
}
