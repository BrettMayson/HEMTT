use std::{ops::Range, sync::Arc};

use arma3_wiki::model::Value;
use float_ord::FloatOrd;
use hemtt_common::config::{LintConfig, ProjectConfig};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{BinaryCommand, Expression, analyze::LintData, parser::database::Database};

crate::analyze::lint!(LintS07SelectParseNumber);

impl Lint<LintData> for LintS07SelectParseNumber {
    fn ident(&self) -> &'static str {
        "select_parse_number"
    }

    fn sort(&self) -> u32 {
        70
    }

    fn description(&self) -> &'static str {
        "Checks for `select` commands that can be replaced with `parseNumber`"
    }

    fn documentation(&self) -> &'static str {
        "### Example

**Incorrect**
```sqf
private _isWater = [0, 1] select (surfaceIsWater getPos player);
```
**Correct**
```sqf
private _isWater = parseNumber (surfaceIsWater getPos player);
```
**Incorrect**
```sqf
private _isLand = [1, 0] select (surfaceIsWater getPos player);
```
**Correct**
```sqf
private _isLand = parseNumber !(surfaceIsWater getPos player);
```

### Explanation

Using `select` on an array with 0 and 1 can be replaced with `parseNumber` for better performance."
    }

    fn default_config(&self) -> LintConfig {
        LintConfig::warning()
    }

    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(Runner)]
    }
}

struct Runner;
impl LintRunner<LintData> for Runner {
    type Target = Expression;

    fn run(
        &self,
        _project: Option<&ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &hemtt_common::config::RuntimeArguments,
        target: &Self::Target,
        data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let Expression::BinaryCommand(BinaryCommand::Named(name), expression, condition, _) =
            target
        else {
            return Vec::new();
        };
        if !name.eq_ignore_ascii_case("select") {
            return Vec::new();
        }
        let Expression::Array(args, _) = &**expression else {
            return Vec::new();
        };
        if args.len() != 2 {
            return Vec::new();
        }
        let &Expression::Number(FloatOrd(mut lhs), _) = &args[0] else {
            return Vec::new();
        };
        let &Expression::Number(FloatOrd(mut rhs), _) = &args[1] else {
            return Vec::new();
        };
        if !(match &**condition {
            Expression::Code(_)
            | Expression::Number(_, _)
            | Expression::Array(_, _)
            | Expression::ConsumableArray(_, _)
            | Expression::Variable(_, _) => false,
            Expression::String(_, _, _) | Expression::Boolean(_, _) => true,
            Expression::NularCommand(cmd, _) => safe_command(cmd.as_str(), &data.database),
            Expression::UnaryCommand(cmd, _, _) => safe_command(cmd.as_str(), &data.database),
            Expression::BinaryCommand(cmd, _, _, _) => safe_command(cmd.as_str(), &data.database),
        }) {
            return Vec::new();
        }
        let mut negate = false;
        if rhs.abs() < f32::EPSILON {
            negate = true;
            std::mem::swap(&mut lhs, &mut rhs);
        }
        if lhs.abs() > f32::EPSILON || (rhs - 1.0).abs() > f32::EPSILON {
            return Vec::new();
        }
        let original = crate::analyze::recover_original_source(processed, condition.span().start);
        vec![Arc::new(CodeS07SelectParseNumber::new(
            expression.full_span().start..condition.full_span().end,
            (**condition).clone(),
            processed,
            negate,
            config.severity(),
            original,
        ))]
    }
}

fn safe_command(command: &str, database: &Database) -> bool {
    if let "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||" = command {
        return true;
    }
    let Some(cmd) = database.wiki().commands().get(command) else {
        return false;
    };
    cmd.syntax().iter().all(|s| match s.ret().typ() {
        Value::Boolean | Value::String | Value::StringEnum(_) => true,
        Value::OneOf(rets) => rets
            .iter()
            .all(|r| matches!(r.typ, Value::String | Value::StringEnum(_) | Value::Boolean)),
        _ => false,
    })
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeS07SelectParseNumber {
    span: Range<usize>,
    expr: Expression,
    negate: bool,
    original_source: Option<String>,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeS07SelectParseNumber {
    fn ident(&self) -> &'static str {
        "L-S07"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/sqf.html#select_parse_number")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        String::from("using `select` where `parseNumber` is more appropriate")
    }

    fn label_message(&self) -> String {
        String::from("use `parseNumber`")
    }

    fn suggestion(&self) -> Option<String> {
        let expr_str = self.original_source.as_ref().map_or_else(
            || {
                if matches!(
                    self.expr,
                    Expression::UnaryCommand(_, _, _) | Expression::BinaryCommand(_, _, _, _)
                ) || self.negate
                {
                    let mut display_negate = true;
                    let expr = if self.negate {
                        if let Expression::BinaryCommand(BinaryCommand::NotEq, a, b, c) = &self.expr
                        {
                            display_negate = false;
                            Expression::BinaryCommand(
                                BinaryCommand::Eq,
                                a.clone(),
                                b.clone(),
                                c.clone(),
                            )
                            .source(false)
                        } else if let Expression::BinaryCommand(BinaryCommand::Eq, a, b, c) =
                            &self.expr
                        {
                            display_negate = false;
                            Expression::BinaryCommand(
                                BinaryCommand::NotEq,
                                a.clone(),
                                b.clone(),
                                c.clone(),
                            )
                            .source(false)
                        } else {
                            self.expr.source(false)
                        }
                    } else {
                        self.expr.source(false)
                    };
                    format!(
                        "{}({})",
                        if self.negate && display_negate {
                            "!"
                        } else {
                            ""
                        },
                        expr
                    )
                } else {
                    self.expr.source(false)
                }
            },
            |original| {
                if matches!(
                    self.expr,
                    Expression::UnaryCommand(_, _, _) | Expression::BinaryCommand(_, _, _, _)
                ) || self.negate
                {
                    format!("{}({})", if self.negate { "!" } else { "" }, original)
                } else {
                    original.clone()
                }
            },
        );
        Some(format!("parseNumber {expr_str}"))
    }

    fn note(&self) -> Option<String> {
        if let Expression::BinaryCommand(BinaryCommand::NotEq, _, _, _) = &self.expr {
            if self.negate {
                return Some("!= is now ==".to_string());
            }
        } else if let Expression::BinaryCommand(BinaryCommand::Eq, _, _, _) = &self.expr {
            if self.negate {
                return Some("== is now !=".to_string());
            }
        } else if self.negate {
            return Some("the condition is now negated with !".to_string());
        }
        None
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeS07SelectParseNumber {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        expr: Expression,
        processed: &Processed,
        negate: bool,
        severity: Severity,
        original_source: Option<String>,
    ) -> Self {
        Self {
            span,
            expr,
            negate,
            original_source,
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }
}

hemtt_workspace::generate_processed!(CodeS07SelectParseNumber);
