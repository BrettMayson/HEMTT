pub mod book;
pub mod build;
pub mod check;
pub mod clean;
pub mod dev;
pub mod docs;
pub mod doctor;
pub mod explain;
pub mod format;
pub mod keys;
pub mod launch;
pub mod license;
pub mod link;
pub mod localization;
pub mod manage;
pub mod new;
pub mod publish;
pub mod release;
pub mod script;
pub mod test;
pub mod utils;
pub mod value;
pub mod wiki;

#[cfg(windows)]
pub mod photoshoot;

use hemtt_common::config::MacroDefinition;

use crate::context::Context;

/// Adds modules that should apply to:
/// - hemtt check
/// - hemtt dev
/// - hemtt build
/// - hemtt release
pub fn global_modules(executor: &mut crate::executor::Executor) {
    executor.add_module(Box::<crate::modules::bom::BOMCheck>::default());
    executor.add_module(Box::<crate::modules::fnl::FineNewLineCheck>::default());
    executor.add_module(Box::<crate::modules::git::Git>::default());
    executor.add_module(Box::<crate::modules::Hooks>::default());
    executor.add_module(Box::<crate::modules::Stringtables>::default());
    executor.add_module(Box::<crate::modules::SQFCompiler>::default());
    executor.add_module(Box::<crate::modules::PboPrefix>::default());
}

/// Check that every addon named with `--just` exists, a typo would otherwise
/// build nothing and still succeed
///
/// # Errors
/// [`Error::Addon`] if an addon is not found
pub fn check_just(ctx: &crate::context::Context, just: &[String]) -> Result<(), crate::Error> {
    for name in just {
        if !ctx
            .addons()
            .iter()
            .any(|a| a.name().eq_ignore_ascii_case(name))
        {
            return Err(crate::Error::Addon(
                hemtt_workspace::addons::Error::AddonNotFound(name.clone()),
            ));
        }
    }
    Ok(())
}

// Not a doc comment, clap would use it as the description of the commands
// Macros for the preprocessor, shared by the commands that check or build the project
#[derive(clap::Args, Clone, Debug, Default)]
pub struct MacroArgs {
    #[arg(long, short = 'D', action = clap::ArgAction::Append, value_name = "NAME[=VALUE]", value_parser = hemtt_preprocessor::command_line::define, verbatim_doc_comment)]
    /// Define a macro
    ///
    /// Configs and SQF are checked and built as if every file starts with a `#define` of the macro.
    /// Can be used multiple times, the last one is used if a macro is defined more than once.
    ///
    /// ```bash
    /// hemtt check -DMY_MACRO -D MACRO_WITH_VALUE=1
    /// hemtt check -D "GREETING=\"Hello there\""
    /// ```
    ///
    /// - `NAME` is only defined, like `#define NAME`. It can be used with `#ifdef`, but it has no value.
    /// - `NAME=VALUE` is replaced with the value, like `#define NAME VALUE`.
    /// - `NAME=` is replaced with nothing.
    ///
    /// Macros with arguments are not supported. The built-in macros can't be defined, except for
    /// `__A3_DEBUG__`, `__A3_DIAG__`, `__A3_EXPERIMENTAL__` and `__A3_PROFILING__`. Use `-D__A3_DEBUG__=1`
    /// for what the game does when it is started with `-debug`.
    ///
    /// There is a warning when a file defines the macro too, and the definition in the file is used from there on.
    /// Use `#ifndef` in the file to only define it when it isn't already.
    ///
    /// > [!NOTE]
    /// > Only what HEMTT preprocesses is changed. When the game loads a file from its source, such as `.sqf` files
    /// > with file patching, or configs with `--no-rap`, it does not know about these macros.
    define_macro: Vec<MacroDefinition>,
    #[arg(long, short = 'U', action = clap::ArgAction::Append, value_name = "NAME", value_parser = hemtt_preprocessor::command_line::undefine, verbatim_doc_comment)]
    /// Undefine a macro
    ///
    /// Removes a macro that was defined with `--define-macro`, in any order, or a built-in one such as `__A3_DEBUG__`.
    /// Can be used multiple times.
    ///
    /// ```bash
    /// hemtt build -U__A3_DEBUG__
    /// ```
    ///
    /// It does not change what the files of the project define.
    undefine_macro: Vec<String>,
}

impl MacroArgs {
    /// Use the macros for everything that is preprocessed with the config of the context
    pub(crate) fn apply(&self, ctx: Context) -> Context {
        if self.define_macro.is_empty() && self.undefine_macro.is_empty() {
            return ctx;
        }
        let preprocessor = ctx
            .config()
            .preprocessor()
            .clone()
            .with_macros(self.define_macro.clone(), self.undefine_macro.clone());
        let config = ctx.config().clone().with_preprocessor(preprocessor);
        ctx.with_config(config)
    }
}

#[derive(clap::Args, Debug)]
pub struct JustArgs {
    #[arg(long, action = clap::ArgAction::Append)]
    /// Only build the given addon
    pub(crate) just: Vec<String>,
}
