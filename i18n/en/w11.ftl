# W11 strings (Fluent), feature lane. Reuse element-web key names (docs/rules/ui.md).
w11-spaces-page-failed = Could not load more rooms.
w11-upgrade-invites-failed = { $count ->
    [one] 1 member could not be invited to the new room
   *[other] { $count } members could not be invited to the new room
}
w11-spaces-retry = Retry
w11-spaces-loading-more = Loading…
w11-spaces-remove = Remove
w11-spaces-removing = Removing…
w11-spaces-remove-failed = Could not remove this room. Try again.
w11-spaces-add-existing = Add existing room
w11-spaces-add-title = Add existing rooms
w11-spaces-add-dms = Direct messages
w11-spaces-add-filter = Filter by name
w11-spaces-add-none = No room to add.
w11-spaces-add = Add
w11-spaces-add-failed = Some rooms could not be added. Try again.
w11-spaces-create-title = Create a space
w11-spaces-create-name = Name
w11-spaces-create-name-required = Please enter a name for the space
w11-spaces-create-topic = Description
w11-spaces-create-public = Public
w11-spaces-create-private = Private
w11-spaces-create-confirm = Create
w11-spaces-create-creating = Creating…
w11-spaces-create-failed = Could not create the space. Try again.
w11-spaces-create-back = Back
w11-spaces-create-next = Next
w11-spaces-create-alias = Address
w11-spaces-create-alias-placeholder = e.g. my-space
w11-spaces-create-room-general = General
w11-spaces-create-room-random = Random
w11-spaces-create-room-support = Support
w11-spaces-create-rooms-public = What are some things you want to discuss in { $space }?
w11-spaces-create-rooms-private = What projects are your team working on?
w11-spaces-create-rooms-description = You can add more rooms to the space later, including existing rooms.
w11-account-loading = Loading…
w11-account-load-failed = Could not load your account. Try again.
w11-account-retry = Try again
w11-account-cancel = Cancel
w11-account-saving = Saving…
w11-account-profile-title = Profile
w11-account-name-label = Display name
w11-account-name-placeholder = Not set
w11-account-name-save = Save
w11-account-name-failed = Could not change the display name. Try again.
w11-account-avatar-change = Change picture
w11-account-avatar-remove = Remove picture
w11-account-avatar-failed = Could not change the picture. Try again.
w11-account-avatar-pick-title = Choose a picture
w11-account-emails-title = Email addresses
w11-account-phones-title = Phone numbers
w11-account-emails-none = No email address on this account.
w11-account-emails-refresh-failed = Could not refresh the list of addresses.
w11-account-email-remove = Remove
w11-account-email-remove-ask = Remove { $address } from this account?
w11-account-email-removing = Removing…
w11-account-email-remove-failed = Could not remove this address. Try again.
w11-account-email-add-label = Add an email address
w11-account-email-placeholder = name@example.org
w11-account-email-add = Add
w11-account-email-invalid = Enter a valid email address.
w11-account-email-add-failed = Could not send the validation link. Try again.
w11-account-email-sent = We sent a link to { $address }. Click it, then enter your password to add the address.
w11-account-email-password-label = Password
w11-account-email-confirm = Add address
w11-account-email-confirm-failed = Could not add the address. Try again.
w11-account-password-title = Change password
w11-account-password-current = Current password
w11-account-password-new = New password
w11-account-password-repeat = Repeat the new password
w11-account-password-change = Change password
w11-account-password-mismatch = The new passwords do not match.
w11-account-password-wrong = Incorrect password
w11-account-password-changed = Password changed. Your other devices were signed out.
w11-account-password-failed = Could not change the password. Try again.
w11-account-deactivate-title = Deactivate account
w11-account-deactivate-text = Deactivating is permanent: you cannot sign in again, and the account cannot be reactivated.
w11-account-deactivate-erase = Also ask the server to erase the messages I sent
w11-account-deactivate-start = Deactivate account
w11-account-deactivate-password-label = Password
w11-account-deactivate-confirm = Deactivate my account
w11-account-deactivate-failed = Could not deactivate the account. Try again.
w11-panel-threads = Threads
w11-panel-threads-loading = Loading threads…
w11-panel-threads-failed = Failed to load threads
w11-panel-threads-empty = No threads in this room
w11-panel-threads-empty-hint = A thread starts when someone replies to a message
w11-panel-threads-open = Open thread
w11-panel-threads-all = All threads
w11-panel-threads-mine = My threads
w11-panel-threads-mine-empty = You haven't replied to any thread yet.
w11-panel-threads-unread = Unread replies
w11-panel-files = Files
w11-panel-files-loading = Loading files…
w11-panel-files-failed = Failed to load files
w11-panel-files-empty = No files in this room
w11-panel-files-empty-hint = Files and images shared in the room appear here
w11-panel-files-save = Save file
w11-panel-polls = Polls
w11-polls-loading = Loading polls…
w11-polls-failed = Failed to load polls
w11-polls-filter-active = Active polls
w11-polls-filter-past = Past polls
w11-polls-empty-active = There are no active polls
w11-polls-empty-past = There are no past polls
w11-polls-empty-window-active = There are no active polls for the past { $days } days
w11-polls-empty-window-past = There are no past polls for the past { $days } days
w11-polls-load-window = Load more polls
w11-polls-row-label = { $question }, { $date }
w11-panel-ignore = Ignore
w11-panel-unignore = Stop ignoring
w11-user-settings-tab-security = Security & Privacy
w11-security-title = Ignored users
w11-security-explain = Messages from these users are hidden. Stop ignoring someone to see their messages again.
w11-security-loading = Loading ignored users…
w11-security-empty = You have no ignored users.
w11-security-load-failed = The ignored users could not be loaded.
w11-security-retry = Try again
w11-security-unignore = Unignore
w11-security-unignoring = Unignoring…
w11-security-unignore-failed = The user could not be unignored. Try again.
w11-security-search-title = Message search
w11-security-search-explain = Securely cache encrypted messages locally for them to appear in search results.
w11-security-search-toggle = Enable message search in encrypted rooms
w11-security-search-off = If disabled, messages from encrypted rooms won't appear in search results.
w11-security-search-loading = Loading message search status…
w11-security-search-load-failed = The message search status could not be loaded.
w11-security-search-save-failed = The setting could not be saved. Try again.
w11-security-search-indexing = Indexing messages: { $done } out of { $total } rooms.
w11-security-search-idle = Not currently indexing messages for any room.
w11-security-search-stats = Indexed rooms: { $rooms }. Space used: { $size }.
w11-security-search-size-kb = { $value } KB
w11-security-search-size-mb = { $value } MB
w11-security-search-unreadable = The search index cannot be opened, so messages cannot be searched. Reset it to build it again.
w11-security-search-reset = Reset search index
w11-security-search-reset-failed = The search index could not be reset. Try again.
w11-security-search-reset-warning = Resetting deletes the search index of this device. Messages are indexed again afterwards, which can take a while.
w11-security-search-reset-confirm = Reset
w11-security-cancel = Cancel
w11-logger-cancel-clear = Cancel
w11-security-search-restart = The search index will be deleted when { $brand } restarts.
w11-security-advanced = Advanced
w11-security-bulk-title = Bulk options
w11-security-bulk-accept = Accept all { $count ->
    [one] 1 invite
   *[other] { $count } invites
}
w11-security-bulk-decline = Reject all { $count ->
    [one] 1 invite
   *[other] { $count } invites
}
w11-security-bulk-decline-warning = Rejected invites are removed. The people who sent them are not ignored.
w11-security-bulk-decline-confirm = Reject
w11-security-bulk-working = Answering the invites…
w11-security-bulk-failed = { $count ->
    [one] One invite could not be answered.
   *[other] { $count } invites could not be answered.
}
w11-notif-emails-failed = Could not load the email addresses.
w11-user-settings-tab-encryption = Encryption
w11-encryption-title = Encryption
w11-encryption-loading = Loading encryption status…
w11-encryption-device-title = This device
w11-encryption-device-verified = This device is verified.
w11-encryption-device-unverified = This device is not verified. Verify it to mark it as trusted.
w11-encryption-verify = Verify this device
w11-encryption-recovery-title = Recovery
w11-encryption-recovery-enabled = Recovery is on. This device has your encryption keys.
w11-encryption-recovery-disabled = Recovery is off. Set it up to get your encryption keys back if you lose your devices.
w11-encryption-recovery-incomplete = Recovery is on, but this device does not have your encryption keys yet.
w11-encryption-backup-enabled = Key backup is on.
w11-encryption-backup-working = Key backup is being set up…
w11-encryption-backup-downloading = Keys are being downloaded from the key backup…
w11-encryption-backup-uploading = Backing up keys: { $uploaded } of { $total }
w11-encryption-backup-disabled = Key backup is off.
w11-encryption-set-up-recovery = Set up recovery
w11-encryption-enter-key = Enter recovery key
w11-encryption-change-key = Change recovery key
w11-encryption-turn-off = Turn off recovery
w11-encryption-turn-off-warning = Turning off recovery deletes your encrypted key storage on the server. You will not be able to get your keys back from it.
w11-encryption-turn-off-confirm = Confirm
w11-encryption-turn-off-busy = Turning off…
w11-encryption-turn-off-cancel = Cancel
w11-encryption-turn-off-failed = Recovery could not be turned off. Try again.
w11-encryption-advanced-title = Advanced
w11-encryption-reset-warning = Reset only if you have lost all your devices and your recovery key. Resetting deletes your key backup.
w11-encryption-reset = Reset cryptographic identity
w11-encryption-exclude-insecure = Exclude insecure devices
w11-encryption-exclude-insecure-caption = Takes effect at the next login or start of the app.
w11-encryption-exclude-failed = The setting could not be saved. Try again.
w11-encryption-not-set-up = Cross-signing is not set up for this account yet. Set up recovery to create your encryption keys and their backup.
w11-encryption-exclude-loading = Loading the setting…
w11-encryption-exclude-read-failed = The setting could not be read. Open this tab again to retry.
w11-encryption-passphrase = Passphrase
w11-encryption-passphrase-confirm = Confirm passphrase
w11-encryption-passphrase-mismatch = The passphrases do not match.
w11-encryption-export-title = Export room keys
w11-encryption-export-help = Saves the keys of your encrypted messages to a file, protected by a passphrase. Keep both the file and the passphrase safe.
w11-encryption-export-submit = Export
w11-encryption-export-failed = The room keys could not be exported. Try again.
w11-encryption-export-save-title = Save the room keys
w11-encryption-keys-exported = Keys exported
w11-encryption-import-title = Import room keys
w11-encryption-import-help = Loads the room keys from a file exported from another client, with its passphrase.
w11-encryption-import-choose = Choose file…
w11-encryption-import-pick-title = Choose the room keys file
w11-encryption-import-file = File: { $file }
w11-encryption-import-submit = Import
w11-encryption-import-failed = The room keys could not be imported. Check the passphrase and try again.
w11-encryption-keys-imported = Imported { $imported } of { $total } keys
w11-user-settings-tab-sessions = Sessions
w11-sessions-title = Devices
w11-sessions-explain = Verify your devices and remove any you don't recognise or no longer use.
w11-sessions-loading = Loading devices…
w11-sessions-load-failed = The devices could not be loaded.
w11-sessions-retry = Try again
w11-sessions-current-title = Current device
w11-sessions-other-title = Other devices
w11-sessions-id = Device ID: { $id }
w11-sessions-last-activity = Last activity: { $time }
w11-sessions-ip = IP address: { $ip }
w11-sessions-verified = Verified
w11-sessions-unverified = Unverified
w11-sessions-rename = Rename
w11-sessions-remove = Remove
w11-sessions-rename-title = Rename device
w11-sessions-rename-caption = Please be aware that device names are also visible to people you communicate with.
w11-sessions-rename-save = Save
w11-sessions-rename-saving = Saving…
w11-sessions-rename-cancel = Cancel
w11-sessions-rename-failed = Failed to set device name
w11-sessions-sign-out-selected = Sign out selected ({ $count })
w11-sessions-sign-out-all = Remove all other devices ({ $count })
w11-sessions-sign-out-title = Confirm removing these devices
w11-sessions-sign-out-explain = Enter your account password to remove the selected devices.
w11-sessions-password = Password
w11-sessions-sign-out-confirm = Confirm
w11-sessions-sign-out-busy = Removing…
w11-sessions-sign-out-cancel = Cancel
w11-sessions-wrong-password = Incorrect password
w11-sessions-sign-out-failed = The devices could not be removed. Try again.
w11-sessions-no-sessions = No devices found.
w11-sessions-manage-explain = Your account provider manages these devices.
w11-sessions-manage = Manage
w11-sessions-link-start = Link new device
w11-sessions-link-explain = Use a QR code to sign in to another device and set up secure messaging.
w11-sessions-link-button = Show QR code
w11-sessions-link-approval-title = Approve the sign-in with your account provider
w11-sessions-link-approval-body = Open the approval page, approve the sign-in there, then come back here.
w11-sessions-link-approval-open = Open the approval page
w11-sessions-link-approved = I approved the sign-in
w11-sessions-link-done = The new device is signed in.
w11-sessions-link-close = Close
w11-sessions-link-needs-cross-signing = Set up encryption (cross-signing) on this device first
w11-sessions-link-unsupported = This homeserver does not support linking a device by QR code
w11-sessions-link-failed = The new device could not be linked. Try again.
w11-user-settings-tab-preferences = Preferences
w11-user-settings-tab-sidebar = Sidebar
w11-user-settings-tab-labs = Labs
w11-user-settings-tab-help = Help & About
w11-help-title = Help & About
w11-help-versions = Versions
w11-help-version = { $brand } version: { $version }
w11-help-legal = Attributions
w11-help-faq = FAQ
w11-help-source-code = Source code
w11-help-report-issue = Report an issue
w11-help-keyboard-shortcuts = Keyboard shortcuts
w11-help-licence-section = Legal
w11-help-licence = { $brand } is free software under the GNU Affero General Public License v3.0.
w11-help-licence-link = Read the full licence
w11-help-advanced = Advanced
w11-help-homeserver = Homeserver: { $url }
w11-labs-group = Developer
w11-labs-developer-mode = Developer mode
w11-labs-show-hidden-events = Show hidden events in timeline
w11-labs-load-failed = Could not read these settings. Select the tab again to retry.
w11-labs-dehydrated-devices = Dehydrated devices
w11-labs-dehydrated-hint = Lets this account receive room keys while all your devices are offline. Takes effect at the next recovery key entry.
w11-labs-dehydrated-started = The dehydrated device is set up.
w11-labs-dehydrated-stopped = The dehydrated device is removed.
w11-labs-dehydrated-unsupported = This homeserver does not support it.
w11-labs-dehydrated-failed = Could not set up the dehydrated device.
w11-user-settings-tab-desktop = Desktop
w11-desktop-group-startup = Start-up and window behaviour
w11-desktop-group-spell = Spell check
w11-desktop-autostart = Open { $brand } when you log in to your computer
w11-desktop-autostart-unreadable = Could not read whether { $brand } starts at login.
w11-desktop-autostart-failed = Could not change whether { $brand } starts at login. Try again.
w11-desktop-start-minimised = Start minimised
w11-desktop-tray = Show tray icon and minimise window to it on close
w11-desktop-tray-unavailable = No tray is available on this desktop, so closing the window quits.
w11-desktop-app-menu = Show { $brand } in the app menu
w11-desktop-hardware-acceleration = Enable hardware acceleration
w11-desktop-hardware-restart = The graphics renderer changes when { $brand } restarts.
w11-desktop-spell-check = Allow spell check
w11-desktop-no-dictionaries = No spell check dictionaries are installed on this system.
w11-desktop-load-failed = Could not read these settings. Select the tab again to retry.
w11-desktop-save-failed = Could not save the change. Try again.
w11-desktop-group-network = Network
w11-desktop-proxy-label = Network proxy
w11-desktop-proxy-help = An http, https or socks5 proxy address. Leave empty to use the system proxy settings.
w11-desktop-proxy-save = Save proxy
w11-desktop-proxy-invalid = This is not a valid proxy address.
w11-desktop-proxy-scheme = Use an http, https, socks5 or socks5h proxy address. { $scheme } is not supported.
w11-desktop-proxy-restart = The proxy is used for the connection once { $brand } restarts.
w11-user-settings-tab-voice = Voice & Video
w11-voice-group = Devices
w11-voice-microphone = Microphone
w11-voice-speaker = Speaker
w11-voice-camera = Camera
w11-voice-default = System default
w11-voice-unavailable = Not connected
w11-voice-load-failed = Could not read these settings. Select the tab again to retry.
w11-voice-looking = Looking for devices…
w11-voice-unsupported = This build cannot list these devices.
w11-voice-failed = Could not list the devices. Try again.
w11-voice-none = No devices found.
w11-voice-save-failed = Could not save the change. Try again.
w11-voice-refresh = Refresh devices
w11-preferences-loading = Loading preferences…
w11-preferences-load-failed = The preferences could not be loaded.
w11-preferences-retry = Try again
w11-preferences-language = Language
w11-preferences-error = Could not save the change. Try again.
w11-preferences-section-spaces = Spaces
w11-preferences-all-rooms-in-home = Show all rooms in Home
w11-preferences-section-keyboard = Keyboard shortcuts
w11-preferences-ctrl-f = Use Ctrl + F to search timeline
w11-preferences-section-time = Displaying time
w11-preferences-twelve-hour = Show timestamps in 12 hour format (e.g. 2:30pm)
w11-preferences-always-timestamps = Always show message timestamps
w11-preferences-section-presence = Presence
w11-preferences-presence-explain = Share your activity and status with others.
w11-preferences-read-receipts = Send read receipts
w11-preferences-typing = Send typing notifications
w11-preferences-section-composer = Composer
w11-preferences-auto-emoji = Automatically replace plain text Emoji
w11-preferences-markdown = Enable Markdown
w11-preferences-suggest-emoji = Enable Emoji suggestions while typing
w11-preferences-ctrl-enter = Use Ctrl + Enter to send a message
w11-preferences-surround = Surround selected text when typing special characters
w11-preferences-trailing-colon = Insert a trailing colon after user mentions at the start of a message
w11-preferences-section-code = Code blocks
w11-preferences-syntax-detect = Enable automatic language detection for syntax highlighting
w11-preferences-expand-code = Expand code blocks by default
w11-preferences-line-numbers = Show line numbers in code blocks
w11-preferences-section-link-previews = Link previews
w11-preferences-link-previews-explain = Shows information about links underneath messages
w11-preferences-url-previews = Enable previews
w11-preferences-url-previews-e2ee = Enable previews in encrypted rooms
w11-preferences-section-media = Images, GIFs and videos
w11-preferences-autoplay-gifs = Autoplay GIFs
w11-preferences-autoplay-video = Autoplay videos
w11-preferences-section-timeline = Timeline
w11-preferences-show-typing = Show typing notifications
w11-preferences-show-redactions = Show a placeholder for removed messages
w11-preferences-show-read-receipts = Show read receipts sent by other users
w11-preferences-show-join-leaves = Show join/leave messages (invites/removes/bans unaffected)
w11-preferences-show-displayname = Show display name changes
w11-preferences-show-chat-effects = Show chat effects (animations when receiving e.g. confetti)
w11-preferences-show-avatar-changes = Show profile picture changes
w11-preferences-show-pill-avatar = Show avatars in user, room and event mentions
w11-preferences-big-emoji = Enable big emoji in chat
w11-preferences-scroll-on-send = Jump to the bottom of the timeline when you send a message
w11-preferences-section-directory = Room directory
w11-preferences-nsfw = Show NSFW content
w11-preferences-section-general = General
w11-preferences-prompt-invite = Prompt before sending invites to potentially invalid matrix IDs
w11-sidebar-title = Spaces to show
w11-sidebar-explain = Spaces are ways to group rooms and people. Alongside the spaces you're in, you can use some pre-built ones too.
w11-sidebar-home-title = Home
w11-sidebar-home-explain = Home is useful for getting an overview of everything.
w11-sidebar-all-rooms = Show all rooms
w11-sidebar-all-rooms-explain = Show all your rooms in Home, even if they're in a space.

# Composer format bar (F14b), from element-web composer|mode_rich_text, mode_plain, format_*.
w11-composer-mode-rich-text = Show formatting
w11-composer-mode-plain = Hide formatting
w11-composer-save = Save
w11-composer-format-bold = Bold
w11-composer-format-italics = Italics
w11-composer-format-strikethrough = Strikethrough
w11-composer-format-inline-code = Code
w11-composer-format-quote = Quote
w11-composer-format-insert-link = Insert link

# Rich text composer (F66b): the mode button and the rich format bar, from element-web composer|format_*
# and wysiwyg_composer. Remove links has no Element string.
w11-composer-rich-mode-toggle = Rich text editor
w11-composer-format-underline = Underline
w11-composer-format-code-block = Code block
w11-composer-format-ordered-list = Numbered list
w11-composer-format-unordered-list = Bulleted list
w11-composer-format-indent = Indent increase
w11-composer-format-unindent = Indent decrease
w11-composer-format-remove-links = Remove links

# Room list context menu (F14b), from element-web common|settings.
w11-room-list-menu-settings = Settings

# Room list header (D2): the icon button of the sort menu, labelled like Element's room options.
w11-room-list-options = Room options
w11-room-list-search = Search

# Space settings (F13d), from element-web room_settings|access and room_settings|visibility.
w11-room-settings-tab-visibility = Visibility
w11-room-settings-access-title = Access
w11-room-settings-access-private = Private (invite only)
w11-room-settings-access-public = Public
w11-room-settings-preview = Preview space
w11-room-settings-preview-description = Allow people to preview your space before they join.
w11-space-settings-title = Settings - { $name }
w11-spaces-move-up = Move up
w11-spaces-move-down = Move down

# Message actions (F15b), from element-web timeline|context_menu, action|forward, forward|*,
# timeline|context_menu|view_source and report_content|*.
w11-action-forward = Forward
w11-action-pin = Pin
w11-action-unpin = Unpin
w11-action-view-source = View source
w11-action-report = Report
w11-action-copy-image = Copy image
w11-action-save-image = Save image
w11-image-copy-failed = Could not copy the image. Try again.
w11-action-edit-history = View edit history
w11-forward-title = Forward message
w11-forward-filter-placeholder = Search for rooms
w11-forward-send = Send
w11-forward-sending = Sending
w11-forward-sent = Sent
w11-forward-failed = Failed to send
w11-forward-no-results = No results found
w11-source-title = View source
w11-source-room-id = Room ID: { $id }
w11-source-event-id = Event ID: { $id }
w11-source-loading = Loading source
w11-source-unavailable = Source unavailable
w11-edit-history-title = Message edits
w11-edit-history-loading = Loading edits
w11-edit-history-error = Failed to load the edit history
w11-edit-history-retry = Retry
w11-edit-history-original = Original
w11-report-title = Report
w11-report-description = Reporting this message will send its unique 'event ID' to your account provider. If messages in this chat are encrypted, your account provider will not be able to read the message text or view any files or images.
w11-report-reason = Reason
w11-report-ignore-user = Ignore user
w11-report-ignore-help = Check if you want to hide all current and future messages from this user.
w11-report-send = Send report
w11-report-cancel = Cancel
w11-report-missing-reason = Please fill why you're reporting.
w11-report-failed = Failed to send the report
w11-report-room-title = Report room
w11-report-room-description = Report this chat to your account provider. If the messages are encrypted, your account provider will not be able to read them.
w11-report-room-reason = Describe the reason
w11-report-room-leave = Leave room
w11-report-user-title = Report user
w11-report-user-description = Report this user to your account provider.
w11-report-user-unsupported = Your server does not support reporting users.
w11-room-list-menu-report = Report room
w11-panel-report-room = Report room
w11-panel-report-user = Report

# Search (F16)
w11-search-open = Search messages
w11-search-title = Search
w11-search-placeholder = Search messages
w11-search-close = Close search
w11-search-scope-room = This room
w11-search-scope-all = All rooms
w11-search-idle = Type a query and press Enter to search.
w11-search-loading = Searching
w11-search-failed = The search failed
w11-search-no-results = No messages found
w11-search-loading-more = Loading more results
w11-search-retry = Retry
w11-search-load-more = Load more
w11-search-index-disabled = Local index off: encrypted messages are not searched
w11-search-index-idle = Local index up to date
w11-search-index-crawling = Indexing history: { $done } of { $total } rooms
w11-search-index-unreadable = Local index unreadable
w11-search-index-turn-on = Turn on in Settings

# Notifications panel (F18b), from element-web NotificationPanel.tsx.
w11-notif-title = Notifications
w11-notif-empty-heading = You're all caught up
w11-notif-empty-description = You have no visible notifications.
w11-notif-loading = Loading notifications…
w11-notif-failed = Failed to load notifications
w11-notif-row-label = { $room } — { $sender }: { $body }
w11-notif-filter-all = All
w11-notif-filter-mentions = Mentions
w11-notif-empty-mentions = You have no mentions.
w11-space-move-failed = Failed to move space
w11-space-rooms-failed = Could not create { $names }

# Slash commands (F19b): descriptions and usage lines, from element-web en_EN.json (slash_command).
w11-slash-shrug = Prepends ¯\_(ツ)_/¯ to a plain-text message
w11-slash-tableflip = Prepends (╯°□°）╯︵ ┻━┻ to a plain-text message
w11-slash-unflip = Prepends ┬──┬ ノ( ゜-゜ノ) to a plain-text message
w11-slash-lenny = Prepends ( ͡° ͜ʖ ͡°) to a plain-text message
w11-slash-plain = Sends a message as plain text, without interpreting it as markdown
w11-slash-html = Sends a message as html, without interpreting it as markdown
w11-slash-rainbow = Sends the given message coloured as a rainbow
w11-slash-rainbowme = Sends the given emote coloured as a rainbow
w11-slash-spoiler = Sends the given message as a spoiler
w11-slash-join = Joins room with given address
w11-slash-part = Leaves the current room
w11-slash-invite = Invites user with given id to current room
w11-slash-kick = Kicks user with given id from the current room
w11-slash-ban = Bans user with given id
w11-slash-unban = Unbans user with given ID
w11-slash-op = Sets the power level of a user
w11-slash-deop = Deops user with given id
w11-slash-nick = Changes your display nickname
w11-slash-topic = Gets or sets the room topic
w11-slash-roomname = Sets the room name
w11-slash-ignore = Ignores a user, hiding their messages from you
w11-slash-unignore = Stops ignoring a user, showing their messages going forward
w11-slash-help = Displays list of commands with usages and descriptions
w11-slash-devtools = Opens the Developer Tools dialog
w11-slash-myroomnick = Changes your display nickname in the current room only
w11-slash-roomavatar = Changes the avatar of the current room, from a picture or an mxc:// link
w11-slash-converttodm = Converts the room to a DM
w11-slash-converttoroom = Converts the DM to a room
w11-slash-help-title = Command Help
w11-slash-help-busy = Close the open dialog first
w11-slash-usage-plain = /plain <message>
w11-slash-usage-html = /html <message>
w11-slash-usage-rainbow = /rainbow <message>
w11-slash-usage-rainbowme = /rainbowme <action>
w11-slash-usage-spoiler = /spoiler <message>
w11-slash-usage-join = /join <#alias:server | !room:server>
w11-slash-usage-invite = /invite <@user:server> [reason]
w11-slash-usage-kick = /kick <@user:server> [reason]
w11-slash-usage-ban = /ban <@user:server> [reason]
w11-slash-usage-unban = /unban <@user:server> [reason]
w11-slash-usage-op = /op <@user:server> <power level>
w11-slash-usage-deop = /deop <@user:server>
w11-slash-usage-nick = /nick <name>
w11-slash-usage-topic = /topic <text>
w11-slash-usage-roomname = /roomname <name>
w11-slash-usage-ignore = /ignore <@user:server>
w11-slash-usage-unignore = /unignore <@user:server>
w11-slash-usage-myroomnick = /myroomnick <display_name>
w11-slash-usage-roomavatar = /roomavatar [mxc://server/id]

# The composer's refusal of a command (F19b), from element-web slash_command.unknown_command.
w11-composer-unknown-command = Unrecognised command: /{ $command }
w11-composer-invalid-command = Usage: { $usage }
w11-composer-edit-attachments = Remove the attached files to edit this message.
w11-composer-send-as-message = Send as message

# A file the server refused to send (F45b): the name and the reason the server gave.
w11-composer-attachment-refused = Could not send { $name }: { $reason }
w11-composer-attachment-refused-generic = the server refused it
w11-composer-command-failed = Command failed: { $reason }
w11-composer-command-failed-generic = the command could not be run
w11-composer-command-forbidden = you do not have the permission for it
w11-composer-command-not-found = the room or the person was not found
w11-autocomplete-at-room = Notify the whole room

# The files of a draft are kept up to 20 MB in all (F43b): a larger set is saved as text only.
w11-draft-files-too-big = Attachments over 20 MB are not kept in the draft
w11-composer-not-kept = An edit or files you had not sent were not kept.

# Accessible labels of icon buttons (F20, D27), from element-web en_EN.json. The other labels
# reuse the keys that already hold their text.
w11-a11y-voice-call = Voice call
w11-a11y-video-call = Video call
w11-a11y-cancel-reply = Cancel replying to a message
w11-source-original = Original event source
w11-source-decrypted = Decrypted event source

# Link previews under the messages (F30c). Element has no en_EN string for these: new keys.
w11-preview-close = Close link preview
w11-preview-show-more =
    { $count ->
        [one] Show 1 other preview
       *[other] Show { $count } other previews
    }

# Auth: create account and forgotten password (F31b). Wording from element-web where it exists.
w11-auth-create-account = Create account
w11-auth-forgot-password = Forgotten your password?
w11-auth-confirm-password = Confirm password
w11-auth-passwords-mismatch = Passwords don't match
w11-auth-working = Working…
w11-auth-email = Email
w11-auth-back = Go back
w11-auth-footer-powered-by-matrix = Powered by Matrix
w11-auth-accept = Accept
w11-auth-terms-title = Terms of service
w11-auth-terms-intro = Accept the terms to continue:
w11-auth-email-stage-title = Add your email address
w11-auth-email-sent-title = Check your email to continue
w11-auth-email-sent-body = To create your account, open the link in the email we just sent to { $email }.
w11-auth-email-verified = I've verified my email
w11-auth-resend = Resend it
w11-auth-token-title = Registration token
w11-auth-token-prompt = Enter a registration token provided by the account provider.
w11-auth-captcha-title = Complete the captcha
w11-auth-captcha-body = Solve the captcha in your browser, then come back here to continue.
w11-auth-captcha-start = Start authentication
w11-auth-unsupported-title = Can't create an account here
w11-auth-unsupported-body = This server asks for a step this app can't complete. Create the account on the server's website instead.
w11-auth-refused-user-in-use = Someone already has that username. Try another one.
w11-auth-refused-invalid-username = This username is not allowed on this server.
w11-auth-refused-weak-password = This password is too weak for this server.
w11-auth-refused-exclusive = This username is reserved on this server.
w11-auth-refused-disabled = Sign-up is closed on this server.
w11-auth-refused-email-in-use = This email address is already used by another account.
w11-auth-refused-email-not-found = Your email address does not appear to be associated with a Matrix ID on this account provider.
w11-auth-refused-not-confirmed = The link in the email has not been clicked yet.
w11-auth-refused-other = Something went wrong. Please try again.
w11-auth-reset-title = Reset your password
w11-auth-reset-email-not-found-title = This email address was not found
w11-auth-reset-intro = { $homeserver } will send you a verification link to let you reset your password.
w11-auth-reset-send = Send email
w11-auth-reset-sent-title = Check your email to continue
w11-auth-reset-sent-body = We sent a reset link to { $email }. Open it, then continue here.
w11-auth-reset-new-title = Set a new password
w11-auth-reset-new-password = New password
w11-auth-reset-logout-devices = Sign out of all other sessions
w11-auth-reset-submit = Reset password
w11-auth-reset-done-title = Your password has been reset.
w11-auth-reset-return = Return to login screen
w11-advanced-loading = Loading…
w11-advanced-load-failed = Could not load the room details. Try again.
w11-advanced-version-label = Room version
w11-advanced-version-unknown = Unknown
w11-advanced-upgrade = Upgrade
w11-advanced-upgrade-to = Upgrade to version { $version }
w11-advanced-upgrade-failed = Could not upgrade the room. Try again.
w11-advanced-predecessor = This room replaces an earlier room.
w11-advanced-predecessor-link = Go to the earlier room
w11-advanced-successor = This room was replaced by another room.
w11-advanced-successor-reason = Reason: { $reason }
w11-advanced-successor-link = Go to the new room
w11-advanced-upgrade-title = Upgrade this room
w11-advanced-upgrade-warning = The upgrade closes this room and opens a new one at version { $version }. Members must move to the new room.
w11-advanced-invite-members = Invite the members to the new room
w11-advanced-cancel = Cancel
w11-roles-banned-title = Banned users
w11-roles-banned-reason = Reason: { $reason }
w11-roles-banned-no-reason = No reason given
w11-roles-banned-by = Banned by { $name }
w11-roles-unban = Unban
w11-roles-unban-failed = Could not unban this user. Try again.
w11-roles-banned-load-failed = Could not load the banned users. Try again.
w11-advanced-retry = Retry
w11-room-bridges-description = This room is bridging messages to the following platforms.
w11-room-bridges-loading = Loading…
w11-room-bridges-failed = Could not load the bridges.
w11-room-bridges-channel = Channel: { $channel }
w11-room-bridges-workspace = Workspace: { $network }
w11-room-bridges-bot = Bridged by { $bot }
w11-room-bridges-creator = Set up by { $creator }
w11-room-acl-title = Server ACL
w11-room-acl-allow = Allowed servers
w11-room-acl-deny = Blocked servers
w11-room-acl-none = None
w11-room-acl-ip-yes = Servers given by IP address are allowed.
w11-room-acl-ip-no = Servers given by IP address are blocked.
w11-room-replaced = This room was replaced by an upgrade.
w11-room-replaced-link = Go to the new room
w11-action-end-poll = End poll
w11-action-edit-poll = Edit poll
w11-poll-preview = Poll: { $question }
w11-poll-footer-based = { $count ->
    [one] Based on 1 vote
   *[other] Based on { $count } votes
}
w11-poll-footer-final = { $count ->
    [one] Final result, based on 1 vote
   *[other] Final result, based on { $count } votes
}
w11-poll-footer-choose = Vote to see the results. Results are hidden until the poll ends.
w11-poll-footer-hidden = Results are hidden until the poll ends.
w11-poll-select-many = Select up to { $count } answers
w11-poll-max-reached = You can pick up to { $count } answers
w11-poll-winner = Winner
w11-poll-create-title = Create a poll
w11-poll-edit-title = Edit poll
w11-poll-question = Question
w11-poll-missing-question = Write a question.
w11-poll-option = Answer { $number }
w11-poll-missing-option = Write an answer.
w11-poll-add-option = Add an answer
w11-poll-max-answers = A poll has at most { $count } answers.
w11-poll-remove-option = Remove
w11-poll-type-label = Poll type
w11-poll-type-open = Open poll
w11-poll-type-closed = Closed poll
w11-poll-type-help = An open poll shows the results as votes come in. A closed poll shows them once it ends.
w11-poll-create = Create poll
w11-poll-save = Save
w11-poll-cancel = Cancel
w11-poll-create-failed = The poll could not be created. Try again.
w11-poll-end-title = End poll
w11-poll-end-body = Ending the poll closes it to new votes and shows the final results. This cannot be undone.
w11-poll-end-confirm = End poll
w11-poll-end-failed = The poll could not be ended. Try again.
w11-jump-last-week = Last week
w11-jump-last-month = Last month
w11-jump-beginning = The beginning
w11-jump-to-date = Jump to date…
w11-jump-dialog-title = Jump to date
w11-jump-date-label = Date (YYYY-MM-DD)
w11-jump-date-placeholder = YYYY-MM-DD
w11-jump-invalid = Enter a date as YYYY-MM-DD.
w11-jump-future = The date is in the future.
w11-jump-go = Go
w11-jump-cancel = Cancel
w11-jump-no-messages = No messages found after { $date }
w11-jump-no-messages-room = No messages in this room
w11-jump-failed = Could not jump there. Try again.
w11-jump-present = Jump to present
w11-jump-event-unavailable = Could not load that message. It may have been deleted or you may not have access.
w11-jump-present-failed = Could not return to the latest messages.

# Keyboard tab (F29): the Escape row. Element's "Close dialog or context menu" is not used,
# since the key also closes the search and the create-space form.
w11-keyboard-close-escape = Close dialog or search

# Alias permalinks (F35b): a #alias:server link opens the room when the user is in it.
w11-alias-not-found = Could not find { $alias }
w11-alias-preview-busy = Close the open dialog, then open the link to { $alias } again

# Links opened from another app, and links to a room the account does not have.
w11-link-room-not-found = Can't open this link: the room doesn't exist or you're not in it.
w11-link-alias-unsupported = Links to a room address can't be opened from another app yet: { $alias }
w11-link-user-unsupported = Links to a person can't be opened from another app yet: { $user }

# Room preview (F41a): an alias link to a room we are not in opens its preview, with Join when
# anyone can join it. The network line is the failure of a join that never reached the core.
w11-room-preview-title = Room preview
w11-room-preview-join = Join
w11-room-preview-joining = Joining…
w11-room-preview-members =
    { $count ->
        [one] 1 member
       *[other] { $count } members
    }
w11-room-preview-cannot-join = You need an invite to join this room.
w11-room-preview-knock-only = This room only accepts requests to join, which Lattice can't send yet
w11-room-preview-join-failed = Could not join this room. Try again.
w11-room-preview-network-failed = Could not reach the server. Try again.

# Spelling suggestions (F39b): the popover of a misspelled word in the composer.
w11-spell-no-suggestions = No suggestions

# Room creation summary (D3a), from element-web's created_and_configured_the_room: the
# creator's events of a new room folded into one line.
w11-timeline-created-and-configured = { $name } created and configured the room.

# Home page of the room pane (D5b), from element-web's HomePage: shown while no room is open.
w11-home-welcome = Welcome to { $brand }
w11-home-welcome-user = Welcome { $name }
w11-home-byline = Own your conversations.
w11-home-send-dm = Send a Direct Message
w11-home-explore = Explore Public Rooms
w11-home-create-room = Create a Group Chat

# Shell banners as toasts (D5a), from element-web's verify_toast_description and
# key_backup.setup_secure_backup.description, and its enter_recovery_key.
w11-banner-verify-description = Soon, unverified devices will not be able to send and receive messages.
w11-banner-set-up-description = Safeguard against losing access to encrypted messages & data by backing up encryption keys on your server.
w11-banner-enter-key-title = Enter recovery key
w11-banner-later = Later
# Identity reset warning of the verification dialog (element-web settings.encryption.advanced.breadcrumb_*).
w11-forgot-recovery-key = Forgot recovery key?
w11-reset-confirm-title = Can't confirm? You’ll need to reset your digital identity.
w11-reset-confirm-kept = Your account details, contacts, preferences, and chat list will be kept
w11-reset-confirm-history = You'll lose any encrypted chat history that's stored only on the server
w11-reset-confirm-others = Other users will see that your digital identity has been reset
w11-reset-confirm-devices = Any devices you're signed in to will need to be reconfirmed
w11-reset-confirm-action = Reset identity

# Create a room dialog (F44a), from element-web's CreateRoomDialog and its create_room strings.
w11-create-room-title = Create a room
w11-create-room-name = Name
w11-create-room-topic = Topic (optional)
w11-create-room-visibility = Room visibility
w11-create-room-rule-invite = Invite only
w11-create-room-rule-knock = Ask to join
w11-create-room-rule-public = Public room
w11-create-room-encryption = Enable end-to-end encryption
w11-create-room-encryption-warning = You can't disable this later. Bridges & most bots won't work yet.
w11-create-room-address = Address
w11-create-room-address-placeholder = e.g. my-room
w11-create-room-cancel = Cancel
w11-create-room-confirm = Create room
w11-create-room-creating = Creating…
w11-create-room-failed = Could not create the room. Try again.
w11-create-room-hint-name = Enter a name for the room.
w11-create-room-hint-address = Enter an address for the public room.
w11-create-room-alias-invalid = Use only lowercase letters, numbers, and . _ - = /

# Start chat dialog (F44b), from element-web's InviteDialog. Element has no en_EN string for the
# search label, the Go button or the failure line: new keys.
w11-start-dm-title = Start chat
w11-start-dm-search = Search for people
w11-start-dm-placeholder = Name or Matrix ID
w11-start-dm-no-results = No results
w11-start-dm-opening = Opening…
w11-start-dm-cancel = Cancel
w11-start-dm-go = Go
w11-start-dm-failed = Could not start the chat. Try again.
w11-start-dm-search-failed = Could not search. Try again.
w11-start-dm-check-failed = Could not check the accounts. Try again.
w11-start-dm-hint = Pick a person from the results.

# Invite dialog (F50): the start-chat dialog in invite mode, from element-web's InviteDialog.
# The invite line and the toast have no element-web string: new keys.
w11-invite-title = Invite to { $room }
w11-invite-go = Invite
w11-invite-inviting = Inviting…
w11-invite-in-room = In the room
w11-invite-invited = Invited
w11-invite-unpick = Remove { $name }
w11-invite-failed = Could not invite { $users }. Try again.
w11-invite-hint = Pick the people to invite.
w11-invite-checking = Checking that the account exists…
w11-invite-unknown = { $users } may not exist
w11-invite-unknown-title = Unknown account
w11-invite-anyway = Invite anyway
w11-invite-done = { $count ->
    [one] Invited 1 person.
   *[other] Invited { $count } people.
}

# Verify a user (F50): from the right panel, the verification of one user (element-web's
# user verification). The waiting and done lines name the user.
w11-verify-user-title = Verify { $user }
w11-verify-user-waiting = Waiting for { $user } to accept…
# Verify another device from the Sessions tab: the waiting line names the device.
w11-verify-waiting-device = Waiting for { $device } to accept…
w11-verify-user-done = You have verified { $user }.

# Explore rooms dialog (F44c), from element-web's public room directory (SpotlightDialog). Element
# has the title ("Explore rooms"), "Join", "View", "Joining…", "No results" and "Load more"; the
# search label, its placeholder and the failure line are new keys.
w11-explore-rooms-title = Explore rooms
w11-explore-rooms-title-spaces = Explore spaces
w11-explore-rooms-search-label = Search for rooms
w11-explore-rooms-placeholder = Name or address
w11-explore-rooms-join = Join
w11-explore-rooms-joining = Joining…
w11-explore-rooms-view = View
w11-explore-rooms-no-results = No results
w11-explore-rooms-load-more = Load more
w11-explore-rooms-members =
    { $count ->
        [one] 1 member
       *[other] { $count } members
    }
w11-explore-rooms-join-failed = Could not join this room. Try again.
w11-explore-rooms-search-failed = Could not search. Try again.
w11-user-menu = User menu
w11-user-menu-all-settings = All settings
w11-user-menu-notifications = Notifications
w11-user-menu-security = Security & Privacy
w11-lightbox-zoom-out = Zoom out
w11-lightbox-zoom-in = Zoom in
w11-lightbox-fit = Fit
w11-lightbox-rotate-left = Rotate left
w11-lightbox-rotate-right = Rotate right
w11-lightbox-save = Save
w11-lightbox-close = Close
w11-lightbox-failed = This image could not be loaded.

## Locations (F53)
w11-location-title = Location
w11-location-open-map = Open in map
w11-location-share-title = Share location
w11-location-place = Place
w11-location-place-help = "lat, lon", a geo: link, or an OpenStreetMap or Google Maps link.
w11-location-description = Description (optional)
w11-location-invalid = This is not a place. Use "lat, lon", a geo: link, or a map link.
w11-location-share = Share location
w11-location-cancel = Cancel
w11-location-share-failed = The location could not be shared. Try again.
w11-location-no-map = No map is configured, so there is no map to pick from. Type the coordinates or paste a map link.
w11-location-pick-drop = Select a location
w11-location-pick-move = Select a new location
w11-share-room-title = Share room
w11-share-room-copied = Copied
w11-copied = Copied
w11-share-room-creating = Creating link…
w11-panel-share-room = Share room
w11-panel-export-chat = Export chat
w11-export-title = Export Chat
w11-export-format-label = Format
w11-export-format-html = HTML
w11-export-format-text = Plain Text
w11-export-format-json = JSON
w11-export-range-label = Messages
w11-export-range-all = From the beginning
w11-export-range-last = Last messages
w11-export-num-messages = Number of messages
w11-export-num-messages-placeholder = Specify a number of messages
w11-export-num-messages-invalid = Number of messages can only be a number between { $min } and { $max }
w11-export-attachments = Include Attachments
w11-export-size-limit = Size limit (MB)
w11-export-size-invalid = Size can only be a number between { $min } MB and { $max } MB
w11-export-action = Export
w11-export-progress = Exporting… { $count ->
    [one] 1 event
   *[other] { $count } events
}
w11-export-done = Chat exported
w11-export-done-skipped = Chat exported ({ $count ->
    [one] 1 attachment skipped
   *[other] { $count } attachments skipped
})
w11-export-failed = The chat could not be exported. Try again.
w11-export-error-network = The chat could not be exported: the server could not be reached.
w11-room-list-menu-copy-link = Copy room link
w11-link-copied = Link copied

## keyboard settings: names of the shortcuts (F55, keymap)
w11-keyboard-category-navigation = Navigation
w11-keyboard-category-room = Room
w11-keyboard-category-room-list = Room list
w11-keyboard-category-composer = Composer
w11-keyboard-category-calls = Calls
w11-keyboard-category-accessibility = Accessibility
w11-keyboard-category-autocomplete = Autocomplete
w11-keyboard-key-ctrl = Ctrl
w11-keyboard-key-alt = Alt
w11-keyboard-key-shift = Shift
w11-keyboard-key-digits = 0-9
w11-keyboard-key-escape = Esc
w11-keyboard-key-enter = Enter
w11-keyboard-key-space = Space
w11-keyboard-key-backspace = Backspace
w11-keyboard-key-delete = Delete
w11-keyboard-key-home = Home
w11-keyboard-key-end = End
w11-keyboard-key-page-up = Page Up
w11-keyboard-key-page-down = Page Down
w11-keyboard-action-toggle-user-menu = Account menu
w11-keyboard-action-toggle-room-side-panel = Toggle room info panel
w11-keyboard-action-toggle-space-panel = Toggle space panel
w11-keyboard-action-show-keyboard-settings = Show keyboard shortcuts
w11-keyboard-action-go-to-home = Go to home
w11-keyboard-action-filter-rooms = Quick switcher
w11-keyboard-action-next-unread-room = Next room with unread messages
w11-keyboard-action-prev-unread-room = Previous room with unread messages
w11-keyboard-action-next-room = Next room
w11-keyboard-action-prev-room = Previous room
w11-keyboard-action-open-user-settings = Open user settings
w11-keyboard-action-switch-to-space = Switch to space by number
w11-keyboard-action-previous-visited = Previous visited room or space
w11-keyboard-action-next-visited = Next visited room or space
w11-keyboard-action-next-landmark = Next landmark
w11-keyboard-action-previous-landmark = Previous landmark
w11-keyboard-action-search-in-room = Search in room
w11-keyboard-action-upload-file = Upload file
w11-keyboard-action-dismiss-read-marker = Dismiss read marker
w11-keyboard-action-jump-oldest-unread = Jump to oldest unread message
w11-keyboard-action-scroll-up = Scroll up in the timeline
w11-keyboard-action-scroll-down = Scroll down in the timeline
w11-keyboard-action-jump-first-message = Jump to first message
w11-keyboard-action-jump-latest-message = Jump to latest message
w11-keyboard-action-select-room = Open selected room
w11-keyboard-action-collapse-section = Collapse room list section
w11-keyboard-action-expand-section = Expand room list section
w11-keyboard-action-room-list-down = Next room in the list
w11-keyboard-action-room-list-up = Previous room in the list
w11-keyboard-action-send-message = Send message
w11-keyboard-action-new-line = New line
w11-keyboard-action-format-bold = Bold
w11-keyboard-action-format-italics = Italic
w11-keyboard-action-format-quote = Quote
w11-keyboard-action-format-link = Link
w11-keyboard-action-format-code = Inline code
w11-keyboard-action-undo = Undo
w11-keyboard-action-redo = Redo
w11-keyboard-action-cursor-start = Move cursor to start
w11-keyboard-action-cursor-end = Move cursor to end
w11-keyboard-action-cancel-reply-or-edit = Cancel reply or edit
w11-keyboard-action-edit-next = Edit next message
w11-keyboard-action-edit-prev = Edit previous message
w11-keyboard-action-history-next = Next message in history
w11-keyboard-action-history-prev = Previous message in history
w11-keyboard-action-toggle-mic = Toggle microphone in call
w11-keyboard-action-toggle-webcam = Toggle camera in call
w11-keyboard-action-enter = Enter
w11-keyboard-action-space = Space
w11-keyboard-action-backspace = Backspace
w11-keyboard-action-delete = Delete
w11-keyboard-action-home = Home
w11-keyboard-action-end = End
w11-keyboard-action-arrow-left = Left arrow
w11-keyboard-action-arrow-up = Up arrow
w11-keyboard-action-arrow-right = Right arrow
w11-keyboard-action-arrow-down = Down arrow
w11-keyboard-action-comma = Comma
w11-keyboard-action-save = Save
w11-keyboard-action-cancel-autocomplete = Close autocomplete
w11-keyboard-action-next-suggestion = Next suggestion
w11-keyboard-action-previous-suggestion = Previous suggestion
w11-custom-emoji = Custom emoji
w11-receipts-seen-by = Seen by { $users }
w11-actions-react = React
w11-actions-remove-reason = Reason (optional)
w11-actions-quote = Quote
w11-reaction-picker-title = Add reaction
w11-devtools-title = Developer tools
w11-devtools-back = Back
w11-devtools-edit = Edit
w11-devtools-room-id = Room ID: { $id }
w11-devtools-explore-room-state = Explore room state
w11-devtools-explore-room-account-data = Explore room account data
w11-devtools-explore-account-data = Explore account data
w11-devtools-send-timeline-event = Send custom timeline event
w11-devtools-send-state-event = Send custom state event
w11-devtools-send-account-data = Send account data
w11-devtools-state-empty = This room has no state events.
w11-devtools-account-empty = No account data is set.
w11-devtools-loading = Loading…
w11-devtools-type-count = { $event_type } ({ $count })
w11-devtools-empty-key = (empty)
w11-devtools-event-type = Event Type
w11-devtools-type-placeholder = For example m.room.topic
w11-devtools-state-key = State Key
w11-devtools-form-state-event = State event
w11-devtools-event-content = Event Content
w11-devtools-send = Send
w11-devtools-event-sent = Event sent!
w11-devtools-event-id = Event ID: { $id }
w11-devtools-saved = Saved
w11-devtools-lookup = Look up
w11-devtools-lookup-absent = No account data of this type
w11-devtools-error-network = Could not reach the server.
w11-devtools-error-auth = You are not signed in.
w11-devtools-error-forbidden = You are not allowed to do this.
w11-devtools-error-not-found = Not found.
w11-devtools-error-rate-limited = Too many requests, try again later.
w11-devtools-error-crypto = Encryption error.
w11-devtools-json-label = JSON
w11-user-menu-feedback = Feedback
w11-feedback-title = Feedback
w11-feedback-description = Report a bug or suggest an improvement on the issue tracker of Lattice.
w11-feedback-open-tracker = Open the issue tracker
w11-feedback-debug-logs = Send debug logs
w11-feedback-debug-logs-hint = Debug logs help us find the cause of a problem. You can add a note when you send them.
w11-pinned-row-label = Open the pinned message from { $sender }: { $body }
w11-user-menu-sign-out = Sign out
w11-sign-out-title = Sign out
w11-sign-out-confirm = Are you sure you want to sign out?
w11-sign-out-no-backup = Key backup is not set up. If you sign out, the encrypted messages on this device will be lost, and you will not be able to read them again.
w11-sign-out-set-up-backup = Set up key backup
w11-sign-out-anyway = I don't want my encrypted messages
w11-sign-out-cancel = Cancel
w11-sign-out-action = Sign out
w11-sign-out-busy = Signing out…
w11-sign-out-error = Could not sign out. Try again.
w11-sign-out-error-network = Could not reach the server. Try again.
w11-auth-sign-in-qr = Sign in with QR code
w11-auth-qr-instructions = Scan the QR code with another device
w11-auth-qr-follow = Follow the remaining instructions
w11-auth-qr-code-label = QR code to scan with another device
w11-auth-qr-starting = Starting…
w11-auth-qr-check-title = Enter the number shown on your other device
w11-auth-qr-check-explainer = This will verify that the connection to your other device is secure.
w11-auth-qr-check-label = 2-digit code
w11-auth-qr-approval-title = Your confirmation code
w11-auth-qr-approval-body = Your account provider may ask for the following code to confirm the sign-in.
w11-auth-qr-waiting = Waiting for your other device
w11-auth-qr-syncing = Setting up encryption…
w11-auth-qr-unsupported = This homeserver does not support QR code sign-in
w11-auth-qr-wrong-code = The code didn't match
w11-room-list-filters-show = Show all filters
w11-room-list-filters-hide = Show fewer filters
# Recovery key accepted, but this session is still not verified (key storage out of sync).
w11-recovery-unverified = Your recovery key unlocked your message history, but this session could not be verified: the key storage is out of sync with your account's current identity.
w11-recovery-unverified-reset = Reset identity
w11-recovery-restoring = Restoring keys from backup
# --- task A ---
w11-account-phone-remove-failed = Could not remove this phone number. Try again.
w11-auth-sign-in-hint-both = Enter a username and a password to sign in.
w11-auth-sign-in-hint-username = Enter a username to sign in.
w11-auth-sign-in-hint-password = Enter a password to sign in.
# --- task C ---
w11-slash-confetti = Sends the given message with confetti
w11-slash-fireworks = Sends the given message with fireworks
w11-slash-rainfall = Sends the given message with rainfall
w11-slash-snowfall = Sends the given message with snowfall
w11-slash-spaceinvaders = Sends the given message with a space themed effect
w11-slash-hearts = Sends the given message with hearts
# --- task B ---
w11-panel-copy-user-id = Copy user ID
w11-sessions-verify = Verify
w11-search-quick-heading = Messages
w11-search-quick-messages = Search messages for “{ $query }”
w11-search-quick-searching = Searching…
# The server ended the session for good: shown on the sign-in form.
w11-auth-signed-out = You've been signed out. Sign in again to continue.
# Soft logout of an account that signs in through the browser (Element: soft_logout_intro_sso).
w11-auth-soft-logout-intro-sso = Sign in and regain access to your account.

## Split long messages
w11-settings-split-long-messages = Split long messages
w11-feature-split-long-messages = Split long messages
w11-feature-split-long-messages-description = Send a long message as several messages under the length you choose, splitting at paragraph, sentence or word boundaries and keeping code blocks whole.
w11-split-intro = When a message is longer than the limit it is sent as several messages in order. Breaks come after a paragraph, else after a sentence or line, else between words.
w11-split-off = Turn on the Split long messages feature to change these settings.
w11-split-loading = Loading the settings…
w11-split-failed = Couldn't load the settings.
w11-split-max-chars = Maximum characters per message
w11-split-preset-default = Default ({ $chars })
w11-split-preset-discord = Discord ({ $chars })
w11-split-preset-irc = IRC ({ $chars })
w11-split-irc-hint = IRC limits messages to about 400 bytes; characters outside ASCII take more than one byte.
w11-split-keep-formatting = Keep formatting
w11-split-keep-formatting-hint = Markdown and code blocks stay formatted; each part is rendered separately.
w11-split-show-counter = Add a part counter like (1/3) to each message
w11-split-save = Save
w11-split-invalid = Enter a whole number between 100 and 10000 characters.
w11-split-save-failed = Couldn't save the settings. Try again.
w11-split-edit-hint = This edit is longer than the split limit. Edits are not split into several messages.
w11-split-in-progress = Wait for the parts of the previous message to be sent.
w11-split-send-failed = Couldn't send all parts of the message. The unsent text is back in the composer.
w11-composer-text-refused = Couldn't send the message. Its text is back in the composer.
w11-composer-edit-refused = Couldn't save the edit. Its text is back in the composer, as a new message.
w11-unsent-text = Couldn't send a message in { $room }. Its text is back in the draft of that room.
# A failure in an account that is not the one shown.
w11-unsent-account = { $account }: { $notice }
w11-split-html-hint = Rich text and HTML messages are split as plain text parts, so no markup is cut.

## Custom commands
w11-settings-custom-commands = Custom commands
w11-feature-custom-commands = Custom commands
w11-feature-custom-commands-description = Your own /commands and aliases that expand in the composer, with {"{args}"}, {"{room}"}, {"{me}"} and {"{date}"}.
w11-custom-commands-intro = Each custom command starts with a slash in the composer. Placeholders: {"{args}"}, {"{room}"}, {"{me}"} and {"{date}"}.
w11-custom-commands-off = Turn on the Custom commands feature to change the commands. The commands are kept while it is off, but not expanded.
w11-custom-commands-loading = Loading the commands…
w11-custom-commands-failed = Couldn't load the custom commands.
w11-custom-commands-action-failed = Couldn't save the change. The commands are shown as stored.
w11-custom-commands-none = No custom commands yet.
w11-custom-commands-send-immediately = Sends immediately
w11-custom-commands-insert = Inserts in the composer
w11-custom-commands-up = Move up
w11-custom-commands-down = Move down
w11-custom-commands-edit = Edit
w11-custom-commands-delete = Delete
w11-custom-commands-form-title = Add or edit a command
w11-custom-commands-name = Command name (without /)
w11-custom-commands-expansion = Expansion
w11-custom-commands-placeholders = Placeholders: {"{args}"} arguments, {"{room}"} room ID, {"{me}"} your user ID, {"{date}"} today's date.
w11-custom-commands-builtin-clash = This name is a built-in command. Built-in commands win: choose another name.
w11-custom-commands-duplicate = Another custom command already uses this name.
w11-custom-commands-add = Add
w11-custom-commands-update = Save
w11-custom-commands-cancel = Cancel
w11-custom-commands-limits = A name is at most { $name_chars } characters, an expansion at most { $expansion_chars }, and the list keeps at most { $count } commands.
w11-custom-commands-import-export-title = Import / export (JSON)
w11-custom-commands-import-json = Paste JSON here
w11-custom-commands-import = Import
w11-custom-commands-export = Copy JSON
w11-custom-commands-import-invalid = This is not a JSON list of custom commands.
w11-custom-commands-import-too-large = The JSON is larger than 512 KB.
w11-custom-commands-import-empty = Paste JSON first.
w11-custom-commands-exported = The JSON was copied to the clipboard.
w11-custom-commands-import-failed = Couldn't import the commands. Check their names and limits.
w11-custom-commands-tag = custom
w11-lock-shortcut = Lock the app
w11-lock-tray-toggle = Show/Hide
w11-lock-tray-lock = Lock
w11-lock-tray-quit = Quit
w11-lock-title = { $app } is locked
w11-lock-passcode = Passcode
w11-lock-unlock = Unlock
w11-lock-unlocking = Checking…
w11-lock-wrong = Wrong passcode. Try again.
w11-lock-wait = Too many wrong passcodes. Try again in { $time }.
w11-lock-keyring-failed = The system keyring didn't answer, so the passcode can't be checked. Unlock your keyring, then try again.
w11-lock-call = Incoming call. Unlock to answer.
w11-lock-call-silence = Silence
w11-lock-call-active = Call in progress. Microphone on.
w11-lock-call-muted = Call in progress. Microphone off.
w11-lock-call-connecting = Joining a call. The microphone will be on.
w11-lock-call-connecting-muted = Joining a call. The microphone will be off.
w11-lock-call-mute = Mute microphone
w11-lock-call-hang-up = Hang up
w11-voice-recording-stopped = Recording stopped
w11-lock-recording-kept = Your voice recording stopped when the app was locked. You can still send it.
w11-lock-recording-lost = Your voice recording stopped when the app was locked, and it couldn't be kept.
w11-lock-checking-title = Checking the app lock…
w11-lock-keyring-title = Can't open your keyring
w11-lock-keyring = Your passcode is checked with the system keyring, which can't be read right now. Unlock your keyring, then try again. Nothing was deleted.
w11-lock-retry = Try again
w11-lock-damaged-title = The passcode can't be checked
w11-lock-damaged = A passcode was set, but what is needed to check it is missing from the system keyring or damaged. To use the app again, sign out of all accounts on this device.
w11-lock-forgot = Forgot passcode?
w11-lock-forgot-title = Sign out of all accounts?
w11-lock-forgot-continue = Sign out of all accounts…
w11-lock-forgot-explain = The passcode can't be recovered. You can only remove it by signing out of every account on this device. You can then sign in again with your account password.
w11-lock-forgot-keys = Encrypted messages can't be read again unless key backup is on and you have your recovery key, or you are signed in on another device.
w11-lock-forgot-local = What is stored only on this device is deleted for good: drafts, scheduled messages, reminders, saved messages, folders, themes and other settings of the extra features.
w11-lock-erase = Sign out and delete
w11-lock-erase-failed = Couldn't start. Nothing was deleted. Try again.
w11-lock-cancel = Cancel
w11-lock-erasing-title = Signing out…
w11-lock-erasing = The app restarts when this is done.
w11-lock-settings-title = App lock
w11-lock-settings-explain = Ask for a passcode before showing anything, for every account on this device. This is a privacy screen: it keeps people who pass by from reading your messages. It doesn't encrypt your files, so it doesn't stop someone who can use your computer session or copy your files.
w11-lock-settings-unsupported = The app lock isn't available here.
w11-lock-settings-set = Set a passcode
w11-lock-settings-change = Change passcode
w11-lock-settings-off = Turn off
w11-lock-settings-now = Lock now ({ $keys })
w11-lock-settings-current = Current passcode
w11-lock-settings-new = New passcode
w11-lock-settings-repeat = Repeat the new passcode
w11-lock-settings-hint = At least { $count } characters. Letters and symbols are allowed, and longer is safer. If you forget it, you have to sign out of all accounts.
w11-lock-settings-too-short = Use at least { $count } characters.
w11-lock-settings-mismatch = The two passcodes are different.
w11-lock-settings-save = Save
w11-lock-settings-confirm-off = Turn off the app lock
w11-lock-settings-cancel = Cancel
w11-lock-settings-failed = The system keyring can't be used, so nothing was changed. Unlock your keyring, then try again.
w11-lock-settings-idle = Lock when I'm away
w11-lock-settings-idle-minutes = After { $count ->
    [one] { $count } minute
   *[other] { $count } minutes
}
w11-lock-settings-idle-hour = After 1 hour
w11-lock-settings-idle-never = Never
w11-lock-settings-idle-help = Time without using the keyboard or the mouse in the app, including while the computer sleeps. The app never locks by itself during a call or a voice recording.
w11-lock-settings-hide = Lock when the window is hidden to the tray
w11-lock-settings-minimise = Lock when the window is minimised
w11-lock-settings-minimise-help = Some Linux desktops don't tell apps that they are minimised. There, use the time above.
w11-lock-settings-start = Lock when the app starts
w11-lock-settings-start-help = If the app was locked when it closed, it always starts locked.
w11-lock-settings-notifications = Hide names and messages in notifications while locked
