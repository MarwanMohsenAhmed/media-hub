//! Tool detection.
//!
//! Task 2.1 checks only the managed bin directory. Task 2.2 adds PATH
//! search and version probing by running each tool.

use std::path::{Path, PathBuf};

use crate::{ToolInfo, ToolKind};

/// Find a tool inside the managed bin directory.
pub fn find_managed(bin_dir: &Path, kind: ToolKind) -> Option<PathBuf> {
    let candidate = bin_dir.join(kind.executable_name());
    candidate.is_file().then_some(candidate)
}

/// Inspect one tool. Version probing arrives in Task 2.2, so the
/// version is `None` for now even when the tool is present.
pub async fn inspect(bin_dir: &Path, kind: ToolKind) -> Option<ToolInfo> {
    let path = find_managed(bin_dir, kind);
    Some(ToolInfo {
        kind,
        is_managed: path.is_some(),
        path,
        version: None,
    })
}
