# W5 strings (Fluent). Reuse element-web key names (docs/rules/ui.md).
w5-placeholder = W5

# Shared (W5.3c): the close button of a dialog or a toast, and its accessible label (D27).
# Element: "Close".
w5-action-close = Close

# Server info screen (reference slice). Element: "Server", "Continue", "Single Sign On".
w5-server-info-title = Server info
w5-server-info-placeholder = Server name or URL
w5-server-info-continue = Continue
w5-server-info-hint = Enter a server name or a homeserver URL to see what it supports.
w5-server-info-checking = Checking…
w5-server-info-error-network = Can't reach the server
w5-server-info-error-other = Something went wrong while checking the server.
w5-server-info-homeserver = Homeserver
w5-server-info-versions = Supports Matrix
w5-server-info-versions-none = No Matrix spec versions listed.
w5-server-info-and = and
w5-server-info-more = more
w5-server-info-login-flows = Login
w5-server-info-flows-none = The server offers no login flow.
w5-server-info-flow-password = Username and password
w5-server-info-flow-sso = Single sign-on
w5-server-info-sso-none = (no providers listed)
w5-server-info-flow-token = Login token

# Help & About attribution for the bundled emoji font (CC-BY 4.0, must be shown).
w5-emoji-attribution = Emoji graphics: Twemoji, © Twitter, Inc. and other contributors, licensed under CC-BY 4.0; font by Mozilla (twemoji-colr).

# Display widgets (W5.3a): the text shown next to a spinner. Element: "Loading".
w5-spinner-label = Loading

# Composer (W5.6a): the hint in the empty message box. Same text as Element's
# composer.placeholder_encrypted (reference/element-web en_EN.json).
w5-composer-placeholder = Send a message…

# Composer (W5.6b): attachments. The × of a chip, and the size of a file, in bytes, KB or MB.
w5-composer-attachment-remove = Remove attachment
w5-composer-attachments-cancel = Cancel
w5-composer-size-bytes = { $count } B
w5-composer-size-kb = { $count } KB
w5-composer-size-mb = { $count } MB

# Composer (W5.6b): why an attachment was refused. Shown to the user by the app.
w5-composer-attach-disabled = The composer is disabled, so the file was not attached.
w5-composer-attach-empty = { $name } is empty and was not attached.
w5-composer-attach-too-large = { $name } is larger than the { $max } limit per file.
w5-composer-attach-too-many = A message can have at most { $max } attachments.
w5-composer-attach-total-too-large = The attachments together would be larger than { $max }.

# Media (W5.10): an image that does not show, the download button of a file tile, and a file of
# unknown size. The size of a file reuses w5-composer-size-* (bytes, KB, MB).
w5-media-image-failed = This picture could not be shown.
w5-media-file-download = Download
w5-media-file-unknown-size = Unknown size

# Local time (ui::widgets::time). The parts of a clock or a date are passed in as arguments,
# so a language can reorder them; the zero padding of the minutes is done in code.
w5-time-today = Today
w5-time-yesterday = Yesterday
w5-time-tomorrow = Tomorrow
w5-time-day-at = { $day } at { $time }
w5-time-weekday-date = { $weekday } { $date }
w5-time-am = AM
w5-time-pm = PM
w5-time-clock-24 = { $hour }:{ $minute }
w5-time-clock-24-seconds = { $hour }:{ $minute }:{ $second }
w5-time-clock-12 = { $hour }:{ $minute } { $period }
w5-time-clock-12-seconds = { $hour }:{ $minute }:{ $second } { $period }
w5-time-weekday-sun = Sunday
w5-time-weekday-mon = Monday
w5-time-weekday-tue = Tuesday
w5-time-weekday-wed = Wednesday
w5-time-weekday-thu = Thursday
w5-time-weekday-fri = Friday
w5-time-weekday-sat = Saturday
w5-time-weekday-short-sun = Sun
w5-time-weekday-short-mon = Mon
w5-time-weekday-short-tue = Tue
w5-time-weekday-short-wed = Wed
w5-time-weekday-short-thu = Thu
w5-time-weekday-short-fri = Fri
w5-time-weekday-short-sat = Sat
w5-time-month-jan = January
w5-time-month-feb = February
w5-time-month-mar = March
w5-time-month-apr = April
w5-time-month-may = May
w5-time-month-jun = June
w5-time-month-jul = July
w5-time-month-aug = August
w5-time-month-sep = September
w5-time-month-oct = October
w5-time-month-nov = November
w5-time-month-dec = December
w5-time-month-short-jan = Jan
w5-time-month-short-feb = Feb
w5-time-month-short-mar = Mar
w5-time-month-short-apr = Apr
w5-time-month-short-may = May
w5-time-month-short-jun = Jun
w5-time-month-short-jul = Jul
w5-time-month-short-aug = Aug
w5-time-month-short-sep = Sep
w5-time-month-short-oct = Oct
w5-time-month-short-nov = Nov
w5-time-month-short-dec = Dec
w5-time-date-short = { $day } { $month }
w5-time-date-short-year = { $day } { $month } { $year }
w5-time-date-long = { $weekday }, { $day } { $month }
w5-time-date-long-year = { $weekday }, { $day } { $month } { $year }
w5-time-timestamp-date = { $weekday }, { $day } { $month } { $year }
w5-time-timestamp = { $date }, { $time }

# Emoji picker (W5.9)
w5-emoji-search = Search emoji
w5-emoji-no-results = No emoji found
w5-emoji-recent-empty = Emoji you use often appear here
w5-emoji-select-hint = Choose an emoji
w5-emoji-shortcode = :{ $name }:
w5-emoji-recent = Frequently used
w5-emoji-group-smileys = Smileys and emotion
w5-emoji-group-people = People and body
w5-emoji-group-animals = Animals and nature
w5-emoji-group-food = Food and drink
w5-emoji-group-travel = Travel and places
w5-emoji-group-activities = Activities
w5-emoji-group-objects = Objects
w5-emoji-group-symbols = Symbols
w5-emoji-group-flags = Flags
w5-emoji-tone-default = Default skin tone
w5-emoji-tone-1 = Light skin tone
w5-emoji-tone-2 = Medium-light skin tone
w5-emoji-tone-3 = Medium skin tone
w5-emoji-tone-4 = Medium-dark skin tone
w5-emoji-tone-5 = Dark skin tone

w5-autocomplete-header-users = People
w5-autocomplete-header-rooms = Rooms
w5-autocomplete-header-emoji = Emoji
w5-autocomplete-header-commands = Commands
w5-autocomplete-no-results = No results

# Tests of the Fluent arguments (ui i18n tests only, not shown to users).
w5-test-greeting = Hello { $name }
w5-test-count =
    { $count ->
        [one] { $count } item
       *[other] { $count } items
    }

# Colour picker (17.15). The first two are read by assistive tools.
w5-colour-picker-square = { $name }: strength { $strength }%, brightness { $brightness }%
w5-colour-picker-hue = { $name }: hue { $hue }°
w5-colour-picker-code = Colour code
w5-colour-picker-code-example = Colour code, such as 1e6edc
w5-colour-picker-code-wrong = Not a colour code. It has six digits or letters from a to f, such as 1e6edc.
