use std::fmt::Write;
use std::sync::Arc;

use hemtt_common::config::LintEnabled;
use hemtt_config::analyze::CONFIG_LINTS;
use hemtt_sqf::analyze::{
    LintData, SQF_LINTS,
    lints::s02_event_handlers::{
        LintS02EventIncorrectCommand, LintS02EventInsufficientVersion, LintS02EventParams,
        LintS02EventUnknown,
    },
};
use hemtt_stringtable::analyze::STRINGTABLE_LINTS;
use hemtt_workspace::lint::{Lint, Lints};
use mdbook_preprocessor::book::{BookItem, Chapter};

pub fn run(chapter: &mut Chapter) {
    for item in &mut chapter.sub_items {
        if let BookItem::Chapter(chapter) = item {
            if chapter.name == "Config" {
                config(chapter);
            }
            if chapter.name == "SQF" {
                sqf(chapter);
            }
            if chapter.name == "Stringtables" {
                stringtables(chapter);
            }
        }
    }
}

fn config(chapter: &mut Chapter) {
    let mut output = String::from(
        "# Lints - Config\n\nThe mistakes that HEMTT finds in Arma 3 configs, with examples of incorrect and correct code. They are checked by `hemtt check`, every build, and the [VS Code extension](../vscode.md).\n\n",
    );
    let mut lint_text: Vec<(u32, String)> = Vec::new();
    for lint in CONFIG_LINTS.iter().filter(|l| l.display()) {
        lint_text.push((lint.sort(), get_text(&**lint, "L-C")));
    }
    lint_text.sort_by_key(|a| a.0);
    for (_, text) in lint_text {
        output.push_str(&text);
    }
    chapter.content = output;
}

fn sqf(chapter: &mut Chapter) {
    let mut output = String::from(
        "# Lints - SQF\n\nThe mistakes that HEMTT finds in Arma 3 SQF scripts, with examples of incorrect and correct code. They are checked by `hemtt check`, every build, and the [VS Code extension](../vscode.md).\n\n",
    );
    let mut lint_text: Vec<(u32, String)> = Vec::new();
    let lints = SQF_LINTS
        .iter()
        .filter(|l| l.display())
        .map(|l| (**l).clone())
        .chain({
            let lints: Lints<LintData> = vec![
                Arc::new(Box::new(LintS02EventUnknown)),
                Arc::new(Box::new(LintS02EventIncorrectCommand)),
                Arc::new(Box::new(LintS02EventInsufficientVersion)),
                Arc::new(Box::new(LintS02EventParams)),
            ];
            lints.into_iter()
        })
        .collect::<Vec<_>>();
    for lint in lints {
        lint_text.push((lint.sort(), get_text(&lint, "L-S")));
    }
    lint_text.sort_by_key(|a| a.0);
    for (_, text) in lint_text {
        output.push_str(&text);
    }
    chapter.content = output;
}

fn stringtables(chapter: &mut Chapter) {
    let mut output = String::from(
        "# Lints - Stringtables\n\nThe mistakes that HEMTT finds in Arma 3 stringtables, with examples of incorrect and correct code. They are checked by `hemtt check`, every build, and the [VS Code extension](../vscode.md).\n\n",
    );
    let mut lint_text: Vec<(u32, String)> = Vec::new();
    for lint in STRINGTABLE_LINTS.iter().filter(|l| l.display()) {
        lint_text.push((lint.sort(), get_text(&**lint, "L-L")));
    }
    lint_text.sort_by_key(|a| a.0);
    for (_, text) in lint_text {
        output.push_str(&text);
    }
    chapter.content = output;
}

fn get_text<D>(lint: &Arc<Box<dyn Lint<D>>>, prefix: &str) -> String {
    let mut text = String::new();
    let _ = write!(text, "\n***\n## {}\n", lint.ident());
    let _ = writeln!(text, "Code: **{prefix}{}**  ", lint.doc_ident());
    let _ = writeln!(
        text,
        "Default Severity: **{:?}** {}  ",
        lint.default_config().severity(),
        match lint.default_config().enabled() {
            LintEnabled::Enabled => "",
            LintEnabled::Disabled => "(Disabled)",
            LintEnabled::Pedantic => "(Pedantic)",
        }
    );
    let _ = writeln!(text, "Minimum Severity: {:?}  ", lint.minimum_severity());
    let _ = write!(text, "\n{}\n", lint.description());
    let _ = write!(text, "\n{}\n", lint.documentation());
    text
}
