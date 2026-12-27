//! The mods with one file each (`mods/<mod>.rs`), and what the login and the logout ask of them.
//!
//! A mod is added by its line in [`mod_table!`] and its `mod` line: the table dispatches its
//! commands, keeps its state, applies its migrations, and calls its [`ModHooks`]. [`ModHooks::logout`]
//! has no default, so a mod that forgets to reset the UI at logout does not compile.

use std::future::Future;
use std::sync::Arc;

use crate::api::Event;
use crate::api::extras::{FeatureId, ModCmd};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::{self, StoreState};
use super::store::ExtrasStore;
use super::{choices, gif};

mod image_editor;
mod message_reminders;
mod room_folders;
mod room_tabs;
mod text_replace;
pub(super) mod translate;

/// What a mod does when the account changes. Implemented by the `Mod` struct of its file, which
/// also holds its in-memory state (`state.mods.<mod>`).
pub(super) trait ModHooks {
    /// The schema of the mod's own tables, one SQL text per version. Only append to a list that
    /// shipped: each store records how many of them it applied, under the module's name. Name the
    /// tables `mod_<module>_…`, so two mods never use the same one.
    const MIGRATIONS: &'static [&'static str] = &[];

    /// The account just logged in and its store is open: pushes what the UI shows, with
    /// [`Account::read`] and [`Account::push`], and starts the mod's tasks (`ctx.replace_task`).
    /// The mods run one after the other, so nothing here waits on the network. Not called when
    /// the store cannot be opened.
    fn login(&self, account: &Account) -> impl Future<Output = ()> + Send;

    /// The account logged out, or another one replaced it: pushes the empty state to the UI, and
    /// drops what the mod keeps in memory. Runs before the login of the next account, and even
    /// when the login was not called.
    fn logout(&self, ctx: &CoreCtx);

    /// The user switched `feature` (any of them) on or off, and the choice is stored. Two quick
    /// switches may call this in any order: read the stored choice (`feature_on`) again.
    fn feature_changed(
        &self,
        _account: &Account,
        _feature: FeatureId,
    ) -> impl Future<Output = ()> + Send {
        async {}
    }
}

/// The logged-in account a hook works for.
pub(super) struct Account {
    /// The state of the extras handler, for a task that outlives the hook and reaches the mod's
    /// own state (`state.mods.<mod>`).
    pub(super) state: Arc<StoreState>,
    /// The context of the core.
    pub(super) ctx: CoreCtx,
    /// The Matrix ID of the account.
    pub(super) user: String,
    /// The open store of the account.
    pub(super) store: Arc<ExtrasStore>,
}

impl Account {
    /// Runs `f` on a blocking thread with the store. A failure is logged with `what` and gives
    /// `None`: it skips the push of this mod only.
    pub(super) async fn read<T, F>(&self, what: &'static str, f: F) -> Option<T>
    where
        F: FnOnce(&ExtrasStore) -> Result<T, ExtrasError> + Send + 'static,
        T: Send + 'static,
    {
        let store = Arc::clone(&self.store);
        match features::blocking(move || f(&store)).await {
            Ok(value) => Some(value),
            Err(err) => {
                tracing::warn!(error = %err, "{what} unreadable at login");
                None
            }
        }
    }

    /// Sends an event to the UI, unless the account is no longer the logged-in one: its state must
    /// not show in the next session.
    pub(super) fn push(&self, event: impl Into<Event>) {
        if features::still_owner(&self.ctx, &self.user).is_ok() {
            self.ctx.emit(event.into());
        }
    }
}

/// Generates [`Mods`], [`handle`] and [`SCHEMAS`] from the rows.
macro_rules! mod_table {
    ($($module:ident $(: $variant:ident)?;)*) => {
        /// The state of every mod, and their hooks.
        #[derive(Debug, Default)]
        pub(super) struct Mods {
            $(pub(super) $module: $module::Mod,)*
        }

        impl Mods {
            /// Runs [`ModHooks::login`] of every mod, in the order of the table.
            pub(super) async fn login(&self, account: &Account) {
                $(self.$module.login(account).await;)*
            }

            /// Runs [`ModHooks::logout`] of every mod.
            pub(super) fn logout(&self, ctx: &CoreCtx) {
                $(self.$module.logout(ctx);)*
            }

            /// Runs [`ModHooks::feature_changed`] of every mod.
            pub(super) async fn feature_changed(&self, account: &Account, feature: FeatureId) {
                $(self.$module.feature_changed(account, feature).await;)*
            }
        }

        /// The migrations of every mod, with the name of its module.
        pub(super) const SCHEMAS: &[(&str, &[&str])] = &[
            $((stringify!($module), <$module::Mod as ModHooks>::MIGRATIONS),)*
        ];

        /// Gives a mod's command to its file.
        pub(super) async fn handle(state: &Arc<StoreState>, cmd: ModCmd, ctx: &CoreCtx) {
            match cmd {
                $($(ModCmd::$variant(cmd) => $module::handle(state, cmd, ctx).await,)?)*
            }
        }
    };
}

// One row per mod, in one line: `module: Variant;`, with the variant of its `ModCmd`. A mod older
// than `ModCmd` has its hooks only: `module;`. The module's name is in the stores (its schema): it
// never changes once the mod has a migration.
mod_table! {
    gif;
    text_replace: TextReplace;
    choices;
    message_reminders: MessageReminders;
    translate: Translate;
    image_editor: ImageEditor;
    room_folders: RoomFolders;
    room_tabs: RoomTabs;
}

#[cfg(test)]
mod tests {
    use crate::api::RequestId;
    use crate::api::extras::TextReplaceEvt;
    use crate::extras::extras_test::logged_in;

    use super::*;

    /// Never equal to a push of the login: those have no request.
    fn rules_event(request: RequestId) -> Event {
        TextReplaceEvt::Rules {
            request: Some(request),
            rules: Vec::new(),
        }
        .into()
    }

    #[tokio::test]
    async fn push_is_dropped_once_the_account_is_gone() {
        let test = logged_in().await;
        let account = Account {
            state: Arc::default(),
            ctx: test.ctx.clone(),
            user: "@someone.else:example.org".to_owned(),
            store: test.store().await,
        };
        let mut events = test.ctx.subscribe_events();
        let dropped = rules_event(RequestId::next());
        account.push(dropped.clone());
        let marker = rules_event(RequestId::next());
        test.ctx.emit(marker.clone());
        loop {
            let event = events.recv().await.unwrap();
            assert_ne!(event, dropped);
            if event == marker {
                break;
            }
        }
    }
}
