//! Tool installation.
//!
//! Task 2.1 defines the entry point and progress reporting. Task 2.3
//! adds the real download (reqwest streaming) and archive extraction
//! (zip on Windows, tar.xz elsewhere) into the managed bin directory.

use std::path::Path;

use async_channel::Sender;

use crate::{InstallProgress, ToolError, ToolInfo, ToolKind};

/// Install or update a tool, reporting progress when a channel is
/// provided. Stub until Task 2.3: reports that it started, then
/// returns an honest not-implemented error.
pub async fn install_or_update(
    bin_dir: &Path,
    kind: ToolKind,
    progress: Option<Sender<InstallProgress>>,
) -> Result<ToolInfo, ToolError> {
    let _ = bin_dir;
    if let Some(sender) = progress {
        let _ = sender
            .send(InstallProgress {
                tool: kind,
                fraction: 0.0,
                message: format!("{} installer lands in Task 2.3", kind.display_name()),
                done: false,
            })
            .await;
    }
    Err(ToolError::Archive(format!(
        "{} installer is not implemented yet (Task 2.3)",
        kind.display_name()
    )))
}
