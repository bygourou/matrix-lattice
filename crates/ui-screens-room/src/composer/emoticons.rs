use super::*;

impl State {
    /// Asks the core for the image packs of the open room (the account's and the room's), and
    /// keeps the request: only its answer is applied.
    pub(super) fn request_packs(&mut self) {
        let request = RequestId::next();
        self.packs_request = Some(request);
        self.outbox
            .push(Command::Timeline(TimelineCmd::GetImagePacks {
                request,
                room: self.room.clone(),
            }));
    }

    /// Applies the packs the core listed for the open room: the picker and the `:` suggestions
    /// get their custom emoji, and the avatars of the packs are asked to the emoji cache. The
    /// emoticons are asked later, when a view shows them (see [`Self::settle_emoji`]): a pack can
    /// hold more than the cache keeps.
    pub(super) fn packs_arrived(&mut self, packs: &[ImagePack]) {
        self.packs_request = None;
        self.packs = packs.to_vec();
        let avatars = packs
            .iter()
            .filter_map(|pack| pack.avatar.as_ref())
            .map(|mxc| mxc.as_str().to_owned());
        let commands = self.emoji.want(avatars);
        self.outbox.extend(commands);
        let emoticons: Vec<Emoticon> = packs
            .iter()
            .flat_map(|pack| pack.emoticons.iter().cloned())
            .collect();
        self.emoticons_from_text();
        if let Some(picker) = self.picker.as_mut() {
            picker.set_packs(self.packs.clone());
        }
        self.autocomplete.set_custom_emoji(emoticons);
    }

    /// Sets the custom emoji the text uses, from the packs listed: a restored draft, or a listing
    /// that arrives after the text, finds the emoji already written in it.
    pub(super) fn emoticons_from_text(&mut self) {
        let text = self.editor.text();
        let used: Vec<Emoticon> = self
            .packs
            .iter()
            .flat_map(|pack| pack.emoticons.iter())
            .filter(|emoticon| text.contains(&format!(":{}:", emoticon.shortcode)))
            .cloned()
            .collect();
        self.emoticons.clear();
        for emoticon in used {
            self.record_emoticon(emoticon);
        }
    }

    /// Brings the custom emoji up to date after a change. The used emoji go with an empty editor,
    /// and the images the open views draw are asked to the emoji cache: the custom rows of the
    /// `:` popup, and the custom entries of the picker (its pack tab or its search).
    pub(super) fn settle_emoji(&mut self) {
        if self.editor.is_empty() {
            self.emoticons.clear();
        }
        let mut uris: Vec<String> = self
            .picker
            .iter()
            .flat_map(|picker| picker.list().items().iter().flatten())
            .filter_map(|entry| match entry {
                emoji_picker::Entry::Custom(emoticon) => Some(emoticon.mxc.as_str().to_owned()),
                emoji_picker::Entry::Standard(_) => None,
            })
            .collect();
        uris.extend(
            self.autocomplete
                .items()
                .iter()
                .filter_map(|item| item.emoticon.as_ref())
                .map(|emoticon| emoticon.mxc.as_str().to_owned()),
        );
        let commands = self.emoji.want(uris);
        self.outbox.extend(commands);
    }

    /// Records the custom emoji `emoticon` as used by the text: it is sent with the message.
    /// One per shortcode.
    pub(super) fn record_emoticon(&mut self, emoticon: Emoticon) {
        if self
            .emoticons
            .iter()
            .all(|known| known.shortcode != emoticon.shortcode)
        {
            self.emoticons.push(emoticon);
        }
    }

    /// The recorded custom emoji whose `:shortcode:` is still in `body`, in the order recorded.
    pub(super) fn emoticons_in(&self, body: &str) -> Vec<Emoticon> {
        self.emoticons
            .iter()
            .filter(|emoticon| body.contains(&format!(":{}:", emoticon.shortcode)))
            .cloned()
            .collect()
    }
}
