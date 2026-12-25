//! Interface glyphs and the window icon bitmap.
//!
//! Glyphs map to CPUI's built-in vector icon set, so nothing has to be drawn as
//! SVG here (and nothing depends on tiny-skia SVG rendering at high DPI).

use cpui::{Bitmap, IconName};
use panda_core::icon::{self, IconTint};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    ArrowUp,
    Back,
    Bell,
    Bilibili,
    Bolt,
    Check,
    Contrast,
    Copy,
    Disc,
    Doc,
    Download,
    Drive,
    Export,
    External,
    FoldBack,
    FoldForward,
    Folder,
    FolderOpen,
    Gear,
    Github,
    Globe,
    Heart,
    Home,
    Info,
    Install,
    Palette,
    Panel,
    Play,
    Retry,
    Rewind,
    Shield,
    Trash,
    Update,
    Usb,
    Warn,
}

impl Glyph {
    pub fn icon(self) -> IconName {
        match self {
            Self::ArrowUp => IconName::ArrowUp,
            Self::Back => IconName::ArrowLeft,
            Self::Bell => IconName::Bell,
            Self::Bilibili => IconName::Video,
            Self::Bolt => IconName::Zap,
            Self::Check => IconName::Check,
            Self::Contrast => IconName::Contrast,
            Self::Copy => IconName::Copy,
            Self::Disc => IconName::Circle,
            Self::Doc => IconName::FileText,
            Self::Download => IconName::Download,
            Self::Drive => IconName::HardDrive,
            Self::Export => IconName::Upload,
            Self::External => IconName::ExternalLink,
            Self::FoldBack => IconName::ChevronsLeft,
            Self::FoldForward => IconName::ChevronsRight,
            Self::Folder => IconName::Folder,
            Self::FolderOpen => IconName::FolderOpen,
            Self::Gear => IconName::Gear,
            Self::Github => IconName::Code,
            Self::Globe => IconName::Globe,
            Self::Heart => IconName::Heart,
            Self::Home => IconName::Home,
            Self::Info => IconName::Info,
            Self::Install => IconName::Download,
            Self::Palette => IconName::Palette,
            Self::Panel => IconName::PanelBottom,
            Self::Play => IconName::Play,
            Self::Retry => IconName::RotateCcw,
            Self::Rewind => IconName::Undo,
            Self::Shield => IconName::ShieldCheck,
            Self::Trash => IconName::Trash,
            Self::Update => IconName::Refresh,
            Self::Usb => IconName::Usb,
            Self::Warn => IconName::Warning,
        }
    }
}

/// Extracts the 128×128 frame from `panda_core::icon::ico` and turns it from a
/// bottom-up BGRA DIB into the top-down RGBA buffer CPUI's `Bitmap` expects.
pub fn brand_bitmap() -> Bitmap {
    const SIZE: usize = 128;
    let ico = icon::ico(IconTint::default());

    // Frame index 5 in `SIZES = [16, 24, 32, 48, 64, 128, 256]`.
    let entry = 6 + 16 * 5;
    let data_offset = u32::from_le_bytes([
        ico[entry + 12],
        ico[entry + 13],
        ico[entry + 14],
        ico[entry + 15],
    ]) as usize;

    let pixels_start = data_offset + 40;
    let stride = SIZE * 4;
    let mut rgba = Vec::with_capacity(stride * SIZE);
    for y in (0..SIZE).rev() {
        let row = pixels_start + y * stride;
        for x in 0..SIZE {
            let p = row + x * 4;
            rgba.push(ico[p + 2]);
            rgba.push(ico[p + 1]);
            rgba.push(ico[p]);
            rgba.push(ico[p + 3]);
        }
    }

    Bitmap::from_rgba(SIZE as u32, SIZE as u32, rgba).expect("128×128 icon frame")
}
