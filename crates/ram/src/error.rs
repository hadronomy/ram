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

/// Every diagnostic of one file, drawn against its text, under the file's
/// name. It is as severe as the worst of them, so a file with only advice
/// does not show an error mark.
#[derive(Error, Debug, Clone, Eq, PartialEq)]
#[error("{}", src.name())]
pub struct Report {
    pub src: NamedSource<String>,
    pub errors: Vec<SingleReport>,
}

impl miette::Diagnostic for Report {
    fn source_code(&self) -> Option<&dyn miette::SourceCode> {
        Some(&self.src)
    }

    fn related<'a>(&'a self) -> Option<Box<dyn Iterator<Item = &'a dyn miette::Diagnostic> + 'a>> {
        Some(Box::new(self.errors.iter().map(|it| it as &dyn miette::Diagnostic)))
    }

    fn severity(&self) -> Option<miette::Severity> {
        self.errors.iter().filter_map(|it| it.severity).max()
    }
}

/// The report for `diagnostics`, found in `source`, the text of the file
/// `name`.
pub fn convert_errors(name: &str, source: &str, diagnostics: Vec<Diagnostic>) -> Report {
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
    Report { src: NamedSource::new(name, source.to_owned()), errors }
}
