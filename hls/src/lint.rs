//! What the config and sqf checks share: running the preprocessor over the
//! live buffers, and turning codes into per-file LSP diagnostics.

use std::{collections::HashMap, sync::Arc};

use hemtt_common::config::{PreprocessorOptions, ProjectConfig};
use hemtt_preprocessor::Processor;
use hemtt_workspace::{
    WorkspacePath,
    reporting::{Code, Processed, WorkspaceFiles},
};
use tower_lsp::lsp_types::Diagnostic;
use tracing::{debug, warn};
use url::Url;

use crate::{diag_manager::DiagManager, sources::SourceSync, workspace::EditorWorkspace};

pub type FileDiagnostics = HashMap<WorkspacePath, Vec<Diagnostic>>;

/// Preprocess `source` from the open buffers, falling back to disk.
///
/// On failure, the preprocessor's error is added to `diags`, and the files it
/// got through are returned as the error, so the file is still rechecked when
/// one of them changes.
pub fn preprocess(
    source: &WorkspacePath,
    config: Option<&ProjectConfig>,
    diags: &mut FileDiagnostics,
) -> Result<Processed, Vec<WorkspacePath>> {
    let default = PreprocessorOptions::default();
    let options = config.map_or(&default, ProjectConfig::preprocessor);
    Processor::run_with_sources(source, options, &SourceSync::get().database()).map_err(
        |(sources, err)| {
            debug!("failed to preprocess {source}: {err:?}");
            if let hemtt_preprocessor::Error::Code(code) = err {
                push(code.as_ref(), diags);
            }
            sources
        },
    )
}

/// Add the diagnostics of `codes` to `diags`, by file.
pub fn push_all(codes: &[Arc<dyn Code>], diags: &mut FileDiagnostics) {
    for code in codes {
        push(code.as_ref(), diags);
    }
}

fn push(code: &dyn Code, diags: &mut FileDiagnostics) {
    let Some(diag) = code.diagnostic() else {
        return;
    };
    // a diagnostic inside a vendored include is not actionable from the
    // project, so it is not shown
    if diag.labels.iter().all(|l| l.file().is_include()) {
        return;
    }
    for (file, diag) in diag.to_lsp(&WorkspaceFiles::new()) {
        diags.entry(file).or_default().push(diag);
    }
}

/// Replace everything stored under `key` with `diags`.
pub fn store(key: &str, workspace: &EditorWorkspace, diags: FileDiagnostics) {
    let Some(manager) = DiagManager::get() else {
        warn!("failed to get diag manager");
        return;
    };
    manager.clear_current(key);
    for (file, diags) in diags {
        manager.set_current(key.to_string(), &workspace.to_url(&file), diags);
    }
}

/// `true` for a file that configures the project, so every check depends on
/// it: `.hemtt/project.toml`, launch configs, custom commands and the like.
pub fn is_project_file(url: &Url) -> bool {
    url.path().contains("/.hemtt/")
}

/// The addon a workspace path is in: `/addons/main/x.sqf` => `main`.
pub fn addon_name(source: &WorkspacePath) -> Option<&str> {
    let mut parts = source.as_str().split('/');
    parts.next()?;
    let folder = parts.next()?;
    if folder != "addons" && folder != "optionals" {
        return None;
    }
    parts.next().filter(|name| !name.is_empty())
}
