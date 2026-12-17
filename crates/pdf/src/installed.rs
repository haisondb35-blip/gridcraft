//! The fonts installed on this machine, by name: a cell set in Calibri is printed in Calibri, embedded
//! as a subset, and not in the standard font that looks closest. [`crate::Font::installed`] finds a face;
//! a character it lacks is drawn in the standard font it stands beside ([`crate::Font::standard`]).
//!
//! Off until the program asks for it ([`use_installed_fonts`]), so a library's or a test's PDF is the
//! same on every machine. On the web there are no installed fonts.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use crate::Font;
use crate::embed::Face;

/// Characters whose glyph ids are looked up once, when the face is loaded (through Latin Extended
/// Additional, the Vietnamese letters).
const LATIN: u32 = 0x1F00;
/// Most font names (each in four styles) and font bytes kept for the life of the process; a font past
/// them is drawn in the standard font, as one that isn't installed.
const MAX_FONTS: usize = 512;
const MAX_FONT_BYTES: usize = 256 << 20;

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Print with the fonts installed on this machine from now on. The programs call it at startup.
pub fn use_installed_fonts() {
    ENABLED.store(true, Ordering::Relaxed);
}

/// Find the installed fonts on a background thread, so the first print doesn't wait for them.
pub fn scan_installed_fonts() {
    #[cfg(not(target_arch = "wasm32"))]
    craft_font_catalog::Catalog::global().scan_in_background();
}

/// One installed face, kept for the life of the process.
struct Loaded {
    id: usize,
    face: Face,
    standard: Font,
    slant: bool,
    embolden: bool,
    latin: Vec<u16>,
}

/// An installed face ([`Font::installed`]).
#[derive(Clone, Copy)]
pub struct InstalledFont(&'static Loaded);

impl InstalledFont {
    pub(crate) fn id(self) -> usize {
        self.0.id
    }
    pub(crate) fn face(self) -> &'static Face {
        &self.0.face
    }
    /// The standard font drawn for what the face lacks.
    pub(crate) fn standard(self) -> Font {
        self.0.standard
    }
    /// Italic was asked for and the family has no italic face: the text is slanted.
    pub(crate) fn slant(self) -> bool {
        self.0.slant
    }
    /// Bold was asked for and the family has no bold face: the text is outlined too.
    pub(crate) fn embolden(self) -> bool {
        self.0.embolden
    }
    /// The glyph of `c`, if the face has one.
    pub(crate) fn glyph(self, c: char) -> Option<u16> {
        if c.is_control() {
            return None;
        }
        match self.0.latin.get(c as usize) {
            Some(g) => Some(*g).filter(|g| *g != 0),
            None => self.0.face.glyphs(c.encode_utf8(&mut [0; 4])).first().and_then(|(_, g)| *g),
        }
    }
    /// The advance of `c` in 1/1000 em, if the face has it.
    pub(crate) fn width(self, c: char) -> Option<u16> {
        self.glyph(c).map(|g| u16::try_from(self.0.face.width_1000(g)).unwrap_or(u16::MAX))
    }
}

impl std::fmt::Debug for InstalledFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("InstalledFont").field(&self.0.id).finish()
    }
}
impl PartialEq for InstalledFont {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id
    }
}
impl Eq for InstalledFont {}
impl std::hash::Hash for InstalledFont {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.id.hash(state);
    }
}
impl PartialOrd for InstalledFont {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for InstalledFont {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.id.cmp(&other.0.id)
    }
}

/// Keeps `face` for the life of the process.
fn keep(id: usize, face: Face, standard: Font, slant: bool, embolden: bool) -> InstalledFont {
    let latin: String = (0..LATIN).map(|u| char::from_u32(u).unwrap_or('\0')).collect();
    let latin = face.glyphs(&latin).into_iter().map(|(_, g)| g.unwrap_or(0)).collect();
    InstalledFont(Box::leak(Box::new(Loaded { id, face, standard, slant, embolden, latin })))
}

#[derive(Default)]
struct Fonts {
    by_name: HashMap<(String, bool, bool), Option<InstalledFont>>,
    bytes: usize,
}

fn fonts() -> &'static Mutex<Fonts> {
    static FONTS: OnceLock<Mutex<Fonts>> = OnceLock::new();
    FONTS.get_or_init(Mutex::default)
}

/// The installed face for a font name and style, found once per name; `None` while installed fonts
/// are off, and for a font that isn't installed or can't be embedded.
pub(crate) fn find(name: &str, bold: bool, italic: bool) -> Option<InstalledFont> {
    if name.is_empty() || !ENABLED.load(Ordering::Relaxed) {
        return None;
    }
    let key = (name.to_lowercase(), bold, italic);
    let mut fonts = fonts().lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(found) = fonts.by_name.get(&key) {
        return *found;
    }
    if fonts.by_name.len() >= MAX_FONTS {
        return None;
    }
    let loaded = load(name, bold, italic).filter(|l| fonts.bytes.saturating_add(l.bytes) <= MAX_FONT_BYTES);
    let found = loaded.map(|l| {
        fonts.bytes += l.bytes;
        let standard = Font::styled(Font::family_for(name), bold, italic);
        keep(fonts.by_name.len(), l.face, standard, l.slant, l.embolden)
    });
    fonts.by_name.insert(key, found);
    found
}

/// A face read from its file, and what has to be imitated with it.
#[cfg_attr(target_arch = "wasm32", allow(dead_code, reason = "no font is ever read on the web"))]
struct Read {
    face: Face,
    bytes: usize,
    slant: bool,
    embolden: bool,
}

#[cfg(not(target_arch = "wasm32"))]
fn load(name: &str, bold: bool, italic: bool) -> Option<Read> {
    let style = match (bold, italic) {
        (true, true) => "Bold Italic",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (false, false) => "Regular",
    };
    let catalog = craft_font_catalog::Catalog::global();
    let (info, _) = catalog.resolve(name, style)?;
    let data = catalog.load(&info).ok()?;
    let bytes = data.bytes.len();
    let face = Face::parse(data.bytes.to_vec(), data.index)?;
    // A variable font is embedded in its default instance, the regular weight.
    let own_bold = info.weight >= 600.0 && info.variations.is_empty();
    Some(Read { face, bytes, slant: italic && !info.italic, embolden: bold && !own_bold })
}

#[cfg(target_arch = "wasm32")]
fn load(_name: &str, _bold: bool, _italic: bool) -> Option<Read> {
    None
}

/// A font of the test's own bytes, without the machine's fonts.
#[cfg(test)]
pub(crate) fn for_test(bytes: &[u8], slant: bool, embolden: bool) -> Option<Font> {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(100_000);
    let face = Face::parse(bytes.to_vec(), 0)?;
    Some(Font::Installed(keep(NEXT.fetch_add(1, Ordering::Relaxed), face, Font::Helvetica, slant, embolden)))
}
