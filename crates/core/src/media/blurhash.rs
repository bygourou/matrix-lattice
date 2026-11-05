//! `MediaCmd::DecodeBlurhash`: a blurhash placeholder decoded to RGBA pixels, off the runtime.

use crate::api::{Area, ErrorKind, Event, MediaEvt, RequestId};
use crate::ctx::CoreCtx;

use super::MediaError;

/// Largest width or height, in pixels, a placeholder is decoded at.
const MAX_SIDE: u32 = 512;

/// Decodes `hash` to `width * height * 4` RGBA bytes.
pub fn decode(hash: &str, width: u32, height: u32) -> Result<Vec<u8>, MediaError> {
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(MediaError::Blurhash(format!(
            "size {width}x{height} is outside 1..={MAX_SIDE}"
        )));
    }
    ::blurhash::decode(hash, width, height, 1.0)
        .map_err(|err| MediaError::Blurhash(err.to_string()))
}

/// Handles `MediaCmd::DecodeBlurhash`: answers with the pixels or an error.
pub(super) async fn handle(
    request: RequestId,
    hash: String,
    width: u32,
    height: u32,
    ctx: &CoreCtx,
) {
    let decoded = tokio::task::spawn_blocking(move || decode(&hash, width, height)).await;
    match decoded {
        Ok(Ok(rgba)) => ctx.emit(Event::Media(MediaEvt::Blurhash {
            request,
            width,
            height,
            rgba,
        })),
        Ok(Err(err)) => {
            tracing::warn!(error = %err, "blurhash decode failed");
            ctx.error(Area::Media, Some(request), err.kind());
        }
        Err(err) => ctx.error(
            Area::Media,
            Some(request),
            ErrorKind::Other(err.to_string()),
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::broadcast;

    use super::*;
    use crate::test_util::{self, await_event};

    /// A blurhash of a small gradient, as produced by the blurhash reference encoder.
    const HASH: &str = "LEHV6nWB2yk8pyo0adR*.7kCMdnj";

    #[tokio::test]
    async fn blurhash_decodes_to_rgba_of_requested_size() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let request = RequestId::next();

        handle(request, HASH.to_owned(), 4, 3, &ctx).await;
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Media(MediaEvt::Blurhash { request: got, .. }) if *got == request)
        })
        .await;

        let Some(Event::Media(MediaEvt::Blurhash {
            width,
            height,
            rgba,
            ..
        })) = got
        else {
            panic!("no Blurhash event: {got:?}");
        };
        assert_eq!((width, height), (4, 3));
        assert_eq!(rgba.len(), 4 * 3 * 4);
        assert!(rgba.iter().skip(3).step_by(4).all(|alpha| *alpha == 255));
    }

    #[tokio::test]
    async fn blurhash_rejects_zero_size() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let request = RequestId::next();

        handle(request, HASH.to_owned(), 0, 3, &ctx).await;
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Error { area: Area::Media, request: Some(got), .. } if *got == request)
        })
        .await;

        let Some(Event::Error { kind, .. }) = got else {
            panic!("no Error event: {got:?}");
        };
        assert!(matches!(kind, ErrorKind::Other(_)), "{kind:?}");
    }

    #[tokio::test]
    async fn invalid_hash_reports_error() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let request = RequestId::next();

        handle(request, String::new(), 4, 3, &ctx).await;
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Error { area: Area::Media, request: Some(got), .. } if *got == request)
        })
        .await;

        let Some(Event::Error { kind, .. }) = got else {
            panic!("no Error event: {got:?}");
        };
        assert!(matches!(kind, ErrorKind::Other(_)), "{kind:?}");
    }

    #[test]
    fn decode_rejects_sizes_over_the_bound() {
        assert!(decode(HASH, MAX_SIDE + 1, 1).is_err());
        assert!(decode(HASH, 1, MAX_SIDE + 1).is_err());
        assert!(decode(HASH, MAX_SIDE, MAX_SIDE).is_ok());
    }
}
