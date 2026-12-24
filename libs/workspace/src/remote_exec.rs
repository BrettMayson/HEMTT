//! What `CfgRemoteExec` allows, and the calls that need it

use std::{collections::HashMap, ops::Range};

use crate::WorkspacePath;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
/// `CfgRemoteExec >> Functions` or `CfgRemoteExec >> Commands`
pub struct AllowList {
    /// 0: nothing, 1: only what is listed, 2: everything
    pub mode: Option<i32>,
    /// `allowedTargets` of each class, with the names in lowercase
    ///
    /// 0: everyone, 1: clients, 2: the server
    pub allowed: HashMap<String, i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Why something can't be remotely executed
pub enum Denied {
    /// `mode = 0`
    Disabled,
    /// `mode = 1`, and not in the list
    NotListed,
    /// `allowedTargets = 1`, but the target is the server
    OnlyClients,
    /// `allowedTargets = 2`, but the target is not the server
    OnlyServer,
}

impl AllowList {
    #[must_use]
    /// Would a call from a client be denied?
    ///
    /// The name has to be lowercase.
    pub fn denies(&self, name: &str, target: Option<i32>) -> Option<Denied> {
        match self.mode {
            Some(0) => return Some(Denied::Disabled),
            Some(1) => {}
            _ => return None,
        }
        match (self.allowed.get(name), target) {
            (None, _) => Some(Denied::NotListed),
            (Some(1), Some(2)) => Some(Denied::OnlyClients),
            (Some(2), Some(target)) if target <= 0 => Some(Denied::OnlyServer),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
/// The content of `CfgRemoteExec`
pub struct RemoteExecRules {
    pub functions: AllowList,
    pub commands: AllowList,
}

#[derive(Debug, Clone)]
/// A use of `remoteExec` or `remoteExecCall`
pub struct RemoteExecCall {
    /// What is executed, in lowercase
    pub name: String,
    /// Is it a command, instead of a function
    pub is_command: bool,
    /// The target, if it's a number in the code
    pub target: Option<i32>,
    pub file: WorkspacePath,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, Default)]
/// All uses in an addon
pub struct RemoteExec {
    /// The rules, with the folder of the mission if it is from a `description.ext`
    pub rules: Vec<(Option<WorkspacePath>, RemoteExecRules)>,
    pub calls: Vec<RemoteExecCall>,
}

#[cfg(test)]
mod tests {
    use super::{AllowList, Denied};

    fn list(mode: Option<i32>) -> AllowList {
        AllowList {
            mode,
            allowed: [("all", 0), ("clients", 1), ("server", 2)]
                .map(|(name, targets)| (name.to_string(), targets))
                .into(),
        }
    }

    #[test]
    fn modes() {
        assert_eq!(list(None).denies("other", None), None);
        assert_eq!(list(Some(2)).denies("other", None), None);
        assert_eq!(list(Some(0)).denies("all", None), Some(Denied::Disabled));
        assert_eq!(list(Some(1)).denies("other", None), Some(Denied::NotListed));
        assert_eq!(list(Some(1)).denies("all", Some(2)), None);
    }

    #[test]
    fn targets() {
        let list = list(Some(1));
        assert_eq!(list.denies("clients", Some(0)), None);
        assert_eq!(list.denies("clients", Some(2)), Some(Denied::OnlyClients));
        assert_eq!(list.denies("server", Some(2)), None);
        assert_eq!(list.denies("server", None), None);
        assert_eq!(list.denies("server", Some(0)), Some(Denied::OnlyServer));
        assert_eq!(list.denies("server", Some(-2)), Some(Denied::OnlyServer));
    }
}
