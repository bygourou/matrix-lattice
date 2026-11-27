//! Chat export, output: the export file itself, or a zip of it with its attachments. Written under
//! a temporary name next to the destination and renamed once complete, so a failed or cancelled
//! export leaves no partial file (the same rule as `media/save.rs`). Entries are stored, not
//! compressed: photos and videos do not shrink, and the export file is small next to them.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::rooms::RoomsError;

/// Suffix of the file written before its rename.
const PART_SUFFIX: &str = ".part";

const RUNNING: u8 = 0;
const CANCELLED: u8 = 1;
const COMMITTED: u8 = 2;

/// Whether an export is still running, shared by the export and its cancel. The export claims its
/// commit (the rename) and a cancel claims the cancellation with one compare-and-swap each, so they
/// cannot both win: a cancelled export never renames its file, and a committed one is not
/// reported as cancelled. A plain flag would not do: a cancel could set it between the check and
/// the rename.
#[derive(Clone, Debug, Default)]
pub(super) struct Cancel(Arc<AtomicU8>);

impl Cancel {
    /// Cancels the export unless it has already committed its file. Returns whether it cancelled.
    pub(super) fn cancel(&self) -> bool {
        self.0
            .compare_exchange(RUNNING, CANCELLED, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    /// Fails once cancelled.
    fn check(&self) -> Result<(), RoomsError> {
        match self.0.load(Ordering::SeqCst) {
            CANCELLED => Err(RoomsError::ExportCancelled),
            _ => Ok(()),
        }
    }

    /// Claims the commit: fails when cancelled. Only the caller that gets `Ok` may rename.
    fn commit(&self) -> Result<(), RoomsError> {
        self.0
            .compare_exchange(RUNNING, COMMITTED, Ordering::SeqCst, Ordering::SeqCst)
            .map(|_| ())
            .map_err(|_| RoomsError::ExportCancelled)
    }
}

/// The file being written: the export itself, or a zip that holds it and its attachments.
pub(super) struct Output {
    /// The temporary file, renamed to `destination` once complete.
    part: PathBuf,
    /// The file the user asked for.
    destination: PathBuf,
    /// The open file; `None` once the export has been written.
    sink: Option<Sink>,
    /// The export's cancel state, checked before each write and claimed before the rename.
    cancel: Cancel,
}

/// What the bytes go to.
enum Sink {
    /// The export file alone.
    Single(File),
    /// A zip with the export and the attachments (boxed: the writer is large).
    Zip(Box<ZipWriter<File>>),
}

impl Output {
    /// Opens the temporary file for `destination`: a zip when `zipped`, else the export file.
    pub(super) async fn create(
        destination: PathBuf,
        zipped: bool,
        cancel: Cancel,
    ) -> Result<Self, RoomsError> {
        blocking(move || Self::open(destination, zipped, cancel)).await
    }

    /// Adds an attachment to the zip under `name` (`attachments/...`).
    pub(super) async fn add_attachment(
        self,
        name: String,
        bytes: Vec<u8>,
    ) -> Result<Self, RoomsError> {
        blocking(move || {
            let mut out = self;
            out.cancel.check()?;
            out.store(&name, &bytes)?;
            Ok(out)
        })
        .await
    }

    /// Writes the export document: as `entry` in the zip, or as the whole file. Renames the
    /// temporary file to the destination and returns that destination.
    pub(super) async fn finish(self, entry: String, body: String) -> Result<PathBuf, RoomsError> {
        blocking(move || {
            let mut out = self;
            out.write_export(&entry, body.as_bytes())?;
            Ok(out.destination.clone())
        })
        .await
    }

    fn open(destination: PathBuf, zipped: bool, cancel: Cancel) -> Result<Self, RoomsError> {
        let (Some(name), parent) = (destination.file_name(), destination.parent()) else {
            return Err(RoomsError::Export(
                "destination has no file name".to_owned(),
            ));
        };
        let parent = match parent {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let part = parent.join(format!(
            ".{}.{}.{unique}{PART_SUFFIX}",
            name.to_string_lossy(),
            std::process::id()
        ));
        let file = File::create(&part).map_err(export_err)?;
        let sink = if zipped {
            Sink::Zip(Box::new(ZipWriter::new(file)))
        } else {
            Sink::Single(file)
        };
        Ok(Self {
            part,
            destination,
            sink: Some(sink),
            cancel,
        })
    }

    /// Stores `bytes` as the zip entry `name`.
    fn store(&mut self, name: &str, bytes: &[u8]) -> Result<(), RoomsError> {
        match self.sink.as_mut() {
            Some(Sink::Zip(zip)) => {
                zip.start_file(name, stored()).map_err(zip_err)?;
                zip.write_all(bytes).map_err(export_err)
            }
            _ => Err(RoomsError::Export(
                "attachments need the zip output".to_owned(),
            )),
        }
    }

    /// Writes `body` and syncs it, then renames the temporary file over the destination.
    fn write_export(&mut self, entry: &str, body: &[u8]) -> Result<(), RoomsError> {
        self.cancel.check()?;
        match self.sink.take() {
            Some(Sink::Single(mut file)) => {
                file.write_all(body).map_err(export_err)?;
                file.sync_all().map_err(export_err)?;
            }
            Some(Sink::Zip(mut zip)) => {
                zip.start_file(entry, stored()).map_err(zip_err)?;
                zip.write_all(body).map_err(export_err)?;
                let file = zip.finish().map_err(zip_err)?;
                file.sync_all().map_err(export_err)?;
            }
            None => return Err(RoomsError::Export("export already written".to_owned())),
        }
        // The last check: after this claim the cancel is refused, so no rename can follow a cancel.
        self.cancel.commit()?;
        std::fs::rename(&self.part, &self.destination).map_err(export_err)
    }
}

impl Drop for Output {
    /// Removes the temporary file when the export did not finish (an error, or a cancel). After a
    /// rename there is nothing at that name, and the removal does nothing.
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.part);
    }
}

/// A file name safe for a zip entry and for any OS: letters, digits, `.`, `-` and `_` are kept,
/// everything else becomes `_`. Empty names become `file`.
pub(super) fn safe_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .take(120)
        .collect();
    if clean.trim_matches('.').is_empty() {
        "file".to_owned()
    } else {
        clean
    }
}

/// Entries are stored, not compressed.
fn stored() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
}

/// Runs a blocking file operation off the async runtime.
async fn blocking<T: Send + 'static>(
    call: impl FnOnce() -> Result<T, RoomsError> + Send + 'static,
) -> Result<T, RoomsError> {
    tokio::task::spawn_blocking(call)
        .await
        .map_err(|err| RoomsError::Export(err.to_string()))?
}

/// A file error as the export's error.
fn export_err(err: std::io::Error) -> RoomsError {
    RoomsError::Export(err.to_string())
}

/// A zip error as the export's error.
fn zip_err(err: zip::result::ZipError) -> RoomsError {
    RoomsError::Export(err.to_string())
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    /// The files left in `dir`, by name.
    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[tokio::test]
    async fn plain_output_writes_the_file_and_leaves_no_part() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("chat.txt");

        let out = Output::create(destination.clone(), false, Cancel::default())
            .await
            .unwrap();
        let path = out
            .finish("export.txt".to_owned(), "hello\n".to_owned())
            .await
            .unwrap();

        assert_eq!(path, destination);
        assert_eq!(std::fs::read_to_string(&destination).unwrap(), "hello\n");
        assert_eq!(names_in(dir.path()), vec!["chat.txt".to_owned()]);
    }

    #[tokio::test]
    async fn zip_output_holds_the_export_and_the_stored_attachments() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("chat.zip");

        let out = Output::create(destination.clone(), true, Cancel::default())
            .await
            .unwrap();
        let out = out
            .add_attachment("attachments/1-cat.png".to_owned(), b"PNGDATA".to_vec())
            .await
            .unwrap();
        out.finish("export.html".to_owned(), "<p>hi</p>".to_owned())
            .await
            .unwrap();

        let mut archive = zip::ZipArchive::new(File::open(&destination).unwrap()).unwrap();
        let mut html = String::new();
        archive
            .by_name("export.html")
            .unwrap()
            .read_to_string(&mut html)
            .unwrap();
        let mut png = Vec::new();
        archive
            .by_name("attachments/1-cat.png")
            .unwrap()
            .read_to_end(&mut png)
            .unwrap();
        assert_eq!(html, "<p>hi</p>");
        assert_eq!(png, b"PNGDATA");
        let stored = archive.by_name("attachments/1-cat.png").unwrap();
        assert_eq!(stored.compression(), CompressionMethod::Stored);
        assert_eq!(names_in(dir.path()), vec!["chat.zip".to_owned()]);
    }

    #[tokio::test]
    async fn dropped_output_removes_its_part_file() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("chat.txt");

        let out = Output::create(destination.clone(), false, Cancel::default())
            .await
            .unwrap();
        assert_eq!(
            names_in(dir.path()).len(),
            1,
            "the part file exists while writing"
        );
        drop(out);

        assert!(
            names_in(dir.path()).is_empty(),
            "a cancelled export leaves nothing"
        );
    }

    #[tokio::test]
    async fn cancelled_export_renames_nothing_and_leaves_no_part() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("chat.zip");
        let cancel = Cancel::default();

        let out = Output::create(destination.clone(), true, cancel.clone())
            .await
            .unwrap();
        assert!(cancel.cancel(), "a running export is cancelled");
        let got = out
            .add_attachment("attachments/1-cat.png".to_owned(), b"PNGDATA".to_vec())
            .await;

        assert!(matches!(got, Err(RoomsError::ExportCancelled)));
        assert!(!destination.exists());
        assert!(names_in(dir.path()).is_empty(), "the part file is removed");
    }

    #[tokio::test]
    async fn cancel_during_the_last_write_stops_the_rename() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("chat.txt");
        let cancel = Cancel::default();

        let out = Output::create(destination.clone(), false, cancel.clone())
            .await
            .unwrap();
        // The cancel lands after the export's last check and before its rename.
        assert!(cancel.cancel());
        let got = out
            .finish("export.txt".to_owned(), "hello\n".to_owned())
            .await;

        assert!(matches!(got, Err(RoomsError::ExportCancelled)));
        assert!(!destination.exists());
        assert!(names_in(dir.path()).is_empty());
    }

    #[tokio::test]
    async fn cancel_after_the_commit_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("chat.txt");
        let cancel = Cancel::default();

        let out = Output::create(destination.clone(), false, cancel.clone())
            .await
            .unwrap();
        out.finish("export.txt".to_owned(), "hello\n".to_owned())
            .await
            .unwrap();

        assert!(!cancel.cancel(), "a committed export is not cancelled");
        assert_eq!(std::fs::read_to_string(&destination).unwrap(), "hello\n");
    }

    #[tokio::test]
    async fn create_in_a_missing_directory_fails_without_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("missing").join("chat.txt");

        let got = Output::create(destination, false, Cancel::default()).await;

        assert!(matches!(got, Err(RoomsError::Export(_))));
        assert!(names_in(dir.path()).is_empty());
    }

    #[test]
    fn safe_name_keeps_plain_names_and_replaces_the_rest() {
        assert_eq!(safe_name("cat-1.png"), "cat-1.png");
        assert_eq!(safe_name("my photo/../x.png"), "my_photo_.._x.png");
        assert_eq!(safe_name("..."), "file");
        assert_eq!(safe_name(""), "file");
    }
}
