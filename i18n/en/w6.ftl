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
auth-continue-with = Continue with
auth-sso-button = Sign in with single sign-on
auth-no-flows = The server offers no login method.
auth-cancel = Cancel
auth-copy-link = Copy link
auth-error-credentials = Incorrect username and/or password.
auth-error-password = Incorrect password.
auth-error-network = Can't reach the server.
auth-error-rate-limit = Too many attempts in a short time. Wait some time before trying again.
auth-error-other = Something went wrong. Please try again.
auth-picker-title = Choose a server
auth-picker-hint = Enter a server name such as matrix.org, or the address of a homeserver.
auth-picker-label = Server name or URL
auth-browser-title = Go to your browser to complete sign in
auth-browser-body = Finish signing in in your browser. This screen continues when you are done.
auth-browser-failed-title = Couldn't open your browser
auth-browser-failed-body = Open this link in your browser to continue signing in.
auth-soft-logout-title = You're signed out
auth-soft-logout-intro = Enter your password to sign in and regain access to your account.
auth-signed-in-as = Signed in as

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
w6-room-list-weekday-sun = Sun
w6-room-list-weekday-mon = Mon
w6-room-list-weekday-tue = Tue
w6-room-list-weekday-wed = Wed
w6-room-list-weekday-thu = Thu
w6-room-list-weekday-fri = Fri
w6-room-list-weekday-sat = Sat
w6-room-list-month-jan = Jan
w6-room-list-month-feb = Feb
w6-room-list-month-mar = Mar
w6-room-list-month-apr = Apr
w6-room-list-month-may = May
w6-room-list-month-jun = Jun
w6-room-list-month-jul = Jul
w6-room-list-month-aug = Aug
w6-room-list-month-sep = Sep
w6-room-list-month-oct = Oct
w6-room-list-month-nov = Nov
w6-room-list-month-dec = Dec

## room list header and context menu (6.3a2)
w6-room-list-filter-all = All
w6-room-list-filter-unread = Unread
w6-room-list-filter-people = People
w6-room-list-filter-rooms = Rooms
w6-room-list-filter-favourites = Favourites
w6-room-list-filter-mentions = Mentions
w6-room-list-filter-invites = Invites
w6-room-list-filter-low-priority = Low priority
w6-room-list-sort = Sort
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
w6-room-list-menu-remove-low-priority = Remove from low priority
w6-room-list-menu-leave = Leave
w6-room-list-leave-title = Leave room?
w6-room-list-leave-body = Are you sure you want to leave this room?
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

## room view (6.4a)
w6-room-no-room = No room selected
w6-room-encrypted = Encrypted
w6-room-calls-unavailable = Calls are not available yet
w6-room-voice-call = Voice call
w6-room-video-call = Video call
w6-room-info = Room info
w6-room-jump-unread = Jump to first unread message
w6-room-jump-bottom = Jump to latest
w6-room-typing-one = is typing…
w6-room-typing-many = are typing…
w6-room-typing-and = and
w6-room-typing-others = others
w6-room-invited-by = Invited by
w6-room-loading-invite = Loading the invite…
w6-room-accept = Accept
w6-room-decline = Decline
w6-room-join = Join
w6-room-requested = You requested to join this room
w6-room-banned = You were banned from this room
w6-room-error-invite = Could not load this invite.
w6-room-error-action = The request failed. Try again.

## app wiring (6.4a)
w6-app-quick-switcher = Quick switcher
w6-app-verify = Verify
w6-app-verify-request = Verification request

## state, UTD and redacted tiles (6.4b2)
# State sentences: "{sender} {fragment} {name}". Names are filled in by the code.
w6-tile-joined-room = joined the room
w6-tile-left-room = left the room
w6-tile-invited = invited
w6-tile-accepted-invite = accepted the invitation
w6-tile-rejected-invite = rejected the invitation
w6-tile-withdrew-invite = withdrew the invitation for
w6-tile-removed = removed
w6-tile-banned = banned
w6-tile-unbanned = unbanned
w6-tile-removed-and-banned = removed and banned
w6-tile-knocked = asked to join the room
w6-tile-knock-accepted = accepted the request to join from
w6-tile-knock-withdrawn = withdrew the request to join
w6-tile-knock-denied = denied the request to join from
w6-tile-membership-changed = changed the membership of
w6-tile-reason = Reason:
w6-tile-display-name-changed = changed their display name to
w6-tile-display-name-removed = removed their display name
w6-tile-avatar-changed = changed their profile picture
w6-tile-avatar-removed = removed their profile picture
w6-tile-name-changed = changed the room name to
w6-tile-name-removed = removed the room name
w6-tile-topic-changed = changed the topic to
w6-tile-topic-removed = removed the room topic
w6-tile-room-avatar-changed = changed the room avatar
w6-tile-room-avatar-removed = removed the room avatar
w6-tile-alias-changed = set the main address of this room to
w6-tile-alias-removed = removed the main address of this room
w6-tile-created = created and configured the room
w6-tile-encryption-enabled = enabled end-to-end encryption
w6-tile-settings-changed = changed the room settings
w6-tile-upgraded = upgraded this room to a new version
# Summary of a run: "5 membership changes", "Alice and 2 others joined, Bob left".
w6-tile-membership-changes = membership changes
w6-tile-and = and
w6-tile-others = others
w6-tile-verb-joined = joined
w6-tile-verb-left = left
w6-tile-verb-invited = was invited
w6-tile-verb-invited-many = were invited
w6-tile-verb-removed = was removed
w6-tile-verb-removed-many = were removed
w6-tile-verb-banned = was banned
w6-tile-verb-banned-many = were banned
w6-tile-verb-unbanned = was unbanned
w6-tile-verb-unbanned-many = were unbanned
w6-tile-verb-accepted-invite = accepted the invitation
w6-tile-verb-rejected-invite = rejected the invitation
w6-tile-verb-revoked = had their invitation withdrawn
w6-tile-verb-revoked-many = had their invitations withdrawn
w6-tile-verb-removed-and-banned = was removed and banned
w6-tile-verb-removed-and-banned-many = were removed and banned
w6-tile-verb-knocked = asked to join
w6-tile-verb-knock-withdrawn = withdrew their request to join
w6-tile-verb-knock-accepted = had their request to join accepted
w6-tile-verb-knock-accepted-many = had their requests to join accepted
w6-tile-verb-knock-denied = had their request to join denied
w6-tile-verb-knock-denied-many = had their requests to join denied
w6-tile-verb-membership = changed their membership
w6-tile-verb-profile = changed their profile
w6-tile-expand = Expand
w6-tile-collapse = Collapse
# Undecryptable, removed and unsupported events.
w6-tile-utd = Unable to decrypt message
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
w6-verify-match = They match
w6-verify-mismatch = They don't match
w6-verify-done = This session is verified.
w6-verify-mismatched = The emoji did not match. Someone may be trying to intercept the verification. Don't continue, and check the other device again.
w6-verify-cancelled-by-us = You cancelled the verification.
w6-verify-cancelled-by-them = The other side cancelled the verification.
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
w6-recovery-progress-upload = Backing up keys:
w6-recovery-progress-of = of
w6-recovery-key-title = Recovery key
w6-recovery-key-intro = Store this key somewhere safe. You will need it to recover your messages if you lose access to your devices. It is shown only once.
w6-recovery-copy = Copy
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
