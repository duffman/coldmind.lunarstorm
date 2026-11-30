//! Splits a unified TSX form into its layout and backend class source.

use std::fmt;

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Class, ClassElement, Declaration, ExportDefaultDeclarationKind, Expression, MethodDefinition,
    MethodDefinitionKind, PropertyKey, Statement,
};
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType};

/// The two inputs produced by splitting a unified form.
#[derive(Debug, PartialEq, Eq)]
pub struct Split<'source> {
    /// The original JSX expression returned by `content()`.
    pub frontend_jsx: &'source str,
    /// The original module with the `content()` method blanked out.
    pub backend_source: String,
}

/// Why a form could not be split.
#[derive(Debug, PartialEq, Eq)]
pub enum SplitError {
    Syntax(String),
    MissingContent,
    MultipleContent,
    InvalidContent,
}

impl fmt::Display for SplitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax(message) => write!(f, "TSX syntax error: {message}"),
            Self::MissingContent => f.write_str("expected an instance method named content()"),
            Self::MultipleContent => f.write_str("expected one content() method in the module"),
            Self::InvalidContent => {
                f.write_str("content() must take no arguments and return one JSX element")
            }
        }
    }
}

impl std::error::Error for SplitError {}

/// Reads a single form module and extracts its two source inputs.
/// The backend keeps the original line breaks so later diagnostics can refer to the form source.
pub fn split(source: &str) -> Result<Split<'_>, SplitError> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::tsx()).parse();
    if let Some(diagnostic) = parsed.diagnostics.first() {
        return Err(SplitError::Syntax(diagnostic.message.to_string()));
    }

    let mut methods = parsed
        .program
        .body
        .iter()
        .filter_map(top_level_class)
        .flat_map(|class| class.body.body.iter())
        .filter_map(content_method);
    let method = methods.next().ok_or(SplitError::MissingContent)?;
    if methods.next().is_some() {
        return Err(SplitError::MultipleContent);
    }

    let function = &method.value;
    if function.r#async
        || function.generator
        || !function.params.items.is_empty()
        || function.params.rest.is_some()
    {
        return Err(SplitError::InvalidContent);
    }
    let body = function.body.as_ref().ok_or(SplitError::InvalidContent)?;
    let [Statement::ReturnStatement(returned)] = body.statements.as_slice() else {
        return Err(SplitError::InvalidContent);
    };
    let Some(Expression::JSXElement(element)) = returned
        .argument
        .as_ref()
        .map(Expression::without_parentheses)
    else {
        return Err(SplitError::InvalidContent);
    };

    let jsx = element.span();
    let frontend_jsx = &source[jsx.start as usize..jsx.end as usize];
    let method_range = method.span.start as usize..method.span.end as usize;
    let blanked: String = source[method_range.clone()]
        .bytes()
        .map(|byte| match byte {
            b'\n' => '\n',
            b'\r' => '\r',
            _ => ' ',
        })
        .collect();
    let mut backend_source = source.to_owned();
    backend_source.replace_range(method_range, &blanked);
    Ok(Split {
        frontend_jsx,
        backend_source,
    })
}

fn top_level_class<'node, 'ast>(statement: &'node Statement<'ast>) -> Option<&'node Class<'ast>> {
    match statement {
        Statement::ClassDeclaration(class) => Some(class),
        Statement::ExportDeclaration(export) => match &export.declaration {
            Declaration::ClassDeclaration(class) => Some(class),
            _ => None,
        },
        Statement::ExportDefaultDeclaration(export) => match &export.declaration {
            ExportDefaultDeclarationKind::ClassDeclaration(class) => Some(class),
            _ => None,
        },
        _ => None,
    }
}

fn content_method<'node, 'ast>(
    element: &'node ClassElement<'ast>,
) -> Option<&'node MethodDefinition<'ast>> {
    let ClassElement::MethodDefinition(method) = element else {
        return None;
    };
    let PropertyKey::StaticIdentifier(key) = &method.key else {
        return None;
    };
    (key.name == "content"
        && method.kind == MethodDefinitionKind::Method
        && !method.r#static
        && !method.computed)
        .then_some(method)
}

#[cfg(test)]
mod tests {
    use super::{split, SplitError};

    #[test]
    fn splits_one_form_at_its_content_method() {
        let source = r#"export class Counter extends Form {
  #clicks = 0;
  @action increment() { this.#clicks++; }

  content () {
    return (<button onClick={this.increment}>Räkna</button>);
  }
}"#;
        let parts = split(source).unwrap();
        assert_eq!(
            parts.frontend_jsx,
            "<button onClick={this.increment}>Räkna</button>"
        );
        assert!(parts
            .backend_source
            .contains("@action increment() { this.#clicks++; }"));
        assert!(!parts.backend_source.contains("<button"));
        assert_eq!(parts.backend_source.len(), source.len());
        assert_eq!(parts.backend_source.lines().count(), source.lines().count());
    }

    #[test]
    fn reports_missing_or_ambiguous_layouts() {
        assert_eq!(split("class Counter {}"), Err(SplitError::MissingContent));
        let two =
            "class A { content() { return <form />; } } class B { content() { return <form />; } }";
        assert_eq!(split(two), Err(SplitError::MultipleContent));
    }

    #[test]
    fn rejects_a_non_jsx_return() {
        let source = "export default class { content() { return layout(); } }";
        assert_eq!(split(source), Err(SplitError::InvalidContent));
    }

    #[test]
    fn reports_tsx_syntax_errors() {
        assert!(matches!(
            split("class Counter { content( {"),
            Err(SplitError::Syntax(_))
        ));
    }
}
