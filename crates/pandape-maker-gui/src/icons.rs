//! Interface glyphs drawn from the design mock-up's SVG geometry, plus the window icon bitmap.

//!
//! Every glyph keeps the exact path, stroke width and two-tone slots of the
//! finalized Iced interface. Shapes are parsed once per `(Glyph, size)` into
//! pixel-space `Path`s and cached in a thread-local map, so per-frame drawing
//! is just `Painter::fill_path` / `stroke_path` against CPUI's mesh cache.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use cpui::{Bitmap, Color, FillRule, LineCap, LineJoin, Path, StrokeStyle, Ui};
use pandape_maker_core::icon::{self, IconTint};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Glyph {
    ArrowUp,
    Back,
    Bell,
    Bilibili,
    Bolt,
    Check,
    ChevronDown,
    Clock,
    Close,
    Contrast,
    Copy,
    DialogInfo,
    DialogPlay,
    DialogUp,
    Disc,
    Doc,
    Drive,
    Export,
    External,
    Folder,
    FolderOpen,
    FolderUp,
    Forward,
    Gear,
    Github,
    Globe,
    Heart,
    Home,
    Info,
    Install,
    Keyboard,
    MadeMark,
    Minimize,
    Moon,
    Palette,
    Panda,
    Panel,
    Play,
    Power,
    Radius,
    Retry,
    Rewind,
    Search,
    Shield,
    Sidebar,
    SmallCheck,
    Sun,
    Sunrise,
    Sunset,
    Terminal,
    Type,
    Trash,
    Update,
    Usb,
    UsbDown,
    Warn,
    WarnRing,
}

struct Entry {
    glyph: Glyph,
    grid: f32,
    body: &'static str,
}

const GLYPHS: &[Entry] = &[
    Entry { glyph: Glyph::ArrowUp, grid: 24.0, body: r##"<path d="M12 19.4V4.9" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M6.6 10.3 12 4.9l5.4 5.4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Back, grid: 24.0, body: r##"<path d="M19 12H5.4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M10.4 6.4 5 12l5.4 5.6" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Bell, grid: 24.0, body: r##"<path d="M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M10.3 21a1.94 1.94 0 0 0 3.4 0" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Bilibili, grid: 24.0, body: r##"<rect x="2.8" y="7.6" width="18.4" height="12.2" rx="4" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M7.2 4.4l2.7 3.2M16.8 4.4l-2.7 3.2" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><rect x="8.4" y="11.6" width="2.1" height="4.2" rx="1.05" fill="{FG}" stroke="none"/><rect x="13.5" y="11.6" width="2.1" height="4.2" rx="1.05" fill="{FG}" stroke="none"/>"## },
    Entry { glyph: Glyph::Bolt, grid: 24.0, body: r##"<path d="M13.2 3.4L5.6 13.2H11l-.9 7.4 8.3-10.2H13z" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Check, grid: 24.0, body: r##"<path d="M5.6 12.6l4.3 4.3 8.5-10.2" fill="none" stroke="{FG}" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::ChevronDown, grid: 24.0, body: r##"<path d="M6 9l6 6 6-6" fill="none" stroke="{FG}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Clock, grid: 24.0, body: r##"<circle cx="12" cy="12" r="8.3" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 7.2v5.2l4 2.2" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Close, grid: 24.0, body: r##"<path d="M6 6l12 12M18 6L6 18" fill="none" stroke="{FG}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Contrast, grid: 24.0, body: r##"<circle cx="12" cy="12" r="8.2" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 3.8v16.4" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 6.4a5.6 5.6 0 0 1 0 11.2z" fill="{FG}" stroke="none"/>"## },
    Entry { glyph: Glyph::Copy, grid: 24.0, body: r##"<rect x="8.6" y="8.6" width="11.4" height="11.4" rx="2.4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M15.4 5.6A2.1 2.1 0 0 0 13.4 4H6.5A2.5 2.5 0 0 0 4 6.5v6.9a2.1 2.1 0 0 0 1.6 2" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::DialogInfo, grid: 24.0, body: r##"<circle cx="12" cy="12" r="8.6" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 11.2v5.4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12" cy="7.9" r="1.05" fill="{FG}" stroke="none"/>"## },
    Entry { glyph: Glyph::DialogPlay, grid: 24.0, body: r##"<circle cx="12" cy="12" r="8.6" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M10.4 8.6l5 3.4-5 3.4z" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::DialogUp, grid: 24.0, body: r##"<circle cx="12" cy="12" r="8.6" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 16.4V8" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M8.5 11.5L12 8l3.5 3.5" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Disc, grid: 24.0, body: r##"<circle cx="12" cy="12" r="7.5" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12" cy="12" r="2.4" fill="{FG}" stroke="none"/>"## },
    Entry { glyph: Glyph::Doc, grid: 24.0, body: r##"<path d="M6 3.5h12v17H6z" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M9 8h6" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M9 11.6h6" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M9 15.2h3.6" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Drive, grid: 24.0, body: r##"<rect x="3.5" y="5" width="17" height="11" rx="1.6" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M9 19.5h6" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 16v3.5" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Export, grid: 24.0, body: r##"<path d="M12 3.8v10.2" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M8.3 10.4 12 14.1l3.7-3.7" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M4.6 16.2v1.8a2.5 2.5 0 0 0 2.5 2.5h9.8a2.5 2.5 0 0 0 2.5-2.5v-1.8" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::External, grid: 24.0, body: r##"<path d="M13.4 5.2h5.4v5.4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M18.8 5.2l-7.2 7.2" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M16 13.8v5H5.2V8h5" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Folder, grid: 24.0, body: r##"<path d="M4.5 7.4a2 2 0 0 1 2-2h3.1l1.8 2.2h6.1a2 2 0 0 1 2 2v6.9a2 2 0 0 1-2 2H6.5a2 2 0 0 1-2-2z" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::FolderOpen, grid: 24.0, body: r##"<path d="M3.5 7.5h5l1.6 2H20.5v9.5h-17z" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::FolderUp, grid: 24.0, body: r##"<path d="M3.5 7.5h4.6l1.5 2h10.9v9.5h-17z" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 12.4v4.4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M10.1 14.3L12 12.4l1.9 1.9" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Forward, grid: 24.0, body: r##"<path d="M5 12h13.6" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M13.6 6.4 19 12l-5.4 5.6" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Gear, grid: 24.0, body: r##"<circle cx="12" cy="12" r="3.1" fill="none" stroke="{FG}" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/><path d="M19.1 14.9a1.7 1.7 0 0 0 .34 1.87l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.7 1.7 0 0 0-1.87-.34 1.7 1.7 0 0 0-1.03 1.56V21a2 2 0 1 1-4 0v-.09A1.7 1.7 0 0 0 8.7 19.4a1.7 1.7 0 0 0-1.87.34l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.7 1.7 0 0 0 .34-1.87 1.7 1.7 0 0 0-1.56-1.03H2.6a2 2 0 1 1 0-4h.09A1.7 1.7 0 0 0 4.25 8.7a1.7 1.7 0 0 0-.34-1.87l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.7 1.7 0 0 0 1.87.34h.04A1.7 1.7 0 0 0 9.68 2.78V2.6a2 2 0 1 1 4 0v.09a1.7 1.7 0 0 0 1.03 1.56 1.7 1.7 0 0 0 1.87-.34l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.7 1.7 0 0 0-.34 1.87v.04a1.7 1.7 0 0 0 1.56 1.03h.09a2 2 0 1 1 0 4h-.09a1.7 1.7 0 0 0-1.56 1.03z" fill="none" stroke="{FG}" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Github, grid: 24.0, body: r##"<path d="M12 2.6a9.4 9.4 0 0 0-2.97 18.32c.47.09.64-.2.64-.45v-1.57c-2.6.56-3.15-1.25-3.15-1.25-.43-1.08-1.04-1.37-1.04-1.37-.85-.58.07-.57.07-.57.94.07 1.44.97 1.44.97.84 1.44 2.2 1.02 2.73.78.08-.61.33-1.02.6-1.26-2.07-.23-4.25-1.04-4.25-4.61 0-1.02.36-1.86.97-2.51-.1-.24-.42-1.19.09-2.48 0 0 .78-.25 2.56.95a8.9 8.9 0 0 1 4.66 0c1.78-1.2 2.55-.95 2.55-.95.51 1.29.19 2.24.1 2.48.6.65.96 1.49.96 2.51 0 3.58-2.18 4.37-4.26 4.6.34.29.64.86.64 1.74v2.58c0 .25.16.55.65.45A9.4 9.4 0 0 0 12 2.6z" fill="{FG}" stroke="none"/>"## },
    Entry { glyph: Glyph::Globe, grid: 24.0, body: r##"<circle cx="12" cy="12" r="8.4" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M3.6 12h16.8" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round"/><path d="M12 3.6c2.2 2.3 3.4 5.2 3.4 8.4S14.2 18.1 12 20.4c-2.2-2.3-3.4-5.2-3.4-8.4S9.8 5.9 12 3.6z" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Heart, grid: 24.0, body: r##"<path d="M12 20.2C10.3 18.9 4.4 14.6 4.4 10.7A4.1 4.1 0 0 1 12 8.4a4.1 4.1 0 0 1 7.6 2.3c0 3.9-5.9 8.2-7.6 9.5z" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Home, grid: 24.0, body: r##"<path d="M4 10.5L12 4l8 6.5V20H4z" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M9.5 20v-5h5v5" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Info, grid: 24.0, body: r##"<circle cx="12" cy="12" r="8.2" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 11v5.5" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12" cy="7.8" r="1" fill="{FG}" stroke="none"/>"## },
    Entry { glyph: Glyph::Install, grid: 24.0, body: r##"<path d="M12 4v10" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M8 10.5l4 4 4-4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M5 19.5h14" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Keyboard, grid: 24.0, body: r##"<rect x="2.8" y="5.5" width="18.4" height="13" rx="2.4" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M6.5 9.5v0.1M10 9.5v0.1M13.5 9.5v0.1M17 9.5v0.1M7 14.5h10" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::MadeMark, grid: 24.0, body: r##"<circle cx="12" cy="12" r="9.3" fill="none" stroke="{FG}" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/><path d="M7.4 12.4l3.2 3.2 6.1-7.4" fill="none" stroke="{FG}" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Minimize, grid: 24.0, body: r##"<path d="M5 12h14" fill="none" stroke="{FG}" stroke-width="2" stroke-linecap="round"/>"## },
    Entry { glyph: Glyph::Moon, grid: 24.0, body: r##"<path d="M20.2 14.6A8.6 8.6 0 0 1 9.4 3.8a8.6 8.6 0 1 0 10.8 10.8z" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Palette, grid: 24.0, body: r##"<g transform="translate(12 12) scale(.84) translate(-12 -12)"><path d="M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10c.926 0 1.648-.746 1.648-1.688 0-.437-.18-.835-.437-1.125-.29-.289-.438-.652-.438-1.125a1.64 1.64 0 0 1 1.668-1.668h1.996c3.051 0 5.555-2.503 5.555-5.554C21.965 6.012 17.461 2 12 2z" fill="none" stroke="{FG}" stroke-width="2.38" stroke-linecap="round" stroke-linejoin="round"/></g><circle cx="8.3" cy="9" r="1.35" fill="{FG}" stroke="none"/><circle cx="12.4" cy="7.5" r="1.35" fill="{FG}" stroke="none"/><circle cx="15.9" cy="10.2" r="1.35" fill="{FG}" stroke="none"/>"## },
    Entry { glyph: Glyph::Panda, grid: 24.0, body: r##"<g transform="translate(.8 1.2)"><circle cx="5.88" cy="6.48" r="2.7" fill="{FG}" stroke="none"/><circle cx="18.12" cy="6.48" r="2.7" fill="{FG}" stroke="none"/><path fill="{FG}" stroke="none" d="M10.55 5.25h2.8a7.2 7.2 0 0 1 0 14.4h-2.8a7.2 7.2 0 0 1 0-14.4Z"/><ellipse cx="8.46" cy="11.47" rx="2.05" ry="2.25" transform="rotate(16 8.46 11.47)" fill="{HOLE}" stroke="none"/><ellipse cx="15.54" cy="11.47" rx="2.05" ry="2.25" transform="rotate(-16 15.54 11.47)" fill="{HOLE}" stroke="none"/><ellipse cx="9.37" cy="11.45" rx=".66" ry=".92" transform="rotate(16 9.37 11.45)" fill="{FG}" stroke="none"/><ellipse cx="14.63" cy="11.45" rx=".66" ry=".92" transform="rotate(-16 14.63 11.45)" fill="{FG}" stroke="none"/><path fill="{HOLE}" stroke="none" d="M11.32 13.02H12.68a.3 .3 0 0 1 .104 .228l-.588 .684a.3 .3 0 0 1-.392 0l-.588-.684a.3 .3 0 0 1 .104-.228Z"/><path d="M9.75 15.65 10.7 16.5 12 15.4 13.3 16.5 14.25 15.65" fill="none" stroke="{HOLE}" stroke-width=".6" stroke-linecap="round" stroke-linejoin="round"/></g>"## },
    Entry { glyph: Glyph::Panel, grid: 24.0, body: r##"<rect x="3.5" y="4.5" width="17" height="15" rx="2.4" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M9.6 4.5v15" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M12.8 9.4h4.6" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M12.8 12.8h3" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Play, grid: 24.0, body: r##"<path d="M8.8 5.6 19.2 12l-10.4 6.4z" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Power, grid: 24.0, body: r##"<path d="M12 3.8v7.4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M18.3 6.5a8.2 8.2 0 1 1-12.6 0" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Radius, grid: 24.0, body: r##"<path d="M4 9.2A5.2 5.2 0 0 1 9.2 4h5.6A5.2 5.2 0 0 1 20 9.2v5.6A5.2 5.2 0 0 1 14.8 20H9.2A5.2 5.2 0 0 1 4 14.8z" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Retry, grid: 24.0, body: r##"<path d="M19.6 12a7.6 7.6 0 1 1-2.3-5.4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M19.6 4.6V9h-4.4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Rewind, grid: 24.0, body: r##"<path d="M4.6 10.1h10.3a4.4 4.4 0 0 1 0 8.8H8.4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M8.4 6.3 4.4 10.1l4 3.8" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Search, grid: 24.0, body: r##"<circle cx="10.8" cy="10.8" r="6.4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M15.6 15.6 20 20" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Shield, grid: 24.0, body: r##"<path d="M12 4.2L19.2 7.2v5.2c0 4.2-3.4 6.6-7.2 7.8-3.8-1.2-7.2-3.6-7.2-7.8V7.2z" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M8.9 12.1l2.3 2.3 4.2-4.6" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Sidebar, grid: 24.0, body: r##"<rect x="3.5" y="4.5" width="17" height="15" rx="2.4" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M9.4 4.5v15" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M6.4 8.8v6.4" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round"/>"## },
    Entry { glyph: Glyph::SmallCheck, grid: 24.0, body: r##"<path d="M4.5 12.5l5 5 10-11" fill="none" stroke="{FG}" stroke-width="3.4" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Sun, grid: 24.0, body: r##"<circle cx="12" cy="12" r="4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6L7 7M17 17l1.4 1.4M18.4 5.6L17 7M7 17l-1.4 1.4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Sunrise, grid: 24.0, body: r##"<path d="M12 8.5V3.5" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M9.8 5.7L12 3.5l2.2 2.2" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M2.5 19h19" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M8 19a4 4 0 0 1 8 0" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Sunset, grid: 24.0, body: r##"<path d="M12 3.5v5" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M9.8 6.3L12 8.5l2.2-2.2" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M2.5 19h19" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M8 19a4 4 0 0 1 8 0" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Terminal, grid: 24.0, body: r##"<rect x="3" y="4.5" width="18" height="15" rx="2.4" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M7 9.5l3 3-3 3M12.8 15.5h4.2" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Type, grid: 24.0, body: r##"<path d="M5 7V4.5h14V7M12 4.5v15M9 19.5h6" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Trash, grid: 24.0, body: r##"<path d="M5.5 7.6h13" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M9.6 7.6V5.7a1.1 1.1 0 0 1 1.1-1.1h2.6a1.1 1.1 0 0 1 1.1 1.1v1.9" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M7.5 7.6l.8 10.5a2 2 0 0 0 2 1.9h3.4a2 2 0 0 0 2-1.9l.8-10.5" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Update, grid: 24.0, body: r##"<circle cx="12" cy="12" r="8.4" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 16.3V8.3" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M8.6 11.7L12 8.3l3.4 3.4" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Usb, grid: 24.0, body: r##"<rect x="7.5" y="8" width="9" height="12" rx="2" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M10 8V4.5h4V8" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M11 14h2" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::UsbDown, grid: 24.0, body: r##"<rect x="7.5" y="8" width="9" height="12" rx="2" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M10 8V4.5h4V8" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 11.5v4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M10 13.5l2 2 2-2" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Warn, grid: 24.0, body: r##"<path d="M12 8.4v5.2" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12" cy="17" r="1" fill="{FG}" stroke="none"/><path d="M12 3.6L21.4 20H2.6z" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::WarnRing, grid: 24.0, body: r##"<circle cx="12" cy="12" r="9" fill="none" stroke="{FG}" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 7.5v6.2" fill="none" stroke="{FG}" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12" cy="17.3" r="1.3" fill="{FG}" stroke="none"/>"## },
];

#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Fg,
    Hole,
}

enum ShapeStyle {
    Fill { slot: Slot },
    Stroke {
        width: f32,
        cap: LineCap,
        join: LineJoin,
        slot: Slot,
    },
}

struct Shape {
    style: ShapeStyle,
    path: Path,
}

thread_local! {
    static SHAPES: RefCell<HashMap<(Glyph, u32), Rc<Vec<Shape>>>> = RefCell::new(HashMap::new());
}

#[derive(Clone, Copy, Default)]
struct Affine {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Affine {
    const fn identity() -> Self {
        Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 }
    }

    const fn scale(s: f32) -> Self {
        Self { a: s, b: 0.0, c: 0.0, d: s, e: 0.0, f: 0.0 }
    }

    fn translate(x: f32, y: f32) -> Self {
        Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: x, f: y }
    }

    fn rotate(deg: f32, cx: f32, cy: f32) -> Self {
        let rad = deg.to_radians();
        let (s, co) = (rad.sin(), rad.cos());
        let r = Self { a: co, b: s, c: -s, d: co, e: 0.0, f: 0.0 };
        Self::translate(cx, cy).then(r).then(Self::translate(-cx, -cy))
    }

    /// Composition: applying `other` first, then `self`.
    fn then(self, other: Self) -> Self {
        Self {
            a: self.a * other.a + self.c * other.b,
            b: self.b * other.a + self.d * other.b,
            c: self.a * other.c + self.c * other.d,
            d: self.b * other.c + self.d * other.d,
            e: self.a * other.e + self.c * other.f + self.e,
            f: self.b * other.e + self.d * other.f + self.f,
        }
    }

    fn point(self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }

    fn scale_len(self) -> f32 {
        ((self.a * self.a + self.b * self.b).sqrt() + (self.c * self.c + self.d * self.d).sqrt()) * 0.5
    }
}

fn parse_transform(value: &str, base: Affine) -> Affine {
    let mut acc = base;
    let mut rest = value.trim();
    while !rest.is_empty() {
        let Some(open) = rest.find('(') else { break };
        let Some(close) = rest[open..].find(')') else { break };
        let close = open + close;
        let name = rest[..open].trim();
        let args: Vec<f32> = number_list(&rest[open + 1..close]);
        let m = match name {
            "translate" => Affine::translate(args.first().copied().unwrap_or(0.0), args.get(1).copied().unwrap_or(0.0)),
            "scale" => {
                let sx = args.first().copied().unwrap_or(1.0);
                let sy = args.get(1).copied().unwrap_or(sx);
                Affine { a: sx, b: 0.0, c: 0.0, d: sy, e: 0.0, f: 0.0 }
            }
            "rotate" => {
                let deg = args.first().copied().unwrap_or(0.0);
                let cx = args.get(1).copied().unwrap_or(0.0);
                let cy = args.get(2).copied().unwrap_or(0.0);
                Affine::rotate(deg, cx, cy)
            }
            _ => Affine::identity(),
        };
        acc = acc.then(m);
        rest = rest[close + 1..].trim_start();
    }
    acc
}

fn number_list(s: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() || c == '.' || c == '-' || c == '+' {
            let start = i;
            if chars[i] == '-' || chars[i] == '+' { i += 1; }
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') { i += 1; }
            if i < chars.len() && chars[i] == 'e' {
                i += 1;
                if i < chars.len() && (chars[i] == '-' || chars[i] == '+') { i += 1; }
                while i < chars.len() && chars[i].is_ascii_digit() { i += 1; }
            }
            let text: String = chars[start..i].iter().collect();
            if let Ok(v) = text.parse::<f32>() { out.push(v); }
        } else {
            i += 1;
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum PrevCmd {
    None,
    Cubic,
    Other,
}

fn svg_path(d: &str, mat: Affine) -> Path {
    let mut path = Path::default();
    let tokens = tokenize_path(d);
    let mut pos = 0usize;
    let mut cmd = '\0';
    let mut cx = 0.0f32;
    let mut cy = 0.0f32;
    let mut sx = 0.0f32;
    let mut sy = 0.0f32;
    let mut ctrl = (0.0f32, 0.0f32);
    let mut prev = PrevCmd::None;

    fn take(tokens: &[String], pos: &mut usize) -> f32 {
        let v = tokens.get(*pos).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
        *pos += 1;
        v
    }

    while pos < tokens.len() {
        let tok = &tokens[pos];
        if tok.len() == 1 && tok.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            cmd = tok.chars().next().unwrap_or('M');
            pos += 1;
        }
        if cmd == 'Z' || cmd == 'z' {
            path.close();
            cx = sx;
            cy = sy;
            prev = PrevCmd::Other;
            cmd = '\0';
            continue;
        }
        if cmd == '\0' {
            break;
        }
        match cmd {
            'M' | 'm' => {
                let mut x = take(&tokens, &mut pos);
                let mut y = take(&tokens, &mut pos);
                if cmd == 'm' { x += cx; y += cy; }
                cx = x; cy = y; sx = x; sy = y;
                let (px, py) = mat.point(x, y);
                path.move_to(px, py);
                prev = PrevCmd::Other;
                // Subsequent implicit pairs after M/m are line-tos.
                cmd = if cmd == 'M' { 'L' } else { 'l' };
            }
            'L' | 'l' => {
                let mut x = take(&tokens, &mut pos);
                let mut y = take(&tokens, &mut pos);
                if cmd == 'l' { x += cx; y += cy; }
                cx = x; cy = y;
                let (px, py) = mat.point(x, y);
                path.line_to(px, py);
                prev = PrevCmd::Other;
            }
            'H' | 'h' => {
                let mut x = take(&tokens, &mut pos);
                if cmd == 'h' { x += cx; }
                cx = x;
                let (px, py) = mat.point(cx, cy);
                path.line_to(px, py);
                prev = PrevCmd::Other;
            }
            'V' | 'v' => {
                let mut y = take(&tokens, &mut pos);
                if cmd == 'v' { y += cy; }
                cy = y;
                let (px, py) = mat.point(cx, cy);
                path.line_to(px, py);
                prev = PrevCmd::Other;
            }
            'C' | 'c' => {
                let mut x1 = take(&tokens, &mut pos);
                let mut y1 = take(&tokens, &mut pos);
                let mut x2 = take(&tokens, &mut pos);
                let mut y2 = take(&tokens, &mut pos);
                let mut x = take(&tokens, &mut pos);
                let mut y = take(&tokens, &mut pos);
                if cmd == 'c' { x1 += cx; y1 += cy; x2 += cx; y2 += cy; x += cx; y += cy; }
                ctrl = (x2, y2);
                cx = x; cy = y;
                let p1 = mat.point(x1, y1);
                let p2 = mat.point(x2, y2);
                let p = mat.point(x, y);
                path.cubic_to(p1.0, p1.1, p2.0, p2.1, p.0, p.1);
                prev = PrevCmd::Cubic;
            }
            's' | 'S' => {
                let mut x2 = take(&tokens, &mut pos);
                let mut y2 = take(&tokens, &mut pos);
                let mut x = take(&tokens, &mut pos);
                let mut y = take(&tokens, &mut pos);
                if cmd == 's' { x2 += cx; y2 += cy; x += cx; y += cy; }
                let (x1, y1) = if prev == PrevCmd::Cubic { (2.0 * cx - ctrl.0, 2.0 * cy - ctrl.1) } else { (cx, cy) };
                ctrl = (x2, y2);
                cx = x; cy = y;
                let p1 = mat.point(x1, y1);
                let p2 = mat.point(x2, y2);
                let p = mat.point(x, y);
                path.cubic_to(p1.0, p1.1, p2.0, p2.1, p.0, p.1);
                prev = PrevCmd::Cubic;
            }
            'A' | 'a' => {
                let rx = take(&tokens, &mut pos).abs();
                let ry = take(&tokens, &mut pos).abs();
                let rot = take(&tokens, &mut pos);
                let large = take(&tokens, &mut pos) != 0.0;
                let sweep = take(&tokens, &mut pos) != 0.0;
                let mut x = take(&tokens, &mut pos);
                let mut y = take(&tokens, &mut pos);
                if cmd == 'a' { x += cx; y += cy; }
                draw_arc(&mut path, mat, cx, cy, rx, ry, rot, large, sweep, x, y);
                cx = x; cy = y;
                prev = PrevCmd::Other;
            }
            _ => {
                // Unsupported command safety break.
                pos = tokens.len();
            }
        }
    }
    path
}

fn tokenize_path(d: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = d.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_alphabetic() {
            out.push(c.to_string());
            i += 1;
        } else if c.is_ascii_digit() || c == '.' || c == '-' || c == '+' {
            let start = i;
            if c == '-' || c == '+' { i += 1; }
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                // Stop if a second '.' appears (e.g. ".8.3").
                if chars[i] == '.' && chars[start..i].contains(&'.') { break; }
                i += 1;
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                i += 1;
                if i < chars.len() && (chars[i] == '-' || chars[i] == '+') { i += 1; }
                while i < chars.len() && chars[i].is_ascii_digit() { i += 1; }
            }
            out.push(chars[start..i].iter().collect());
        } else {
            i += 1;
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn draw_arc(
    path: &mut Path,
    mat: Affine,
    x1: f32, y1: f32,
    mut rx: f32, mut ry: f32,
    phi_deg: f32,
    large_arc: bool, sweep: bool,
    x2: f32, y2: f32,
) {
    if (x1 - x2).abs() < 1e-6 && (y1 - y2).abs() < 1e-6 {
        return;
    }
    if rx < 1e-6 || ry < 1e-6 {
        let (px, py) = mat.point(x2, y2);
        path.line_to(px, py);
        return;
    }
    let phi = phi_deg.to_radians();
    let (sin_p, cos_p) = (phi.sin(), phi.cos());
    let dx2 = (x1 - x2) * 0.5;
    let dy2 = (y1 - y2) * 0.5;
    let x1p = cos_p * dx2 + sin_p * dy2;
    let y1p = -sin_p * dx2 + cos_p * dy2;
    let lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }
    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let num = (rx2 * ry2 - rx2 * y1p * y1p - ry2 * x1p * x1p).max(0.0);
    let den = (rx2 * y1p * y1p + ry2 * x1p * x1p).max(1e-12);
    let mut coef = (num / den).sqrt();
    if large_arc == sweep { coef = -coef; }
    let cxp = coef * (rx * y1p) / ry;
    let cyp = -coef * (ry * x1p) / rx;
    let cx = cos_p * cxp - sin_p * cyp + (x1 + x2) * 0.5;
    let cy = sin_p * cxp + cos_p * cyp + (y1 + y2) * 0.5;

    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| -> f32 {
        let dot = ux * vx + uy * vy;
        let len = ((ux * ux + uy * uy) * (vx * vx + vy * vy)).sqrt().max(1e-12);
        let mut a = (dot / len).clamp(-1.0, 1.0).acos();
        if ux * vy - uy * vx < 0.0 { a = -a; }
        a
    };
    let th1 = angle(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry);
    let mut dth = angle((x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry);
    if !sweep && dth > 0.0 { dth -= 2.0 * std::f32::consts::PI; }
    if sweep && dth < 0.0 { dth += 2.0 * std::f32::consts::PI; }

    let steps = ((dth.abs() / 0.12).ceil() as usize).clamp(4, 64);
    for s in 1..=steps {
        let th = th1 + dth * (s as f32 / steps as f32);
        let ex = cx + rx * th.cos() * cos_p - ry * th.sin() * sin_p;
        let ey = cy + rx * th.cos() * sin_p + ry * th.sin() * cos_p;
        let (px, py) = mat.point(ex, ey);
        path.line_to(px, py);
    }
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, rx: f32, mat: Affine) -> Path {
    let r = rx.min(w * 0.5).min(h * 0.5).max(0.0);
    let mut p = Path::default();
    if r <= 0.0 {
        let (x0, y0) = mat.point(x, y);
        let (x1, y1) = mat.point(x + w, y);
        let (x2, y2) = mat.point(x + w, y + h);
        let (x3, y3) = mat.point(x, y + h);
        p.move_to(x0, y0);
        p.line_to(x1, y1);
        p.line_to(x2, y2);
        p.line_to(x3, y3);
        p.close();
        return p;
    }
    // Build in local coordinates then transform control points via a scaled
    // arc per corner: use 4 cubic segments on each rounded corner is overkill;
    // trace corners with short segments.
    let k = 8usize;
    let corners = [
        (x + w - r, y + r, -std::f32::consts::FRAC_PI_2, 0.0),
        (x + w - r, y + h - r, 0.0, std::f32::consts::FRAC_PI_2),
        (x + r, y + h - r, std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
        (x + r, y + r, std::f32::consts::PI, 3.0 * std::f32::consts::FRAC_PI_2),
    ];
    for (idx, (ccx, ccy, a0, a1)) in corners.iter().enumerate() {
        for s in 0..=k {
            let t = s as f32 / k as f32;
            let a = a0 + (a1 - a0) * t;
            let px_local = ccx + r * a.cos();
            let py_local = ccy + r * a.sin();
            let (px, py) = mat.point(px_local, py_local);
            if idx == 0 && s == 0 {
                p.move_to(px, py);
            } else {
                p.line_to(px, py);
            }
        }
    }
    p.close();
    p
}

fn ellipse_path(cx: f32, cy: f32, rx: f32, ry: f32, mat: Affine) -> Path {
    const K: f32 = 0.5522847498;
    let mut p = Path::default();
    let start = mat.point(cx + rx, cy);
    p.move_to(start.0, start.1);
    let segs = [
        (cx + rx, cy + K * ry, cx + K * rx, cy + ry, cx, cy + ry),
        (cx - K * rx, cy + ry, cx - rx, cy + K * ry, cx - rx, cy),
        (cx - rx, cy - K * ry, cx - K * rx, cy - ry, cx, cy - ry),
        (cx + K * rx, cy - ry, cx + rx, cy - K * ry, cx + rx, cy),
    ];
    for (c1x, c1y, c2x, c2y, ex, ey) in segs {
        let p1 = mat.point(c1x, c1y);
        let p2 = mat.point(c2x, c2y);
        let pe = mat.point(ex, ey);
        p.cubic_to(p1.0, p1.1, p2.0, p2.1, pe.0, pe.1);
    }
    p.close();
    p
}

fn slot_of(value: &str) -> Option<Slot> {
    match value.trim() {
        "{FG}" => Some(Slot::Fg),
        "{HOLE}" => Some(Slot::Hole),
        _ => None,
    }
}

fn shapes_for(glyph: Glyph, size: f32) -> Rc<Vec<Shape>> {
    SHAPES.with(|cache| {
        let mut map = cache.borrow_mut();
        if let Some(found) = map.get(&(glyph, size.to_bits())) {
            return Rc::clone(found);
        }
        let entry = GLYPHS.iter().find(|e| e.glyph == glyph).expect("known glyph");
        let body = entry.body;
        let base = Affine::scale(size / entry.grid);
        let mut gmat = base;
        let mut out = Vec::new();

        // Walk tags: `<g ...>` / `</g>` change transform stack; shapes push a Shape.
        let bytes = body.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] != b'<' {
                i += 1;
                continue;
            }
            if body[i..].starts_with("</g>") {
                gmat = base;
                i += 4;
                continue;
            }
            let Some(end_rel) = body[i..].find('>') else { break };
            let tag = &body[i + 1..i + end_rel];
            i += end_rel + 1;
            let tag = tag.trim_end_matches('/').trim();
            if let Some(rest) = tag.strip_prefix("g") {
                if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                    if let Some(tv) = attr_value(rest, "transform") {
                        gmat = parse_transform(tv, base);
                    }
                    continue;
                }
            }
            let mut mat = gmat;
            if let Some(tv) = attr_value(tag, "transform") {
                mat = parse_transform(tv, gmat);
            }
            let path_opt: Option<Path> = match tag.split_whitespace().next().unwrap_or("") {
                "path" => attr_value(tag, "d").map(|d| svg_path(d, mat)),
                "circle" => {
                    let cx = attr_f32(tag, "cx", 0.0);
                    let cy = attr_f32(tag, "cy", 0.0);
                    let r = attr_f32(tag, "r", 0.0);
                    Some(ellipse_path(cx, cy, r, r, mat))
                }
                "ellipse" => {
                    let cx = attr_f32(tag, "cx", 0.0);
                    let cy = attr_f32(tag, "cy", 0.0);
                    let rx = attr_f32(tag, "rx", 0.0);
                    let ry = attr_f32(tag, "ry", 0.0);
                    Some(ellipse_path(cx, cy, rx, ry, mat))
                }
                "rect" => {
                    let x = attr_f32(tag, "x", 0.0);
                    let y = attr_f32(tag, "y", 0.0);
                    let w = attr_f32(tag, "width", 0.0);
                    let h = attr_f32(tag, "height", 0.0);
                    let rx = attr_f32(tag, "rx", 0.0);
                    Some(rounded_rect_path(x, y, w, h, rx, mat))
                }
                _ => None,
            };
            let Some(path) = path_opt else { continue };
            let fill_slot = attr_value(tag, "fill").and_then(slot_of);
            let stroke_slot = attr_value(tag, "stroke").and_then(slot_of);
            let width = attr_f32(tag, "stroke-width", 1.0) * mat.scale_len();
            let cap = match attr_value(tag, "stroke-linecap").unwrap_or("butt") {
                "round" => LineCap::Round,
                "square" => LineCap::Square,
                _ => LineCap::Butt,
            };
            let join = match attr_value(tag, "stroke-linejoin").unwrap_or("miter") {
                "round" => LineJoin::Round,
                "bevel" => LineJoin::Bevel,
                _ => LineJoin::Miter,
            };
            if let Some(slot) = fill_slot {
                out.push(Shape { style: ShapeStyle::Fill { slot }, path: path.clone() });
            }
            if let Some(slot) = stroke_slot {
                out.push(Shape { style: ShapeStyle::Stroke { width, cap, join, slot }, path });
            }
        }

        let rc = Rc::new(out);
        if map.len() >= 256 { map.clear(); }
        map.insert((glyph, size.to_bits()), Rc::clone(&rc));
        rc
    })
}

fn attr_value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(pos) = rest.find(name) {
        let before_ok = pos == 0 || !rest.as_bytes()[pos - 1].is_ascii_alphanumeric() && rest.as_bytes()[pos - 1] != b'-';
        let after = &rest[pos + name.len()..];
        let trimmed = after.trim_start();
        if before_ok && trimmed.starts_with('=') {
            let after_eq = trimmed[1..].trim_start();
            if let Some(stripped) = after_eq.strip_prefix('"') {
                if let Some(end) = stripped.find('"') {
                    return Some(&stripped[..end]);
                }
            }
        }
        rest = &rest[pos + name.len()..];
    }
    None
}

fn attr_f32(tag: &str, name: &str, default: f32) -> f32 {
    attr_value(tag, name).and_then(|s| s.parse::<f32>().ok()).unwrap_or(default)
}

/// Draws a glyph in a single ink colour.
pub fn icon(ui: &mut Ui<'_>, glyph: Glyph, size: f32, color: Color) {
    icon_two_tone(ui, glyph, size, color, color);
}

/// Draws a glyph with `{FG}` and `{HOLE}` slots (brand mark and two-tone rings).
pub fn icon_two_tone(ui: &mut Ui<'_>, glyph: Glyph, size: f32, fg: Color, hole: Color) {
    let shapes = shapes_for(glyph, size);
    // pointer_events_none: icons are pure visuals and must never steal clicks
    // from the button, row or switch wrapping them.
    ui.canvas(size, size).pointer_events_none().paint(move |p| {
        for shape in shapes.iter() {
            let color = match shape.style {
                ShapeStyle::Fill { slot: Slot::Fg } | ShapeStyle::Stroke { slot: Slot::Fg, .. } => fg,
                ShapeStyle::Fill { slot: Slot::Hole } | ShapeStyle::Stroke { slot: Slot::Hole, .. } => hole,
            };
            match shape.style {
                ShapeStyle::Fill { .. } => p.fill_path(&shape.path, FillRule::NonZero, color),
                ShapeStyle::Stroke { width, cap, join, .. } => {
                    p.stroke_path(&shape.path, StrokeStyle::new(width).cap(cap).join(join), color)
                }
            }
        }
    });
}

/// Extracts the 128×128 frame from `pandape_maker_core::icon::ico` and turns it from a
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
