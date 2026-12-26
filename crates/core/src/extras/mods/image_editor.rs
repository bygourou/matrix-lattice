//! The Image editor mod: it keeps the settings. The pictures never come here: they are
//! edited in the UI process (`ui_kit::image_edit`) and sent as any other attachment.

use std::sync::Arc;

use crate::api::extras::{ImageEditorCmd, ImageEditorEvt, ImageEditorSettings};
use crate::api::{Area, Event, RequestId};
use crate::ctx::CoreCtx;

use super::super::error::ExtrasError;
use super::super::features::StoreState;
use super::super::status;
use super::super::store::ModSettings;
use super::{Account, ModHooks};

/// Where the settings are stored.
const SETTINGS: ModSettings<ImageEditorSettings> = ModSettings::new("mod.image_editor.settings");

/// The state of the mod.
#[derive(Debug, Default)]
pub(in crate::extras) struct Mod {
    /// Held across a change or a read and its answer, and across the login push, so the settings
    /// leave in the order the store changed. Never hold it across a network request.
    order: tokio::sync::Mutex<()>,
}

impl ModHooks for Mod {
    async fn login(&self, account: &Account) {
        let _order = self.order.lock().await;
        if let Some(settings) = account
            .read("image-editor settings", |s| SETTINGS.read(s))
            .await
        {
            account.push(event(None, settings));
        }
    }

    fn logout(&self, ctx: &CoreCtx) {
        ctx.emit(event(None, ImageEditorSettings::default()));
    }
}

/// Handles a command of the mod.
pub(super) async fn handle(state: &Arc<StoreState>, cmd: ImageEditorCmd, ctx: &CoreCtx) {
    let _order = state.mods.image_editor.order.lock().await;
    match cmd {
        ImageEditorCmd::GetSettings { request } => {
            let result = status::for_account(state, ctx, |store| SETTINGS.read(store)).await;
            answer(request, result, ctx);
        }
        ImageEditorCmd::SetSettings { request, settings } => {
            let result = status::for_account(state, ctx, move |store| {
                SETTINGS.write(store, &settings)?;
                Ok(settings)
            })
            .await;
            answer(request, result, ctx);
        }
    }
}

/// The `Settings` event, answering `request` or pushed when it is `None`.
fn event(request: Option<RequestId>, settings: ImageEditorSettings) -> Event {
    ImageEditorEvt::Settings { request, settings }.into()
}

/// Emits the answer to a request, or the error the UI can show.
fn answer(request: RequestId, result: Result<ImageEditorSettings, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(settings) => ctx.emit(event(Some(request), settings)),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extras::extras_test::logged_in;

    fn changed() -> ImageEditorSettings {
        ImageEditorSettings {
            open_on_paste: true,
            pixelate: true,
        }
    }

    #[tokio::test]
    async fn settings_are_pushed_at_login_and_reset_at_logout() {
        let defaults = event(None, ImageEditorSettings::default());
        let mut account = logged_in().await;
        account.pushed(|event| *event == defaults).await;
        account
            .send(|request| ImageEditorCmd::SetSettings {
                request,
                settings: changed(),
            })
            .await;

        account.log_out();
        account.pushed(|event| *event == defaults).await;

        account.log_in().await;
        let stored = event(None, changed());
        account.pushed(|event| *event == stored).await;
    }
}
