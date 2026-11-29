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

# Call lobby (8.4b). Element: "Cancel", "Join".
w8-call-lobby-title = Join the call
w8-call-camera-is-off = Your camera is off
w8-call-microphone = Microphone
w8-call-speaker = Speaker
w8-call-lobby-camera = Camera
w8-call-lobby-camera-starting = Starting camera…
w8-call-lobby-device-failed = Couldn't switch the device
w8-call-default-device = Default
w8-call-lobby-join = Join
w8-call-lobby-cancel = Cancel
w8-call-no-microphone = No microphone found
w8-call-no-speaker = No speaker found
w8-call-no-camera = No camera found
w8-call-encrypted = End-to-end encrypted
w8-call-not-encrypted = Not encrypted
w8-call-camera-unavailable = Camera unavailable

# Incoming call toast (8.4c). Element: "Join", "Decline".
w8-call-incoming-video = Incoming video call from { $room }
w8-call-incoming-voice = Incoming voice call from { $room }
w8-call-started-video = Video call started in { $room }
w8-call-started-voice = Voice call started in { $room }
w8-call-join = Join
w8-call-decline = Decline
w8-call-decline-failed = Couldn't decline the call.

# Call layout (8.4d): the button names the layout it switches to.
w8-call-layout-grid = Grid
w8-call-layout-spotlight = Spotlight
w8-call-pin-tile = Pin { $name }
w8-call-your-screen = Your screen
w8-call-screen-tile = { $name }'s screen

# Screen share (8.5): the button, the picker and its errors.
w8-call-share-screen = Share screen
w8-call-stop-share = Stop sharing
w8-call-share-screens = Screens
w8-call-share-windows = Windows
w8-call-share-none = No screen to share
w8-call-share-failed = Couldn't share the screen.
w8-call-share-list-failed = Couldn't list the screens and windows to share.
