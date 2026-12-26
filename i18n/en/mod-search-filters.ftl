# Search filters
mod-search-filters = Search filters
mod-search-filters-description = Filter search with from:, in:, has:, before: and after:. A search with filters looks only in the search index of this device, not on the server.

## The filters
mod-search-filters-idle = Type words and press Enter. Filters such as from:, in:, has:, before: and after: narrow the search; they also work without words.
mod-search-filters-add = Add filter:
mod-search-filters-from = From
mod-search-filters-in = In
mod-search-filters-has = Has
mod-search-filters-before = Before
mod-search-filters-after = Since
mod-search-filters-me = me
mod-search-filters-has-image = image
mod-search-filters-has-file = file
mod-search-filters-has-video = video
mod-search-filters-has-audio = audio
mod-search-filters-has-link = link
mod-search-filters-day-today = today
mod-search-filters-day-yesterday = yesterday
mod-search-filters-day-week = a week ago
mod-search-filters-day-month = 30 days ago

## Chips
mod-search-filters-chip-from = From: { $name }
mod-search-filters-chip-in = In: { $name }
mod-search-filters-chip-has = Has: { $kind }
mod-search-filters-chip-before = Before { $date }
mod-search-filters-chip-after = Since { $date }
mod-search-filters-remove = Remove the filter “{ $filter }”

## Suggestions
mod-search-filters-which-person = Several people have this name. Choose one:
mod-search-filters-which-room = Several rooms have this name. Choose one:
mod-search-filters-more = There are more: keep typing to narrow the list.
mod-search-filters-no-match = No match on this device.
mod-search-filters-date-help = Or type a date: 2026-03-31. before: leaves that day out, after: includes it.

## What is wrong
mod-search-filters-no-value = Write a value right after “{ $filter }”, without a space.
mod-search-filters-bad-date = “{ $value }” is not a date. Write it as 2026-03-31, or today or yesterday.
mod-search-filters-bad-has = “has:” does not know “{ $value }”. It takes image, file, video, audio or link.
mod-search-filters-unknown-person-here = This device knows nobody called “{ $name }” in this room. Search in all rooms, or type a full user ID such as @name:example.org.
mod-search-filters-unknown-person = This device knows nobody called “{ $name }”. You can type a full user ID such as @name:example.org.
mod-search-filters-unknown-room = You are in no room called “{ $name }”.
mod-search-filters-no-open-room = “in:this” needs an open room. Open one first, or type the name of a room.
mod-search-filters-empty-range = These dates leave nothing between them: the after: date must be earlier than the before: date.
mod-search-filters-lookup-failed = The name could not be looked up. Press Enter to try again.

## Results
mod-search-filters-covers = Filters search only this device’s index: messages received here, and up to about 2,000 older ones per room.
mod-search-filters-covers-since = Filters search only this device’s index, which goes back to { $date } in this room.
mod-search-filters-still-indexing = Older messages are still being added ({ $done } of { $total } rooms).
mod-search-filters-no-results = No message on this device matches these filters.
mod-search-filters-index-off = Filters need the search index of this device, which is off. Turn it on, or remove the filters to search without it.
mod-search-filters-no-index = Filters need a search index, which this version of the app does not have. Remove the filters to search on the server.
mod-search-filters-nothing-yet = Nothing found back to { $date }.
mod-search-filters-looked-back = Searched back to { $date }.
mod-search-filters-further = Search further back
