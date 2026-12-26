use super::*;

/// The unread count of the joined rooms (saturated at `u32::MAX`), and whether one of them has
/// a highlight.
pub(super) fn unread_state(rooms: &[RoomSummary]) -> (u32, bool) {
    let mut count: u64 = 0;
    let mut highlight = false;
    for room in rooms
        .iter()
        .filter(|room| room.membership == Membership::Joined)
    {
        count = count.saturating_add(room.unread_count);
        highlight |= room.highlight_count > 0;
    }
    (u32::try_from(count).unwrap_or(u32::MAX), highlight)
}

/// Reads dropped files on the blocking pool; they come back as [`Message::FilesRead`] and go to
/// the composer as attachments. A file that cannot be read, or is above the attachment limit
/// (checked from its metadata, so it is never read whole), is named in a toast instead.
pub(super) fn read_files(paths: Vec<PathBuf>) -> Task<Message> {
    let job = tokio::task::spawn_blocking(move || {
        let mut read = Vec::new();
        let mut failed = Vec::new();
        for path in paths {
            let name = file_label(&path);
            let too_big = std::fs::metadata(&path)
                .map(|meta| meta.len() > MAX_ATTACHMENT_BYTES as u64)
                .unwrap_or(false);
            match (too_big, std::fs::read(&path)) {
                (false, Ok(bytes)) => read.push(Attachment::new(name, mime_for(&path), bytes)),
                _ => failed.push(name),
            }
        }
        (read, failed)
    });
    Task::perform(
        async move { job.await.unwrap_or_default() },
        |(read, failed)| Message::FilesRead(read, failed),
    )
}

/// The answer of a listing job on the blocking pool. A job that panicked or was cancelled counts
/// as a failed listing.
pub(super) fn media_list(job: Result<MediaList, tokio::task::JoinError>) -> MediaList {
    job.unwrap_or_else(|err| MediaList::Failed(err.to_string()))
}

/// Reads and checks the first picked file as a custom notification sound on the blocking pool:
/// its size, then its audio content through the host decoder. The result goes back to the
/// Custom notification sounds mod. Nothing picked is reported as a cancelled pick.
pub(super) fn read_notification_sound_file(
    paths: Vec<PathBuf>,
    validate: std::sync::Arc<crate::host::ValidateAudioFn>,
) -> Task<Message> {
    use crate::screens::extras::Message as ExtrasMessage;
    use crate::screens::extras::notification_sounds::{Message as SoundsMessage, PickError};

    let picked = |result| {
        Task::done(Message::Extras(ExtrasMessage::NotificationSounds(
            SoundsMessage::FilePicked(result),
        )))
    };
    let Some(path) = paths.into_iter().next() else {
        return picked(Err(PickError::Cancelled));
    };
    let job =
        tokio::task::spawn_blocking(move || read_notification_sound(&path, validate.as_ref()));
    Task::perform(
        async move { job.await.unwrap_or(Err(PickError::Read)) },
        move |result| {
            Message::Extras(ExtrasMessage::NotificationSounds(
                SoundsMessage::FilePicked(result),
            ))
        },
    )
}

/// Reads and checks a picked sound file: at most 2 MiB read with `take`, decoded with `validate`,
/// and at most 30 seconds long.
fn read_notification_sound(
    path: &Path,
    validate: &crate::host::ValidateAudioFn,
) -> Result<core_api::extras::SoundFile, crate::screens::extras::notification_sounds::PickError> {
    use std::io::Read;
    use std::time::Duration;

    use core_api::extras::{
        NOTIFICATION_SOUND_MAX_BYTES, NOTIFICATION_SOUND_MAX_DURATION_SECS, SoundFile,
    };

    use crate::screens::extras::notification_sounds::PickError;

    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("sound")
        .to_owned();
    let file = std::fs::File::open(path).map_err(|_| PickError::Read)?;
    let mut bytes = Vec::new();
    file.take(NOTIFICATION_SOUND_MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| PickError::Read)?;
    if bytes.len() > NOTIFICATION_SOUND_MAX_BYTES {
        return Err(PickError::TooLarge);
    }
    let duration = validate(&bytes).map_err(|_| PickError::Unsupported)?;
    if duration > Duration::from_secs(NOTIFICATION_SOUND_MAX_DURATION_SECS) {
        return Err(PickError::TooLong);
    }
    Ok(SoundFile { name, bytes })
}

/// Reads the first picked file as a theme on the blocking pool, and gives its text to the Themes
/// mod. The text is not read above the theme size limit. Nothing comes back when nothing was
/// picked.
pub(super) fn read_theme_file(paths: Vec<PathBuf>) -> Task<Message> {
    let Some(path) = paths.into_iter().next() else {
        return Task::none();
    };
    let job = tokio::task::spawn_blocking(move || {
        let too_big = std::fs::metadata(&path)
            .map(|meta| meta.len() > THEME_MAX_BYTES as u64)
            .unwrap_or(true);
        if too_big {
            return None;
        }
        std::fs::read_to_string(&path).ok()
    });
    Task::perform(async move { job.await.ok().flatten() }, |text| {
        Message::Extras(screens::extras::Message::Themes(
            screens::extras::themes::Message::File(text.map(ThemeText)),
        ))
    })
}

/// Prepares the first picked image on the blocking pool: its palette theme and its background
/// (see `theme::custom::image`). The Themes mod is told first that the preparing starts
/// (`ImageStarted`), or that the dialog returned nothing (`ImageCancelled`). The result comes back
/// as the Themes message `ImagePrepared`. A failed job is a read failure.
pub(super) fn prepare_theme_image(paths: Vec<PathBuf>, blurred: bool) -> Task<Message> {
    tracing::info!(count = paths.len(), "theme image: dialog returned");
    let Some(path) = paths.into_iter().next() else {
        return Task::done(Message::Extras(screens::extras::Message::Themes(
            screens::extras::themes::Message::ImageCancelled,
        )));
    };
    Task::done(Message::Extras(screens::extras::Message::Themes(
        screens::extras::themes::Message::ImageStarted,
    )))
    .then(move |_| {
        let path = path.clone();
        tracing::info!("theme image: preparing started");
        let job = tokio::task::spawn_blocking(move || {
            crate::theme::custom::image::prepare_file(&path, blurred)
        });
        Task::perform(
            async move {
                let result = match job.await {
                    Ok(result) => result,
                    Err(err) => {
                        tracing::warn!(%err, "theme image: preparing job did not finish");
                        Err(crate::theme::custom::image::PrepareError::Read)
                    }
                };
                match &result {
                    Ok(_) => tracing::info!("theme image: prepared"),
                    Err(err) => tracing::warn!(%err, "theme image: not prepared"),
                }
                result
            },
            |result| {
                Message::Extras(screens::extras::Message::Themes(
                    screens::extras::themes::Message::ImagePrepared(result.map(Box::new)),
                ))
            },
        )
    })
}

/// Reads the first picked file for the theme editor on the blocking pool: the picture and its
/// colours, or the colours only. The answer carries `serial`; it is empty when nothing was picked.
pub(super) fn read_editor_image(
    paths: Vec<PathBuf>,
    serial: u64,
    image: screens::extras::themes::editor::ImageUse,
) -> Task<Message> {
    use crate::theme::custom::image::{PrepareError, colours_of_file, picture_of_file};
    use screens::extras::themes::editor::{self, ImageRead, ImageUse};
    let done = move |result| {
        Message::Extras(screens::extras::Message::Themes(
            screens::extras::themes::Message::Editor(editor::Message::Image(serial, result)),
        ))
    };
    let Some(path) = paths.into_iter().next() else {
        return Task::done(done(None));
    };
    let job = tokio::task::spawn_blocking(move || match image {
        ImageUse::Background => picture_of_file(&path).map(ImageRead::Background),
        ImageUse::Colours => colours_of_file(&path).map(ImageRead::Colours),
    });
    Task::perform(
        async move { job.await.unwrap_or(Err(PrepareError::Read)) },
        move |result| done(Some(result)),
    )
}

/// The name of the file a theme is exported to: the letters and digits of its name.
pub(super) fn theme_file_name(name: &str) -> String {
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        return "theme.json".to_owned();
    }
    format!("{}.json", words.join("-"))
}

impl App {
    /// Asks where to write a theme and writes it. The Themes mod is told how it went; nothing comes
    /// back when the dialog is cancelled.
    pub(super) fn export_theme(&self, id: String, name: &str, text: ThemeText) -> Task<Message> {
        let ask = (self.host.save_file)(t!("theme-editor-export-title"), theme_file_name(name));
        Task::perform(
            async move {
                let path = ask.await?;
                let job = tokio::task::spawn_blocking(move || std::fs::write(path, text.0));
                Some(matches!(job.await, Ok(Ok(()))))
            },
            |written| written,
        )
        .then(move |written| match written {
            Some(written) => Task::done(Message::Extras(screens::extras::Message::Themes(
                screens::extras::themes::Message::Exported(id.clone(), written),
            ))),
            None => Task::none(),
        })
    }
}

/// Reads the first picked file as a picture on the blocking pool; `done` wraps the result as the
/// MIME type and bytes, or `None` when the file is not an image, is above the attachment limit or
/// cannot be read. Nothing comes back when nothing was picked.
pub(super) fn read_picture(
    paths: Vec<PathBuf>,
    done: impl FnOnce(Option<(String, Vec<u8>)>) -> Message + Send + 'static,
) -> Task<Message> {
    let Some(path) = paths.into_iter().next() else {
        return Task::none();
    };
    let mime = mime_for(&path);
    if !mime.starts_with("image/") {
        return Task::done(done(None));
    }
    let job = tokio::task::spawn_blocking(move || {
        let too_big = std::fs::metadata(&path)
            .map(|meta| meta.len() > MAX_ATTACHMENT_BYTES as u64)
            .unwrap_or(true);
        if too_big {
            return None;
        }
        std::fs::read(&path).ok()
    });
    Task::perform(async move { job.await.ok().flatten() }, move |bytes| {
        done(bytes.map(|bytes| (mime.to_owned(), bytes)))
    })
}

/// The MIME type of a file from its extension; `application/octet-stream` when unknown.
pub(super) fn mime_for(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// Encodes a clipboard image as PNG bytes. `None` when the pixels do not match the size.
pub(super) fn encode_png(image: ClipboardImage) -> Option<Vec<u8>> {
    let buffer = image::RgbaImage::from_raw(image.width, image.height, image.rgba)?;
    let mut png = Cursor::new(Vec::new());
    buffer.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::extras::notification_sounds::PickError;

    fn picked_path(name: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("lattice-{name}-{stamp}"))
    }

    #[test]
    fn a_sound_file_is_read_and_checked() {
        use std::time::Duration;
        let path = picked_path("ok.ogg");
        std::fs::write(&path, b"sound").unwrap();
        let validate = |bytes: &[u8]| {
            assert_eq!(bytes, b"sound");
            Ok(Duration::from_secs(12))
        };
        let file = read_notification_sound(&path, &validate).expect("accepted");
        assert_eq!(file.name, path.file_name().unwrap().to_str().unwrap());
        assert_eq!(file.bytes, b"sound");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_sound_file_over_the_size_cap_is_bounded_while_reading() {
        use core_api::extras::NOTIFICATION_SOUND_MAX_BYTES;
        use std::time::Duration;
        let path = picked_path("huge.ogg");
        std::fs::write(&path, vec![0_u8; NOTIFICATION_SOUND_MAX_BYTES + 1]).unwrap();
        let validate = |_: &[u8]| Ok(Duration::from_secs(1));
        assert_eq!(
            read_notification_sound(&path, &validate).err(),
            Some(PickError::TooLarge)
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_sound_file_over_30_seconds_is_refused() {
        use std::time::Duration;
        let path = picked_path("long.ogg");
        std::fs::write(&path, b"sound").unwrap();
        let validate = |_: &[u8]| Ok(Duration::from_secs(31));
        assert_eq!(
            read_notification_sound(&path, &validate).err(),
            Some(PickError::TooLong)
        );
        let validate = |_: &[u8]| Ok(Duration::from_secs(30));
        assert!(read_notification_sound(&path, &validate).is_ok());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn an_undecodable_file_is_refused() {
        let path = picked_path("bad.ogg");
        std::fs::write(&path, b"nope").unwrap();
        let validate = |_: &[u8]| Err("unsupported".to_owned());
        assert_eq!(
            read_notification_sound(&path, &validate).err(),
            Some(PickError::Unsupported)
        );
        let _ = std::fs::remove_file(path);
    }
}
