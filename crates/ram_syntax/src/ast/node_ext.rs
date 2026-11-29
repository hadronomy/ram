//! Methods on typed nodes that the grammar cannot generate.

use super::{
    AstNode, AstToken, Comment, Literal, Name, NameRef, Number, Operand, SourceFile, Statement,
    Value, support,
};

impl<'a> SourceFile<'a> {
    /// The statements, skipping declarations and lines the parser could not
    /// read.
    pub fn statements(self) -> impl Iterator<Item = Statement<'a>> + use<'a> {
        support::children(self.syntax())
    }
}

impl<'a> Name<'a> {
    pub fn text(self) -> &'a str {
        self.ident().map_or("", AstToken::text)
    }
}

impl<'a> NameRef<'a> {
    pub fn text(self) -> &'a str {
        self.ident().map_or("", AstToken::text)
    }
}

impl<'a> Operand<'a> {
    /// The value after the addressing mark: `5` in `=5`, `*5` and `5`.
    pub fn value(self) -> Option<Value<'a>> {
        match self {
            Self::Immediate(it) => it.value(),
            Self::Direct(it) => it.value(),
            Self::Indirect(it) => it.value(),
        }
    }
}

impl Literal<'_> {
    /// `None` when the number does not fit in an `i64`. Validation reports
    /// that case as a syntax error.
    pub fn value(self) -> Option<i64> {
        self.number().and_then(Number::value)
    }
}

impl Number<'_> {
    /// `None` when the number does not fit in an `i64`.
    pub fn value(self) -> Option<i64> {
        self.text().parse().ok()
    }
}

impl<'a> Comment<'a> {
    /// Whether this is a `#*` comment, which documents the item below it.
    pub fn is_doc(self) -> bool {
        self.text().starts_with("#*")
    }

    /// The text after `#` or `#*`.
    pub fn content(self) -> &'a str {
        let text = self.text();
        text.strip_prefix("#*").or_else(|| text.strip_prefix('#')).unwrap_or(text)
    }
}
