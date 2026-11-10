//! Entries contributed by W10. Owned by W10.

use iced::Element;

use super::{ExtCtx, Extension, SettingsScope, SettingsTarget};
use crate::screens::extras::settings;

/// Registers the W10 entries in the extension registries.
pub fn register(extensions: &mut super::Extensions) {
    extensions.settings_tabs.register(Box::new(FeaturesTab));
}

/// The Features page of the user settings' Extensions tab.
struct FeaturesTab;

impl Extension<SettingsTarget> for FeaturesTab {
    fn key(&self) -> &'static str {
        "w10.features"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        target: &SettingsTarget,
    ) -> Option<Element<'a, crate::app::Message>> {
        match target.scope {
            SettingsScope::User => {
                Some(settings::view(ctx.extras).map(crate::app::Message::Extras))
            }
            SettingsScope::Room(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::Extensions;
    use crate::screens::{call, extras};
    use lattice_core::api::RoomId;

    #[test]
    fn settings_tab_registered_for_user_scope_only() {
        let extensions = Extensions::new();
        assert!(extensions.settings_tabs.keys().contains(&"w10.features"));

        let extras: extras::State = Default::default();
        let call: call::State = Default::default();
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        let user = SettingsTarget {
            scope: SettingsScope::User,
        };
        let room = SettingsTarget {
            scope: SettingsScope::Room(RoomId::from("!room:example.org")),
        };
        let user_views = extensions.settings_tabs.views(&ctx, &user);
        let room_views = extensions.settings_tabs.views(&ctx, &room);
        assert_eq!(user_views.len(), 1);
        assert_eq!(room_views.len(), 0);
    }
}
