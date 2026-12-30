use std::{path::PathBuf, sync::Arc};

use gpui::Global;
use terminalt_core::{ChannelEventSink, CoreEvent, CoreServices};
use tokio::{runtime::Runtime, sync::mpsc};

const EVENT_CHANNEL_CAPACITY: usize = 2048;

pub struct TokioBridge {
    pub runtime: Runtime,
}

impl Global for TokioBridge {}

impl TokioBridge {
    pub fn new() -> Result<Self, std::io::Error> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("terminalt-tokio")
            .enable_all()
            .build()?;
        Ok(Self { runtime })
    }

    pub fn start_core_services(
        &self,
        data_dir: PathBuf,
        download_dir: PathBuf,
    ) -> (Arc<CoreServices>, mpsc::Receiver<CoreEvent>) {
        let (sink, receiver) = ChannelEventSink::new(EVENT_CHANNEL_CAPACITY);
        let core = CoreServices::new(data_dir, download_dir, sink, self.runtime.handle().clone());
        (core, receiver)
    }
}

pub fn default_app_dirs() -> (PathBuf, PathBuf) {
    let data_dir = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("TerminalT-GPUI-Dev");
    let download_dir = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| data_dir.clone())
        .join("Downloads");
    (data_dir, download_dir)
}
