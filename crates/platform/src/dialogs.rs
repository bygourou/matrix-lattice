//! Native file open and save dialogs. Behind the [`FileDialogs`] trait so no other
//! crate depends on `rfd`.

use std::collections::VecDeque;
use std::future::{Future, ready};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Mutex, PoisonError};

/// A named list of extensions shown in a dialog, e.g. `Images: png, jpg`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

/// The future returned by a dialog. It owns its inputs, so it can outlive the call.
pub type DialogFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// Native file dialogs. A cancelled dialog gives `None` (or an empty `Vec`).
pub trait FileDialogs: Send + Sync + 'static {
    /// Asks for one existing file.
    fn pick_file(&self, title: &str, filters: &[FileFilter]) -> DialogFuture<Option<PathBuf>>;
    /// Asks for one or more existing files. Empty when cancelled.
    fn pick_files(&self, title: &str, filters: &[FileFilter]) -> DialogFuture<Vec<PathBuf>>;
    /// Asks for a path to save to, starting from `suggested_name`.
    fn save_file(
        &self,
        title: &str,
        suggested_name: &str,
        filters: &[FileFilter],
    ) -> DialogFuture<Option<PathBuf>>;
}

/// Dialogs of the OS, through `rfd`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemDialogs;

/// Applies the title and filters shared by every dialog kind.
fn configure(
    mut dialog: rfd::AsyncFileDialog,
    title: &str,
    filters: &[FileFilter],
) -> rfd::AsyncFileDialog {
    dialog = dialog.set_title(title);
    for filter in filters {
        dialog = dialog.add_filter(filter.name.as_str(), &filter.extensions);
    }
    dialog
}

impl FileDialogs for SystemDialogs {
    fn pick_file(&self, title: &str, filters: &[FileFilter]) -> DialogFuture<Option<PathBuf>> {
        let dialog = configure(rfd::AsyncFileDialog::new(), title, filters);
        Box::pin(async move { dialog.pick_file().await.map(PathBuf::from) })
    }

    fn pick_files(&self, title: &str, filters: &[FileFilter]) -> DialogFuture<Vec<PathBuf>> {
        let dialog = configure(rfd::AsyncFileDialog::new(), title, filters);
        Box::pin(async move {
            dialog
                .pick_files()
                .await
                .unwrap_or_default()
                .into_iter()
                .map(PathBuf::from)
                .collect()
        })
    }

    fn save_file(
        &self,
        title: &str,
        suggested_name: &str,
        filters: &[FileFilter],
    ) -> DialogFuture<Option<PathBuf>> {
        let dialog =
            configure(rfd::AsyncFileDialog::new(), title, filters).set_file_name(suggested_name);
        Box::pin(async move { dialog.save_file().await.map(PathBuf::from) })
    }
}

/// Dialog answers queued by a test. Each call pops one answer from the queue for its
/// kind; an empty queue answers "cancelled".
#[derive(Debug, Default)]
pub struct ScriptedDialogs {
    picks: Mutex<VecDeque<Option<PathBuf>>>,
    multi_picks: Mutex<VecDeque<Vec<PathBuf>>>,
    saves: Mutex<VecDeque<Option<PathBuf>>>,
}

impl ScriptedDialogs {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues the answer of the next `pick_file` call (`None` = cancel).
    pub fn push_pick(&self, answer: Option<PathBuf>) {
        push(&self.picks, answer);
    }

    /// Queues the answer of the next `pick_files` call (empty = cancel).
    pub fn push_pick_files(&self, answer: Vec<PathBuf>) {
        push(&self.multi_picks, answer);
    }

    /// Queues the answer of the next `save_file` call (`None` = cancel).
    pub fn push_save(&self, answer: Option<PathBuf>) {
        push(&self.saves, answer);
    }
}

impl FileDialogs for ScriptedDialogs {
    fn pick_file(&self, _title: &str, _filters: &[FileFilter]) -> DialogFuture<Option<PathBuf>> {
        Box::pin(ready(pop(&self.picks).flatten()))
    }

    fn pick_files(&self, _title: &str, _filters: &[FileFilter]) -> DialogFuture<Vec<PathBuf>> {
        Box::pin(ready(pop(&self.multi_picks).unwrap_or_default()))
    }

    fn save_file(
        &self,
        _title: &str,
        _suggested_name: &str,
        _filters: &[FileFilter],
    ) -> DialogFuture<Option<PathBuf>> {
        Box::pin(ready(pop(&self.saves).flatten()))
    }
}

fn push<T>(queue: &Mutex<VecDeque<T>>, answer: T) {
    queue
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push_back(answer);
}

fn pop<T>(queue: &Mutex<VecDeque<T>>) -> Option<T> {
    queue
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pop_front()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn scripted_dialogs_return_queued_answers() {
        let dialogs = ScriptedDialogs::new();
        let filters = [FileFilter {
            name: "Images".into(),
            extensions: vec!["png".into()],
        }];

        dialogs.push_pick(Some(PathBuf::from("/tmp/a.png")));
        dialogs.push_pick(None);
        dialogs.push_pick_files(vec![PathBuf::from("/tmp/b.png")]);
        dialogs.push_save(Some(PathBuf::from("/tmp/c.png")));

        assert_eq!(
            dialogs.pick_file("Open", &filters).await,
            Some(PathBuf::from("/tmp/a.png"))
        );
        assert_eq!(dialogs.pick_file("Open", &filters).await, None);
        assert_eq!(
            dialogs.pick_files("Open", &filters).await,
            vec![PathBuf::from("/tmp/b.png")]
        );
        assert_eq!(
            dialogs.save_file("Save", "c.png", &filters).await,
            Some(PathBuf::from("/tmp/c.png"))
        );

        // Queues are empty now: every dialog is cancelled.
        assert_eq!(dialogs.pick_file("Open", &filters).await, None);
        assert!(dialogs.pick_files("Open", &filters).await.is_empty());
        assert_eq!(dialogs.save_file("Save", "c.png", &filters).await, None);
    }
}
