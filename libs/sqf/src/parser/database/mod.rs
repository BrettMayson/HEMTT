//! Allows customization of the commands list at runtime in order to facilitate forwards-compatibility.

use std::collections::HashSet;

use arma3_wiki::{
    Wiki,
    model::{Call, EventHandlerNamespace, Function, Version},
};
use hemtt_common::config::InspectorOptions;
use hemtt_workspace::WorkspacePath;
use tracing::{error, trace, warn};

use crate::Error;

/// The list of commands that are valid nular command constants for the compiler.
pub const NULAR_COMMANDS_CONSTANTS: &[&str] = &[
    // NOTE: `netobjnull` is not included because it's broken
    // TODO: find out if there are more commands valid as constants
    "nil",
    "confignull",
    "controlnull",
    "diaryrecordnull",
    "displaynull",
    "grpnull",
    "locationnull",
    "objnull",
    "scriptnull",
    "tasknull",
    "teammembernull",
];

/// Nular commands that are alpha-numeric and have special meaning.
///
/// Adding or removing these from a [`Database`] will do nothing, as they are handled manually by the parser.
pub const NULAR_COMMANDS_SPECIAL: &[&str] = &["true", "false"];

/// Binary commands that are alpha-numeric and have special precedence.
///
/// Adding or removing these from a [`Database`] will do nothing, as they are handled manually by the parser.
pub const BINARY_COMMANDS_SPECIAL: &[&str] = &["or", "and", "else", "max", "min", "mod", "atan2"];

/// Commands (operators) that are non-alpha-numeric or have special precedence.
pub const COMMANDS_OPERATORS: &[&str] = &[
    "!", "||", "&&", "==", "!=", ">>", ">=", "<=", ">", "<", "+", "-", "*", "/", "%", "^", ":", "#",
];

/// Contains a list of most nular, unary, and binary commands.
///
/// Instances of [`Database`] should only contain commands that are alpha-numeric, and commands that do not have special precedence.
/// Non-alpha-numeric commands and commands with special precedence are handled manually by the parser.
pub struct Database {
    nular_commands: HashSet<String>,
    unary_commands: HashSet<String>,
    binary_commands: HashSet<String>,
    wiki: Wiki,
    /// Configuration for the inspector.
    inspector_config: Option<InspectorOptions>,
    /// Lowercase prefix of the project, with a trailing underscore
    project_prefix: Option<String>,
}

impl Database {
    #[must_use]
    /// An empty database with no entries.
    pub fn empty(force_pull: bool) -> Self {
        Self {
            nular_commands: HashSet::new(),
            unary_commands: HashSet::new(),
            binary_commands: HashSet::new(),
            wiki: load_wiki(force_pull),
            inspector_config: None,
            project_prefix: None,
        }
    }

    #[must_use]
    pub fn a3(force_pull: bool) -> Self {
        let mut nular_commands = HashSet::new();
        let mut unary_commands = HashSet::new();
        let mut binary_commands = HashSet::new();

        let wiki = load_wiki(force_pull);

        for command in wiki.commands().raw().values() {
            for syntax in command.syntax() {
                match syntax.call() {
                    Call::Nular => {
                        nular_commands.insert(command.name().to_ascii_lowercase());
                    }
                    Call::Unary(_) => {
                        unary_commands.insert(command.name().to_ascii_lowercase());
                    }
                    Call::Binary(_, _) => {
                        binary_commands.insert(command.name().to_ascii_lowercase());
                    }
                }
            }
        }

        for &command in NULAR_COMMANDS_SPECIAL {
            nular_commands.remove(command);
        }
        for &command in BINARY_COMMANDS_SPECIAL {
            binary_commands.remove(command);
        }

        Self {
            nular_commands,
            unary_commands,
            binary_commands,
            wiki,
            inspector_config: None,
            project_prefix: None,
        }
    }

    /// Creates a new database with the default commands and custom commands from the workspace.
    ///
    /// # Errors
    /// [`Error::CustomCommandError`] if a custom command could not be parsed.
    /// [`Error::CustomCommandIo`] if a custom command could not be read.
    pub fn a3_with_workspace(workspace: &WorkspacePath, force_pull: bool) -> Result<Self, Error> {
        let mut database = Self::a3(force_pull);
        let custom_root = workspace.join("/.hemtt/commands");
        if let Ok(custom_root) = custom_root
            && custom_root.exists().unwrap_or(false)
        {
            let entries = custom_root
                .read_dir()
                .map_err(|e| Error::CustomCommandIo(format!("{custom_root}: {e}")))?;
            for entry in entries {
                if !entry.is_file().unwrap_or(false) {
                    continue;
                }
                let content = entry
                    .read_to_string()
                    .map_err(|e| Error::CustomCommandIo(format!("{entry}: {e}")))?;
                let command = database
                    .wiki
                    .add_custom_command_parse(&content)
                    .map_err(|e| Error::CustomCommandError(format!("{entry}: {e}")))?;
                // ignored by the parser, the command would accept anything
                if content.lines().any(|line| line.trim() == "params:") {
                    warn!(
                        "{entry} describes its arguments with `params`, which is no longer used. Use `left` and `right` instead, see https://hemtt.dev/configuration/custom-commands.html"
                    );
                }
                for syntax in command.syntax() {
                    match syntax.call() {
                        Call::Nular => {
                            database
                                .nular_commands
                                .insert(command.name().to_ascii_lowercase());
                        }
                        Call::Unary(_) => {
                            database
                                .unary_commands
                                .insert(command.name().to_ascii_lowercase());
                        }
                        Call::Binary(_, _) => {
                            database
                                .binary_commands
                                .insert(command.name().to_ascii_lowercase());
                        }
                    }
                }
            }
        }
        if let Some(project) = workspace.workspace().project() {
            database.project_prefix = Some(format!("{}_", project.prefix().to_lowercase()));
            database.inspector_config = Some(project.inspector().clone());
        }
        Ok(database)
    }

    pub fn add_nular_command(&mut self, command: &str) {
        if is_valid_name(command) && !is_in(NULAR_COMMANDS_SPECIAL, command) {
            self.nular_commands.insert(command.to_ascii_lowercase());
        }
    }

    pub fn add_unary_command(&mut self, command: &str) {
        if is_valid_name(command) {
            self.unary_commands.insert(command.to_ascii_lowercase());
        }
    }

    pub fn add_binary_command(&mut self, command: &str) {
        if is_valid_name(command) && !is_in(BINARY_COMMANDS_SPECIAL, command) {
            self.binary_commands.insert(command.to_ascii_lowercase());
        }
    }

    #[must_use]
    pub fn has_nular_command(&self, command: &str) -> bool {
        self.nular_commands.contains(&command.to_ascii_lowercase())
    }

    #[must_use]
    pub fn has_unary_command(&self, command: &str) -> bool {
        self.unary_commands.contains(&command.to_ascii_lowercase())
    }

    #[must_use]
    pub fn has_binary_command(&self, command: &str) -> bool {
        self.binary_commands.contains(&command.to_ascii_lowercase())
    }

    #[must_use]
    /// If a name is a command, including the ones the parser handles itself, like `max` and `and`
    pub fn is_command_name(&self, name: &str) -> bool {
        is_in(BINARY_COMMANDS_SPECIAL, name) || self.has_command(name)
    }

    #[must_use]
    pub fn has_command(&self, command: &str) -> bool {
        let command = command.to_ascii_lowercase();
        self.nular_commands.contains(&command)
            || self.unary_commands.contains(&command)
            || self.binary_commands.contains(&command)
    }

    #[must_use]
    pub const fn nular_commands(&self) -> &HashSet<String> {
        &self.nular_commands
    }

    #[must_use]
    pub const fn unary_commands(&self) -> &HashSet<String> {
        &self.unary_commands
    }

    #[must_use]
    pub const fn binary_commands(&self) -> &HashSet<String> {
        &self.binary_commands
    }

    #[must_use]
    pub const fn wiki(&self) -> &Wiki {
        &self.wiki
    }

    #[must_use]
    pub fn command_version(&self, command: &str) -> Option<&Version> {
        self.wiki
            .commands()
            .get(command)
            .and_then(|c| c.since().arma_3())
    }

    #[must_use]
    /// If there is an event for displays and controls with this name, without the `on` used in configs
    pub fn is_ui_event(&self, name: &str) -> bool {
        self.wiki
            .event_handlers()
            .get(&EventHandlerNamespace::UserInterface)
            .is_some_and(|events| events.iter().any(|e| e.id().eq_ignore_ascii_case(name)))
    }

    #[must_use]
    /// A function documented by the wiki, if the project wants calls to it checked.
    ///
    /// Never one of the project's own functions, the wiki describes a released
    /// version that may not match. Their headers are used instead.
    pub fn checked_function(&self, name: &str) -> Option<&Function> {
        let name = name.to_lowercase();
        (self.wants_calls_checked(&name) && !self.is_own_function(&name))
            .then(|| self.wiki.functions().get(&name))
            .flatten()
    }

    #[must_use]
    /// If calls to the project's own functions can be checked, using their headers
    pub fn checks_project_functions(&self) -> bool {
        self.inspector_config.as_ref().is_some_and(|config| {
            !config.check_function_calls().is_empty() && !config.header_regex().is_empty()
        })
    }

    #[must_use]
    /// If the project wants calls to a function checked, and it could be one of its own
    pub fn may_be_checked_in_project(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        self.checks_project_functions()
            && self.wants_calls_checked(&name)
            && name.contains("_fnc_")
            // `CfgFunctions` can use any tag, not only the project's prefix
            && (self.is_own_function(&name) || self.wiki.functions().get(&name).is_none())
    }

    fn wants_calls_checked(&self, name_lower: &str) -> bool {
        self.inspector_config.as_ref().is_some_and(|config| {
            config
                .check_function_calls()
                .iter()
                .any(|prefix| prefix == "*" || name_lower.starts_with(&prefix.to_lowercase()))
        })
    }

    fn is_own_function(&self, name_lower: &str) -> bool {
        self.project_prefix
            .as_ref()
            .is_some_and(|prefix| name_lower.starts_with(prefix))
    }

    #[must_use]
    pub const fn inspector_config(&self) -> Option<&InspectorOptions> {
        self.inspector_config.as_ref()
    }
    #[must_use]
    pub fn with_inspector_config(mut self, inspector_config: Option<InspectorOptions>) -> Self {
        self.inspector_config = inspector_config;
        self
    }
}

#[must_use]
/// Whether or not this command is valid as a nular constant.
///
/// The given command must be lowercase.
pub fn is_constant_command(command: &str) -> bool {
    is_in(NULAR_COMMANDS_CONSTANTS, command)
}

#[must_use]
/// Whether or not this command is special (has special meaning or precedence).
///
/// The given command must be lowercase.
pub fn is_special_command(command: &str) -> bool {
    is_in(NULAR_COMMANDS_SPECIAL, command) || is_in(BINARY_COMMANDS_SPECIAL, command)
}

#[must_use]
/// Whether or not this command is an operator.
pub fn is_operator_command(command: &str) -> bool {
    is_in(COMMANDS_OPERATORS, command)
}

#[must_use]
/// Whether or not this command is alpha-numeric or a valid command name.
pub fn is_valid_name(command: &str) -> bool {
    command
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

#[must_use]
/// Whether or not this command is alpha-numeric, or an operator command (passes [`is_operator_command`]).
pub fn is_valid_command(command: &str) -> bool {
    is_valid_name(command) || is_operator_command(command)
}

fn is_in(list: &[&str], item: &str) -> bool {
    list.iter().any(|i| i.eq_ignore_ascii_case(item))
}

fn load_wiki(force_pull: bool) -> Wiki {
    Wiki::load_git(force_pull).unwrap_or_else(|e| {
        trace!(?e, "failed to load arma 3 wiki from git: {}", e);
        if force_pull {
            error!("Failed to update Arma 3 wiki from remote\n   WIKI: {}", e);
        } else {
            warn!(
                "Failed to load Arma 3 wiki from git, falling back to bundled version\n   WIKI: {}",
                e
            );
        }
        Wiki::load_dist()
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use hemtt_workspace::Workspace;

    use super::Database;
    use crate::Error;

    /// A custom command that cannot be read used to panic, which is fatal in
    /// the language server since this runs on a request path.
    #[test]
    fn unreadable_custom_command_is_an_error() {
        let workspace = Workspace::builder()
            .memory()
            .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
            .expect("workspace");
        workspace
            .join("/.hemtt")
            .expect("join")
            .create_dir()
            .expect("mkdir");
        let commands = workspace.join("/.hemtt/commands").expect("join");
        commands.create_dir().expect("mkdir");
        let mut file = commands
            .join("bad.txt")
            .expect("join")
            .create_file()
            .expect("create");
        file.write_all(&[0xff, 0xfe, 0xff]).expect("write");
        drop(file);

        let Err(error) = Database::a3_with_workspace(&workspace, false) else {
            panic!("expected an error for a command file that is not valid utf-8");
        };
        assert!(matches!(error, Error::CustomCommandIo(_)), "{error:?}");
    }

    fn with_custom_command(command: &str) -> Result<Database, Error> {
        let workspace = Workspace::builder()
            .memory()
            .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
            .expect("workspace");
        for folder in ["/.hemtt", "/.hemtt/commands"] {
            workspace
                .join(folder)
                .expect("join")
                .create_dir()
                .expect("mkdir");
        }
        workspace
            .join("/.hemtt/commands/bananize.yml")
            .expect("join")
            .create_file()
            .expect("create")
            .write_all(command.as_bytes())
            .expect("write");
        Database::a3_with_workspace(&workspace, false)
    }

    /// The example in the book
    #[test]
    fn custom_command() {
        let book =
            include_str!("../../../../../book/configuration/custom-commands.md").replace('\r', ""); // checked out with CRLF on Windows
        let yaml = book
            .split_once("bananize.yaml\n")
            .and_then(|(_, rest)| rest.split_once("```"))
            .expect("has an example")
            .0;
        let database = with_custom_command(yaml).expect("valid");
        assert!(database.has_unary_command("bananize"));
        assert!(database.wiki().is_custom_command("Bananize"));
        let command = database.wiki().commands().get("bananize").expect("exists");
        assert!(command.syntax()[0].right().is_some());
    }

    /// `params` was replaced by `left` and `right`, the command still has to work
    #[test]
    fn custom_command_in_the_old_format() {
        let database = with_custom_command(
            r"name: bananize
description: Bananize the player
syntax:
- call: !Unary unit
  ret:
    - Boolean
    - The success of the bananization
  params:
  - name: unit
    description: The unit to bananize
    type: Unknown
argument_loc: Global
effect_loc: Global
examples: []
",
        )
        .expect("valid");
        assert!(database.has_unary_command("bananize"));
        let command = database.wiki().commands().get("bananize").expect("exists");
        assert!(command.syntax()[0].right().is_none());
    }

    #[test]
    fn invalid_custom_command_names_the_file() {
        let Err(error) = with_custom_command("name: bananize\nsyntax: 1\n") else {
            panic!("expected an error");
        };
        assert!(error.to_string().contains("bananize.yml"), "{error}");
    }

    #[test]
    fn ui_events() {
        let database = Database::a3(false);
        for event in ["buttonclick", "ButtonClick", "load", "treeselchanged"] {
            assert!(database.is_ui_event(event), "{event}");
        }
        // an event of units, and the name with the prefix
        for event in ["killed", "onLoad", ""] {
            assert!(!database.is_ui_event(event), "{event}");
        }
    }

    #[test]
    fn checked_functions() {
        let database = |prefixes: &[&str]| {
            let mut database = Database::a3(false).with_inspector_config(Some(
                hemtt_common::config::InspectorOptions::default()
                    .with_check_function_calls(prefixes.iter().map(ToString::to_string).collect())
                    .with_header_regex("ace".to_string()),
            ));
            database.project_prefix = Some("ace_".to_string());
            database
        };
        let cba = "CBA_fnc_localEvent";
        let own = "ace_common_fnc_addActionEventHandler";
        let off = database(&[]);
        assert!(off.checked_function(cba).is_none());
        assert!(!off.may_be_checked_in_project(own));
        // the project's own functions may differ from the released version,
        // so only their headers are used
        let all = database(&["*"]);
        assert!(all.checked_function(cba).is_some());
        assert!(!all.may_be_checked_in_project(cba));
        assert!(all.checked_function(own).is_none());
        assert!(all.may_be_checked_in_project(own));
        assert!(all.may_be_checked_in_project("other_tag_fnc_thing"));
        let only_own = database(&["ace_"]);
        assert!(only_own.checked_function(cba).is_none());
        assert!(only_own.checked_function(own).is_none());
        assert!(only_own.may_be_checked_in_project(own));
        assert!(!only_own.may_be_checked_in_project("other_tag_fnc_thing"));
    }
}
