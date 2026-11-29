//! The unified form: one module holding a view class whose markers say what
//! crosses between the frontend and the backend.
//!
//! ```tsx
//! export class Main extends Form {
//!   @outlet greeting!: Label;          // a control the backend reads and writes
//!   #count = 0;                        // backend state: never crosses
//!   @action countClick(): void { … }   // a method the UI may call; runs on the backend
//!   content() { return <form name="Main">…</form>; }   // the frontend
//! }
//! ```
//!
//! [`split`] parses the module once and gives the two halves the rest of the
//! build already understands:
//!
//! | half      | made from                    | consumed as                              |
//! |-----------|------------------------------|------------------------------------------|
//! | `view`    | the JSX `content()` returns  | a view resource (`resource::read`)       |
//! | `backend` | the module without `content()`, decorators lowered | a form class (`class::members`, the backend bundle) |
//!
//! Decisions:
//! - The split is decided by syntax alone (the two markers and the `content`
//!   method), never by types, so one parse per module is enough.
//! - `@outlet name!: T;` is lowered to `get name() { return this.find<T>("name"); }`,
//!   the accessor it replaces, so the existing compile-time check of `find`
//!   (the control exists and is a `T`) checks every outlet.
//! - `@action` is only removed: the method stays a public member, which is what a
//!   handler already is. A handler `content()` names must carry the marker; that
//!   is checked by the caller against [`Split::actions`].
//! - Both halves keep every byte offset of a line they keep (removed text becomes
//!   spaces, `this` and `form` have the same length), so a diagnostic points at
//!   the developer's own source. Only the line of a lowered outlet or a rewritten
//!   import changes length.
//! - Static relative imports in the backend half are anchored to the original
//!   form directory.

use std::path::Path;

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Class, ClassElement, Declaration, Decorator, ExportDefaultDeclarationKind, Expression, JSXElement, MethodDefinitionKind,
    PropertyKey, Statement, ThisExpression,
};
use oxc_ast_visit::{walk, Visit};
use oxc_span::{GetSpan, SourceType, Span};

use crate::model::Code;
use crate::resource::{parse, Report};

/// The method whose JSX is the frontend.
pub(crate) const CONTENT: &str = "content";

/// The marker of a member that refers to a control.
pub(crate) const OUTLET: &str = "outlet";

/// The marker of a method the UI may call.
pub(crate) const ACTION: &str = "action";

/// The two halves of a unified module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Split {
    /// The view resource: `export default <form …>…</form>`, handlers as `form.<member>`.
    pub(crate) view: String,
    /// The backend module: the class without `content()`, markers lowered.
    pub(crate) backend: String,
    /// The `@outlet` members, in source order.
    pub(crate) outlets: Vec<String>,
    /// The `@action` methods, in source order.
    pub(crate) actions: Vec<String>,
}

/// Collects the `this` expressions inside the layout, to rewrite as `form`.
struct Receivers(Vec<Span>);

impl<'a> Visit<'a> for Receivers {
    /// Records one `this`.
    ///
    /// # Arguments
    /// * `this` - the expression.
    fn visit_this_expression(&mut self, this: &ThisExpression) {
        self.0.push(this.span);
    }
}

/// # Arguments
/// * `decorators` - the decorators of one class element.
/// * `name` - a marker name.
///
/// # Returns
/// The decorator that is the bare identifier `@name`, if present.
fn marker<'d>(decorators: &'d [Decorator<'_>], name: &str) -> Option<&'d Decorator<'d>> {
    decorators.iter().find(|decorator| matches!(&decorator.expression, Expression::Identifier(identifier) if identifier.name == name))
}

/// # Arguments
/// * `key` - a class element's key.
///
/// # Returns
/// The name when it is a plain identifier (not `#private`, not computed).
fn plain<'k>(key: &'k PropertyKey<'_>) -> Option<&'k str> {
    match key {
        PropertyKey::StaticIdentifier(identifier) => Some(identifier.name.as_str()),
        _ => None,
    }
}

/// # Arguments
/// * `class` - a class.
///
/// # Returns
/// The JSX element its `content()` returns, when the method is exactly
/// `content() { return <element>; }`; `Err` with the method's span otherwise;
/// `None` when the class has no `content` method.
fn layout<'c, 'a>(class: &'c Class<'a>) -> Option<Result<(&'c JSXElement<'a>, Span), Span>> {
    class.body.body.iter().find_map(|element| {
        let ClassElement::MethodDefinition(method) = element else { return None };
        if method.kind != MethodDefinitionKind::Method || method.r#static || plain(&method.key) != Some(CONTENT) {
            return None;
        }
        let returned = method.value.body.as_ref().and_then(|body| match body.statements.as_slice() {
            [Statement::ReturnStatement(statement)] => statement.argument.as_ref(),
            _ => None,
        });
        Some(match returned.map(Expression::without_parentheses) {
            Some(Expression::JSXElement(element)) => Ok((&**element, method.span)),
            _ => Err(method.span),
        })
    })
}

/// # Arguments
/// * `source` - a module's text.
///
/// # Returns
/// Whether the module can be a unified form: it mentions a `content` method.
/// A cheap test, so modules that are not forms are never parsed here.
pub(crate) fn candidate(source: &str) -> bool {
    source.match_indices(CONTENT).any(|(offset, _)| {
        let tail = source[offset + CONTENT.len()..].trim_start();
        tail.starts_with('(') || tail.starts_with("/*") || tail.starts_with("//")
    })
}

/// Overwrites a byte range with spaces, keeping its line breaks.
///
/// # Arguments
/// * `text` - the bytes.
/// * `span` - the range.
fn blank(text: &mut [u8], span: Span) {
    for byte in &mut text[span.start as usize..span.end as usize] {
        if *byte != b'\n' && *byte != b'\r' {
            *byte = b' ';
        }
    }
}

/// Splits a unified module into its view resource and its backend module.
///
/// # Arguments
/// * `source` - the module's text (TSX).
/// * `directory` - the module's directory, absolute; relative imports of the
///   backend half are resolved against it.
/// * `report` - receives syntax errors, and a [`Code::Root`] error when
///   `content()` is not one `return` of one JSX element.
///
/// # Returns
/// The halves, or `None` when the module has no class with a `content` method
/// (it is not a form; nothing is reported) or after reporting.
pub(crate) fn split(source: &str, directory: &Path, report: &mut Report<'_>) -> Option<Split> {
    let allocator = Allocator::default();
    let program = parse(&allocator, source, SourceType::tsx(), report)?;
    let classes = program.body.iter().filter_map(|statement| match statement {
        Statement::ClassDeclaration(class) => Some(&**class),
        Statement::ExportDeclaration(export) => match &export.declaration {
            Declaration::ClassDeclaration(class) => Some(&**class),
            _ => None,
        },
        Statement::ExportDefaultDeclaration(export) => match &export.declaration {
            ExportDefaultDeclarationKind::ClassDeclaration(class) => Some(&**class),
            _ => None,
        },
        _ => None,
    });
    let (class, found) = classes.filter_map(|class| layout(class).map(|found| (class, found))).next()?;
    let (element, method) = match found {
        Ok(found) => found,
        Err(span) => {
            report.error(Code::Root, span, "content() returns the form's layout: one `return` of one <form> element");
            return None;
        }
    };

    // The view half: only the layout survives, in place.
    let mut view = source.as_bytes().to_vec();
    blank(&mut view, Span::new(0, element.span.start));
    blank(&mut view, Span::new(element.span.end, source.len() as u32));
    let mut receivers = Receivers(Vec::new());
    walk::walk_jsx_element(&mut receivers, element);
    for this in receivers.0 {
        view[this.start as usize..this.end as usize].copy_from_slice(b"form");
    }
    // `export default` goes on the first line before the layout that has room for
    // it, so no line of the layout moves.
    const EXPORT: &[u8] = b"export default ";
    let before = &source.as_bytes()[..element.span.start as usize];
    let mut line = 0;
    let slot = loop {
        let end = before[line..].iter().position(|byte| *byte == b'\n').map_or(before.len(), |at| line + at);
        if end - line >= EXPORT.len() || end == before.len() {
            break line;
        }
        line = end + 1;
    };
    if before.len() - slot < EXPORT.len() {
        report.error(Code::Root, method, "content() must not be on the module's first line");
        return None;
    }
    view[slot..slot + EXPORT.len()].copy_from_slice(EXPORT);

    // The backend half: edits as (range, replacement), applied from the end.
    let mut edits: Vec<(Span, String)> = Vec::new();
    let spaces = |span: Span| {
        let mut text = source.as_bytes()[span.start as usize..span.end as usize].to_vec();
        let whole = Span::new(0, text.len() as u32);
        blank(&mut text, whole);
        String::from_utf8(text).expect("spaces and line breaks")
    };
    edits.push((method, spaces(method)));
    let (mut outlets, mut actions) = (Vec::new(), Vec::new());
    for member in &class.body.body {
        match member {
            ClassElement::PropertyDefinition(property) => {
                let (Some(decorator), Some(name)) = (marker(&property.decorators, OUTLET), plain(&property.key)) else { continue };
                let whole = Span::new(decorator.span.start.min(property.span.start), property.span.end);
                let ty = property.type_annotation.as_ref().map(|annotation| annotation.type_annotation.span());
                let ty = ty.map(|span| format!("<{}>", &source[span.start as usize..span.end as usize])).unwrap_or_default();
                // Line breaks inside the declaration are kept after the accessor.
                let breaks = source[whole.start as usize..whole.end as usize].matches('\n').count();
                edits.push((whole, format!("get {name}() {{ return this.find{ty}({name:?}); }}{}", "\n".repeat(breaks))));
                outlets.push(name.to_owned());
            }
            ClassElement::MethodDefinition(method) => {
                let (Some(decorator), Some(name)) = (marker(&method.decorators, ACTION), plain(&method.key)) else { continue };
                edits.push((decorator.span, spaces(decorator.span)));
                actions.push(name.to_owned());
            }
            _ => {}
        }
    }
    for statement in &program.body {
        let literal = match statement {
            Statement::ImportDeclaration(import) => Some(&import.source),
            Statement::ExportFromDeclaration(export) => Some(&export.source),
            Statement::ExportAllDeclaration(export) => Some(&export.source),
            _ => None,
        };
        let Some(literal) = literal else { continue };
        let Some(specifier) = literal.value.as_str() else { continue };
        if specifier.starts_with("./") || specifier.starts_with("../") {
            edits.push((literal.span, format!("{:?}", directory.join(specifier).to_string_lossy())));
        }
    }
    edits.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut backend = source.to_owned();
    for (span, replacement) in edits {
        backend.replace_range(span.start as usize..span.end as usize, &replacement);
    }

    Some(Split { view: String::from_utf8(view).expect("ASCII written over whole characters"), backend, outlets, actions })
}
