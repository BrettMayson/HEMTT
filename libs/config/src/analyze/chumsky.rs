use hemtt_workspace::reporting::{Code, Diagnostic, Processed};

use crate::parse::Error;

#[allow(clippy::module_name_repetitions)]
#[derive(Debug, Clone)]
/// A chumsky error
pub struct ChumskyCode {
    message: String,
    diagnostic: Option<Diagnostic>,
}

impl Code for ChumskyCode {
    fn ident(&self) -> &'static str {
        "CCHU"
    }

    fn message(&self) -> String {
        self.message.clone()
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl ChumskyCode {
    #[must_use]
    pub fn new(err: &Error, processed: &Processed) -> Self {
        let mut code = Self {
            message: err.reason().to_string(),
            diagnostic: None,
        };
        code.diagnostic = Diagnostic::from_code_processed(&code, err.span().clone(), processed)
            .map(|diagnostic| {
                diagnostic.with_note(format!(
                    "The processed output of the line with the error was:\n{} ",
                    processed.lines_of(err.span()).trim_start()
                ))
            });
        code
    }
}
