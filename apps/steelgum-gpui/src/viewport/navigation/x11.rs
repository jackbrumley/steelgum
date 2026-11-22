use anyhow::{Context as _, Result};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use xkeysym::Keysym;

use super::MovementKey;

#[derive(Default)]
struct KeyMapping {
    masks: [[u8; 32]; 5],
}

impl KeyMapping {
    fn add(&mut self, code: u8, symbols: &[u32]) {
        // GPUI uses the US key position for non-ASCII symbols. Include that
        // position alongside the logical keys advertised by all layout groups.
        let fallback = match code {
            25 => Some(MovementKey::Forward),
            38 => Some(MovementKey::Left),
            39 => Some(MovementKey::Backward),
            40 => Some(MovementKey::Right),
            _ => None,
        };
        for &symbol in symbols.iter().filter(|&&symbol| symbol != 0) {
            let key = match Keysym::new(symbol).key_char() {
                Some('w' | 'W') => Some(MovementKey::Forward),
                Some('a' | 'A') => Some(MovementKey::Left),
                Some('s' | 'S') => Some(MovementKey::Backward),
                Some('d' | 'D') => Some(MovementKey::Right),
                Some(' ') => Some(MovementKey::Up),
                Some(character) if character.is_ascii() => None,
                _ => fallback,
            };
            if let Some(key) = key {
                self.masks[key as usize][usize::from(code / 8)] |= 1 << (code % 8);
            }
        }
    }

    fn clear_released(&self, held: &mut [bool; 5], keymap: [u8; 32]) {
        for (held, mask) in held.iter_mut().zip(self.masks) {
            *held &= mask
                .into_iter()
                .zip(keymap)
                .any(|(mask, keys)| mask & keys != 0);
        }
    }
}

pub(super) struct Keyboard {
    connection: RustConnection,
    mapping: KeyMapping,
}

impl Keyboard {
    pub(super) fn connect(window: &gpui::Window, cx: &gpui::App) -> Result<Option<Self>> {
        if !matches!(
            HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()),
            Ok(RawWindowHandle::Xcb(_) | RawWindowHandle::Xlib(_))
        ) {
            return Ok(None);
        }
        let environment = cx
            .graphical_environment()
            .context("Missing X11 environment")?;
        let display = environment
            .x11_display
            .as_deref()
            .and_then(|display| display.to_str());
        let (connection, _) = x11rb::connect(display).context("Could not connect to X11")?;
        Ok(Some(Self {
            connection,
            mapping: KeyMapping::default(),
        }))
    }

    pub(super) fn refresh_mapping(&mut self) -> Result<()> {
        let setup = self.connection.setup();
        let first = setup.min_keycode;
        let key_count = setup.max_keycode - first + 1;
        let reply = self
            .connection
            .get_keyboard_mapping(first, key_count)?
            .reply()?;
        let symbols_per_key = usize::from(reply.keysyms_per_keycode);
        anyhow::ensure!(symbols_per_key > 0, "Empty X11 keyboard mapping");
        let mut mapping = KeyMapping::default();
        for (code, symbols) in
            (first..=setup.max_keycode).zip(reply.keysyms.chunks_exact(symbols_per_key))
        {
            mapping.add(code, symbols);
        }
        self.mapping = mapping;
        Ok(())
    }

    pub(super) fn clear_released(&self, held: &mut [bool; 5]) -> Result<()> {
        // GPUI's X11 repeat filter can drop the first of consecutive KeyRelease
        // events. Only use the server state to clear inputs we already accepted.
        let keymap = self.connection.query_keymap()?.reply()?.keys;
        self.mapping.clear_released(held, keymap);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_a_missed_release_without_starting_untracked_keys() {
        let mut mapping = KeyMapping::default();
        mapping.add(25, &[u32::from('z'), u32::from('Z')]);
        mapping.add(52, &[u32::from('w'), u32::from('W')]);
        mapping.add(40, &[u32::from('d'), u32::from('D')]);
        mapping.add(65, &[u32::from(' ')]);
        let mut held = [false, true, false, false, true];

        // The server still sees the remapped W and Space. D's release was lost.
        let mut keymap = [0; 32];
        keymap[52 / 8] |= 1 << (52 % 8);
        keymap[65 / 8] |= 1 << (65 % 8);
        mapping.clear_released(&mut held, keymap);
        assert_eq!(held, [false, false, false, false, true]);

        mapping.clear_released(&mut held, [0; 32]);
        assert_eq!(held, [false; 5]);
    }
}
