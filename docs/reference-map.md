# Reference map

Where a feature lives in the read-only references. **Grep this file for your feature;
don't read it whole.** Open only the file(s) on the matching line.

Roots (fetched by `tools/fetch-reference`, pinned in `docs/decisions.md` D14):
- element-web: `reference/element-web/` (paths below are relative to it; `aw/` =
  `apps/web/src/`, `ad/` = `apps/desktop/src/`, `sc/` = `packages/shared-components/src/`)
- Compound tokens + icons: `reference/compound-tokens/package/`
  (`assets/web/css/cpd-theme-{light,dark,light-hc,dark-hc}-{base,semantic}.css` = colour
  tokens, `cpd-common-*.css` = spacing/type/radii, `icons/*.svg` = 248 icons)
- elements-modding: `~/Desktop/allowed/Tools/elements-modding/patches/<id>/index.js` (W10 only)

## Auth
- Login form (password, SSO, QR) — `aw/components/structures/auth/Login.tsx`, `aw/components/views/auth/PasswordLogin.tsx`, `aw/components/views/auth/LoginWithQR.tsx`
- Login flow / client creation — `aw/Login.ts`
- Registration — `aw/components/structures/auth/Registration.tsx`, `aw/components/views/auth/RegistrationForm.tsx`
- Forgot password — `aw/components/structures/auth/ForgotPassword.tsx`, `aw/components/structures/auth/forgot-password/`
- SSO buttons — `aw/components/views/elements/SSOButtons.tsx`
- OIDC / next-gen auth — `aw/utils/oauth/` (authorize.ts, registerClient.ts, persistOAuthSettings.ts)
- Interactive auth (UIA) — `aw/components/structures/InteractiveAuth.tsx`, `aw/components/views/dialogs/InteractiveAuthDialog.tsx`
- Auth page shell / welcome — `aw/components/views/auth/AuthPage.tsx`, `aw/components/views/auth/Welcome.tsx`
- Soft logout — `aw/components/structures/auth/SoftLogout.tsx`
- Session lock (other tab) — `aw/components/structures/auth/SessionLockStolenView.tsx`
- Lifecycle (restore, login, logout) — `aw/Lifecycle.ts`, `aw/stores/LifecycleStore.ts`
- Session restore error — `aw/components/views/dialogs/SessionRestoreErrorDialog.tsx`
- Server picker — `aw/components/views/elements/ServerPicker.tsx`, `aw/components/views/dialogs/ServerPickerDialog.tsx`
- Top-level routing — `aw/components/structures/MatrixChat.tsx`

## Room list
- Panel / view — `aw/components/views/rooms/RoomListPanel/` (RoomListPanel.tsx, RoomListView.tsx, RoomListSearch.tsx)
- View models — `aw/viewmodels/room-list/` (RoomListViewModel.ts, RoomListItemViewModel.ts, RoomListHeaderViewModel.ts)
- Shared views — `sc/room-list/`
- Store, sections — `aw/stores/room-list-v3/RoomListStoreV3.ts`, `aw/stores/room-list-v3/section.ts`
- Filters / sorters — `aw/stores/room-list-v3/skip-list/filters/`, `aw/stores/room-list-v3/skip-list/sorters/`
- Room context menu — `aw/components/views/context_menus/RoomGeneralContextMenu.tsx`
- Room notification menu — `aw/components/views/context_menus/RoomNotificationContextMenu.tsx`
- Badge — `aw/components/views/rooms/NotificationBadge/`, `aw/viewmodels/room/notification-badge/`
- Quick switcher (spotlight) — `aw/components/views/dialogs/spotlight/SpotlightDialog.tsx`

## Spaces
- Space panel — `aw/components/views/spaces/SpacePanel.tsx`, `aw/components/views/spaces/SpaceTreeLevel.tsx`
- Space store — `aw/stores/spaces/SpaceStore.ts`, `aw/stores/spaces/flattenSpaceHierarchy.ts`
- Hierarchy / explore — `aw/components/structures/SpaceHierarchy.tsx`
- Space home — `aw/components/structures/SpaceRoomView.tsx`
- Create space — `aw/components/views/spaces/SpaceCreateMenu.tsx`, `aw/components/views/dialogs/CreateSubspaceDialog.tsx`
- Add rooms to space — `aw/components/views/dialogs/AddExistingToSpaceDialog.tsx`
- Space context menu — `aw/components/views/context_menus/SpaceContextMenu.tsx`
- Space settings — `aw/components/views/dialogs/SpaceSettingsDialog.tsx`, `aw/components/views/spaces/SpaceSettings*Tab.tsx`
- Threads activity centre — `aw/components/views/spaces/threads-activity-centre/`

## Timeline
- Room view container — `aw/components/structures/RoomView.tsx`
- Timeline panel — `aw/components/structures/TimelinePanel.tsx` (legacy), `aw/components/structures/NewTimelinePanel.tsx`, `aw/viewmodels/room/timeline/RoomTimelineViewModel.ts`
- Scrolling list — `aw/components/structures/MessagePanel.tsx`, `aw/components/structures/ScrollPanel.tsx`
- Event tile — `aw/components/views/rooms/EventTile.tsx`, `aw/components/views/rooms/EventTile/`, `aw/viewmodels/room/timeline/event-tile/`
- Type dispatch — `aw/events/EventTileFactory.tsx`
- Per-type bodies — `aw/components/views/messages/` (MBodyFactory, TextualBody, MVoiceMessageBody, MPollBody, MLocationBody…)
- Media bodies — `aw/viewmodels/message-body/` (Image, Video, AudioPlayer, File view models)
- Shared timeline views — `sc/room/timeline/` (EventTileView, ReadMarker, DateSeparatorView)
- Grouped membership (MELS) — `aw/components/views/elements/EventListSummary.tsx`, `aw/components/structures/grouper/`
- Read receipts — `aw/components/views/rooms/ReadReceiptGroup.tsx`, `aw/viewmodels/room/timeline/event-tile/EventTileReceiptState.ts`
- Jump to unread — `aw/components/views/rooms/TopUnreadMessagesBar.tsx`
- Date separators — `aw/viewmodels/room/timeline/DateSeparatorViewModel.tsx`
- Reactions — `aw/components/views/rooms/EventTile/ReactionsRowAdapter.tsx`, `aw/viewmodels/room/timeline/event-tile/reactions/`, `aw/components/views/emojipicker/ReactionPicker.tsx`
- Action bar — `aw/viewmodels/room/EventTileActionBarViewModel.ts`
- Message context menu — `aw/components/views/context_menus/MessageContextMenu.tsx`
- UTD — `aw/viewmodels/room/timeline/event-tile/body/DecryptionFailureBodyViewModel.ts`, `aw/DecryptionFailureTracker.ts`
- Redacted body — `aw/viewmodels/message-body/RedactedBodyViewModel.ts`
- Edit history — `aw/components/views/dialogs/MessageEditHistoryDialog.tsx`
- View source — `aw/components/structures/ViewSource.tsx`
- Thread summary — `aw/viewmodels/room/timeline/event-tile/ThreadSummaryViewModel.ts`
- Upload bar — `aw/components/structures/UploadBar.tsx`

## Composer
- Composer frame / buttons — `aw/components/views/rooms/MessageComposer.tsx`, `aw/components/views/rooms/MessageComposerButtons.tsx`
- Plain composer + editor model — `aw/components/views/rooms/BasicMessageComposer.tsx`, `aw/components/views/rooms/SendMessageComposer.tsx`, `aw/editor/` (model, parts, serialize, history)
- Edit composer — `aw/components/views/rooms/EditMessageComposer.tsx`
- WYSIWYG — `aw/components/views/rooms/wysiwyg_composer/`, `aw/components/views/rooms/MessageComposerFormatBar.tsx`
- Autocomplete — `aw/autocomplete/` (Autocompleter.ts, User/Room/Emoji/Command/Space/NotifProvider), `aw/components/views/rooms/Autocomplete.tsx`
- Emoji picker — `aw/emojipicker/EmojiPickerWithRecents.tsx`, `aw/emojipicker/recent.ts`
- Slash commands — `aw/slash-commands/` (SlashCommands.tsx, command.ts), `aw/components/views/dialogs/SlashCommandHelpDialog.tsx`
- Pills / mentions — `aw/components/views/elements/Pill.tsx`, `aw/renderer/pill.tsx`
- Drafts — `aw/DraftCleaner.ts`, `aw/components/views/rooms/SendMessageComposer.tsx`
- Upload — `aw/ContentMessages.ts`, `aw/components/views/dialogs/UploadConfirmDialog.tsx`
- URL preview — `aw/viewmodels/composer/MessageComposerUrlPreviewViewModel.ts`
- Voice recording — `aw/components/views/rooms/VoiceRecordComposerTile.tsx`, `aw/stores/VoiceRecordingStore.ts`

## Right panel
- Container / store — `aw/components/structures/RightPanel.tsx`, `aw/stores/right-panel/RightPanelStore.ts`
- Room summary — `aw/components/views/right_panel/RoomSummaryCardView.tsx`
- Member list — `aw/components/views/rooms/MemberList/`, `aw/stores/MemberListStore.ts`
- Member info — `aw/components/views/right_panel/UserInfo.tsx`, `aw/components/views/right_panel/user_info/`
- Files — `aw/components/structures/FilePanel.tsx`
- Pinned — `aw/components/views/right_panel/PinnedMessagesCard.tsx`, `aw/components/views/rooms/PinnedMessageBanner.tsx`
- Threads — `aw/components/structures/ThreadPanel.tsx`, `aw/components/structures/ThreadView.tsx`
- Notifications panel — `aw/components/structures/NotificationPanel.tsx`

## Dialogs
- Create room — `aw/components/views/dialogs/CreateRoomDialog.tsx`, `aw/createRoom.ts`
- Invite / start DM — `aw/components/views/dialogs/InviteDialog.tsx`, `aw/components/views/dialogs/invite/`
- Forward — `aw/components/views/dialogs/ForwardDialog.tsx`
- Report — `aw/components/views/dialogs/ReportEventDialog.tsx`, `aw/components/views/dialogs/ReportRoomDialog.tsx`
- Share — `aw/components/views/dialogs/ShareDialog.tsx`
- Leave — `aw/utils/leave-behaviour.ts`, `aw/components/views/dialogs/LeaveSpaceDialog.tsx`
- Logout — `aw/components/views/dialogs/LogoutDialog.tsx`
- Base / error / text input — `aw/components/views/dialogs/{BaseDialog,ErrorDialog,TextInputDialog}.tsx`

## Settings
- User settings — `aw/components/views/dialogs/UserSettingsDialog.tsx`, tabs in `aw/components/views/settings/tabs/user/`
- Room settings — `aw/components/views/dialogs/RoomSettingsDialog.tsx`, tabs in `aw/components/views/settings/tabs/room/`
- Setting definitions + labs — `aw/settings/Settings.tsx`, `aw/settings/UIFeature.ts`
- Levels / store — `aw/settings/SettingsStore.ts`, `aw/settings/SettingLevel.ts`, `aw/settings/handlers/`
- `im.vector.web.settings` — `aw/settings/handlers/AccountSettingsHandler.ts`

## Crypto
- Settings tabs — `aw/components/views/settings/tabs/user/EncryptionUserSettingsTab.tsx`, `aw/components/views/settings/encryption/`
- Recovery dialogs — `aw/components/views/dialogs/security/`
- Post-login setup — `aw/components/structures/auth/CompleteSecurity.tsx`, `aw/stores/SetupEncryptionStore.ts`, `aw/stores/InitialCryptoSetupStore.ts`
- Verification — `aw/verification.ts`, `aw/components/views/verification/`, `aw/components/views/right_panel/VerificationPanel.tsx`
- Verification toasts / dialogs — `aw/components/views/toasts/VerificationRequestToast.tsx`, `aw/components/views/dialogs/IncomingSasDialog.tsx`
- QR — `aw/components/views/elements/crypto/VerificationQRCode.tsx`
- Banners logic (verify, recovery) — `aw/device-listener/DeviceListener.ts`
- Shields — `aw/components/views/rooms/E2EIcon.tsx`, `aw/viewmodels/room/timeline/event-tile/EventTileE2eViewModel.ts`

## Notifications
- Notifier — `aw/Notifier.ts`
- Push rules — `aw/notifications/` (VectorPushRulesDefinitions.ts, PushRuleVectorState.ts, ContentRules.ts)
- Room/space unread state — `aw/stores/notifications/`
- Settings UI — `aw/components/views/settings/Notifications.tsx`

## Search
- UI — `aw/components/structures/RoomSearchView.tsx`, `aw/components/views/rooms/SearchResultTile.tsx`
- Logic (server + local) — `aw/Searching.ts`
- Event index (seshat) — `aw/indexing/EventIndex.ts`, `ad/seshat.ts`, `aw/components/views/settings/EventIndexPanel.tsx`

## HTML / text
- Sanitiser allow-list — `aw/HtmlUtils.tsx`
- Markdown — `aw/Markdown.ts`
- Linkify — `aw/Linkify.ts`, `aw/linkify-matrix.ts`
- Code blocks — `aw/components/views/messages/CodeBlock.tsx`
- Spoiler — `aw/components/views/elements/Spoiler.tsx`

## Theme
- Tokens: see Compound root above (no compound package in element-web)
- Theme loader / custom themes — `aw/theme.ts`
- Theme files — `apps/web/res/themes/`
- Global CSS — `apps/web/res/css/_common.pcss`, `apps/web/res/css/_font-sizes.pcss`
- Theme picker — `aw/components/views/settings/ThemeChoicePanel.tsx`

## Keyboard / i18n
- Key bindings — `aw/KeyBindingsDefaults.ts`, `aw/accessibility/KeyboardShortcuts.ts`
- Strings — `aw/i18n/strings/en_EN.json` (41 locales alongside)
- Language handling — `aw/languageHandler.ts`

## Desktop (Electron)
- Main process — `ad/electron-main.ts`
- Tray — `ad/tray.ts`; badge — `ad/badge.ts`; menus — `ad/vectormenu.ts`
- Settings / config — `ad/settings.ts`, `ad/config.ts`
- Seshat — `ad/seshat.ts`, `ad/seshat-index.ts`
- Deep links / OIDC redirect — `ad/protocol.ts`
- Updater — `ad/updater.ts`
- Secrets (keytar / safeStorage) — `ad/store.ts`
- Spellcheck — `ad/spellcheck.ts`
- Links / new windows — `ad/webcontents-handler.ts`
- Close-to-tray — `ad/window-close.ts`
- Notifications: no desktop module, the web `aw/Notifier.ts` is used
- Packaging metadata — `apps/desktop/electron-builder.ts`
