# UI/UX checklist (W11)

The bar every screen, dialog and widget must pass before it counts as done. Reviewers and QA
passes go through it item by item; a failure is a bug, not a nit. Element Web
(`reference/element-web`) is the reference for behaviour and proportions, not for pixels.

How to look:

- `target/debug/gallery --page <p> [--fixture <f>] --size 1440x900 --shot <png>` (real window
  size), also `--size 1024x700` (small window) and `--dark`; plus the 800 px `tools/shot`.
- `--script` with `hover "<label>"`, `click`, `type` to see hover, open menus and filled states.
- The composed app (`app` page) is the only place where cross-panel bugs show: check it first.

## 1. Layout and geometry

1. Nothing is clipped at the window edges or by a parent (top, bottom, sides), at both sizes.
2. Content in a row is vertically centred in the row and in its hover/selection background.
3. Columns of icons + labels share one left edge; icons share one size per list.
4. Fixed-size elements (icons, avatars, badges) are centred in their box.
5. Stacks start where the eye expects (top-aligned lists, actions below their group), never
   centred in leftover space unless they are an empty state.
6. Dialogs scale with the window: large dialogs (settings) take most of it (Element: ~90 % up
   to a max), small ones keep their natural width; nothing tiny in a huge window.
7. Long text (names, topics, URLs) ellipsises or wraps; it never pushes siblings out.
8. Spacing comes from the tokens (4 px grid); same element, same padding everywhere.
9. Overlays (tooltips, menus, popovers, pickers) are anchored to their trigger, stay in the
   window, and never cover the thing they belong to (a tooltip hides while its menu is open).
10. Hover does not change layout (no shift, no reflow).

## 2. Visual

1. Readable contrast in light, dark and high-contrast themes (text, icons, disabled state).
2. Proportions match Element: reaction pills, badges, avatars, buttons, row heights.
3. Emoji drawn with the emoji font; no tofu, no system fallback.
4. Theme surfaces: translucent themes show the backdrop through panels consistently; no panel
   is opaque while its neighbours are glass; text stays readable over the backdrop.
5. One visual language per control kind (all icon buttons alike, all pills alike).

## 3. Interaction

1. Every clickable thing shows a pointer cursor and a hover state; pressed and focused states
   exist for buttons, rows, chips, menu items.
2. Every visible control does something. No dead buttons: wire it or remove it.
3. Every action gives feedback: Copy → "Copied" (about 2 s), Save → saved state, long work →
   spinner, failure → selectable error with Copy.
4. Hints that name a setting link to it ("Local index off" → opens that setting).
5. Pickers and menus open in place (popover at the trigger), not as a full modal, when Element
   does so (emoji picker, reaction picker, room options).
6. Escape closes the top overlay; click outside closes menus and popovers.
7. Keyboard: Tab reaches every control in order; Enter activates; focus is visible.
8. Destructive actions confirm with a clear warning; the safe choice is the default.
9. Prompts that can wait have a dismiss ("Later") and disappear once their reason is gone
   (e.g. "Verify this device" after the device is verified).

## 4. Motion

1. State changes animate briefly (120–200 ms): hover backgrounds, menus and popovers
   appearing, modals fading in, toggles sliding, panels opening.
2. Loading states animate (spinners turn, skeletons pulse).
3. No animation blocks input or delays the content.

## 5. Flows

1. Every flow can be completed end to end in the real app (create, save, apply), and its
   result is visible right after (a created theme appears and is applied).
2. Disabled controls say why (tooltip or helper text).
3. Empty states explain what to do next.
4. A success message is only shown when the result is true: after "Recovery key accepted"
   the device is verified; if it is not, say why and offer the next step.
5. A change is reflected everywhere it shows (a new avatar in the user menu, the settings,
   the timeline and the member list; a rename in the header and the room list).

## 6. Parity per surface

1. Every message action Element offers exists on every surface that shows messages: the
   main timeline, threads, search results (react, reply, edit, pin, forward, copy link,
   view source, report, redact), each with the same rules.
2. Images are images: avatars (own, rooms, senders, members) show the picture once loaded,
   initials only as the placeholder.
3. Media behave as in Element: GIFs play on hover (or always, with the autoplay setting);
   opening an image shows the thumbnail with a spinner over it until the full file is in.
4. Two pickers of one kind look and behave the same (the composer emoji picker and the
   reaction picker; the GIF picker opens like them).
5. A feature that exists but is hidden must be discoverable where Element puts it (the
   format bar appears when text is selected, not only behind a toggle).
