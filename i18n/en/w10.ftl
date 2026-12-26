# W10 strings (Fluent). Reuse element-web key names (docs/rules/ui.md).
w10-placeholder = W10

## Features tab (10.2)
w10-settings-features = Features
w10-features-intro = Optional features. Changes apply at once.
w10-features-loading = Loading…
w10-features-failed = Could not save the change. Try again.
w10-feature-hide-room = Hide rooms
w10-feature-hide-room-description = Right-click a room and choose "Hide room" to remove it from the room list. Unhide it from the Hidden rooms tab.
w10-feature-pin-rooms = Pinned rooms
w10-feature-pin-rooms-description = Pin rooms from the room menu; they show as buttons in the space bar, below the spaces.
w10-feature-room-list-sections = Room list sections
w10-feature-room-list-sections-description = Show or hide each room list section, and add a Latest section with every conversation, newest first.
w10-feature-status-control = Status control
w10-feature-status-control-description = Choose Online, Away, Busy, Offline or Automatic from the menu of your avatar.
w10-feature-user-status = User status
w10-feature-user-status-description = Set an emoji and a short text shown next to your name.
w10-feature-message-logger = Deleted message logger
w10-feature-message-logger-description = Remembers message text on this device and shows deleted messages in red, with a dismiss button.
w10-feature-save-message = Saved messages
w10-feature-save-message-description = Right-click a message to save it; open your saved messages from the space bar.
w10-feature-message-subscriptions = Message subscriptions
w10-feature-message-subscriptions-description = Gather every message containing a word you choose from a room you choose, in a space bar button.
w10-feature-gif-picker = GIFs & memes
w10-feature-gif-picker-description = Adds a button to the composer to search GIFs and memes from Giphy, Klipy, urGIF, Imgflip or Wikimedia Commons and send them.
w10-feature-autocorrect = Autocorrect
w10-feature-autocorrect-description = Spelling and grammar checks in the composer, using a LanguageTool server.
w10-feature-themes = Custom themes
w10-feature-themes-description = Apply and stack custom themes: bundled, imported, or generated from an image.
w10-feature-clean-urls = Clean URLs
w10-feature-clean-urls-description = Removes tracking parameters (utm_*, fbclid, gclid…) from the links in the messages you send.
w10-feature-anonymise-uploads = Anonymise uploads
w10-feature-anonymise-uploads-description = Sends files under a random name and removes the metadata (EXIF, GPS, camera, author) from JPEG and PNG images.
w10-feature-blur-media = Blur media
w10-feature-blur-media-description = Images and videos stay blurred until you click them.
w10-feature-ghost-mode = Ghost mode
w10-feature-ghost-mode-description = Stops sending read receipts (private ones are sent instead), typing notifications and your online presence. Hides only, nothing is faked.
w10-feature-streamer-mode = Streamer mode
w10-feature-streamer-mode-description = Hides the names, the avatars and the message previews outside the open timeline, in the room list, the timeline and the desktop notifications, so you can share your screen. Message bodies in the open room stay visible.

## Hide room (10.3)
w10-hide-room = Hide room
w10-settings-hidden-rooms = Hidden rooms
w10-hidden-rooms-intro = Hidden rooms don't show in the room list or in spaces. Invites still show.
w10-hidden-rooms-empty = No hidden rooms.
w10-unhide-room = Unhide
w10-unhide-room-named = Unhide { $room }
w10-hidden-rooms-failed = Could not update the hidden rooms. Try again.

## Pin rooms (10.4)
w10-pin-room = Pin room
w10-unpin-room = Unpin room

## Room list sections (10.5)
w10-settings-room-list = Room list
w10-room-list-intro = Choose the filters shown above the room list. Latest shows every conversation, newest first.
w10-section-unreads = Unreads
w10-section-people = People
w10-section-rooms = Rooms
w10-section-mentions = Mentions
w10-section-invites = Invites
w10-section-latest = Latest
w10-room-list-failed = Could not save the change. Try again.

## Save message (10.9)
w10-save-message = Save message
w10-unsave-message = Remove from saved messages
w10-saved-messages = Saved messages
w10-saved-search = Search saved messages
w10-saved-empty = No saved messages.
w10-saved-no-match = No saved message matches.
w10-saved-jump = Jump
w10-saved-jump-named = Jump to the message from { $sender }
w10-saved-remove = Remove
w10-saved-remove-named = Remove the message from { $sender }
w10-saved-failed = Could not update the saved messages. Try again.

## GIF picker (10.11)
w10-gif-picker = GIFs & memes
w10-gif-provider = GIF provider
w10-gif-provider-giphy = Giphy
w10-gif-provider-klipy = Klipy
w10-gif-provider-urgif = urGIF
w10-gif-provider-imgflip = Imgflip
w10-gif-provider-wikimedia = Wikimedia Commons
w10-gif-attribution = via { $provider }
w10-gif-privacy = Searches are sent to { $provider } while the GIF picker is on.
w10-gif-popular = Popular on { $provider }
w10-gif-no-key-needed = No API key needed.
w10-gif-search = Search GIFs
w10-gif-search-button = Search
w10-gif-keys-named = API keys for { $provider }
w10-gif-no-key = Add an API key for { $provider } to search.
w10-gif-searching = Searching...
w10-gif-search-failed = Could not search GIFs. Try again.
w10-gif-settings-failed = Could not update the GIF settings. Try again.
w10-gif-no-favourites = No favourite GIFs yet. Star a GIF to keep it here.
w10-gif-no-results = No GIF found.
w10-gif-favourite = Add to favourites
w10-gif-unfavourite = Remove from favourites
w10-gif-downloading = Downloading the GIF...
w10-gif-download-failed = Could not download the GIF. Try again.
w10-gif-key-title = { $provider } API key
w10-gif-key-label = API key
w10-gif-key-placeholder = Paste your API key
w10-gif-key-save = Save
w10-gif-key-remove = Remove key
w10-gif-key-cancel = Cancel
w10-gif = GIF
w10-gif-button = GIF

## Status control (10.6)
w10-status-online = Online
w10-status-away = Away
w10-status-busy = Busy
w10-status-offline = Offline
w10-status-automatic = Automatic
w10-status-failed = Could not change your status.

## Message logger (10.8)
w10-settings-message-logger = Message logger
w10-logger-intro = The message log stays on this device and is encrypted. It keeps the text of messages that are deleted, so you can still read them.
w10-logger-entries = Max messages kept
w10-logger-body = Max characters per message
w10-logger-range = Between { $min } and { $max }. The oldest messages are dropped first.
w10-logger-apply = Apply
w10-logger-invalid = Enter a whole number in each field. Nothing was changed.
w10-logger-clamped = Values out of range were set to the nearest limit ({ $min } to { $max }).
w10-logger-failed = Could not update the message log limits. Try again.
w10-logger-clear = Clear log
w10-logger-clear-help = Deletes every message in the log. This cannot be undone.
w10-logger-confirm-clear = Confirm clear
w10-logger-clear-failed = Could not clear the message log. Try again.
w10-logger-update-failed = Could not update the message log. Try again.
w10-logger-deleted = Deleted message
w10-logger-dismiss = ×
w10-logger-dismiss-label = Dismiss deleted message

## Message subscriptions (10.10b)
w10-settings-subscriptions = Subscriptions
w10-subs-settings-intro = Each subscription collects the messages that contain a word, in one room, over a look-back window.
w10-subs-hint = Add one from a room's menu.
w10-subs-settings-empty = No subscriptions yet.
w10-subs-settings-failed = Could not load your subscriptions. Try again.
w10-subs-row = { $word } — { $room } — { $look_back } — { $total }
w10-subs-look-back = last { $count ->
    [one] 1 day
   *[other] { $count } days
}
w10-subs-no-limit = no limit
w10-subs-total = { $count ->
    [one] 1 match
   *[other] { $count } matches
}
w10-subs-remove = Remove
w10-subs-remove-named = Remove the subscription to { $word } in { $room }
w10-subs-title = { $word } in { $room }
w10-subs-dialog = Subscription
w10-subs-add-entry = Subscribe to a word…
w10-subs-add-title = Subscribe to a word
w10-subs-add-submit = Subscribe
w10-subs-add-failed = Could not add the subscription. Try again.
w10-subs-word-label = Word
w10-subs-word-placeholder = A word to follow
w10-subs-days-label = Look back (days)
w10-subs-days-placeholder = 7
w10-subs-days-help = 0 means no limit. The largest look-back is { $max } days.
w10-subs-invalid-word = Enter a word of 1 to { $max } characters.
w10-subs-invalid-days = Enter a whole number of days, from 0 to { $max }.
w10-subs-matches-loading = Loading…
w10-subs-matches-empty = No messages match yet
w10-subs-matches-failed = Could not load the messages. Try again.
w10-subs-remove-failed = Could not remove the subscription. Try again.
w10-subs-open = Open
w10-subs-open-named = Open the subscription to { $word } in { $room }
w10-subs-more = +{ $count }
w10-subs-more-title = { $count ->
    [one] One more subscription, in Settings
   *[other] { $count } more subscriptions, in Settings
}
w10-subs-jump = Jump
w10-subs-jump-named = Jump to the message from { $sender }

w10-settings-autocorrect = Autocorrect
w10-autocorrect-intro = Underlines spelling and grammar problems as you type in the composer. Click an underlined word to see its suggestions.
w10-autocorrect-check-failed = The last spelling check failed. Check the server address, and that the server is running. Nothing is underlined until a check works.
w10-autocorrect-privacy = The text of the composer is sent to the LanguageTool server below, a moment after you stop typing. Nothing is sent while Autocorrect is off.
w10-autocorrect-loading = Loading the Autocorrect settings…
w10-autocorrect-server = LanguageTool server
w10-autocorrect-server-help = http:// only for this computer, https:// for any other server. Leave empty to use the default.
w10-autocorrect-language = Language
w10-autocorrect-language-help = A language code such as en-US or fr, or auto to let the server detect it.
w10-autocorrect-username = User name
w10-autocorrect-username-help = Sent with the checks, for a LanguageTool account. Leave empty to send none.
w10-autocorrect-key = API key
w10-autocorrect-key-help = Kept in the system keyring, not in the settings file. Press Enter to save it.
w10-autocorrect-key-saved = An API key is saved.
w10-autocorrect-key-none = No API key is saved.
w10-autocorrect-save-key = Save key
w10-autocorrect-remove-key = Remove key
w10-autocorrect-key-failed = The API key could not be saved or removed. Try again.
w10-autocorrect-native = Turn off the native spellcheck
w10-autocorrect-native-help = While Autocorrect is on, the composer uses only Autocorrect's underlines, not the spellcheck of the system.
w10-autocorrect-invalid = Check the server address, language and username.
w10-autocorrect-save-failed = The settings could not be saved. Try again.
w10-autocorrect-action-failed = The change could not be made. Try again.
w10-autocorrect-save = Save
w10-autocorrect-rules-title = Disabled rules
w10-autocorrect-rules-none = No rule is disabled.
w10-autocorrect-enable = Enable
w10-autocorrect-ignore = Ignore
w10-autocorrect-disable-rule = Disable this rule
w10-autocorrect-clear-ignored = Clear ignored matches ({ $count })

## Themes (10.13b)
w10-settings-themes = Themes
w10-themes-intro = Enabled themes apply in this order, one over the other. A bundled theme can be switched on or off and moved, not edited.
w10-themes-empty = No theme yet. Import one below.
w10-themes-loading = Loading the themes…
w10-themes-failed = The themes could not be loaded. Try again later.
w10-themes-action-failed = The change could not be made. Try again.
w10-themes-up = Up
w10-themes-down = Down
w10-themes-bundled = Bundled theme: it can be switched on or off and moved, not edited.
w10-themes-rename = Rename
w10-themes-delete = Delete
w10-themes-delete-yes = Delete theme
w10-themes-delete-confirm = Delete this theme? This cannot be undone.
w10-themes-unreadable = This theme could not be read, so it is not applied.
w10-themes-name = Name
w10-themes-rename-invalid = The name must have between 1 and 100 characters.
w10-themes-save = Save
w10-themes-cancel = Cancel
w10-themes-token-placeholder = Token name
w10-themes-value-placeholder = Colour
w10-themes-remove-token = Remove
w10-themes-add-token = Add token
w10-themes-err-colour = A colour is not understood. Use a colour such as #1a2b3c.
w10-themes-err-too-large = The theme is too large to save.
w10-themes-err-save = The theme could not be saved. Try again.
w10-themes-import-title = Import a theme
w10-themes-css-note = Only the colour tokens of a CSS theme are used; other CSS is ignored.
w10-themes-paste-placeholder = Paste a theme (JSON or CSS)
w10-themes-import = Import
w10-themes-pick-file = Import from file
w10-themes-pick-title = Choose a theme file
w10-themes-url = Theme URL
w10-themes-url-placeholder = https://example.org/theme.json
w10-themes-fetch = Fetch
w10-themes-import-invalid = This is not a theme that can be read.
w10-themes-import-too-large = The theme is too large.
w10-themes-import-read = The file could not be read.
w10-themes-import-fetch = The theme could not be fetched. Only https:// addresses are used.
w10-themes-import-ignored = Unknown tokens ignored: { $count }.
w10-themes-default-name = Imported theme
w10-themes-from-image = From image
w10-themes-blur = Blurred background
w10-themes-image-pick-title = Choose a background image
w10-themes-image-note = The colours of the image become a theme, and the image its background.
w10-themes-image-invalid = This image cannot be used as a theme.
w10-themes-image-too-large = The image is too large.
w10-themes-image-preparing = Preparing the image…
w10-themes-image-background-failed = The image could not be saved; the theme was added without it.
w10-themes-image-busy = Preparing…
w10-themes-image-cancelled = No image was chosen.
w10-themes-image-add-failed = The theme could not be saved, so the image was not used.

## Blur media (10.6b)
w10-settings-blur-media = Blur media
w10-blur-media-intro = Images and videos stay blurred until you click them.
w10-blur-media-off = Turn on Blur media in the Features tab to choose where it applies.
w10-blur-media-scope-everywhere = Everywhere
w10-blur-media-scope-non-dm = Everywhere except direct messages
w10-blur-media-failed = Could not save the choice. Try again.
w10-blur-media-click-to-show = Click to show

## Ghost mode (6.3): the quick switch of the user menu
w10-ghost-menu-on = Ghost mode: on — click to turn off
w10-ghost-menu-off = Ghost mode: off — click to turn on

## Streamer mode (6.7): the quick switch of the user menu, and what it hides
w10-streamer-menu-on = Streamer mode: on — click to turn off
w10-streamer-menu-off = Streamer mode: off — click to turn on
w10-streamer-hidden = Hidden
w10-streamer-notification-body = New message

## Rageshake (M3)
# Submit debug logs dialog. Element: bug_reporting keys (en_EN.json), except the cancel label.
w10-rageshake-title = Submit debug logs
w10-rageshake-description = Debug logs contain application usage data including your username, the IDs or aliases of the rooms you have visited, which UI elements you last interacted with, and the usernames of other users. They do not contain messages. The report also includes your user ID, your device ID and the app version.
w10-rageshake-introduction = If you've submitted a bug as an issue, debug logs can help us track down the problem.
w10-rageshake-issue = Issue link (optional)
w10-rageshake-notes = Notes
w10-rageshake-additional-context = If there is additional context that would help in analysing the issue, such as what you were doing at the time, room IDs, user IDs, etc., please include those things here.
w10-rageshake-error-empty = Please tell us what went wrong, or link an issue that describes the problem.
w10-rageshake-uploading = Uploading logs…
w10-rageshake-thank-you = Logs sent. Thank you!
w10-rageshake-failed = Failed to send logs: { $error }
w10-rageshake-send = Send logs
w10-rageshake-cancel = Cancel
w10-rageshake-section = Bug reporting

## Voice message tile (M1d)
w10-voice-play = Play voice message
w10-voice-pause = Pause voice message

## Audio file tile (M2c): position and length of the file, e.g. 1:15 / 5:00
w10-audio-play = Play audio
w10-audio-pause = Pause audio
w10-audio-time = { $position } / { $duration }

## Video player controls (M2a): play and pause, mute, position and length of the video
w10-video-play = Play video
w10-video-pause = Pause video
w10-video-mute = Mute
w10-video-unmute = Unmute
w10-video-time = { $position } / { $duration }
w10-video-loading = Loading video…
w10-video-failed = This video could not be played.

## Voice recording composer (M1d-b)
w10-voice-recording = Recording…
w10-voice-cancel = Cancel
w10-voice-send = Send

## Updates (M6b): the Help tab's Updates section, and the toast raised by a new version.
# Element: update keys (en_EN.json), matched by English text.
w10-update-section = Updates
w10-update-check = Check for update
w10-update-checking = Checking for an update…
w10-update-up-to-date = No update available.
w10-update-downloading = Downloading update…
w10-update-failed = Error encountered ({ $errorDetail }).
w10-update-available = Version { $version } is available.
w10-update-restart = Restart to update
w10-update-toast = Version { $version } of { $brand } is available.
w10-update-install-failed = Could not install the update: { $error }
w10-update-none = No update is available right now.

## Share location: the three ways (M5c)
# Element: location_sharing keys (share_type_*, live_share_button, find_my_location, failed_*,
# error_sharing_live_location, live_enable_description), matched by English text.
w10-location-type-pin = Drop a Pin
w10-location-type-own = My current location
w10-location-type-live = My live location
w10-location-live-share = Share for { $duration }
w10-location-find = Find my location
w10-location-not-available = Location not available
w10-location-failed = Failed to fetch your location. Please try again later.
w10-location-timeout = Timed out trying to fetch your location. Please try again later.
w10-location-denied = { $brand } was denied permission to fetch your location. Allow location access in the system settings, then try again.
w10-location-locating = Finding your location…
w10-location-coordinates = Latitude { $latitude }, longitude { $longitude }
w10-location-accuracy = Accuracy: about { $metres } m
w10-location-live-error = An error occurred whilst sharing your live location
w10-location-live-note = Please note: this is a labs feature using a temporary implementation. This means you will not be able to delete your location history, and advanced users will be able to see your location history even after you stop sharing your live location with this room.
w10-location-duration-15min = 15 minutes
w10-location-duration-1h = 1 hour
w10-location-duration-8h = 8 hours

## Live location tiles and the share bar (M5d)
# Element: live_location_active, live_location_ended, live_location_error, live_until,
# loading_live_location, stop (common), matched by English text.
w10-live-sharing = You are sharing your live location
w10-live-stop = Stop
w10-live-error = Live location error
w10-live-ended = Live location ended
w10-live-until = Live until { $time }
w10-live-loading = Loading live location…
# Element: live_description, matched by English text.
w10-live-header = { $name }'s live location
w10-feature-timed-mute = Mute for a time
w10-feature-timed-mute-description = Adds Mute for 1 hour, 8 hours, 24 hours or until you turn it back on to the room menu. The previous notification setting comes back by itself.
w10-mute-one-hour = Mute for 1 hour
w10-mute-eight-hours = Mute for 8 hours
w10-mute-twenty-four-hours = Mute for 24 hours
w10-mute-forever = Mute until I turn it back on
w10-unmute-room = Unmute
w10-spaces-mark-all-read = Mark all as read
w10-spaces-mark-all-failed = Couldn't mark everything as read

w10-feature-message-link-previews = Message link previews
w10-feature-message-link-previews-description = Shows the message that a link to an event of a room you have joined points to, under the message that holds the link. Click it to open the event.
w10-feature-preload-on-hover = Preload rooms on hover
w10-feature-preload-on-hover-description = Opens a room in the background when the pointer rests on it, so it opens instantly. Uses a few extra requests.
w10-preload-aggressiveness = Aggressiveness
w10-preload-level-light = Light
w10-preload-level-balanced = Balanced
w10-preload-level-aggressive = Aggressive
w10-preload-aggressiveness-hint = Light waits longer, loads the first page and keeps one room; Balanced is the default and keeps two; Aggressive preloads right away, also when moving through the room list with the keyboard, and keeps four.
w10-preload-aggressiveness-failed = Could not save the choice. Try again.
w10-quote-loading = Loading the linked message…
w10-quote-unavailable = Unable to load the linked message
w10-quote-room = In { $room }

# Message layout (Appearance tab): the modern grouped layout, the IRC layout, the bubbles.
w10-layout-title = Message layout
w10-layout-group = Modern
w10-layout-irc = IRC (experimental)
w10-layout-bubble = Message bubbles

w10-feature-user-notes = User notes
w10-feature-user-notes-description = Keeps private notes about people, shown on their profile and in the member list.
w10-user-notes-hint = Notes stay on this device by default.
w10-user-notes-local = Keep notes on this device only
w10-user-notes-synced = Sync notes through my Matrix account (stored on your homeserver, not end-to-end encrypted)
w10-feature-code-link-previews = Code link previews
w10-feature-code-link-previews-description = Shows cards for GitHub and GitLab repositories, issues, pull/merge requests and commits.
w10-settings-code-previews = Code link previews
w10-code-previews-intro = Shows cards under messages that link to GitHub or GitLab repositories, issues, pull/merge requests and commits.
w10-code-previews-privacy = Requests go to the public APIs without credentials unless you add a personal token for a host. Tokens are stored in your operating system's keychain.
w10-code-previews-loading = Loading the code link preview settings…
w10-code-previews-hosts = Hosts
w10-code-previews-built-in = Built in
w10-code-previews-token-set = Token saved
w10-code-previews-token-none = No token
w10-code-previews-set-token = Set token
w10-code-previews-change-token = Change token
w10-code-previews-remove = Remove
w10-code-previews-add-label = Add a GitLab host
w10-code-previews-add-placeholder = gitlab.example.org
w10-code-previews-add = Add host
w10-code-previews-invalid-host = Enter a host name such as gitlab.example.org.
w10-code-previews-action-failed = Could not save the change. Try again.
w10-code-previews-token-label = Personal token for { $host }
w10-code-previews-token-help = Optional. Sent only to this host's API; stored in your keychain.
w10-code-previews-save-token = Save token
w10-code-previews-remove-token = Remove token
w10-code-previews-cancel = Cancel
w10-code-previews-token-failed = Could not save the token. Try again.
w10-code-status-open = Open
w10-code-status-closed = Closed
w10-code-status-merged = Merged
w10-code-platform-github = GitHub
w10-code-platform-gitlab = GitLab
w10-code-stars = { $count } stars
w10-code-issue = Issue #{ $number }
w10-code-pull = Pull request #{ $number }
w10-code-merge-request = Merge request !{ $number }
w10-code-commit = Commit { $sha }
w10-code-close = Close preview
w10-code-by = by { $author }
w6-panel-note = Note
w6-panel-note-hint = Private note about this person, saved automatically.
w6-panel-note-saving = Saving…
w6-panel-note-failed = Could not save the note. Try again.
w6-panel-note-too-long = The note is too long (at most { $max } characters).
w6-panel-has-note = Has a note
w6-panel-note-too-large = Your notes are too large to save. Shorten them and try again (at most 6 KB per note and 60 KB in total).
w10-user-notes-switch-failed = Could not change where notes are stored. Your notes stay on this device.
w10-user-notes-too-large = Your notes are too large to sync. Shorten them and try again (at most 60 KB in total).

# Playback speed (W11)
w10-settings-playback-speed = Playback speed
w10-feature-playback-speed = Playback speed
w10-feature-playback-speed-description = Play voice messages and audio files faster or slower.
w10-playback-speed-intro = Adds a speed control to voice messages and audio files, cycling between 1×, 1.5×, 2× and 0.5×.
w10-playback-speed-off = Turn on the Playback speed feature to change the default speed. The settings are kept while it is off.
w10-playback-speed-failed = Couldn't save the playback speed setting. Try again.
w10-playback-speed-default = Default speed
w10-playback-speed-remember = Remember the last speed
w10-playback-speed-value = { $speed }×
w10-playback-speed-chip = Playback speed: { $speed }. Click to change.

# Custom notification sounds (W11)
w10-settings-notification-sounds = Notification sounds
w10-feature-notification-sounds = Custom notification sounds
w10-feature-notification-sounds-description = Use your own sound files for notifications, globally or per room.
w10-notification-sounds-intro = Custom sounds play exactly when the system notification sound would (muted rooms and quiet rules are respected). Files are copied into the app's data directory: at most 2 MB and 30 seconds, in Ogg/Opus, WAV or MP3.
w10-notification-sounds-off = Turn on the Custom notification sounds feature to choose sounds. The sounds and volume are kept while it is off.
w10-notification-sounds-failed = Couldn't save the notification sound setting. Try again.
w10-notification-sounds-default = Default notification sound
w10-notification-sounds-system = System sound
w10-notification-sounds-mention = Mentions and keywords
w10-notification-sounds-mention-fallback = Default notification sound
w10-notification-sounds-volume = Volume
w10-notification-sounds-volume-percent = { $percent }%
w10-notification-sounds-hint = The volume applies to all custom notification sounds. A room's own sound takes precedence over the mention sound, which takes precedence over the default sound.
w10-notification-sounds-room-title = Notification sound
w10-notification-sounds-room-fallback = Account default sound
w10-notification-sounds-change = Change…
w10-notification-sounds-choose = Choose file…
w10-notification-sounds-play-test = Play test
w10-notification-sounds-reset = Reset to default
w10-notification-sounds-pick-title = Choose a notification sound
w10-notification-sounds-error-read = Could not read the file. Choose another file.
w10-notification-sounds-error-too-large = The file is too large. Choose a sound of at most 2 MB.
w10-notification-sounds-error-too-long = The sound is longer than 30 seconds. Choose a shorter sound.
w10-notification-sounds-error-unsupported = This file is not a supported audio file. Choose an Ogg/Opus, WAV or MP3 file.
w10-notification-sounds-error-audio = This build cannot decode audio, so custom notification sounds are unavailable.

# Theme editor (17.15): for someone who has never heard of a token.
theme-editor-customise = Customise
theme-editor-title = Customise your colours
theme-editor-intro = The app changes as you go. Nothing is kept until you save.
theme-editor-solo = Saving also turns on Custom themes, in Settings › Extensions.
theme-editor-others = Other themes are on too. This one goes on top of them.
theme-editor-name = Name of this look
theme-editor-new-name = My colours
theme-editor-copy-name = My { $name }
theme-editor-colours = Colours
theme-editor-background = Background
theme-editor-background-hint = Panels and lines follow it
theme-editor-text = Text
theme-editor-text-hint = Messages, names of rooms, icons
theme-editor-accent = Accent
theme-editor-accent-hint = Buttons and what is selected
theme-editor-links = Links
theme-editor-links-hint = Links in messages
theme-editor-colour-label = { $name }: { $code }
theme-editor-both-modes = This background is used in both light and dark mode.
theme-editor-reset = Reset
theme-editor-presets = Ready-made accents
theme-editor-preset-green = Green
theme-editor-preset-teal = Teal
theme-editor-preset-blue = Blue
theme-editor-preset-indigo = Indigo
theme-editor-preset-purple = Purple
theme-editor-preset-pink = Pink
theme-editor-preset-red = Red
theme-editor-preset-orange = Orange
theme-editor-preset-yellow = Yellow
theme-editor-preset-grey = Grey
theme-editor-picture-colours = Take colours from a picture…
theme-editor-behind = Behind the app
theme-editor-behind-none = None
theme-editor-behind-gradient = Gradient
theme-editor-behind-picture = Picture
theme-editor-gradient-from = First colour
theme-editor-gradient-to = Second colour
theme-editor-picture-change = Change picture…
theme-editor-picture-blur = Blur the picture
theme-editor-picture-use-colours = Use its colours
theme-editor-picture-reading = Opening…
theme-editor-picture-failed = This picture could not be opened. Try another one.
theme-editor-picture-pick-title = Choose a picture
theme-editor-panels = Panels
theme-editor-contrast = How much panels stand out
theme-editor-transparency = How see-through panels are
theme-editor-unreadable-text = This text is hard to read on this background.
theme-editor-unreadable-links = Links are hard to read on this background.
theme-editor-fix = Fix it
theme-editor-advanced-show = Advanced
theme-editor-advanced-hide = Hide advanced
theme-editor-advanced-intro = Every colour of the app has a token name. A colour set here wins over the choices above.
theme-editor-token-unknown = This app does not know this name: it is kept, and not used.
theme-editor-undo = Undo
theme-editor-cancel = Cancel
theme-editor-save = Save
theme-editor-saving = Saving…
theme-editor-saved = Your colours are saved.
theme-editor-ask = Leave without saving your colours?
theme-editor-keep = Keep editing
theme-editor-discard = Leave without saving
theme-editor-err-empty = Change a colour first.
theme-editor-sample-name = Alice
theme-editor-sample-time = 10:24
theme-editor-sample-message = This is how messages look.
theme-editor-sample-link = https://example.org
theme-editor-sample-panel = A panel, with quieter text.
theme-editor-sample-button = Button
theme-editor-sample-error = An error
theme-editor-export = Export
theme-editor-export-title = Save the theme file
theme-editor-export-failed = The theme file could not be written. Try another folder.
theme-editor-exported = Theme file saved.
theme-editor-copy = Copy
theme-editor-copied = Copied. Paste it in a message or in another Lattice.
theme-editor-no-picture = The picture is not included.

# Settings › Appearance (17.15).
appearance-colours-title = Colours
appearance-colours-standard = The standard colours of the theme above are used.
appearance-colours-custom = In use: { $names }
appearance-colours-customise = Customise colours
appearance-colours-use-standard = Use the standard colours
appearance-colours-loading = Your settings are still loading. Try again in a moment.
