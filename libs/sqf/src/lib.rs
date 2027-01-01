pub mod check;
#[cfg(feature = "compiler")]
pub mod compiler;
pub mod parser;

pub mod analyze;
mod error;

use std::{ops::Range, sync::Arc};

pub use self::error::Error;

use analyze::inspector::{Issue, project_functions::FunctionCall};
use arma3_wiki::model::Version;
#[doc(no_inline)]
pub use float_ord::FloatOrd as Scalar;
use hemtt_workspace::{WorkspacePath, reporting::Processed};
use parser::{code_strings::CodeString, database::Database};

#[must_use]
/// Is this a `.sqf` file that can be compiled and linted on its own?
///
/// `.inc.sqf` files rely on the macros of whatever `#include`s them, so they
/// are never their own compilation unit.
pub fn is_compilation_unit(path: &WorkspacePath) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("sqf"))
        && !path.filename().to_ascii_lowercase().ends_with(".inc.sqf")
}

#[must_use]
/// Does this preprocessed source look like a CBA settings file?
///
/// They use `force` as a statement prefix, which is not valid SQF, so they
/// never parse and are skipped rather than reported. Takes the preprocessed
/// output because `force` lines are commonly produced by macros.
pub fn is_cba_settings(processed: &str) -> bool {
    processed.starts_with("force ") || processed.contains("\nforce ")
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Statements {
    content: Vec<Statement>,
    /// The source code string of this section of code.
    /// This isn't required to actually be anything significant, but will be displayed in-game if a script error occurs.
    source: Arc<str>,
    span: Range<usize>,
    issues: Vec<Issue>,
    /// Calls to check once every function of the project is known
    calls: Vec<FunctionCall>,
    /// The code in strings, only for the statements of a whole file
    code_strings: Vec<CodeString>,
}

impl Statements {
    #[must_use]
    pub fn content(&self) -> &[Statement] {
        &self.content
    }

    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    #[must_use]
    pub const fn span(&self) -> &Range<usize> {
        &self.span
    }

    #[must_use]
    /// Everything between the brackets of a code block
    ///
    /// The span is only from the first statement to the last. An `#ifdef` before or after them that
    /// is left out is not in it, there are no tokens that it could be a part of.
    pub fn block_span(&self, processed: &Processed) -> Range<usize> {
        let blank = |c: char| c.is_whitespace() || c == ';';
        let output = processed.as_str();
        let bytes = processed.char_index().to_bytes(self.span.clone());
        // the span of nothing is the closing bracket
        let end = if self.content.is_empty() {
            bytes.start
        } else {
            bytes.end
        };
        let (Some(before), Some(after)) = (output.get(..bytes.start), output.get(end..)) else {
            return self.span.clone();
        };
        let start = before.trim_end_matches(blank).len();
        let end = output.len() - after.trim_start_matches(blank).len();
        processed.char_index().to_chars(start..end)
    }

    #[must_use]
    pub const fn issues(&self) -> &Vec<Issue> {
        &self.issues
    }

    #[must_use]
    pub(crate) const fn calls(&self) -> &Vec<FunctionCall> {
        &self.calls
    }

    #[must_use]
    /// Strings that are run as code by the command they are passed to
    ///
    /// Only the statements of a whole file have them
    pub const fn code_strings(&self) -> &Vec<CodeString> {
        &self.code_strings
    }

    #[must_use]
    pub fn walk_statements(&self) -> Vec<&Statement> {
        let mut root = vec![];
        for statement in &self.content {
            root.extend(statement.walk_statements());
        }
        root
    }

    #[must_use]
    pub fn walk_expressions(&self) -> Vec<&Expression> {
        let mut root = vec![];
        for statement in &self.content {
            root.extend(statement.walk_expressions());
        }
        root
    }

    #[must_use]
    /// Gets the highest version required by any command in this code chunk.
    pub fn required_version(&self, database: &Database) -> (String, Version, Range<usize>) {
        // TODO can probably replace String with Rc<str>
        fn extract_expression(
            expression: &Expression,
            database: &Database,
        ) -> Option<(String, Version, Range<usize>)> {
            match expression {
                Expression::NularCommand(command, span) => Some((
                    command.as_str().to_string(),
                    *database.command_version(command.as_str())?,
                    span.clone(),
                )),
                Expression::UnaryCommand(command, children, span) => {
                    let command_version = database.command_version(command.as_str())?;
                    let left = extract_expression(children, database)?;
                    let left_version = database.command_version(&left.0)?;
                    if command_version > left_version {
                        Some((command.as_str().to_string(), *command_version, span.clone()))
                    } else {
                        Some((left.0, left.1, left.2))
                    }
                }
                Expression::BinaryCommand(command, left, right, span) => {
                    let command_version = database.command_version(command.as_str())?;
                    let left = extract_expression(left, database)?;
                    let left_version = database.command_version(&left.0)?;
                    let right = extract_expression(right, database)?;
                    let right_version = database.command_version(&right.0)?;
                    if command_version > left_version && command_version > right_version {
                        Some((command.as_str().to_string(), *command_version, span.clone()))
                    } else if left_version > right_version {
                        Some((left.0, left.1, left.2))
                    } else {
                        Some((right.0, right.1, right.2))
                    }
                }
                Expression::Code(statements) => {
                    let (command, version, span) = statements.required_version(database);
                    Some((command.as_str().to_string(), version, span))
                }
                _ => None,
            }
        }
        let mut version = Version::new(0, 0);
        let mut span = 0..0;
        let mut command = String::new();
        for statement in &self.content {
            if let Some((used_command, command_version, command_span)) = match statement {
                Statement::AssignGlobal(_, expression, _)
                | Statement::AssignLocal(_, expression, _)
                | Statement::Expression(expression, _) => extract_expression(expression, database),
            } && command_version > version
            {
                command.clone_from(&used_command);
                version = command_version;
                span = command_span;
            }
        }
        (command, version, span)
    }

    pub fn testing_clear_issues(&mut self) {
        self.issues.clear();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Statement {
    AssignGlobal(String, Expression, Range<usize>),
    AssignLocal(String, Expression, Range<usize>),
    Expression(Expression, Range<usize>),
}

impl Statement {
    #[must_use]
    pub fn walk_statements(&self) -> Vec<&Self> {
        match self {
            Self::AssignGlobal(_, expression, _)
            | Self::AssignLocal(_, expression, _)
            | Self::Expression(expression, _) => vec![self]
                .into_iter()
                .chain(expression.walk_statements())
                .collect(),
        }
    }

    #[must_use]
    pub fn walk_expressions(&self) -> Vec<&Expression> {
        match self {
            Self::AssignGlobal(_, expression, _)
            | Self::AssignLocal(_, expression, _)
            | Self::Expression(expression, _) => expression.walk_expressions(),
        }
    }

    #[must_use]
    pub const fn span(&self) -> &Range<usize> {
        match self {
            Self::AssignGlobal(_, _, span)
            | Self::AssignLocal(_, _, span)
            | Self::Expression(_, span) => span,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StringWrapper {
    SingleQuote,
    DoubleQuote,
}

impl StringWrapper {
    #[must_use]
    pub const fn as_str(&self) -> &str {
        match self {
            Self::SingleQuote => "'",
            Self::DoubleQuote => "\"",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Expression {
    Code(Statements),
    String(Arc<str>, Range<usize>, StringWrapper),
    Number(Scalar<f32>, Range<usize>),
    Boolean(bool, Range<usize>),
    Array(Vec<Self>, Range<usize>),
    ConsumableArray(Vec<Self>, Range<usize>),
    NularCommand(NularCommand, Range<usize>),
    UnaryCommand(UnaryCommand, Box<Self>, Range<usize>),
    BinaryCommand(BinaryCommand, Box<Self>, Box<Self>, Range<usize>),
    Variable(String, Range<usize>),
}

impl Expression {
    #[must_use]
    pub fn source(&self, enclose: bool) -> String {
        match self {
            Self::Code(code) => {
                let mut out = String::new();
                out.push('{');
                out.push_str(code.source());
                out.push('}');
                out
            }
            Self::String(string, _, wrapper) => {
                let quote = wrapper.as_str();
                format!("{quote}{}{quote}", string.replace(quote, &quote.repeat(2)))
            }
            Self::Number(number, _) => number.0.to_string(),
            Self::Boolean(boolean, _) => boolean.to_string(),
            Self::ConsumableArray(array, _) | Self::Array(array, _) => {
                let mut out = String::new();
                out.push('[');
                for (i, element) in array.iter().enumerate() {
                    if i != 0 {
                        out.push(',');
                    }
                    out.push_str(element.source(false).as_str());
                }
                out.push(']');
                out
            }
            Self::NularCommand(command, _) => command.as_str().to_string(),
            Self::UnaryCommand(command, child, _) => {
                format!("{} {}", command.as_str(), child.source(true))
            }
            Self::BinaryCommand(command, left, right, _) => {
                format!(
                    "{}{} {} {}{}",
                    if enclose { "(" } else { "" },
                    left.source(true),
                    command.as_str(),
                    right.source(true),
                    if enclose { ")" } else { "" },
                )
            }
            Self::Variable(variable, _) => variable.clone(),
        }
    }

    #[must_use]
    pub fn walk_statements(&self) -> Vec<&Statement> {
        let mut root = vec![];
        match self {
            Self::Code(code) => {
                for statement in code.content() {
                    root.extend(statement.walk_statements());
                }
            }
            Self::UnaryCommand(_, child, _) => {
                root.extend(child.walk_statements());
            }
            Self::BinaryCommand(_, left, right, _) => {
                root.extend(left.walk_statements());
                root.extend(right.walk_statements());
            }
            Self::Array(array, _) => {
                for element in array {
                    root.extend(element.walk_statements());
                }
            }
            _ => {}
        }
        root
    }

    #[must_use]
    pub fn walk_expressions(&self) -> Vec<&Self> {
        let mut root = vec![self];
        match self {
            Self::Code(code) => {
                root.extend(code.walk_expressions());
            }
            Self::UnaryCommand(_, child, _) => {
                root.extend(child.walk_expressions());
            }
            Self::BinaryCommand(_, left, right, _) => {
                root.extend(left.walk_expressions());
                root.extend(right.walk_expressions());
            }
            Self::Array(array, _) => {
                for element in array {
                    root.extend(element.walk_expressions());
                }
            }
            _ => {}
        }
        root
    }

    #[must_use]
    pub fn span(&self) -> Range<usize> {
        match self {
            Self::Code(code) => code.span().clone(),
            #[allow(clippy::range_plus_one)]
            Self::ConsumableArray(items, span) | Self::Array(items, span) => {
                if items.is_empty() {
                    span.start - 1..span.end
                } else {
                    span.start - 1..span.end + 1
                }
            }
            Self::String(_, span, _)
            | Self::Number(_, span)
            | Self::Boolean(_, span)
            | Self::NularCommand(_, span)
            | Self::UnaryCommand(_, _, span)
            | Self::BinaryCommand(_, _, _, span)
            | Self::Variable(_, span) => span.clone(),
        }
    }

    #[must_use]
    pub fn full_span(&self) -> Range<usize> {
        match self {
            Self::Code(code) => code.span().clone(),
            Self::ConsumableArray(_, _) | Self::Array(_, _) => self.span(),
            Self::String(_, span, _)
            | Self::Number(_, span)
            | Self::Boolean(_, span)
            | Self::NularCommand(_, span)
            | Self::Variable(_, span) => span.clone(),
            Self::UnaryCommand(_, child, span) => span.start..child.full_span().end,
            Self::BinaryCommand(_, left, right, _) => left.full_span().start..right.full_span().end,
        }
    }

    #[must_use]
    pub fn command_name(&self) -> Option<&str> {
        match self {
            Self::NularCommand(command, _) => Some(command.as_str()),
            Self::UnaryCommand(command, _, _) => Some(command.as_str()),
            Self::BinaryCommand(command, _, _, _) => Some(command.as_str()),
            _ => None,
        }
    }

    #[must_use]
    pub const fn is_code(&self) -> bool {
        matches!(self, Self::Code(_))
    }

    #[must_use]
    pub const fn is_array(&self) -> bool {
        matches!(self, Self::Array(_, _))
    }

    #[must_use]
    pub const fn is_string(&self) -> bool {
        matches!(self, Self::String(_, _, _))
    }

    #[must_use]
    pub const fn is_binary(&self) -> bool {
        matches!(self, Self::BinaryCommand(_, _, _, _))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NularCommand {
    name: String,
}

impl NularCommand {
    #[must_use]
    pub fn is_constant(&self) -> bool {
        crate::parser::database::is_constant_command(&self.name)
    }

    #[must_use]
    pub const fn as_str(&self) -> &str {
        self.name.as_str()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum UnaryCommand {
    /// A named command.
    /// Non-alphanumeric commands (such as `==` or `!`) should not go here.
    Named(String),
    Plus,
    Minus,
    Not,
}

impl UnaryCommand {
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Named(name) => name,
            Self::Plus => "+",
            Self::Minus => "-",
            Self::Not => "!",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BinaryCommand {
    /// A named command.
    /// Non-alphanumeric commands (such as `==` or `!`) or commands with special precedence should not go here.
    Named(String),
    Or,
    And,
    Eq,
    NotEq,
    Greater,
    Less,
    GreaterEq,
    LessEq,
    /// `>>`
    ConfigPath,
    /// `:`
    Associate,
    Else,
    Add,
    Sub,
    Max,
    Min,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `%`
    Rem,
    Mod,
    Atan2,
    /// `^`
    Exp,
    /// `#`
    Select,
}

impl BinaryCommand {
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Named(name) => name,
            Self::Or => "||",
            Self::And => "&&",
            Self::Eq => "==",
            Self::NotEq => "!=",
            Self::ConfigPath => ">>",
            Self::GreaterEq => ">=",
            Self::LessEq => "<=",
            Self::Greater => ">",
            Self::Less => "<",
            Self::Else => "else",
            Self::Add => "+",
            Self::Sub => "-",
            Self::Max => "max",
            Self::Min => "min",
            Self::Mul => "*",
            Self::Div => "/",
            Self::Rem => "%",
            Self::Mod => "mod",
            Self::Atan2 => "atan2",
            Self::Exp => "^",
            Self::Associate => ":",
            Self::Select => "#",
        }
    }
}

#[cfg(test)]
mod tests {
    use hemtt_workspace::{Workspace, WorkspacePath};

    use super::{is_cba_settings, is_compilation_unit};

    /// Build an in-memory workspace holding a single file at `path`.
    fn path(path: &str) -> WorkspacePath {
        let workspace = Workspace::builder()
            .memory()
            .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
            .expect("failed to build workspace");
        let file = workspace.join(path).expect("failed to join path");
        file.create_file().expect("failed to create file");
        file
    }

    #[test]
    fn compilation_unit_sqf() {
        assert!(is_compilation_unit(&path("script.sqf")));
        assert!(is_compilation_unit(&path("fnc_thing.sqf")));
        assert!(is_compilation_unit(&path("script.SQF")));
        assert!(is_compilation_unit(&path("script.Sqf")));
    }

    #[test]
    fn compilation_unit_not_sqf() {
        assert!(!is_compilation_unit(&path("config.cpp")));
        assert!(!is_compilation_unit(&path("script.hpp")));
        assert!(!is_compilation_unit(&path("script")));
        assert!(!is_compilation_unit(&path("script.sqf.bak")));
    }

    /// Regression for #1308: `.inc.sqf` is not its own compilation unit.
    #[test]
    fn regression_1308_include_sqf() {
        assert!(!is_compilation_unit(&path("initSettings.inc.sqf")));
        assert!(!is_compilation_unit(&path("thing.INC.SQF")));
        assert!(!is_compilation_unit(&path("thing.Inc.Sqf")));
    }

    #[test]
    fn compilation_unit_inc_not_at_end() {
        // only `.inc` directly before the extension disqualifies a file
        assert!(is_compilation_unit(&path("thing.inc.settings.sqf")));
        assert!(is_compilation_unit(&path("incsqf.sqf")));
        assert!(is_compilation_unit(&path("my.inc.file.sqf")));
    }

    /// Regression for #1309: CBA settings files are skipped, not reported.
    #[test]
    fn regression_1309_cba_settings_detected() {
        assert!(is_cba_settings("force ace_medical_level = 2;"));
        assert!(is_cba_settings(
            "// a comment\nforce ace_medical_level = 2;"
        ));
        assert!(is_cba_settings(
            "ace_medical_level = 1;\nforce cba_thing = 2;\n"
        ));
    }

    #[test]
    fn cba_settings_not_detected() {
        assert!(!is_cba_settings(""));
        assert!(!is_cba_settings("private _x = 1;"));
        assert!(!is_cba_settings("_unit forceAddUniform \"uniform\";"));
        assert!(!is_cba_settings("private _f = force _x;"));
        assert!(!is_cba_settings("    force ace_thing = 1;"));
    }
}
