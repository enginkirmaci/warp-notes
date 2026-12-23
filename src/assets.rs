//! Embedded asset source: our icons ship inside the binary, with gpui-kit's
//! bundled Lucide icon set as the fallback so kit components (Input
//! decorations, popovers, …) can resolve their IconName assets.

use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "assets"]
pub struct Assets;

pub type EmbedAssets = warpui_kit_platform::assets::KitBackedAssets<Assets>;

#[cfg(test)]
mod tests {
    use super::*;

    /// The app's own two-line note glyph wins over the kit's shared notebook
    /// icon, so it travels in the binary rather than only on disk.
    #[test]
    fn the_local_note_glyph_is_embedded() {
        let glyph = Assets::get("icons/icon-note.svg").expect("note glyph is embedded");
        let svg = std::str::from_utf8(glyph.data.as_ref()).expect("note glyph is UTF-8");
        assert!(svg.contains("<rect"));
        assert_eq!(
            svg.matches("<path").count(),
            2,
            "the note glyph has two text lines"
        );
    }
}
