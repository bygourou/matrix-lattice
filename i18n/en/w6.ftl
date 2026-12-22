# W6 strings (Fluent). Reuse element-web key names (docs/rules/ui.md).
# One section per screen; each task adds keys only under its own section header.
w6-placeholder = W6

## auth (6.1)
auth-restoring = Loading…
auth-checking = Checking the server…
auth-title = Sign in
auth-homeserver = Homeserver
auth-edit = Edit
auth-username = Username
auth-password = Password
auth-sign-in = Sign in
auth-continue = Continue
auth-continue-with = Continue with { $name }
auth-sso-button = Sign in with single sign-on
auth-no-flows = The server offers no login method.
auth-cancel = Cancel
auth-copy-link = Copy link
auth-error-credentials = Incorrect username and/or password.
auth-error-password = Incorrect password.
auth-error-network = Can't reach the server.
auth-error-rate-limit = Too many attempts in a short time. Wait some time before trying again.
auth-error-account-open = This account is already signed in.
auth-error-other = Something went wrong. Please try again.
auth-picker-title = Choose a server
auth-picker-hint = Enter a server name such as matrix.org, or the address of a homeserver.
auth-picker-invalid = This doesn't look like a valid server address.
auth-picker-label = Server name or URL
auth-browser-title = Go to your browser to complete sign in
auth-browser-body = Finish signing in in your browser. This screen continues when you are done.
auth-browser-failed-title = Couldn't open your browser
auth-browser-failed-body = Open this link in your browser to continue signing in.
auth-soft-logout-title = You're signed out
auth-soft-logout-intro = Enter your password to sign in and regain access to your account.
auth-signed-in-as = Signed in as { $user }

## shell (6.2)
shell-settings = Settings
shell-verify-device = Verify this device
shell-banner-offline = Offline
shell-banner-verify-action = Verify
shell-banner-set-up-backup = Set up Secure Backup
shell-banner-create-recovery-key = Create recovery key
shell-banner-enter-key-text = Access your secure message history and set up secure messaging by entering your Recovery Key.
shell-banner-enter-recovery-key = Enter recovery key.

## room list (6.3a)
w6-room-list-invited = Invited

## room list header and context menu (6.3a2)
w6-room-list-filter-all = All
w6-room-list-filter-unread = Unread
w6-room-list-filter-people = People
w6-room-list-filter-rooms = Rooms
w6-room-list-filter-favourites = Favourites
w6-room-list-filter-mentions = Mentions
w6-room-list-filter-invites = Invites
w6-room-list-filter-low-priority = Low priority
w6-room-list-sort-activity = Activity
w6-room-list-sort-name = A-Z
w6-room-list-compose-start-chat = Start new chat
w6-room-list-compose-new-room = New room
w6-room-list-compose-explore = Explore public rooms
w6-room-list-menu-mark-read = Mark as read
w6-room-list-menu-mark-unread = Mark as unread
w6-room-list-menu-favourite = Favourite
w6-room-list-menu-remove-favourite = Remove from favourites
w6-room-list-menu-low-priority = Low priority
w6-room-list-menu-notifications = Notifications
w6-room-list-menu-remove-low-priority = Remove from low priority
w6-room-list-menu-leave = Leave
w6-room-list-leave-title = Leave room?
w6-room-list-leave-body = Are you sure you want to leave { $room }?
w6-room-list-leave-forget = Also forget this room
w6-room-list-cancel = Cancel
w6-room-list-leave = Leave
w6-room-list-compose = Add

## quick switcher (6.3b)
w6-quick-switcher-placeholder = Search for rooms or people
w6-quick-switcher-rooms = Rooms
w6-quick-switcher-people = People
w6-quick-switcher-public = Public rooms
w6-quick-switcher-no-results = No results
w6-quick-switcher-error = Couldn't open this. Please try again.
w6-quick-switcher-members =
    { $count ->
        [one] 1 member
       *[other] { $count } members
    }
w6-quick-switcher-alias-members = { $alias } · { $members }
w6-quick-switcher-recently-viewed = Recently viewed
w6-quick-switcher-recent-searches = Recent searches
w6-quick-switcher-clear = Clear
w6-quick-switcher-search-for = Search for
w6-quick-switcher-search-for-query = Search for “{ $query }”
w6-quick-switcher-public-spaces = Public spaces
w6-quick-switcher-messages = Messages

## room view (6.4a)
w6-room-no-room = No room selected
w6-room-encrypted = Encrypted
w6-room-calls-unavailable = Calls are not available yet
w6-room-info = Room info
w6-room-jump-unread = Jump to first unread message
w6-room-jump-bottom = Jump to latest
w6-room-typing-one = { $name } is typing…
w6-room-typing-two = { $first } and { $second } are typing…
w6-room-typing-many =
    { $first } and { $count ->
        [one] 1 other
       *[other] { $count } others
    } are typing…
w6-room-invited-by = Invited by
w6-room-loading-invite = Loading the invite…
w6-room-accept = Accept
w6-room-decline = Decline
w6-room-join = Join
w6-room-forget = Forget room
w6-room-requested = You requested to join this room
w6-room-banned = You were banned from this room
w6-room-banned-by = You were banned from { $room } by { $actor }
w6-room-removed-by = You were removed from { $room } by { $actor }
w6-room-removal-reason = Reason: { $reason }
w6-room-error-invite = Could not load this invite.
w6-room-error-action = The request failed. Try again.

## app wiring (6.4a)
w6-app-quick-switcher = Quick switcher
w6-app-verify = Verify
w6-app-decline = Decline
w6-app-files-pick-title = Choose files to attach
w6-app-avatar-pick-title = Choose a room picture
w6-app-avatar-unreadable = This file can't be used as a room picture.
w6-app-save-media-title = Save file
w6-app-save-media-done = Saved { $name }
w6-app-save-media-failed = The file could not be saved.
w6-app-recovery-key-save-title = Save recovery key
w6-app-recovery-key-saved = The recovery key was saved to a file. Keep that file somewhere safe.
w6-app-recovery-key-failed = The recovery key could not be saved.
w6-app-files-unreadable = These files could not be attached (unreadable or larger than 100 MB): { $names }
w6-app-verify-request = Verification request from { $from }

## state, UTD and redacted tiles (6.4b2)
# State sentences, one message each. `$user` is the target of the event, `$actor` the one who
# did it. The names are filled in by the code.
w6-tile-joined-room = { $user } joined the room
w6-tile-left-room = { $user } left the room
w6-tile-invited = { $actor } invited { $user }
w6-tile-accepted-invite = { $user } accepted the invitation
w6-tile-rejected-invite = { $user } rejected the invitation
w6-tile-withdrew-invite = { $actor } withdrew the invitation for { $user }
w6-tile-removed = { $actor } removed { $user }
w6-tile-banned = { $actor } banned { $user }
w6-tile-unbanned = { $actor } unbanned { $user }
w6-tile-removed-and-banned = { $actor } removed and banned { $user }
w6-tile-knocked = { $user } asked to join the room
w6-tile-knock-accepted = { $actor } accepted the request to join from { $user }
w6-tile-knock-withdrawn = { $user } withdrew the request to join
w6-tile-knock-denied = { $actor } denied the request to join from { $user }
w6-tile-membership-changed = { $actor } changed the membership of { $user }
w6-tile-reason = Reason: { $reason }
w6-tile-display-name-changed = { $user } changed their display name to { $name }
w6-tile-display-name-removed = { $user } removed their display name
w6-tile-avatar-changed = { $user } changed their profile picture
w6-tile-avatar-removed = { $user } removed their profile picture
# A display name change and a profile picture change in the same event.
w6-tile-name-and-avatar-changed = { $user } changed their display name to { $name } and changed their profile picture
w6-tile-name-and-avatar-removed = { $user } changed their display name to { $name } and removed their profile picture
w6-tile-name-removed-and-avatar-changed = { $user } removed their display name and changed their profile picture
w6-tile-name-removed-and-avatar-removed = { $user } removed their display name and removed their profile picture
w6-tile-profile-changed = { $user } changed their profile
w6-tile-name-changed = { $actor } changed the room name to { $name }
w6-tile-name-removed = { $actor } removed the room name
w6-tile-topic-changed = { $actor } changed the topic to { $topic }
w6-tile-topic-removed = { $actor } removed the room topic
w6-tile-room-avatar-changed = { $actor } changed the room avatar
w6-tile-room-avatar-removed = { $actor } removed the room avatar
w6-tile-alias-changed = { $actor } set the main address of this room to { $alias }
w6-tile-alias-removed = { $actor } removed the main address of this room
w6-tile-created = { $actor } created and configured the room
w6-tile-encryption-enabled = { $actor } enabled end-to-end encryption
w6-tile-settings-changed = { $actor } changed the room settings
w6-tile-upgraded = { $actor } upgraded this room to a new version
# Summary of a run: "5 membership changes: Alice and 2 others joined, Bob left". One message per
# kind of change. `$count` is the number of users, `$first` the first one, `$second` the second
# one (used when there are two), `$others` the users after the first (`$count` minus one).
w6-tile-summary = { $count } membership changes: { $details }
w6-tile-summary-separator = {", "}
w6-tile-summary-joined =
    { $count ->
        [one] { $first } joined
        [2] { $first } and { $second } joined
       *[other] { $first } and { $others } others joined
    }
w6-tile-summary-left =
    { $count ->
        [one] { $first } left
        [2] { $first } and { $second } left
       *[other] { $first } and { $others } others left
    }
w6-tile-summary-invited =
    { $count ->
        [one] { $first } was invited
        [2] { $first } and { $second } were invited
       *[other] { $first } and { $others } others were invited
    }
w6-tile-summary-accepted =
    { $count ->
        [one] { $first } accepted the invitation
        [2] { $first } and { $second } accepted the invitation
       *[other] { $first } and { $others } others accepted the invitation
    }
w6-tile-summary-rejected =
    { $count ->
        [one] { $first } rejected the invitation
        [2] { $first } and { $second } rejected the invitation
       *[other] { $first } and { $others } others rejected the invitation
    }
w6-tile-summary-revoked =
    { $count ->
        [one] { $first } had their invitation withdrawn
        [2] { $first } and { $second } had their invitations withdrawn
       *[other] { $first } and { $others } others had their invitations withdrawn
    }
w6-tile-summary-removed =
    { $count ->
        [one] { $first } was removed
        [2] { $first } and { $second } were removed
       *[other] { $first } and { $others } others were removed
    }
w6-tile-summary-banned =
    { $count ->
        [one] { $first } was banned
        [2] { $first } and { $second } were banned
       *[other] { $first } and { $others } others were banned
    }
w6-tile-summary-unbanned =
    { $count ->
        [one] { $first } was unbanned
        [2] { $first } and { $second } were unbanned
       *[other] { $first } and { $others } others were unbanned
    }
w6-tile-summary-removed-and-banned =
    { $count ->
        [one] { $first } was removed and banned
        [2] { $first } and { $second } were removed and banned
       *[other] { $first } and { $others } others were removed and banned
    }
w6-tile-summary-knocked =
    { $count ->
        [one] { $first } asked to join
        [2] { $first } and { $second } asked to join
       *[other] { $first } and { $others } others asked to join
    }
w6-tile-summary-knock-withdrawn =
    { $count ->
        [one] { $first } withdrew their request to join
        [2] { $first } and { $second } withdrew their request to join
       *[other] { $first } and { $others } others withdrew their request to join
    }
w6-tile-summary-knock-accepted =
    { $count ->
        [one] { $first } had their request to join accepted
        [2] { $first } and { $second } had their requests to join accepted
       *[other] { $first } and { $others } others had their requests to join accepted
    }
w6-tile-summary-knock-denied =
    { $count ->
        [one] { $first } had their request to join denied
        [2] { $first } and { $second } had their requests to join denied
       *[other] { $first } and { $others } others had their requests to join denied
    }
w6-tile-summary-membership =
    { $count ->
        [one] { $first } changed their membership
        [2] { $first } and { $second } changed their membership
       *[other] { $first } and { $others } others changed their membership
    }
w6-tile-summary-profile =
    { $count ->
        [one] { $first } changed their profile
        [2] { $first } and { $second } changed their profile
       *[other] { $first } and { $others } others changed their profile
    }
w6-tile-expand = Expand
w6-tile-collapse = Collapse
# Undecryptable, removed and unsupported events.
w6-tile-utd = Unable to decrypt message
w6-tile-utd-sent-before-joined = You don't have access to this message
w6-tile-utd-historical-no-backup = Historical messages are not available on this device
w6-tile-utd-historical-unverified-device = You need to verify this device for access to historical messages
w6-tile-utd-withheld-unverified-device = The sender has blocked you from receiving this message because your device is unverified
w6-tile-utd-identity-changed = Sender's verified digital identity was reset
w6-tile-utd-unsigned-device = Sent from an insecure device.
w6-tile-redacted = Message deleted
w6-tile-unsupported = Unsupported event
w6-tile-timeline-start = This is the beginning of the room
w6-tile-read-marker = New messages
# Message placeholder (replaced by 6.4b1).
w6-tile-image = [image]
w6-tile-file = [file]

## tile actions (6.4c1)
w6-actions-react-thumbs-up = React with thumbs up
w6-actions-react-heart = React with heart
w6-actions-react-laugh = React with laughing face
w6-actions-reply = Reply
w6-actions-edit = Edit
w6-actions-options = Options
w6-actions-retry = Retry
w6-actions-cancel = Cancel
w6-actions-copy-text = Copy text
w6-actions-copy-link = Copy link
w6-actions-remove = Remove
w6-actions-remove-title = Remove message?
w6-actions-remove-body = You are about to remove this message. This can't be undone.

## verification and recovery (6.6)
w6-verify-title = Verify this session
w6-verify-emoji-title = Compare emoji
w6-verify-choose = Verify this session from another device, or with your recovery key.
w6-verify-with-device = Verify with another device
w6-verify-with-key = Use recovery key
w6-verify-cant-confirm = Can't confirm?
w6-verify-cancel = Cancel
w6-verify-close = Close
w6-verify-waiting = Waiting for the other device to accept…
w6-verify-working = Working…
w6-verify-emoji-intro = Check that the other device shows the same emoji, in the same order.
w6-verify-decimals-intro = Check that the other device shows the same numbers.
w6-verify-decimals = { $first } { $second } { $third }
w6-verify-from-device = { $user } ({ $device })
w6-verify-match = They match
w6-verify-mismatch = They don't match
w6-verify-done = This session is verified.
w6-verify-mismatched = The emoji did not match. Someone may be trying to intercept the verification. Don't continue, and check the other device again.
w6-verify-cancelled-by-us = You cancelled the verification.
w6-verify-cancelled-simultaneous = Both devices started a verification at the same time. Start it again from one device only.
w6-verify-cancelled-by-them = The other side cancelled the verification.
w6-verify-cancelled-timeout = The verification timed out.
w6-verify-cancelled-unknown-transaction = The other device did not recognise this verification.
w6-verify-cancelled-unknown-method = The other device does not support this verification method.
w6-verify-cancelled-unexpected-message = The verification failed because a message arrived out of order.
w6-verify-cancelled-key-mismatch = The encryption keys did not match.
w6-verify-cancelled-user-mismatch = The verification was for a different user.
w6-verify-cancelled-invalid-message = The verification message was invalid.
w6-verify-cancelled-accepted = The request was accepted by another device.
w6-verify-cancelled-mismatched-commitment = The verification keys did not match the commitment.
w6-verify-cancelled-mismatched-sas = The emoji did not match.
w6-verify-ended = The verification ended.
w6-verify-try-again = Try again
w6-verify-failed = Something went wrong. Try again.
w6-recovery-enter-title = Enter recovery key
w6-recovery-enter-intro = Enter your recovery key to unlock your encrypted messages on this session.
w6-recovery-key-placeholder = Recovery key
w6-recovery-key-invalid = That recovery key is not valid. Check it and try again.
w6-recovery-continue = Continue
w6-recovery-set-up-title = Set up recovery
w6-recovery-change-title = Change recovery key
w6-recovery-progress-starting = Starting…
w6-recovery-progress-backup = Creating the key backup…
w6-recovery-progress-key = Creating the recovery key…
w6-recovery-progress-upload = Backing up keys: { $uploaded } of { $total }
w6-recovery-key-title = Recovery key
w6-recovery-key-intro = Store this key somewhere safe. You will need it to recover your messages if you lose access to your devices. It is shown only once.
w6-recovery-copy = Copy
w6-recovery-save = Save
w6-recovery-done = I've saved it
w6-recovery-key-other = The recovery key could not be checked. Try again.
w6-recovery-failed = Something went wrong with recovery. Close this and try again.
w6-recovery-reset-title = Reset identity
w6-recovery-reset-password-intro = Confirm your password to reset your encryption identity.
w6-recovery-password-placeholder = Password
w6-recovery-wrong-password = Wrong password. Try again.
w6-recovery-reset-browser-intro = Continue the reset in your browser, then come back.
w6-recovery-accepted = Recovery key accepted. Your encrypted messages can now be read.
w6-recovery-reset-done = Your encryption identity was reset.

# Tile decorations (6.4c2): reply preview, edited marker, shield, reactions, send status, receipts.
w6-deco-reply-unloaded = In reply to a message
w6-deco-edited = (edited)
w6-deco-sending = Sending…
w6-deco-failed = Failed to send
w6-deco-retry = Retry
w6-deco-cancel = Cancel
w6-deco-uploading = Uploading { $percent }%
w6-deco-thread-replies =
    { $count ->
        [one] 1 reply
       *[other] { $count } replies
    }
w6-deco-media-image = Image
w6-deco-media-video = Video
w6-deco-media-audio = Audio
w6-deco-media-file = File
w6-deco-media-prefix = { $prefix }: { $preview }
w6-action-thread = Reply in thread
w6-deco-separator = {", "}
w6-deco-reactions-more =
    { $count ->
        [one] and { $count } other
       *[other] and { $count } others
    }
w6-deco-reactions-with-more = { $list } { $others }
w6-deco-receipts-more = +{ $count }
w6-deco-shield-authenticity = The authenticity of this encrypted message cannot be guaranteed on this device.
w6-deco-shield-unknown-device = Encrypted by an unknown or deleted device.
w6-deco-shield-unsigned-device = Encrypted by a device not verified by its owner.
w6-deco-shield-unverified-identity = Encrypted by a user you have not verified.
w6-deco-shield-verification-violation = Encrypted by a user whose identity changed after you verified them.
w6-deco-shield-mismatched-sender = The sender does not match the device that sent this message.
w6-deco-shield-sent-in-clear = Sent in clear text.

## Composer (6.5a)
w6-composer-replying-to = Replying to { $name }
w6-composer-editing = Editing message
w6-composer-cancel = Cancel
w6-composer-emoji = Emoji
w6-composer-more-options = More options
w6-composer-send = Send
w6-composer-attach = Attachment
w6-composer-attach-file = File
w6-composer-attach-poll = Poll
w6-composer-attach-location = Location
w6-composer-attach-voice = Voice message
w6-composer-thread-no-files = Files cannot be sent in a thread yet.

## 6.5b composer extras (autocomplete, emoji picker, attach menu)
w6-composer-cmd-me = Send an emote

## 6.7 right panel
w6-panel-people = People
w6-panel-members =
    { $count ->
        [one] 1 member
       *[other] { $count } members
    }
w6-panel-back = Back
w6-panel-filter = Filter people
w6-panel-invite = Invite
w6-panel-section-joined = Joined
w6-panel-section-invited = Invited
w6-panel-no-matches = No one matches this filter
w6-panel-power-admin = Admin
w6-panel-power-moderator = Moderator
w6-panel-send-message = Send message
w6-panel-verify = Verify
w6-panel-remove = Remove from room
w6-panel-ban = Ban from room
w6-panel-error-action = The action failed. Try again.
w6-panel-security = Security
w6-panel-admin-tools = Admin Tools
w6-panel-share-link = Share Link

## 6.8 thread view
w6-thread-title = Thread
w6-thread-close = Close thread
w6-thread-loading = Loading thread…
w6-thread-load-failed = The thread could not be loaded.
w6-thread-empty = No replies yet.
w6-panel-pinned = Pinned messages
w6-panel-pinned-count =
    { $count ->
        [one] 1 pinned message
       *[other] { $count } pinned messages
    }
w6-panel-pinned-loading = Loading pinned messages…
w6-panel-pinned-failed = Failed to load pinned messages
w6-panel-pinned-empty = No pinned messages
w6-panel-pinned-empty-hint = Pin important messages so that they can be easily discovered
w6-panel-pinned-unavailable = Message unavailable
w6-panel-extensions = Extensions
w6-panel-extensions-placeholder = Extensions are not available yet.
w6-panel-settings = Settings
w6-panel-power-level = Power level
w6-panel-power-default = Default
w6-panel-power-option = { $role } ({ $level })
w6-panel-power-custom = Custom ({ $level })
w6-panel-confirm-kick = Remove { $name } from the room?
w6-panel-confirm-ban = Ban { $name } from the room?
w6-panel-confirm = Confirm
w6-panel-cancel = Cancel
w6-panel-reason = Reason (optional)
w6-panel-unpin = Unpin

## 6.11b room settings: roles and permissions, notifications
w6-room-roles-loading = Loading permissions…
w6-room-roles-load-failed = Failed to load permissions.
w6-room-roles-error-change = Failed to change power level
w6-room-roles-admin = Admin
w6-room-roles-moderator = Moderator
w6-room-roles-default = Default
w6-room-roles-custom = Custom ({ $level })
w6-room-roles-privileged = Privileged Users
w6-room-roles-no-privileged = No users have specific privileges in this room
w6-room-roles-no-privileged-space = No users have specific privileges in this space
w6-room-roles-permissions = Permissions
w6-room-roles-default-users = Default role
w6-room-roles-default-events = Send messages
w6-room-roles-default-state = Change settings
w6-room-roles-default-ban = Ban users
w6-room-roles-default-kick = Remove users
w6-room-roles-default-invite = Invite users
w6-room-roles-default-redact = Remove messages sent by others
w6-room-roles-event-name = Change room name
w6-room-roles-event-avatar = Change room avatar
w6-room-roles-event-topic = Change topic
w6-room-roles-event-canonical-alias = Change main address for the room
w6-room-roles-event-history-visibility = Change history visibility
w6-room-roles-event-power-levels = Change permissions
w6-room-roles-event-encryption = Enable room encryption
w6-room-roles-event-tombstone = Upgrade the room
w6-room-roles-event-server-acl = Change server ACLs
w6-room-roles-event-pinned-events = Manage pinned events
w6-room-roles-event-reaction = Send reactions
w6-room-roles-event-redaction = Remove messages sent by me
w6-room-notif-loading = Loading notification settings…
w6-room-notif-load-failed = Failed to load notification settings.
w6-room-notif-error = The notification setting could not be changed. Try again.
w6-room-notif-default = Match default setting
w6-room-notif-all = All messages
w6-room-notif-mentions = @mentions & keywords
w6-room-notif-off = Off

## 6.9a spaces: space bar, space home, explore page
w6-spaces-home = Home
w6-spaces-show-all-rooms = Show all rooms
w6-spaces-explore-rooms = Explore rooms
w6-spaces-settings = Settings
w6-spaces-leave = Leave space
w6-spaces-space-tag = Space
w6-spaces-suggested = Suggested
w6-spaces-members =
    { $count ->
        [one] 1 member
       *[other] { $count } members
    }
w6-spaces-view = View
w6-spaces-join = Join
w6-spaces-joining = Joining…
w6-spaces-join-failed = Could not join this room. Try again.
w6-spaces-close = Close
w6-spaces-load-more = Load more
w6-spaces-empty = No rooms in this space.
w6-spaces-loading = Loading rooms…
w6-spaces-expand = Expand
w6-spaces-collapse = Collapse
w6-spaces-leave-confirm = Leave { $name }?
w6-spaces-leave-action = Leave
w6-spaces-cancel = Cancel
w6-spaces-leave-failed = Failed to leave the space

## 6.11a room settings dialog: shell, General, Security & Privacy, Advanced
w6-room-settings-title = Room Settings - { $name }
w6-room-settings-tab-general = General
w6-room-settings-tab-security = Security & Privacy
w6-room-settings-tab-roles = Roles & Permissions
w6-room-settings-tab-notifications = Notifications
w6-room-settings-tab-bridges = Bridges
w6-room-settings-tab-advanced = Advanced
w6-room-settings-tab-extensions = Extensions
w6-room-settings-bridges-empty = No bridges are connected to this room.
w6-room-settings-loading = Loading…
w6-room-settings-load-failed = Failed to load the room settings.
w6-room-settings-error = The change could not be saved. Try again.
w6-room-settings-name = Room name
w6-room-settings-topic = Topic
w6-room-settings-save = Save
w6-room-settings-url-previews = Show previews of links in this room
w6-room-settings-addresses = Addresses
w6-room-settings-published = Published in the room directory
w6-room-settings-main = Main address
w6-room-settings-main-none = None
w6-room-settings-remove = Remove
w6-room-settings-alias-placeholder = #address:server
w6-room-settings-alias-add = Add address
w6-room-settings-alias-invalid = An address is a name such as #team:server, without spaces.
w6-room-settings-alias-no-server = Can't add an address: your server is unknown.
w6-room-settings-avatar = Room avatar
w6-room-settings-avatar-change = Change avatar
w6-room-settings-avatar-remove = Remove avatar
w6-room-settings-join-title = Who can join
w6-room-settings-join-invite = Invited people only
w6-room-settings-join-public = Anyone
w6-room-settings-join-knock = Ask to join
w6-room-settings-join-restricted = Members of other spaces
w6-room-settings-guest = Allow guests to join
w6-room-settings-history-title = History visibility
w6-room-settings-history-world = Anyone
w6-room-settings-history-shared = Members (full history)
w6-room-settings-history-invited = Members since they were invited
w6-room-settings-history-joined = Members since they joined
w6-room-settings-encryption-title = Encryption
w6-room-settings-encryption-on = End-to-end encryption is on
w6-room-settings-encryption-warning = Encryption cannot be turned off once it is on.
w6-room-settings-encryption-enable = Enable encryption
w6-room-settings-encryption-confirm = Once enabled, encryption cannot be disabled.
w6-room-settings-cancel = Cancel
w6-room-settings-advanced-title = Advanced
w6-room-settings-room-id = Internal room ID
w6-room-settings-copy = Copy

## user settings (6.12a)
w6-user-settings-tab-account = Account
w6-user-settings-tab-notifications = Notifications
w6-user-settings-tab-appearance = Appearance
w6-user-settings-tab-keyboard = Keyboard
w6-user-settings-tab-extensions = Features
w6-user-settings-account-title = Account
w6-user-settings-account-user-id = User ID
w6-user-settings-copy = Copy
w6-user-settings-no-user = —
w6-user-settings-soon = Coming soon.
w6-user-settings-keyboard-title = Keyboard shortcuts
w6-user-settings-keyboard-action = Action
w6-user-settings-keyboard-keys = Keys
w6-user-settings-keyboard-close-dialog = Close dialog or context menu

## user settings: notifications (6.12b)
w6-user-settings-notif-loading = Loading…
w6-user-settings-notif-load-failed = Could not load notification settings.
w6-user-settings-notif-retry = Try again
w6-user-settings-notif-desktop-session = Enable desktop notifications for this session
w6-user-settings-notif-error = Could not save the change. Settings were reloaded.
w6-user-settings-notif-default-title = Default notifications
w6-user-settings-notif-direct-messages = Direct messages
w6-user-settings-notif-group-chats = Group chats
w6-user-settings-notif-all-messages = All messages
w6-user-settings-notif-mentions-only = Mentions and keywords
w6-user-settings-notif-mentions-title = Mentions and keywords
w6-user-settings-notif-user-mentions = Messages that mention me
w6-user-settings-notif-room-mentions = @room mentions
w6-user-settings-notif-keyword-placeholder = Add a keyword
w6-user-settings-notif-keyword-add = Add
w6-user-settings-notif-keyword-remove = Remove { $keyword }
w6-user-settings-notif-keyword-label = New keyword
w6-user-settings-notif-other-title = Other
w6-user-settings-notif-invites = Invites
w6-user-settings-notif-calls = Calls
w6-user-settings-notif-email-title = Email notifications
w6-user-settings-notif-email-none = No email address gets notifications. Managing addresses is not available yet.

## user settings: appearance (6.12a)
w6-user-settings-appearance-theme-title = Theme
w6-user-settings-appearance-theme-system = Match system
w6-user-settings-appearance-theme-light = Light
w6-user-settings-appearance-theme-dark = Dark
w6-user-settings-appearance-high-contrast = High contrast
w6-user-settings-appearance-text-size-title = Text size
w6-user-settings-appearance-text-size-percent = { $percent } %
w6-user-settings-appearance-error = Could not save the change.
