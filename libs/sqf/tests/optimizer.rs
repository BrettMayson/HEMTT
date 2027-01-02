#![allow(clippy::unwrap_used)]

pub use float_ord::FloatOrd as Scalar;
use hemtt_preprocessor::Processor;
use hemtt_sqf::{Expression, Statement, Statements, parser::database::Database};
use hemtt_workspace::{LayerType, WorkspacePath, reporting::Processed};

macro_rules! optimize {
    ($dir:ident) => {
        paste::paste! {
            #[test]
            fn [<simple_ $dir>]() {
                insta::assert_debug_snapshot!(optimize(stringify!($dir)));
            }
        }
    };
}

optimize!(consume_array);
optimize!(static_math);
optimize!(scalar);
optimize!(select);
optimize!(string_case);
optimize!(chain);
optimize!(to_string);
optimize!(array_all_positives);
optimize!(array_all_negatives);
optimize!(if_not_else);
optimize!(statement_end_var);

#[test]
fn short_circuit_nesting() {
    let (_, _, statements) = process("short_circuit");
    let before = render_statements(&statements);
    let after = render_statements(&statements.optimize());
    let mut out = String::new();
    for (before, after) in before.iter().zip(&after) {
        out.push_str(before);
        out.push_str(if before == after {
            "\n  unchanged\n"
        } else {
            "\n  => "
        });
        if before != after {
            out.push_str(after);
            out.push('\n');
        }
    }
    insta::assert_snapshot!(out);
}

/// A marker in front of the first statement of each line, with the line as its id here
#[test]
fn coverage_markers() {
    let (_, processed, statements) = process("coverage");
    let marked = statements.optimize().with_markers(&mut |offset| {
        processed
            .mapping(offset)
            .map(|mapping| mapping.original().start().line())
    });
    marked.compile(&processed).unwrap();
    insta::assert_snapshot!(render_statements(&marked).join("\n"));
}

/// The nested blocks keep their original source for the game's error messages, so render the
/// expressions themselves
fn render_statements(statements: &Statements) -> Vec<String> {
    statements
        .content()
        .iter()
        .map(|statement| match statement {
            Statement::AssignGlobal(name, expr, _) => format!("{name} = {}", render(expr)),
            Statement::AssignLocal(name, expr, _) => format!("private {name} = {}", render(expr)),
            Statement::Expression(expr, _) => render(expr),
        })
        .collect()
}

fn render(expr: &Expression) -> String {
    match expr {
        Expression::Code(code) => format!("{{{}}}", render_statements(code).join("; ")),
        Expression::Array(items, _) | Expression::ConsumableArray(items, _) => {
            format!(
                "[{}]",
                items.iter().map(render).collect::<Vec<_>>().join(", ")
            )
        }
        Expression::UnaryCommand(command, right, _) => {
            format!("({} {})", command.as_str(), render(right))
        }
        Expression::BinaryCommand(command, left, right, _) => {
            format!("({} {} {})", render(left), command.as_str(), render(right))
        }
        _ => expr.source(false),
    }
}

const ROOT: &str = "tests/optimizer/";
/// Optimize a given SQF file and return the optimized statements.
fn optimize(file: &str) -> Statements {
    process(file).2.optimize()
}
fn process(file: &str) -> (WorkspacePath, Processed, Statements) {
    let folder = std::path::PathBuf::from(ROOT);
    let workspace = hemtt_workspace::Workspace::builder()
        .physical(&folder, LayerType::Source)
        .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
        .unwrap();
    let source = workspace.join(format!("{file}.sqf")).unwrap();
    let processed = Processor::run(
        &source,
        &hemtt_common::config::PreprocessorOptions::default(),
    )
    .unwrap();
    let mut sqf = hemtt_sqf::parser::run(&Database::a3(false), &processed).unwrap();
    sqf.testing_clear_issues();
    (source, processed, sqf)
}

#[test]
#[ignore = "helper to do literal A/B sqfc testing"]
/// # Panics
pub fn dev_testing() {
    let (source, processed, statements) = process("dev");
    let file_a = source.with_extension("a.sqfc").unwrap();
    let mut out = file_a.create_file().unwrap();
    statements.compile_to_writer(&processed, &mut out).unwrap();
    let statements = statements.optimize();
    let file_b = source.with_extension("b.sqfc").unwrap();
    let mut out = file_b.create_file().unwrap();
    statements.compile_to_writer(&processed, &mut out).unwrap();
}
