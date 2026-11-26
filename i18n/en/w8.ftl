# W8 strings (Fluent). Reuse element-web key names (docs/rules/ui.md).
w8-placeholder = W8

# Call screen (8.4a-1). Element: "Join", "Mute", "Unmute", "Leave", "Dismiss".
w8-call-ongoing =
    { $count ->
        [one] Call in progress, { $count } participant
       *[other] Call in progress, { $count } participants
    }
w8-call-join-voice = Join voice
w8-call-join-video = Join video
w8-call-mute = Mute microphone
w8-call-unmute = Unmute microphone
w8-call-camera-on = Turn camera on
w8-call-camera-off = Turn camera off
w8-call-leave = Leave call
w8-call-you = You
w8-call-muted = Muted
w8-call-join-failed = Couldn't join the call.
w8-call-leave-failed = Couldn't leave the call.
w8-call-dismiss = Dismiss
