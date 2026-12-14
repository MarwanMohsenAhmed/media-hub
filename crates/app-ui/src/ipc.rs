//! Lightweight localhost JSON-line IPC server & client for controlling the live MediaHub GUI.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use core_types::managed_bin_dir;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader as TokioBufReader};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "kebab-case")]
pub enum IpcCommand {
    Open { input: String },
    Navigate { route: String },
    PauseAll,
    ResumeAll,
    Theme { mode: String },
    Status,
    SyncDownloads,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcResponse {
    pub ok: bool,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

impl IpcResponse {
    pub fn ok(message: impl Into<String>) -> Self {
        Self {
            ok: true,
            message: message.into(),
            data: None,
        }
    }

    pub fn with_data(message: impl Into<String>, data: serde_json::Value) -> Self {
        Self {
            ok: true,
            message: message.into(),
            data: Some(data),
        }
    }

    pub fn err(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            message: message.into(),
            data: None,
        }
    }
}

pub type IpcRequest = (IpcCommand, oneshot::Sender<IpcResponse>);

pub fn ipc_port_file() -> PathBuf {
    managed_bin_dir()
        .parent()
        .map(|p| p.join("ipc.port"))
        .unwrap_or_else(|| PathBuf::from(".mediahub").join("ipc.port"))
}

/// Spawns the localhost IPC listener on `127.0.0.1:0` using the active Tokio runtime
/// and returns the channel receiver consumed by `AppShell`.
pub async fn start_ipc_server() -> Result<async_channel::Receiver<IpcRequest>> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .context("failed binding MediaHub IPC listener")?;
    let addr = listener.local_addr()?;

    let port_file = ipc_port_file();
    if let Some(parent) = port_file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&port_file, addr.port().to_string());
    eprintln!("[MediaHub] IPC control server listening on 127.0.0.1:{}", addr.port());

    let (tx, rx) = async_channel::bounded::<IpcRequest>(64);
    tokio::spawn(async move {
        loop {
            let Ok((socket, _peer)) = listener.accept().await else {
                continue;
            };
            let tx_conn = tx.clone();
            tokio::spawn(async move {
                let (reader, mut writer) = socket.into_split();
                let mut lines = TokioBufReader::new(reader).lines();
                if let Ok(Some(line)) = lines.next_line().await {
                    let resp = match serde_json::from_str::<IpcCommand>(line.trim()) {
                        Ok(cmd) => {
                            let (reply_tx, reply_rx) = oneshot::channel();
                            if tx_conn.send((cmd, reply_tx)).await.is_err() {
                                IpcResponse::err("GUI event loop closed")
                            } else {
                                tokio::time::timeout(Duration::from_secs(5), reply_rx)
                                    .await
                                    .ok()
                                    .and_then(|r| r.ok())
                                    .unwrap_or_else(|| IpcResponse::err("GUI did not respond in time"))
                            }
                        }
                        Err(e) => IpcResponse::err(format!("invalid IPC command: {e}")),
                    };
                    if let Ok(json) = serde_json::to_string(&resp) {
                        let _ = writer.write_all(json.as_bytes()).await;
                        let _ = writer.write_all(b"\n").await;
                    }
                }
            });
        }
    });

    Ok(rx)
}

/// Sends a single command to the currently running MediaHub GUI instance.
pub fn send_ipc_command(cmd: &IpcCommand) -> Result<IpcResponse> {
    let port_file = ipc_port_file();
    let port_str = std::fs::read_to_string(&port_file).with_context(|| {
        format!(
            "MediaHub GUI is not running (missing {}). Launch media-hub.exe first or use a headless command.",
            port_file.display()
        )
    })?;
    let port: u16 = port_str
        .trim()
        .parse()
        .context("invalid port in MediaHub ipc.port")?;

    let addr: SocketAddr = format!("127.0.0.1:{port}").parse()?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).with_context(|| {
        "Could not connect to running MediaHub GUI. Launch media-hub.exe first."
    })?;
    stream.set_read_timeout(Some(Duration::from_secs(6)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;

    let payload = serde_json::to_string(cmd)?;
    stream.write_all(payload.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    if line.trim().is_empty() {
        return Err(anyhow!("empty response from MediaHub GUI"));
    }
    let resp: IpcResponse = serde_json::from_str(line.trim())?;
    Ok(resp)
}

/// Best-effort notification telling an already-running GUI window to reload downloads from SQLite.
/// Zero-cost when the GUI is not running.
pub fn notify_gui_sync_downloads() {
    let _ = send_ipc_command(&IpcCommand::SyncDownloads);
}
