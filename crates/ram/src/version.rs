use core::fmt;
use std::sync::LazyLock;

use owo_colors::{OwoColorize, Style};
use serde::Serialize;
use shadow_rs::formatcp;
use taplo::formatter::Options;
use taplo::rowan::{NodeOrToken, WalkEvent};

use crate::build;

/// Global VERSION instance that can be accessed from anywhere
pub static VERSION: LazyLock<Version<'static>> = LazyLock::new(Version::default);

#[derive(Debug, Clone, Serialize)]
pub struct Version<'a> {
    #[serde(rename = "version")]
    package: &'a str,
    branch: &'a str,
    commit_hash: &'a str,
    build_time: &'a str,
    build_env: &'a str,
    build_channel: &'a str,
    #[serde(skip)]
    styles: Styles,
    #[serde(skip)]
    colorize: bool,
}

impl Version<'_> {
    /// Creates a new Version instance, with colors on
    pub fn new() -> Self {
        #[allow(clippy::const_is_empty)]
        let package = if build::TAG.is_empty() {
            formatcp!("{}-dev", build::PKG_VERSION)
        } else {
            build::PKG_VERSION
        };

        #[allow(clippy::const_is_empty)]
        let commit_hash = if build::GIT_CLEAN {
            build::SHORT_COMMIT
        } else {
            formatcp!("{}+", build::SHORT_COMMIT)
        };

        Self {
            package,
            branch: build::BRANCH,
            commit_hash,
            build_time: build::BUILD_TIME,
            build_env: build::RUST_VERSION,
            build_channel: build::RUST_CHANNEL,
            styles: Styles::default(),
            colorize: true,
        }
    }

    /// Returns the package version string
    pub fn pkg_version(&self) -> &str {
        self.package
    }

    /// Returns the git branch
    pub fn branch(&self) -> &str {
        self.branch
    }

    /// Returns the commit hash
    pub fn commit_hash(&self) -> &str {
        self.commit_hash
    }

    /// Returns the build time
    pub fn build_time(&self) -> &str {
        self.build_time
    }

    /// Returns the build environment (Rust version)
    pub fn build_env(&self) -> &str {
        self.build_env
    }

    /// Returns the Rust channel
    pub fn build_channel(&self) -> &str {
        self.build_channel
    }

    #[must_use]
    pub fn with_colorization(&self, should_colorize: bool) -> Self {
        Self { colorize: should_colorize, ..self.clone() }
    }
}

impl Default for Version<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for Version<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let toml = toml::to_string(&self).map_err(|_| fmt::Error)?;

        if !self.colorize {
            return write!(f, "{toml}");
        }

        let formatted =
            taplo::formatter::format(&toml, Options { align_entries: true, ..Default::default() });
        let syntax = taplo::parser::parse(&formatted);
        if !syntax.errors.is_empty() {
            return Err(fmt::Error);
        }

        let mut output = String::with_capacity(formatted.len());

        let tokens = syntax.into_syntax().preorder_with_tokens().filter_map(|event| match event {
            WalkEvent::Enter(NodeOrToken::Token(token)) => Some(token),
            _ => None,
        });

        for token in tokens {
            let text = token.text();
            match token.kind() {
                taplo::syntax::SyntaxKind::STRING
                | taplo::syntax::SyntaxKind::INTEGER
                | taplo::syntax::SyntaxKind::FLOAT => {
                    output.push_str(&text.style(self.styles.value_style).to_string());
                }
                taplo::syntax::SyntaxKind::IDENT | taplo::syntax::SyntaxKind::PERIOD => {
                    output.push_str(&text.style(self.styles.name_style).to_string());
                }
                _ => output.push_str(text),
            }
        }

        write!(f, "{output}")
    }
}

#[derive(Debug, Clone, Copy)]
struct Styles {
    name_style: Style,
    value_style: Style,
}

impl Default for Styles {
    fn default() -> Self {
        Self { name_style: Style::new().blue(), value_style: Style::new().yellow() }
    }
}
