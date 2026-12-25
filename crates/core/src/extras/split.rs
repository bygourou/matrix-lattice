//! The Split long messages settings (W11): the maximum length, whether the format is kept and
//! the optional counter. The handler in `mod.rs` only dispatches here.

use std::sync::Arc;

use crate::api::extras::{SPLIT_MAX_CHARS_MAX, SPLIT_MAX_CHARS_MIN, SplitSettings};
use crate::api::{Area, Event, ExtrasEvt, RequestId};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::StoreState;
use super::status;

/// Handles `ExtrasCmd::GetSplitSettings`: answers with the settings.
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let result = status::for_account(state, ctx, |store| store.split_settings()).await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::SetSplitSettings`: checks and stores the settings, then answers with them.
pub(super) async fn set(
    state: &Arc<StoreState>,
    request: RequestId,
    settings: SplitSettings,
    ctx: &CoreCtx,
) {
    let result = match check(&settings) {
        Ok(()) => {
            status::for_account(state, ctx, move |store| {
                store.set_split_settings(&settings)?;
                store.split_settings()
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Checks the settings: the maximum length is in the allowed range.
fn check(settings: &SplitSettings) -> Result<(), ExtrasError> {
    if settings.max_chars < SPLIT_MAX_CHARS_MIN || settings.max_chars > SPLIT_MAX_CHARS_MAX {
        return Err(ExtrasError::InvalidSplit(
            "the maximum length is outside the allowed range",
        ));
    }
    Ok(())
}

/// Emits the answer to a request, or the error the UI can show.
fn answer(request: RequestId, result: Result<SplitSettings, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(settings) => ctx.emit(Event::Extras(ExtrasEvt::SplitSettings {
            request,
            settings,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_are_4000_chars_keep_formatting_and_no_counter() {
        let settings = SplitSettings::default();
        assert_eq!(settings.max_chars, 4000);
        assert!(settings.keep_formatting);
        assert!(!settings.show_counter);
    }

    #[test]
    fn settings_round_trip_through_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let store =
            crate::extras::ExtrasStore::open(&dir.path().join("extras.sqlite"), "key").unwrap();
        assert_eq!(store.split_settings().unwrap(), SplitSettings::default());
        let saved = SplitSettings {
            max_chars: 2000,
            keep_formatting: false,
            show_counter: true,
        };
        store.set_split_settings(&saved).unwrap();
        assert_eq!(store.split_settings().unwrap(), saved);
    }

    #[test]
    fn out_of_range_lengths_are_refused() {
        let too_short = SplitSettings {
            max_chars: SPLIT_MAX_CHARS_MIN - 1,
            ..SplitSettings::default()
        };
        assert!(matches!(
            check(&too_short),
            Err(ExtrasError::InvalidSplit(_))
        ));
        let too_long = SplitSettings {
            max_chars: SPLIT_MAX_CHARS_MAX + 1,
            ..SplitSettings::default()
        };
        assert!(matches!(
            check(&too_long),
            Err(ExtrasError::InvalidSplit(_))
        ));
        let discord_limit = SplitSettings {
            max_chars: crate::api::extras::SPLIT_DISCORD_MAX_CHARS,
            ..SplitSettings::default()
        };
        assert!(check(&discord_limit).is_ok());
    }
}
