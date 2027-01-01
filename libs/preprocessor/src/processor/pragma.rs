use std::{collections::HashMap, str::FromStr, sync::Arc};

use hemtt_workspace::reporting::Token;

use crate::{
    Error,
    codes::{
        pe21_pragma_invalid_suppress::PragmaInvalidSuppress,
        pe22_pragma_invalid_flag::PragmaInvalidFlag,
    },
};

/// What has lints that can be suppressed, as in `lints.toml`
pub const LINT_GROUPS: [&str; 2] = ["config", "sqf"];

#[derive(Debug, Clone)]
pub struct Pragma {
    pub(crate) root: bool,
    suppress: HashMap<Suppress, Scope>,
    flags: HashMap<Flag, Scope>,
    /// Index of the suppression of a lint
    lints: Vec<(usize, Scope)>,
}

impl Pragma {
    pub fn root() -> Self {
        Self {
            root: true,
            suppress: HashMap::new(),
            flags: HashMap::new(),
            lints: Vec::new(),
        }
    }

    pub fn child(&self) -> Self {
        Self {
            root: false,
            suppress: {
                let mut map = HashMap::with_capacity(self.suppress.len());
                for (k, v) in &self.suppress {
                    if *v as u8 == Scope::Config as u8 {
                        map.insert(k.clone(), *v);
                    }
                }
                map
            },
            flags: {
                let mut map = HashMap::with_capacity(self.flags.len());
                for (k, v) in &self.flags {
                    if *v as u8 == Scope::Config as u8 {
                        map.insert(k.clone(), *v);
                    }
                }
                map
            },
            lints: self
                .lints
                .iter()
                .filter(|(_, scope)| *scope == Scope::Config)
                .copied()
                .collect(),
        }
    }

    /// Returns the suppressions of lints that end with the line
    pub fn clear_line(&mut self) -> Vec<usize> {
        self.suppress.retain(|_, v| *v as u8 > Scope::Line as u8);
        self.lints
            .extract_if(.., |(_, scope)| *scope == Scope::Line)
            .map(|(lint, _)| lint)
            .collect()
    }

    pub fn suppress_lint(&mut self, lint: usize, scope: Scope) {
        self.lints.push((lint, scope));
    }

    /// The suppressions of lints that are also for included files
    pub fn config_lints(&self) -> impl Iterator<Item = usize> + '_ {
        self.lints
            .iter()
            .filter(|(_, scope)| *scope == Scope::Config)
            .map(|(lint, _)| *lint)
    }

    pub fn is_suppressed(&self, code: &Suppress) -> bool {
        self.suppress.contains_key(code)
    }

    pub fn suppress(&mut self, token: &Arc<Token>, scope: Scope) -> Result<(), Error> {
        let code = token.symbol().to_string();
        let Ok(suppress) = code.as_str().parse::<Suppress>() else {
            return Err(PragmaInvalidSuppress::code((**token).clone()));
        };
        if let Some(existing) = self.suppress.get(&suppress)
            && *existing as u8 > scope as u8
        {
            return Ok(());
        }
        self.suppress.insert(suppress, scope);
        Ok(())
    }

    pub fn is_flagged(&self, code: &Flag) -> bool {
        self.flags.contains_key(code)
    }

    pub fn flag(&mut self, token: &Arc<Token>, scope: Scope) -> Result<(), Error> {
        let code = token.symbol().to_string();
        let Ok(flag) = code.as_str().parse::<Flag>() else {
            return Err(PragmaInvalidFlag::code((**token).clone()));
        };
        if let Some(existing) = self.flags.get(&flag)
            && *existing as u8 > scope as u8
        {
            return Ok(());
        }
        self.flags.insert(flag, scope);
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
    Line,
    File,
    Config,
}

impl FromStr for Scope {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "line" => Ok(Self::Line),
            "file" => Ok(Self::File),
            "config" => Ok(Self::Config),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Flag {
    Pw3IgnoreFormat,
    Pe23IgnoreIfHasInclude,
    Pe26IgnoreUnsupportedBuiltin,
}

impl Flag {
    pub const fn as_slice() -> &'static [&'static str] {
        &[
            "pw3_ignore_format",
            "pe23_ignore_has_include",
            "pe26_ignore_unsupported_builtin",
        ]
    }
}

impl FromStr for Flag {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "pw3_ignore_format" => Ok(Self::Pw3IgnoreFormat),
            "pe23_ignore_has_include" => Ok(Self::Pe23IgnoreIfHasInclude),
            "pe26_ignore_unsupported_builtin" => Ok(Self::Pe26IgnoreUnsupportedBuiltin),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Suppress {
    Pw3PaddedArg,
}

impl Suppress {
    pub const fn as_slice() -> &'static [&'static str] {
        &["pw3_padded_arg"]
    }
}

impl FromStr for Suppress {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "pw3_padded_arg" => Ok(Self::Pw3PaddedArg),
            _ => Err(()),
        }
    }
}
