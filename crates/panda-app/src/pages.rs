//! The six pages, the dialog layer, and the three job states.
//!
//! Every string comes from the core: labels, hints, error text and the
//! completion copy are all defined next to the logic that produces them, so the
//! interface never keeps a second copy of the wording.

use iced::widget::{
    button, container, row, scrollable, slider, text, text_input, Column, Row, Space,
};
use iced::{Alignment, Color, Element, Length, Padding};

use panda_core::brand;
use panda_core::device::DriveInfo;
use panda_core::model::{
    BootPlan, BootType, CertPlan, ChecksumAlgorithm, Engine, FsType, JobKind, NoticeTimeout,
    PartitionMode, Section, SettingsGroup, SidebarStyle, ThemeMode, ToastKind,
};
use panda_core::partition::{EFI_SIZE_MAX_MIB, EFI_SIZE_MIN_MIB, EFI_SIZE_STEP_MIB};
use panda_core::session::{Dialog, Message as Core, Notice, Options, Screen, Session};
use panda_core::settings::Preferences;
use panda_core::tokens::{metrics, HUE_MAX, HUE_MIN, MAX_CORNER_SCALE, PRESET_HUES, RADIUS_LARGE};

use crate::app::{notice_glyph, App};
use crate::icons::{self, Glyph};
use crate::style::{self, Kind};
use crate::theme::Skin;
use crate::widgets;

/// Shorthand: a session message wrapped in the application message.
fn msg(message: Core) -> App {
    App::Session(message)
}

/// A number on a settings row that can be typed into.
///
/// Only the two rows that hold a *quantity* rather than a reading — a partition
/// size in MiB and a hue in degrees. The third numeric row, 「圆角」, keeps its
/// read-out: its number is a derived one (`RADIUS_LARGE × scale`), so a field
/// over it would be asking for a value the row does not store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberEdit {
    /// 「EFI 分区大小」, in MiB.
    EfiSize,
    /// 「主题色相」, in degrees.
    Hue,
}

impl NumberEdit {
    /// The field's identity, so the click that opens the read-out can also put
    /// the caret in it.
    ///
    /// One fixed id per row rather than one per frame: iced keys a
    /// `text_input`'s state — the caret, the selection, whether it is focused —
    /// by this, so an id minted fresh each frame would drop the focus the
    /// moment it was granted.
    pub fn id(self) -> text_input::Id {
        text_input::Id::new(match self {
            NumberEdit::EfiSize => "settings-efi-size",
            NumberEdit::Hue => "settings-hue",
        })
    }
}

/// The read-out the user has opened for typing, and what is in it.
///
/// Borrowed for the length of a frame and owned by `Boot` — see its `editing`
/// and `typed` fields. The half-typed text is deliberately *not* in the
/// session: a "30" on its way to "3072" is not a preference, and committing
/// each keystroke would write a floor-clamped 2048 to the settings file once
/// per digit, with the slider jumping under the pointer as it went.
#[derive(Debug, Clone, Copy)]
pub struct Typing<'a> {
    /// Which read-out is open.
    pub which: NumberEdit,
    /// What has been typed into it so far.
    pub text: &'a str,
}

// --- the workspace ----------------------------------------------------------

/// Whatever the content area should show.
pub fn workspace<'a>(
    session: &'a Session,
    skin: Skin,
    settings: SettingsGroup,
    about_tab: AboutTab,
    back: Option<App>,
    typing: Option<Typing<'a>>,
    custom: [bool; 6],
    custom_open: bool,
) -> Element<'a, App> {
    match &session.screen {
        Screen::Idle => page(
            session, skin, settings, about_tab, back, typing, custom, custom_open,
        ),
        Screen::Running(state) => running(state, skin),
        Screen::Done(state) => done(state, skin),
        Screen::Failed(state) => failed(state, skin),
    }
}

fn page<'a>(
    session: &'a Session,
    skin: Skin,
    settings: SettingsGroup,
    about_tab: AboutTab,
    back: Option<App>,
    typing: Option<Typing<'a>>,
    custom: [bool; 6],
    custom_open: bool,
) -> Element<'a, App> {
    // 自定义 hangs off home rather than sitting in the rail — see
    // `App::OpenCustom` — so it is answered before the section is read.
    if custom_open {
        return custom_page(custom, skin);
    }

    match session.section {
        Section::Home => home(session, skin),
        Section::Usb => usb(session, skin, back),
        Section::Iso => iso(session, skin, back),
        Section::Local => local(session, skin, back),
        Section::Settings => settings_page(session, skin, settings, back, typing),
        // Named `about_tab` rather than `about`: the page function is called
        // `about`, and a parameter of that name shadows it — `about(..)` then
        // resolves to the tab and the call is an `E0618`.
        Section::About => about(session, skin, about_tab, back),
    }
}

/// The common shape of a page: a fixed header, a scrolling body, then the
/// action bar pinned to the bottom of the column.
///
/// Only the body scrolls. The page header has to stay put, and the action bar
/// has to keep its place at the bottom — if the whole column scrolled, a long
/// page would carry the bar out of the window with it, which is the first thing
/// an 832px-tall window would hit.
fn shell<'a>(
    header: Element<'a, App>,
    blocks: Vec<Element<'a, App>>,
    bar: Element<'a, App>,
) -> Element<'a, App> {
    let body = scrollable(blocks_column(blocks))
        .width(Length::Fill)
        .height(Length::Fill);

    Column::with_children(vec![header, body.into(), bar])
        .spacing(14.0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn blocks_column<'a>(items: Vec<Element<'a, App>>) -> Element<'a, App> {
    Column::with_children(items)
        .spacing(12.0)
        .width(Length::Fill)
        .into()
}

// --- custom -----------------------------------------------------------------

/// The 自定义 page: what the kernel is turned into before it is written.
///
/// One card for the image being edited, one row into the start-menu editor,
/// one card of switches, then the six places that open a page of their own.
/// The switches are held by the window rather than the session — nothing on
/// this page has been written to an image yet — so flipping one is a view
/// change and nothing else.
fn custom_page<'a>(custom: [bool; 6], skin: Skin) -> Element<'a, App> {
    let header = widgets::page_header(
        Glyph::Palette,
        "自定义",
        Some("写入之前，先改好 PE 里的样子"),
        Some(App::OpenCustom(false)),
        skin,
    );

    let kernel = widgets::card(
        widgets::list_row(
            Glyph::Drive,
            "Data\\wim\\boot.wim",
            "Windows 11 PE 网络版 · 976 MB · 内核日期 2025-10-12",
            vec![
                widgets::chip("已就位", style::Chip::Ready, skin),
                widgets::action_inline("更换", None, Kind::Regular, Length::Shrink, skin, None),
                widgets::action_inline(
                    "在线获取",
                    Some(Glyph::External),
                    Kind::Primary,
                    Length::Shrink,
                    skin,
                    None,
                ),
            ],
            skin,
            None,
        ),
        skin,
        [2.0, 2.0],
    );

    let start_menu = widgets::card(
        widgets::list_row(
            Glyph::Panel,
            "开始菜单设置",
            "开始菜单 · 任务栏 · 资源管理器 · 颜色与菜单项",
            vec![widgets::action_inline(
                "打开",
                Some(Glyph::Forward),
                Kind::Plain,
                Length::Shrink,
                skin,
                Some(App::CustomOpen("开始菜单设置")),
            )],
            skin,
            Some(App::CustomOpen("开始菜单设置")),
        ),
        skin,
        [2.0, 2.0],
    );

    let feature_rows = Column::with_children(vec![
        Row::with_children(vec![
            custom_switch_row(
                Glyph::Bolt,
                "PowerShell 7",
                "绿色版 · 6 项文件关联已处理",
                custom[0],
                0,
                skin,
            ),
            custom_switch_row(
                Glyph::Doc,
                "HRime 输入法",
                "混输方案 · PE 里直接打中文",
                custom[1],
                1,
                skin,
            ),
        ])
        .spacing(18.0)
        .width(Length::Fill)
        .into(),
        Row::with_children(vec![
            custom_switch_row(
                Glyph::Trash,
                "显示回收站",
                "PE 桌面上的系统图标只剩它一个",
                custom[2],
                2,
                skin,
            ),
            custom_switch_row(
                Glyph::Panel,
                "硬件信息",
                "HSpec 面板 · 桌面右下角常驻",
                custom[3],
                3,
                skin,
            ),
        ])
        .spacing(18.0)
        .width(Length::Fill)
        .into(),
    ])
    .spacing(10.0)
    .width(Length::Fill);

    let features = widgets::card(
        Column::with_children(vec![
            widgets::section("系统功能", skin),
            feature_rows.into(),
        ])
        .spacing(12.0)
        .width(Length::Fill)
        .into(),
        skin,
        [14.0, 18.0],
    );

    let grid = Column::with_children(vec![
        Row::with_children(vec![
            custom_cell(Glyph::Folder, "自定义工具", "62 项 · 缺文件的自动隐藏", "自定义工具", skin),
            custom_cell(Glyph::Clock, "启动配置", "6 个 ini · 热键与固定项", "启动配置", skin),
            custom_cell(Glyph::FolderUp, "外部配置", "3 个 · 含在线配置", "外部配置", skin),
        ])
        .spacing(10.0)
        .width(Length::Fill)
        .into(),
        Row::with_children(vec![
            custom_cell(Glyph::Doc, "注册表", "5 个 .reg · 离线导入", "注册表", skin),
            custom_cell(Glyph::Drive, "驱动", "2 个包 · 268 MB", "驱动", skin),
            custom_cell(Glyph::Palette, "主题与颜色", "深浅 · 色相旋钮", "主题与颜色", skin),
        ])
        .spacing(10.0)
        .width(Length::Fill)
        .into(),
    ])
    .spacing(10.0)
    .width(Length::Fill);

    let bar = container(
        Row::with_children(vec![
            text("改动保存在本机，写入 U 盘时生效")
                .size(12)
                .font(skin.ui_font())
                .color(skin.t60())
                .into(),
            Space::new(Length::Fill, 0.0).into(),
            widgets::action(
                "还原默认",
                None,
                Kind::Plain,
                Length::Fixed(120.0),
                skin,
                Some(App::CustomReset),
            ),
            widgets::action(
                "保存到内核",
                Some(Glyph::Check),
                Kind::Primary,
                Length::Fixed(150.0),
                skin,
                Some(App::CustomSave),
            ),
        ])
        .spacing(10.0)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([10.0, 12.0]))
    .style(style::actbar(skin));

    shell(
        header,
        vec![kernel, start_menu, features, grid.into()],
        bar.into(),
    )
}

/// One switch row on the 自定义 page: tile, two lines, the switch.
fn custom_switch_row<'a>(
    glyph: Glyph,
    title: &str,
    detail: &str,
    on: bool,
    index: u8,
    skin: Skin,
) -> Element<'a, App> {
    let body = Column::with_children(vec![
        text(title.to_owned())
            .size(14)
            .font(skin.ui_font())
            .color(skin.t90())
            .into(),
        text(detail.to_owned())
            .size(12)
            .font(skin.ui_font())
            .color(skin.t50())
            .into(),
    ])
    .spacing(2.0)
    .width(Length::Fill);

    Row::with_children(vec![
        widgets::row_tile(glyph, skin),
        body.into(),
        widgets::switch(on, skin, App::CustomToggle(index)),
    ])
    .spacing(12.0)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

/// One of the six cards at the foot of 自定义.
fn custom_cell<'a>(
    glyph: Glyph,
    title: &str,
    detail: &str,
    what: &'static str,
    skin: Skin,
) -> Element<'a, App> {
    widgets::quick_card(glyph, title, detail, skin, Some(App::CustomOpen(what)))
}

// --- home -------------------------------------------------------------------

fn home<'a>(session: &'a Session, skin: Skin) -> Element<'a, App> {
    // Home never carries a back button: it is where the application opens, so
    // there is no earlier page to offer.
    let header = widgets::page_header(greeting_glyph(), &session.greeting(), None, None, skin);

    let mut items: Vec<Element<'a, App>> = Vec::new();

    // The finished-drive card and the first-run invitation share one slot and
    // never appear together: making a drive is exactly what retires the
    // invitation.
    if session.shows_completed_card() {
        items.push(completed(session, skin));
    }

    if session.shows_home_banner() {
        items.push(banner(skin));
    }

    items.push(current_device(session, skin));
    items.push(quick_start(skin));

    // The way into 自定义. It is a card rather than a rail row because the
    // folded rail is already full — see `App::OpenCustom`.
    items.push(widgets::card(
        widgets::list_row(
            Glyph::Palette,
            "自定义 PE",
            "开始菜单 · 工具 · 驱动 · 注册表 · 启动配置",
            vec![widgets::action_inline(
                "打开",
                Some(Glyph::Forward),
                Kind::Plain,
                Length::Shrink,
                skin,
                Some(App::OpenCustom(true)),
            )],
            skin,
            Some(App::OpenCustom(true)),
        ),
        skin,
        [2.0, 2.0],
    ));

    if let Some(recent) = recent(session, skin) {
        items.push(recent);
    }

    shell(header, vec![blocks_column(items)], no_bar())
}

/// The greeting icon, keyed off the same hours the greeting itself is built
/// from, so the words and the picture can never disagree.
fn greeting_glyph() -> Glyph {
    match panda_core::os::hour_now() {
        5..=10 => Glyph::Sunrise,
        11..=17 => Glyph::Sun,
        18..=22 => Glyph::Sunset,
        _ => Glyph::Moon,
    }
}

/// The home page has no action bar, but `shell` still needs a last child.
fn no_bar<'a>() -> Element<'a, App> {
    Space::new(Length::Fill, Length::Fixed(0.0)).into()
}

/// The name a stored drive letter refers to.
///
/// The state only remembers `E:`, but the design writes the card as
/// `已完成 <金士顿 DTX 32G>`, so the live device list is consulted for the
/// model. When the drive is unplugged there is nothing to look up and the
/// letter is the honest answer.
fn target_name(session: &Session) -> String {
    let stored = &session.state.prepared_target;

    session
        .devices
        .iter()
        .find(|drive| drive.letter_text() == *stored)
        .map(DriveInfo::display_name)
        .unwrap_or_else(|| stored.clone())
}

/// The first-run invitation.
fn banner<'a>(skin: Skin) -> Element<'a, App> {
    // The subtitle is the product's only chance to explain what the four
    // layouts are before the user picks one, so it names each of them with the
    // thing that distinguishes it rather than listing them. It used to say
    // 「支持单分区 / 双分区 / 三分区与 Ventoy 模式」, which is the list of labels
    // the form already shows — no help to somebody deciding — and to offer two
    // certificate schemes where there are three (多证书, the one that writes
    // both chains to their own volumes, was missing).
    let copy = Column::with_children(vec![
        text("制作专属于你的 PanDa PE 启动盘")
            .size(20)
            .font(skin.ui_font())
            .color(skin.t90())
            .into(),
        text(
            "四种分区布局可选：单分区最省事；双分区按证书链各配一个 EFI 卷；\
             三分区多留一段 UD 区给老主板；Ventoy 则把镜像拖进数据盘即用。\
             EFI 证书可用默认 2011、新 2023 或两者并存，全程无需准备安装镜像。",
        )
        .size(13)
        .font(skin.ui_font())
        .color(skin.t60())
        .width(Length::Fixed(440.0))
        .into(),
    ])
    .spacing(6.0)
    .width(Length::Fill);

    let acts = row![
        widgets::action(
            "ISO 制作",
            None,
            Kind::Regular,
            Length::Shrink,
            skin,
            Some(msg(Core::Navigate(Section::Iso))),
        ),
        widgets::action(
            "开始制作",
            None,
            Kind::Primary,
            Length::Shrink,
            skin,
            Some(msg(Core::Navigate(Section::Usb))),
        ),
    ]
    .spacing(10.0);

    container(
        row![
            copy,
            Space::new(Length::Fill, Length::Fixed(0.0)),
            acts
        ]
        .spacing(20.0)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(Padding::from([24.0, 26.0]))
    .style(style::banner(skin))
    .into()
}

/// "当前设备": the drive the tool would use, with the one verb that changes it.
/// What can be done about an empty device list, as the trailing buttons of the
/// strip that says there is nothing to list.
///
/// Shared by the home page's 当前设备 and the U 盘 page's 目标设备 so the pair
/// cannot drift: same two buttons, same order, both places. 显示所有设备 leads
/// because it is the one that changes the *question* — the list may be empty
/// because the drive in the port is over the size the filter lets through,
/// which is a thing the user can only find out by asking — and 刷新 follows as
/// the plain retry.
///
/// 显示所有设备 is offered only while the filter is still closed. Pressing it
/// when it is already open would ask a question that has been answered, and the
/// button would then be a second 刷新 wearing a different label.
fn device_actions<'a>(session: &'a Session, skin: Skin) -> Vec<Element<'a, App>> {
    let mut acts: Vec<Element<'a, App>> = Vec::new();

    if !session.prefs.show_all_devices {
        // The tooltip carries the reason, because the strip is 12px of sentence
        // and a button that only says 显示所有设备 does not say *what* it will
        // show — the answer is the same sentence the settings switch carries,
        // and this is where the user meets the question.
        acts.push(widgets::tip(
            widgets::action_inline(
                "显示所有设备",
                None,
                Kind::Regular,
                Length::Shrink,
                skin,
                Some(msg(Core::SetShowAllDevices(true))),
            ),
            "把容量超过 256 GB 的可移动设备也列出来",
            skin,
        ));
    }

    acts.push(widgets::action_inline(
        "刷新",
        None,
        Kind::Regular,
        Length::Shrink,
        skin,
        Some(msg(Core::RefreshDevices)),
    ));

    acts
}

fn current_device<'a>(session: &'a Session, skin: Skin) -> Element<'a, App> {
    let mut rows: Vec<Element<'a, App>> = vec![widgets::section("当前设备", skin)];

    match session.selected_device().or_else(|| session.devices.first()) {
        Some(device) => rows.push(widgets::list_row(
            Glyph::Usb,
            device.display_name(),
            device.meta_text(),
            vec![
                widgets::chip("已就绪", style::Chip::Ready, skin),
                widgets::action(
                    "刷新",
                    None,
                    Kind::Regular,
                    Length::Shrink,
                    skin,
                    Some(msg(Core::RefreshDevices)),
                ),
            ],
            skin,
            None,
        )),
        // With no drive to point at there is nothing for a row's own 刷新 to sit
        // on, so the strip carries it. The strip is also the only thing on the
        // page the user can act on at that moment, which makes it the right
        // place for the verbs that help: plugging a stick in does not tell the
        // program anything by itself.
        None => rows.push(widgets::notice_with(
            "未检测到可移动设备，请插入 U 盘后刷新列表",
            device_actions(session, skin),
            skin,
        )),
    }

    Column::with_children(rows)
        .spacing(10.0)
        .width(Length::Fill)
        .into()
}

/// "快捷开始": the three destinations, as a row of cards rather than a list.
fn quick_start<'a>(skin: Skin) -> Element<'a, App> {
    let cards = row![
        widgets::quick_card(
            Glyph::Usb,
            Section::Usb.label(),
            "写入可引导 PE 维护盘",
            skin,
            Some(msg(Core::Navigate(Section::Usb))),
        ),
        widgets::quick_card(
            Glyph::Disc,
            Section::Iso.label(),
            "不写设备，生成可引导镜像",
            skin,
            Some(msg(Core::Navigate(Section::Iso))),
        ),
        widgets::quick_card(
            Glyph::Drive,
            Section::Local.label(),
            "装到本机硬盘，走系统引导",
            skin,
            Some(msg(Core::Navigate(Section::Local))),
        ),
    ]
    .spacing(10.0)
    .width(Length::Fill);

    Column::with_children(vec![widgets::section("快捷开始", skin), cards.into()])
        .spacing(10.0)
        .width(Length::Fill)
        .into()
}

/// "最近制作": what the state still remembers. The whole section is dropped
/// when the tool has nothing to report — an empty heading reads as a bug.
fn recent<'a>(session: &'a Session, skin: Skin) -> Option<Element<'a, App>> {
    let state = &session.state;
    let mut rows: Vec<Element<'a, App>> = Vec::new();

    if state.prepared && !state.prepared_target.is_empty() {
        let mut detail: Vec<String> = vec![target_name(session)];

        if let Some(fs) = state.prepared_fs {
            detail.push(fs.label().to_string());
        }

        if !state.ventoy_installed.is_empty() {
            detail.push(format!("Ventoy {}", state.ventoy_installed));
        }

        rows.push(widgets::list_row(
            Glyph::Usb,
            target_name(session),
            detail.join(widgets::META_SEPARATOR),
            vec![widgets::chip("已制作", style::Chip::Ready, skin)],
            skin,
            None,
        ));
    }

    if !state.last_iso.is_empty() {
        let name = state
            .last_iso
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(&state.last_iso);

        rows.push(widgets::list_row(
            Glyph::Disc,
            name.to_string(),
            state.last_iso.clone(),
            vec![widgets::chip("已完成", style::Chip::Accent, skin)],
            skin,
            None,
        ));
    }

    if rows.is_empty() {
        return None;
    }

    let mut items: Vec<Element<'a, App>> = vec![widgets::section("最近制作", skin)];
    items.extend(rows);

    Some(
        Column::with_children(items)
            .spacing(10.0)
            .width(Length::Fill)
            .into(),
    )
}

/// The card that appears once a PE exists on a drive.
fn completed<'a>(session: &'a Session, skin: Skin) -> Element<'a, App> {
    let state = &session.state;

    let target = target_name(session);

    let headline = if target.is_empty() {
        "已完成".to_string()
    } else {
        format!("已完成 <{target}>")
    };

    let mut meta: Vec<String> = vec![format!(
        "版本: {} {}",
        brand::PRODUCT_NAME,
        brand::version_tag()
    )];

    if let Some(mode) = state.prepared_mode {
        meta.push(mode.label().to_string());
    }

    if let Some(cert) = state.prepared_cert {
        meta.push(cert.badge().to_string());
    }

    if let Some(fs) = state.prepared_fs {
        meta.push(fs.label().to_string());
    }

    let details: Vec<Element<'a, App>> = vec![
        text(headline)
            .size(20)
            .font(skin.ui_font())
            .color(skin.t90())
            .into(),
        widgets::meta_line(&meta, skin),
    ];

    let actions = row![widgets::action(
        "自定义外部配置",
        Some(Glyph::FolderUp),
        Kind::Regular,
        Length::Shrink,
        skin,
        Some(msg(Core::OpenExternalConfig)),
    )]
    .spacing(10.0);

    let details = Column::with_children({
        let mut items = details;
        items.push(actions.into());
        items
    })
    .spacing(16.0)
    .width(Length::Fill);

    let content: Element<'a, App> = details.into();

    // The tick in the corner. The web theme lets it bleed past the card and
    // clips it; a container here does not clip its children, so the mark is
    // placed *inside* the corner at full size and stops there. Same picture,
    // minus the spill.
    let watermark = container(icons::icon(Glyph::Check, 168.0, skin.primary_alpha(0.34)))
        .width(Length::Fixed(168.0))
        .height(Length::Fixed(168.0))
        .align_x(Alignment::End)
        .align_y(Alignment::End);

    // `watermark` goes in as the container it is: `Stack::push` takes
    // `impl Into<Element>`, and an extra `.into()` here leaves the compiler
    // with two candidate conversions and no way to pick (E0283).
    let stacked: Element<'a, App> = iced::widget::Stack::new()
        .push(container(content).width(Length::Fill).height(Length::Fill))
        .push(watermark)
        .into();

    container(stacked)
        .width(Length::Fill)
        .height(Length::Fixed(184.0))
        .padding(Padding::from([22.0, 26.0]))
        .style(style::accent_card(skin))
        .into()
}

// --- usb --------------------------------------------------------------------

fn usb<'a>(session: &'a Session, skin: Skin, back: Option<App>) -> Element<'a, App> {
    let prefs = &session.prefs;

    let header = widgets::page_header(
        Glyph::Usb,
        Section::Usb.label(),
        Some(Section::Usb.subtitle()),
        back,
        skin,
    );

    // Only the fields live in here: "制作参数" is a section heading of the
    // page, not a line inside the card, and the shell puts it in place.
    //
    // The order is the one the writer's own tool uses — which certificates,
    // which layout, how the volumes are filled, which program does it — so the
    // two read the same way to anyone who has used either.
    let mut rows: Vec<Element<'a, App>> = vec![
        cert_row(prefs.cert_plan, skin),
        mode_row(prefs.partition_mode, skin),
    ];

    if prefs.exposes_boot_plan() {
        rows.push(boot_plan_row(prefs.effective_boot_plan(), skin));
    }

    if prefs.exposes_boot_type() {
        rows.push(boot_row(prefs.boot_type, skin));
    }

    if prefs.exposes_file_system() {
        rows.push(fs_row(prefs.partition_mode, prefs.effective_fs(), skin));
    }

    rows.push(widgets::field(
        "U 盘卷标",
        widgets::with_hint(
            widgets::input(
                "PanDaPE-USB",
                &prefs.usb_label,
                |value| msg(Core::SetUsbLabel(value)),
                Length::Fixed(160.0),
                skin,
            ),
            "写入后 U 盘在资源管理器中显示的名称",
            skin,
        ),
        skin,
    ));

    let bar = action_bar(
        vec![
            widgets::action(
                "模拟启动",
                Some(Glyph::Play),
                Kind::Regular,
                Length::Fixed(150.0),
                skin,
                Some(msg(Core::Begin(JobKind::Simulate))),
            ),
            widgets::action(
                "还原磁盘",
                Some(Glyph::Rewind),
                Kind::Regular,
                Length::Fixed(150.0),
                skin,
                Some(msg(Core::Begin(JobKind::Restore))),
            ),
            widgets::action(
                "免格升级",
                Some(Glyph::ArrowUp),
                Kind::Regular,
                Length::Fixed(150.0),
                skin,
                Some(msg(Core::Begin(JobKind::Upgrade))),
            ),
            widgets::action(
                "开始制作",
                None,
                Kind::Primary,
                Length::Fixed(150.0),
                skin,
                Some(msg(Core::Begin(JobKind::Create))),
            ),
        ],
        skin,
    );

    shell(
        header,
        vec![
            widgets::section("目标设备", skin),
            widgets::card(device_picker(session, skin), skin, widgets::CARD_PAD),
            widgets::section("制作参数", skin),
            widgets::form_card(rows, skin),
        ],
        bar,
    )
}

fn device_picker<'a>(session: &'a Session, skin: Skin) -> Element<'a, App> {
    let mut rows: Vec<Element<'a, App>> = Vec::new();

    if session.devices.is_empty() {
        // It used to name 更换设备, which is a button on a device row — and there
        // is no row. The verb that exists here is 刷新, so the sentence names
        // that and the strip carries it.
        rows.push(widgets::notice_with(
            "未检测到可移动设备，请插入 U 盘后点击“刷新”重新扫描",
            device_actions(session, skin),
            skin,
        ));
    }

    for (index, device) in session.devices.iter().enumerate() {
        rows.push(device_row(
            device,
            session.selected == Some(index),
            // "更换设备" belongs to the row it would change. With nothing
            // chosen yet it goes on the first row, so the button is always
            // reachable.
            session.selected.is_none() && index == 0,
            index,
            skin,
        ));
    }

    Column::with_children(rows).spacing(10.0).into()
}

fn device_row<'a>(
    device: &DriveInfo,
    chosen: bool,
    show_change: bool,
    index: usize,
    skin: Skin,
) -> Element<'a, App> {
    // The row carries its own verdict, and the one verb that changes it. A
    // button inside a button is fine here: iced hands the press to the inner
    // widget first and stops, so clicking 更换设备 cannot also re-select the
    // row it sits in.
    let mut trailing: Vec<Element<'a, App>> = vec![widgets::chip(
        if chosen { "已就绪" } else { "可制作" },
        if chosen {
            style::Chip::Ready
        } else {
            style::Chip::Accent
        },
        skin,
    )];

    if show_change {
        // No icon on this one: the design keeps the three inline buttons
        // (更换设备 / 刷新 / 浏览) bare so they stay quiet next to the
        // navigation rows above them.
        trailing.push(widgets::action_inline(
            "更换设备",
            None,
            Kind::Regular,
            Length::Shrink,
            skin,
            Some(msg(Core::ChangeDevice)),
        ));
    }

    widgets::list_row(
        Glyph::Usb,
        device.display_name(),
        device.meta_text(),
        trailing,
        skin,
        Some(msg(Core::SelectDevice(index))),
    )
}

fn cert_row<'a>(chosen: CertPlan, skin: Skin) -> Element<'a, App> {
    let options: Vec<(&'static str, CertPlan)> = CertPlan::ALL
        .iter()
        .map(|plan| (plan.label(), *plan))
        .collect();

    let control = Column::with_children(vec![
        widgets::segmented(&options, chosen, skin, |value| {
            msg(Core::SetCertPlan(value))
        }),
        widgets::hint(chosen.hint(), skin),
    ])
    .spacing(8.0)
    .width(Length::Fill);

    widgets::field("EFI 证书方案", control.into(), skin)
}

fn mode_row<'a>(chosen: PartitionMode, skin: Skin) -> Element<'a, App> {
    let options: Vec<(&'static str, PartitionMode)> = PartitionMode::ALL
        .iter()
        .map(|mode| (mode.label(), *mode))
        .collect();

    let control = Column::with_children(vec![
        widgets::segmented(&options, chosen, skin, |value| {
            msg(Core::SetPartitionMode(value))
        }),
        widgets::hint(chosen.hint(), skin),
    ])
    .spacing(8.0)
    .width(Length::Fill);

    widgets::field("分区方案", control.into(), skin)
}

/// 独立内核 / 共享内核.
///
/// Only offered when there is a second EFI volume for the question to be about
/// — see [`Preferences::exposes_boot_plan`] — and it is the row that decides
/// whether several hundred megabytes of kernel are written once or twice.
fn boot_plan_row<'a>(chosen: BootPlan, skin: Skin) -> Element<'a, App> {
    let options: Vec<(&'static str, BootPlan)> = BootPlan::ALL
        .iter()
        .map(|plan| (plan.label(), *plan))
        .collect();

    let control = Column::with_children(vec![
        widgets::segmented(&options, chosen, skin, |value| {
            msg(Core::SetBootPlan(value))
        }),
        widgets::hint(chosen.hint(), skin),
    ])
    .spacing(8.0)
    .width(Length::Fill);

    widgets::field("启动方案", control.into(), skin)
}

/// 自动 / diskpart / PECMD / Gdisk32.
///
/// 自动 comes first and is the default, and what it means is deliberately not
/// this widget's business: [`Preferences::effective_engine`] answers it, and
/// the hint under the control names the engine that answer produced. So the row
/// always says what a job will really run, whether the user picked something or
/// let the program decide.
///
/// The rest of the list is [`Preferences::engine_choices`] — every engine *this
/// machine* could drive, which is deliberately broader than what the layout on
/// screen can use. A saved engine the current layout cannot honour is therefore
/// still shown as selected rather than silently dropped, and it is the hint
/// that says which engine is in force instead.
fn engine_row<'a>(prefs: &Preferences, skin: Skin) -> Element<'a, App> {
    let choices = prefs.engine_choices();

    let mut options: Vec<(&'static str, Option<Engine>)> = vec![("自动", None)];
    options.extend(choices.iter().map(|engine| (engine.label(), Some(*engine))));

    // What the control *shows* as chosen is not quite what is stored: the
    // store is portable, so a settings file carried in from another machine can
    // name an engine this one cannot run. A segment strip with nothing lit reads
    // as broken, so such a choice is shown as 自动 — which is precisely what it
    // has become — and the hint is left to say which engine is really in force.
    let shown = prefs.engine.filter(|engine| choices.contains(engine));

    let effective = prefs.effective_engine();
    let hint = match prefs.engine {
        Some(stored) if stored != effective => format!(
            "当前环境运行不了 {}，实际使用 {}",
            stored.label(),
            effective.label()
        ),
        _ if prefs.engine.is_none() => {
            format!("按系统自动识别，当前使用 {}", effective.label())
        }
        _ => effective.hint().to_owned(),
    };

    let control = Column::with_children(vec![
        widgets::segmented(&options, shown, skin, |value| msg(Core::SetEngine(value))),
        widgets::hint(hint, skin),
    ])
    .spacing(8.0)
    .width(Length::Fill);

    // `setting` rather than `field`: this row is on the 通用 tab, between its
    // neighbours 通用/外观/设备, and every one of those is a `setting` row — a
    // 30px icon tile, a 110px label column, then the control. `field` is the
    // same row without the tile, which is what the U 盘 page's form rows use,
    // and on a settings page it read as a row that had lost its icon: the label
    // sat against the card's own padding while the rows above and below it
    // started 48px in.
    //
    // `Bolt` because the row chooses what does the work — the three engines are
    // programs, and 自动 is the choice to let the program pick one. The glyph has
    // to be one the tile can carry at 17px, which is what rules out anything
    // with a terminal window's worth of detail in it.
    widgets::setting(Glyph::Bolt, "制作方案", control.into(), skin)
}

fn boot_row<'a>(chosen: BootType, skin: Skin) -> Element<'a, App> {
    let options: Vec<(&'static str, BootType)> = BootType::ALL
        .iter()
        .map(|value| (value.label(), *value))
        .collect();

    widgets::field(
        "引导方式",
        widgets::segmented(&options, chosen, skin, |value| {
            msg(Core::SetBootType(value))
        }),
        skin,
    )
}

fn fs_row<'a>(
    mode: PartitionMode,
    chosen: FsType,
    skin: Skin,
) -> Element<'a, App> {
    // A single-partition drive must be FAT32: that is what UEFI firmware reads.
    // The choice is not removed, it is simply not offered.
    let options: Vec<(&'static str, FsType)> = if mode == PartitionMode::Single {
        vec![(FsType::Fat32.label(), FsType::Fat32)]
    } else {
        FsType::ALL
            .iter()
            .map(|value| (value.label(), *value))
            .collect()
    };

    let control: Element<'a, App> = if mode == PartitionMode::Single {
        Column::with_children(vec![
            widgets::segmented(&options, chosen, skin, |value| {
                msg(Core::SetFileSystem(value))
            }),
            widgets::hint("单分区固定使用 FAT32（UEFI 引导要求）", skin),
        ])
        .spacing(8.0)
        .into()
    } else {
        widgets::segmented(&options, chosen, skin, |value| {
            msg(Core::SetFileSystem(value))
        })
    };

    widgets::field("文件系统", control, skin)
}

// --- iso --------------------------------------------------------------------

fn iso<'a>(session: &'a Session, skin: Skin, back: Option<App>) -> Element<'a, App> {
    let prefs = &session.prefs;

    let header = widgets::page_header(
        Glyph::Disc,
        Section::Iso.label(),
        Some(Section::Iso.subtitle()),
        back,
        skin,
    );

    let output = widgets::form_card(
        vec![
            widgets::field(
                "输出位置",
                row![
                    widgets::input(
                        "D:\\输出\\PanDaPE.iso",
                        &prefs.iso_output,
                        |value| msg(Core::SetIsoOutput(value)),
                        Length::Fill,
                        skin,
                    ),
                    widgets::action_inline(
                        "浏览",
                        None,
                        Kind::Regular,
                        Length::Shrink,
                        skin,
                        // The picker is a native dialog owned by the front end,
                        // so it is not wrapped in a core message.
                        Some(App::BrowseIso),
                    ),
                ]
                .spacing(10.0)
                .align_y(Alignment::Center)
                .width(Length::Fill)
                .into(),
                skin,
            ),
        ],
        skin,
    );

    let algorithms: Vec<(&'static str, ChecksumAlgorithm)> = ChecksumAlgorithm::ALL
        .iter()
        .map(|value| (value.label(), *value))
        .collect();

    let params = widgets::form_card(
        vec![
            widgets::field(
                "ISO 卷标",
                widgets::with_hint(
                    widgets::input(
                        "PanDaPE-ISO",
                        &prefs.iso_label,
                        |value| msg(Core::SetIsoLabel(value)),
                        // The design's `input.short`: a volume label is twelve
                        // characters, so a full-width field would be a runway
                        // with nowhere for the hint to go.
                        Length::Fixed(160.0),
                        skin,
                    ),
                    "写入 ISO 卷标，也是启动菜单里显示的名称",
                    skin,
                ),
                skin,
            ),
            widgets::field(
                "2023 证书",
                widgets::with_hint(
                    widgets::switch(
                        prefs.iso_cert_2023,
                        skin,
                        msg(Core::SetIsoCert2023(!prefs.iso_cert_2023)),
                    ),
                    "默认关闭：只写入 2011 证书。开启后额外写入 2023 证书，兼容较新的主板",
                    skin,
                ),
                skin,
            ),
            widgets::field(
                "生成校验文件",
                widgets::with_hint(
                    widgets::switch(
                        prefs.iso_write_checksum,
                        skin,
                        msg(Core::SetIsoWriteChecksum(!prefs.iso_write_checksum)),
                    ),
                    "在 ISO 同目录生成同名 .sha256 文件",
                    skin,
                ),
                skin,
            ),
            widgets::field(
                "校验算法",
                widgets::segmented(&algorithms, prefs.iso_checksum, skin, |value| {
                    msg(Core::SetChecksum(value))
                }),
                skin,
            ),
        ],
        skin,
    );

    let bar = action_bar(
        vec![
            widgets::action(
                "模拟启动",
                Some(Glyph::Play),
                Kind::Regular,
                Length::Fixed(150.0),
                skin,
                Some(msg(Core::Begin(JobKind::Simulate))),
            ),
            widgets::action(
                "打开文件位置",
                Some(Glyph::Folder),
                Kind::Regular,
                Length::Fixed(170.0),
                skin,
                Some(msg(Core::OpenOutputFolder)),
            ),
            widgets::action(
                "生成 ISO",
                None,
                Kind::Primary,
                Length::Fixed(150.0),
                skin,
                Some(msg(Core::Begin(JobKind::BuildIso))),
            ),
        ],
        skin,
    );

    shell(
        header,
        vec![
            widgets::section("输出", skin),
            output,
            widgets::section("制作参数", skin),
            params,
        ],
        bar,
    )
}

// --- local mode -------------------------------------------------------------

fn local<'a>(session: &'a Session, skin: Skin, back: Option<App>) -> Element<'a, App> {
    let prefs = &session.prefs;

    let header = widgets::page_header(
        Glyph::Drive,
        Section::Local.label(),
        Some(Section::Local.subtitle()),
        back,
        skin,
    );

    // There is no "installed" flag to read: an installation is present exactly
    // when its state file is. Asking the disk keeps the page honest after the
    // user deletes the folder by hand.
    let installed = panda_core::local::state_file(
        &panda_core::local::default_install_directory(),
    )
    .is_file();

    // The same non-breaking-space separator the metadata lines use, so the dot
    // can never be left stranded if the name is long.
    let mut detail: Vec<String> = vec!["启动方式: UEFI (系统引导)".to_string()];

    if installed {
        detail.push(format!("安装位置: {}", session.local_install_display()));
    }

    if let Some(signature) = &session.signature {
        detail.push(signature.clone());
    }

    let mut trailing: Vec<Element<'a, App>> = vec![widgets::chip(
        if installed { "运行正常" } else { "未安装" },
        if installed {
            style::Chip::Ready
        } else {
            style::Chip::Accent
        },
        skin,
    )];

    trailing.push(widgets::action_inline(
        "查询签名状态",
        None,
        Kind::Regular,
        Length::Shrink,
        skin,
        Some(msg(Core::QuerySignature)),
    ));

    let status = widgets::list_row(
        Glyph::Drive,
        if installed {
            format!("已安装{}{}", widgets::META_SEPARATOR, prefs.local_menu_name)
        } else {
            "未安装".to_string()
        },
        detail.join(widgets::META_SEPARATOR),
        trailing,
        skin,
        None,
    );

    let config = widgets::form_card(
        vec![
            widgets::field(
                "菜单名称",
                widgets::with_hint(
                    widgets::input(
                        "PanDa PE",
                        &prefs.local_menu_name,
                        |value| msg(Core::SetLocalMenuName(value)),
                        Length::Fixed(320.0),
                        skin,
                    ),
                    "写入启动菜单后显示的名称",
                    skin,
                ),
                skin,
            ),
            widgets::field(
                "等待时间",
                widgets::with_hint(
                    row![
                        slider(
                            0.0..=30.0,
                            prefs.local_wait_seconds as f32,
                            |value| msg(Core::SetLocalWait(value.round() as u32)),
                        )
                        .step(1.0)
                        .width(Length::Fixed(260.0)),
                        text(format!("{} 秒", prefs.local_wait_seconds))
                            .size(13)
                            .font(skin.ui_font())
                            .color(skin.t60())
                    ]
                    .spacing(12.0)
                    .align_y(Alignment::Center)
                    .into(),
                    "启动菜单停留时长，到 0 自动进入默认项",
                    skin,
                ),
                skin,
            ),
        ],
        skin,
    );

    // The four operations the design lists, in its order: least to most
    // consequential, so the primary one lands in the corner the eye already
    // goes to. Only 卸载 takes the danger colour — a restart is disruptive but
    // destroys nothing.
    //
    // Three of them act on an installation that has to exist first, so they are
    // handed no message until it does. An iced button without `on_press` draws
    // itself disabled, which is the honest picture on a machine that has
    // nothing registered yet.
    let bar = action_bar(
        vec![
            widgets::action(
                "重启进入 PE",
                Some(Glyph::Retry),
                Kind::Regular,
                Length::Fixed(160.0),
                skin,
                installed.then(|| msg(Core::Begin(JobKind::LocalReboot))),
            ),
            widgets::action(
                "卸载",
                Some(Glyph::Trash),
                Kind::DangerSoft,
                Length::Fixed(130.0),
                skin,
                installed.then(|| msg(Core::Begin(JobKind::LocalUninstall))),
            ),
            widgets::action(
                "升级",
                Some(Glyph::ArrowUp),
                Kind::Regular,
                Length::Fixed(130.0),
                skin,
                installed.then(|| msg(Core::Begin(JobKind::LocalUpgrade))),
            ),
            widgets::action(
                "安装",
                None,
                Kind::Primary,
                Length::Fixed(130.0),
                skin,
                Some(msg(Core::Begin(JobKind::LocalInstall))),
            ),
        ],
        skin,
    );

    shell(
        header,
        vec![
            widgets::section("PE 安装配置", skin),
            config,
            widgets::section("当前状态", skin),
            status,
        ],
        bar,
    )
}

// --- settings ---------------------------------------------------------------

/// The settings page: four tabs over four cards.
///
/// One card per tab rather than one long column, because the eight settings on
/// this page are about four unrelated things — how the window looks, how it
/// behaves, which drives it offers, and what it writes to disk. Scrolled
/// together they made the product look longer-winded than it is.
///
/// The strip is pinned with the page header instead of scrolling with the card:
/// it is how the other three groups are reached, so it has to stay reachable.
fn settings_page<'a>(
    session: &'a Session,
    skin: Skin,
    group: SettingsGroup,
    back: Option<App>,
    typing: Option<Typing<'a>>,
) -> Element<'a, App> {
    let header = widgets::page_header(Glyph::Gear, Section::Settings.label(), None, back, skin);

    let options: Vec<(&'static str, SettingsGroup)> = SettingsGroup::ALL
        .iter()
        .map(|value| (value.label(), *value))
        .collect();

    let strip = widgets::tabs(&options, group, skin, App::SettingsGroup);

    let head = Column::with_children(vec![header, strip])
        .spacing(14.0)
        .width(Length::Fill);

    shell(
        head.into(),
        vec![settings_group(session, group, skin, typing)],
        no_bar(),
    )
}

/// The card behind one tab.
fn settings_group<'a>(
    session: &'a Session,
    group: SettingsGroup,
    skin: Skin,
    typing: Option<Typing<'a>>,
) -> Element<'a, App> {
    let prefs = &session.prefs;

    let rows: Vec<Element<'a, App>> = match group {
        // The tab that answers "what will this program actually do here",
        // before any of the pages that answer "how does it look". 制作方案 is
        // the row it exists for: which program partitions the drive is not a
        // property of the U 盘 page, it is a property of the machine, and it
        // was the only row on that page a user could not have looked for there.
        //
        // One row is a thin tab on purpose — it is the first tab in the strip,
        // so it is also the page that opens by default, and a thin page that
        // says the program's one machine-wide choice is better than burying it
        // under a page about making a stick.
        SettingsGroup::General => vec![engine_row(prefs, skin)],

        SettingsGroup::Appearance => vec![
            widgets::setting(
                Glyph::Contrast,
                "明暗模式",
                // Built from `ThemeMode::ALL` so the control and the stored
                // values cannot drift: a mode the page cannot show would be a
                // setting the user could never get back to.
                widgets::segmented(
                    &ThemeMode::ALL.map(|mode| (mode.label(), mode)),
                    prefs.theme,
                    skin,
                    |value| msg(Core::SetTheme(value)),
                ),
                skin,
            ),
            widgets::setting(
                Glyph::Palette,
                "主题色相",
                setting_control(
                    // `Column::with_children` takes `Item = Element` *exactly* —
                    // there is no `Into` on the item, unlike `row!`/`column!`,
                    // which convert each child themselves. So a `row!` needs its
                    // own `.into()` here. The target is pinned by the `Vec`'s
                    // equality bound, so `.into()` cannot be ambiguous.
                    Column::with_children(vec![
                        // The chips are the design's control: five named hues,
                        // one of which is the colour the product ships in. The
                        // slider under them is the way to everything between
                        // them, so the picker is not limited to five colours.
                        //
                        // The chips used to carry a caption on this line saying
                        // which hue was current, which was the slider's own
                        // read-out said a second time — and 300° is the one value
                        // it said anything else about. It is gone; the number
                        // belongs next to the control that changes it.
                        widgets::swatches(&PRESET_HUES, prefs.hue, skin, |value| msg(
                            Core::SetHue(value)
                        )),
                        row![
                            // `HUE_MAX` is 359 rather than 360: see its doc in
                            // `tokens`. A slider that could reach 360 would hand
                            // the session a value the store's `rem_euclid(360.0)`
                            // turns back into 0, and the thumb would jump from
                            // one end of the track to the other on the last step.
                            slider(HUE_MIN..=HUE_MAX, prefs.hue, |value| msg(Core::SetHue(value)))
                                .step(1.0)
                                .width(Length::Fixed(250.0)),
                            number_readout(
                                NumberEdit::Hue,
                                format!("{:.0}", prefs.hue),
                                "°",
                                HUE_NUMBER_SLOT,
                                typing,
                                skin,
                            )
                        ]
                        .spacing(12.0)
                        .align_y(Alignment::Center)
                        .width(Length::Shrink)
                        .into(),
                    ])
                    .spacing(10.0)
                    .width(Length::Shrink)
                    .into(),
                    None,
                    skin,
                ),
                skin,
            ),
            widgets::setting(
                Glyph::Radius,
                "圆角",
                setting_control(
                    row![
                        // The design's corner control runs 0–24px against the
                        // 16px base radius, so the scale tops out at 1.5.
                        slider(0.0..=MAX_CORNER_SCALE, prefs.corner_scale, |value| msg(
                            Core::SetCornerScale(value)
                        ))
                        .step(0.05)
                        .width(Length::Fixed(250.0)),
                        setting_number(
                            format!("{:.0} px", RADIUS_LARGE * prefs.corner_scale),
                            skin,
                        )
                    ]
                    .spacing(12.0)
                    .align_y(Alignment::Center)
                    .into(),
                    None,
                    skin,
                ),
                skin,
            ),
            // 外观 and 界面 are one tab now. Between them they held six rows
            // about a single subject — what the window looks like and how it is
            // laid out — and the two halves were never looked for separately:
            // somebody who wants a different accent has an opinion about the
            // sidebar too. The 折叠后文本 row that used to live here is gone for
            // good rather than moved: the folded rail keeps its labels
            // unconditionally now, which is what that row was choosing between.
            widgets::setting(
                Glyph::Panel,
                "侧栏样式",
                setting_control(
                    widgets::segmented(
                        &[("卡片", SidebarStyle::Card), ("通栏", SidebarStyle::Plain)],
                        prefs.sidebar,
                        skin,
                        |value| msg(Core::SetSidebarStyle(value)),
                    ),
                    Some("卡片式与内容区分开，通栏式更省空间"),
                    skin,
                ),
                skin,
            ),
            widgets::setting(
                Glyph::FoldForward,
                "启动时折叠侧栏",
                setting_control(
                    widgets::switch(
                        prefs.sidebar_folded,
                        skin,
                        msg(Core::ToggleSidebarFold),
                    ),
                    None,
                    skin,
                ),
                skin,
            ),
            widgets::setting(
                Glyph::Bolt,
                "动画效果",
                setting_control(
                    widgets::switch(
                        prefs.animate,
                        skin,
                        msg(Core::SetAnimate(!prefs.animate)),
                    ),
                    Some("低配机 / 远程桌面建议关闭"),
                    skin,
                ),
                skin,
            ),
        ],

        SettingsGroup::Device => vec![
            widgets::setting(
                Glyph::Usb,
                "显示所有设备",
                setting_control(
                    widgets::switch(
                        prefs.show_all_devices,
                        skin,
                        msg(Core::SetShowAllDevices(!prefs.show_all_devices)),
                    ),
                    Some("关闭时只列出容量不超过 256 GB 的可移动设备。"),
                    skin,
                ),
                skin,
            ),
            // The one setting on this page that changes what a job *writes*
            // rather than what the window looks like, and it is here rather than
            // on the U 盘 page for the same reason 制作方案 is on 通用: it is a
            // property of the drive being made, not of one visit to one form.
            //
            // A slider rather than a segmented control, because the useful
            // answer is not one of three: the sizes people want are "as small as
            // the product allows" and "large enough that I never think about it
            // again", and everything between those two is a perfectly good place
            // to stop. The floor is what the range starts at rather than a
            // validation message — a control that cannot be dragged below 2048
            // is a better answer than one that can and then refuses.
            //
            // This row used to carry a sentence under the control — "最小 2048
            // MB；引导管理器、字体与内核副本都放在这个分区，做小了以后没法扩容"
            // — and it is gone by request. What it said is still true and still
            // enforced three times over (the slider's own range, the field's
            // clamp, the config reader), and the reason for the floor lives on
            // `EFI_SIZE_MIN_MIB`'s doc in the core rather than in a string an
            // interface change can delete. The read-out beside the slider is
            // what took its place: the number is now the thing the user can
            // change, which is more use than a sentence about it.
            widgets::setting(
                Glyph::Drive,
                "EFI 分区大小",
                row![
                    slider(
                        EFI_SIZE_MIN_MIB as f32..=EFI_SIZE_MAX_MIB as f32,
                        prefs.efi_size_mib as f32,
                        |value| msg(Core::SetEfiSize(value.round() as u32)),
                    )
                    .step(EFI_SIZE_STEP_MIB as f32)
                    .width(Length::Fixed(250.0)),
                    number_readout(
                        NumberEdit::EfiSize,
                        prefs.efi_size_mib.to_string(),
                        "MB",
                        EFI_NUMBER_SLOT,
                        typing,
                        skin,
                    )
                ]
                .spacing(12.0)
                .align_y(Alignment::Center)
                .into(),
                skin,
            ),
        ],

        SettingsGroup::Notification => {
            // The two system switches are drawn against the window rather than
            // against a bell: `External` is the notice Windows raises outside
            // this window and `Panel` is the bar on its taskbar button, which
            // leaves `Bell` — the plainest notification there is — for the one
            // notice this window draws itself. See `notice_glyph`.
            let mut rows: Vec<Element<'a, App>> = vec![
                widgets::setting(
                    Glyph::External,
                    "系统通知",
                    setting_control(
                        widgets::switch(
                            prefs.native_notices,
                            skin,
                            msg(Core::SetNativeNotices(!prefs.native_notices)),
                        ),
                        Some("任务完成或失败时由 Windows 在右下角弹出通知"),
                        skin,
                    ),
                    skin,
                ),
                widgets::setting(
                    Glyph::Panel,
                    "任务栏进度",
                    setting_control(
                        widgets::switch(
                            prefs.taskbar_progress,
                            skin,
                            msg(Core::SetTaskbarProgress(!prefs.taskbar_progress)),
                        ),
                        Some("制作过程中在任务栏按钮上显示进度"),
                        skin,
                    ),
                    skin,
                ),
                // The master switch for everything the window itself draws. It
                // is deliberately *first* of the two halves: the five category
                // switches below it are the narrower answer to the same
                // question, and the one-off reports — a copy, an export, a
                // simulator that would not start — have no switch of their own
                // and are silenced by this one alone.
                widgets::setting(
                    Glyph::Bell,
                    "灵动通知",
                    setting_control(
                        widgets::switch(
                            prefs.island_notices,
                            skin,
                            msg(Core::SetIslandNotices(!prefs.island_notices)),
                        ),
                        Some("窗口内的浮动提示；关掉后下面五个分类开关一并失效"),
                        skin,
                    ),
                    skin,
                ),
                widgets::setting(
                    Glyph::Clock,
                    "自动收起",
                    setting_control(
                        // Built from `NoticeTimeout::ALL` so the control and the
                        // stored values cannot drift, the same way the appearance
                        // tab's theme picker is built from `ThemeMode::ALL`.
                        widgets::segmented(
                            &NoticeTimeout::ALL.map(|step| (step.label(), step)),
                            prefs.notice_timeout,
                            skin,
                            |value| msg(Core::SetNoticeTimeout(value)),
                        ),
                        Some("收起后的提示停在侧栏顶部，点一下可以再展开"),
                        skin,
                    ),
                    skin,
                ),
            ];

            // One switch per category, in the order `ToastKind::SWITCHED`
            // gives. That is the same list the core walks when it decides
            // whether a notice may be raised, which is what keeps a category
            // from gaining a switch here without gaining one there.
            //
            // The switch shows `notice_switch` and not `notice_enabled`: the
            // latter folds the master switch in, so with 灵动通知 turned off
            // every category would read as off and pressing one would appear to
            // do nothing.
            for kind in ToastKind::SWITCHED {
                let on = prefs.notice_switch(kind);

                rows.push(widgets::setting(
                    notice_glyph(kind),
                    kind.switch_label(),
                    setting_control(
                        widgets::switch(
                            on,
                            skin,
                            msg(Core::SetNoticeCategory(kind, !on)),
                        ),
                        Some(kind.switch_hint()),
                        skin,
                    ),
                    skin,
                ));
            }

            rows
        }

        SettingsGroup::Logging => vec![
            widgets::setting(
                Glyph::Doc,
                "日志级别",
                setting_control(
                    widgets::segmented(&levels(), prefs.log_level, skin, |value| {
                        msg(Core::SetLogLevel(value))
                    }),
                    Some("默认「详细」，出问题时便于定位；日志不会包含设备内容"),
                    skin,
                ),
                skin,
            ),
            log_block(prefs, skin),
        ],
    };

    // The log tab is the one group whose second half is a panel rather than a
    // field, and the mock-up runs no hairline above it — the panel's own
    // tinted surface is the separation. Its one field is padded by hand because
    // the padding normally comes from `form_card`, which this branch bypasses.
    if group == SettingsGroup::Logging {
        let mut items: Vec<Element<'a, App>> = Vec::new();
        for (index, row) in rows.into_iter().enumerate() {
            items.push(if index == 0 { widgets::form_row(row) } else { row });
        }

        return widgets::card(
            Column::with_children(items).spacing(2.0).into(),
            skin,
            widgets::CARD_PAD,
        );
    }

    widgets::form_card(rows, skin)
}

/// The log tab's export panel.
///
/// A panel rather than three more fields because it is one subject — what
/// exporting produces, how big the log is allowed to get, and the two things
/// that can be done with it. As fields it would have been the longest tab on
/// the page while saying the least.
///
/// The figures are the settings themselves rather than a file count: this
/// build writes a report on demand instead of appending to a log directory, so
/// a "4 files, 564 KB" line here would be a number nothing produces.
fn log_block<'a>(prefs: &Preferences, skin: Skin) -> Element<'a, App> {
    let heading = |size: u16| {
        text("导出日志")
            .size(size)
            .font(skin.ui_font())
            .color(skin.t90())
    };

    let head = Column::with_children(vec![
        heading(14).into(),
        text("导出运行日志，方便提交反馈时附带")
            .size(12)
            .font(skin.ui_font())
            .color(skin.t50())
            .into(),
    ])
    .spacing(3.0);

    let facts = widgets::meta_line(
        &[
            format!("日志级别 {}", prefs.log_level.label()),
            format!("单文件上限 {}", prefs.log_limit.label()),
        ],
        skin,
    );

    // `.log-limit` — the cap and the control that sets it, ruled off from the
    // status lines above.
    let limit = Column::with_children(vec![
        heading(13).into(),
        text("超出上限时自动从最早的日志开始清理，上限最高 50 MB")
            .size(12)
            .font(skin.ui_font())
            .color(skin.t50())
            .width(Length::Fill)
            .into(),
    ])
    .spacing(2.0)
    .width(Length::Fill);

    let limit_row = row![
        limit,
        widgets::segmented(&limits(), prefs.log_limit, skin, |value| msg(
            Core::SetLogLimit(value)
        ))
    ]
    .spacing(16.0)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    // `.log-acts` — both are `.btn-sm`: they sit inside a panel rather than on
    // the action bar, and a full-height button would out-weigh the control
    // above it.
    let acts = row![
        widgets::action_inline(
            "导出日志",
            Some(Glyph::Export),
            Kind::Regular,
            Length::Shrink,
            skin,
            Some(msg(Core::ExportLog)),
        ),
        widgets::action_inline(
            "打开配置目录",
            None,
            Kind::Regular,
            Length::Shrink,
            skin,
            Some(msg(Core::OpenStoreFolder)),
        ),
    ]
    .spacing(10.0)
    .align_y(Alignment::Center)
    .width(Length::Shrink);

    let body = Column::with_children(vec![
        head.into(),
        facts,
        widgets::divider(skin),
        limit_row.into(),
        acts.into(),
    ])
    .spacing(14.0)
    .width(Length::Fill);

    container(body)
        .width(Length::Fill)
        .padding(Padding::from([16.0, 18.0]))
        .style(style::log_block(skin))
        .into()
}

/// The log level options, in the order the core lists them.
fn levels() -> Vec<(&'static str, panda_core::model::LogLevel)> {
    panda_core::model::LogLevel::ALL
        .iter()
        .map(|value| (value.label(), *value))
        .collect()
}

/// The size cap options.
fn limits() -> Vec<(&'static str, panda_core::model::LogLimitMb)> {
    panda_core::model::LogLimitMb::ALL
        .iter()
        .map(|value| (value.label(), *value))
        .collect()
}

/// The body of a settings row: the control, then its hint beside it.
fn setting_control<'a>(
    control: Element<'a, App>,
    hint: Option<&'static str>,
    skin: Skin,
) -> Element<'a, App> {
    let value = setting_value(control);

    match hint {
        Some(hint) => widgets::with_hint(value, hint, skin),
        None => value,
    }
}

/// The control, passed through.
///
/// It used to carry a 6px top padding to meet the label's own — the design's
/// `.field-label{padding-top:6px}` — which lines a label up with the mock-up's
/// 32px control and overshoots every taller one: a 40px segment nudged six
/// pixels down ends up eleven pixels below the label's optical centre, because
/// the nudge moves the control's centre and not its first line. `widgets::setting`
/// centres the row instead, so nothing here has to know how tall the control is.
fn setting_value<'a>(control: Element<'a, App>) -> Element<'a, App> {
    control
}

/// The read-out beside a slider: the current value, in figures.
fn setting_number<'a>(text_value: String, skin: Skin) -> Element<'a, App> {
    text(text_value)
        .size(13)
        .font(skin.mono_font())
        .color(skin.t60())
        .into()
}

/// The width of a read-out slot, in logical pixels.
///
/// Two rows, two widths, and both are computed from the widest value the row
/// can hold at the read-out's mono size plus its own 8px of side padding:
/// 「8192 MB」 for the size, 「359°」 for the hue.
///
/// The width is *fixed* rather than shrinking to the text, and that is the
/// whole reason these are named: the read-out and the field that replaces it
/// when it is clicked are then the same width by construction, so the slider
/// beside them cannot shift by four pixels at the moment the field opens.
const EFI_NUMBER_SLOT: f32 = 72.0;
const HUE_NUMBER_SLOT: f32 = 56.0;

/// The read-out's own side padding, from the field's, so the two line up.
const NUMBER_PAD: f32 = 8.0;

/// A read-out beside a slider that can be clicked open and typed into.
///
/// The row shows the value as *text*, not as a field: a `text_input` parked on
/// every numeric row would put a box on rows that have none anywhere else, and
/// a read-out is a number rather than a control. Clicking it swaps it for a
/// field until the number is confirmed — see [`App::EditNumber`] and friends —
/// and the swap is width-neutral (see [`EFI_NUMBER_SLOT`]).
///
/// The unit is part of the read-out's text and not of the field's. The field
/// holds digits, because digits are what the session is handed; a box showing
/// "2048 MB" would have to strip the suffix back off on every keystroke, and
/// would then have to decide what "2048 M" means. The unit is back the moment
/// the field closes, one element to the right of where it was.
fn number_readout<'a>(
    which: NumberEdit,
    value: String,
    suffix: &str,
    slot: f32,
    typing: Option<Typing<'a>>,
    skin: Skin,
) -> Element<'a, App> {
    match typing.filter(|typing| typing.which == which) {
        Some(typing) => text_input("", typing.text)
            .id(which.id())
            .on_input(App::TypedNumber)
            .on_submit(App::CommitNumber)
            .size(13)
            .font(skin.mono_font())
            .padding(Padding::from([4.0, NUMBER_PAD]))
            .style(style::input(skin))
            .width(Length::Fixed(slot))
            .into(),

        // `Kind::Regular` is what makes the number read as a value you can
        // change rather than as a caption: it puts the read-out on the same
        // `btn-regular-bg` wash the sidebar's own buttons use, which is quiet
        // enough to stay a *read-out* — a chip, of the family `widgets::pill`
        // belongs to — and is the only one of the plain treatments whose hover
        // is actually visible on a card this light. `Kind::Plain` was the other
        // candidate and rests a shade quieter, but its hover is a 5% wash that
        // disappears on white, which would leave the number's only sign of being
        // clickable in the pointer cursor.
        //
        // The colour is stated rather than inherited: a button hands its
        // children its own `text_color`, and that one is `content()` — the
        // *tinted* ink the icon tiles use. A number in the accent's tint would
        // be the only coloured figure on a page of grey ones, and it would no
        // longer match the read-out on the 圆角 row two rows down, which is not
        // a control and says `t60`.
        None => button(
            text(format!("{value} {suffix}"))
                .size(13)
                .font(skin.mono_font())
                .color(skin.t60()),
        )
        .width(Length::Fixed(slot))
        .padding(Padding::from([4.0, NUMBER_PAD]))
        .style(style::button(Kind::Regular, skin.radius(6.0), skin))
        .on_press(App::EditNumber(which))
        .into(),
    }
}


// --- about ------------------------------------------------------------------

/// Which half of the About page is open.
///
/// A view of the page and nothing else, exactly like [`SettingsGroup`] one page
/// over: what this program *is* and what it asks of the user are two different
/// things to come here for, and putting the second one behind a tab is what
/// keeps the first from ending in a request for money.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AboutTab {
    #[default]
    About,
    Sponsor,
}

impl AboutTab {
    /// Every tab, in strip order.
    pub const ALL: [AboutTab; 2] = [AboutTab::About, AboutTab::Sponsor];

    /// Tab title.
    pub const fn label(self) -> &'static str {
        match self {
            AboutTab::About => "关于",
            AboutTab::Sponsor => "赞助",
        }
    }
}

fn about<'a>(
    _session: &'a Session,
    skin: Skin,
    tab: AboutTab,
    back: Option<App>,
) -> Element<'a, App> {
    let header = widgets::page_header(Glyph::Info, Section::About.label(), None, back, skin);

    // The same pinned strip the settings page uses, at the same height, so the
    // two pages that have tabs have them in the same place: a tab strip that
    // moved between pages would read as two different controls.
    let options: Vec<(&'static str, AboutTab)> = AboutTab::ALL
        .iter()
        .map(|value| (value.label(), *value))
        .collect();

    let strip = widgets::tabs(&options, tab, skin, App::AboutTab);

    let head = Column::with_children(vec![header, strip])
        .spacing(14.0)
        .width(Length::Fill);

    let body = match tab {
        AboutTab::About => about_the_product(skin),
        AboutTab::Sponsor => sponsor(skin),
    };

    shell(head.into(), body, no_bar())
}

/// What this is, where to find it, and what its licence is.
fn about_the_product<'a>(skin: Skin) -> Vec<Element<'a, App>> {
    // The one place besides the title bar where the mark stands on its own
    // accent tile. That is also the only background the two-tone panda is drawn
    // for: its face is the accent's foreground and its cut-outs are the accent.
    let mark = container(icons::brand(
        metrics::ABOUT_GLYPH,
        skin.on_primary(),
        skin.primary(),
    ))
    .width(Length::Fixed(metrics::ABOUT_TILE))
    .height(Length::Fixed(metrics::ABOUT_TILE))
    .center_x(Length::Fixed(metrics::ABOUT_TILE))
    .center_y(Length::Fixed(metrics::ABOUT_TILE))
    .style(style::brand_tile(skin));

    let identity = widgets::card(
        row![
            mark,
            Column::with_children(vec![
                text(brand::PRODUCT_NAME)
                    .size(20)
                    .font(skin.ui_font())
                    .color(skin.t90())
                    .into(),
                widgets::meta_line(
                    &[brand::PRODUCT_TAGLINE.to_string(), brand::version_tag()],
                    skin,
                ),
            ])
            .spacing(2.0)
            .width(Length::Fill),
        ]
        .spacing(18.0)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into(),
        skin,
        widgets::CARD_PAD,
    );

    // 社区交流: the three places this product is, each with the mark of the site
    // it goes to.
    //
    // The three used to be rows of «地址 + 打开», which is a shape that says
    // "this is a link" three times and never says which link. A logo says which
    // one at a glance, and the tooltip gives the name back for anyone who does
    // not recognise it — which is why the buttons carry no label of their own:
    // the name is already on the left of the row.
    let community = widgets::form_card(
        vec![
            community_row(
                Glyph::Globe,
                "官网",
                "产品主页，版本公告与使用说明",
                "官网",
                Core::OpenOfficialSite,
                skin,
            ),
            community_row(
                Glyph::Github,
                "问题反馈",
                "遇到 bug 或有好点子，到 GitHub 提一个 issue",
                "Github",
                Core::OpenIssues,
                skin,
            ),
            community_row(
                Glyph::Bilibili,
                "哔哩哔哩",
                "制作教程与更新演示",
                "哔哩哔哩",
                Core::OpenBilibili,
                skin,
            ),
        ],
        skin,
    );

    // The licence keeps the plain row the three above it used to have, and the
    // name is the workspace's own — see `brand::LICENSE_NAME`, which is asserted
    // against the manifest. It had said GPL-3.0 while every file that could
    // answer the question said MIT.
    let licence = widgets::form_card(
        vec![licence_row(skin)],
        skin,
    );

    vec![
        identity,
        widgets::section("社区交流", skin),
        community,
        widgets::section("开源许可", skin),
        licence,
    ]
}

/// One row of 社区交流: where it goes, what for, and the mark that opens it.
fn community_row<'a>(
    glyph: Glyph,
    name: &str,
    detail: &str,
    tip: &str,
    message: Core,
    skin: Skin,
) -> Element<'a, App> {
    let words = Column::with_children(vec![
        text(name.to_owned())
            .size(14)
            .font(skin.ui_font())
            .color(skin.t90())
            .into(),
        text(detail.to_owned())
            .size(12)
            .font(skin.ui_font())
            .color(skin.t50())
            .into(),
    ])
    .spacing(3.0)
    .width(Length::Fill);

    row![
        words,
        // The button is wrapped rather than given a `Length`, and that is the
        // point: it is a fixed 34px circle at the end of a row whose other child
        // is the `Fill`, which is the order the row has to resolve in anyway —
        // iced measures the non-`Fill` children first and hands the sentence
        // whatever is left. Neither the words nor the button can be squeezed by
        // the other, and at 794px of column the two are nowhere near touching.
        widgets::tip(
            widgets::icon_button(glyph, skin, Some(msg(message))),
            tip,
            skin,
        )
    ]
    .spacing(10.0)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

/// 开源许可: what the licence is, and the file that says so.
fn licence_row<'a>(skin: Skin) -> Element<'a, App> {
    widgets::field(
        "许可协议",
        row![
            text(brand::LICENSE_NAME.to_owned())
                .size(13)
                .font(skin.ui_font())
                .color(skin.primary()),
            Space::new(Length::Fill, Length::Fixed(0.0)),
            widgets::action_inline(
                "查看",
                None,
                Kind::Regular,
                Length::Shrink,
                skin,
                Some(msg(Core::OpenLicense)),
            ),
        ]
        .spacing(10.0)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into(),
        skin,
    )
}

/// 赞助: the one thing on this page that asks the user for something.
fn sponsor<'a>(skin: Skin) -> Vec<Element<'a, App>> {
    // The button is drawn whether or not there is an address behind it, and it
    // is *pressable* only when there is one. A tab that offered nothing at all
    // while the address is unpublished would leave a blank page two clicks from
    // the home screen; a button that is visibly disabled, under a line saying
    // why, is the honest version of the same fact — and filling
    // `brand::DONATE_URL` in is the whole of what turns it on.
    let offered = !brand::DONATE_URL.is_empty();

    let mut words: Vec<Element<'a, App>> = vec![
        text("支持 PanDa PE")
            .size(17)
            .font(skin.ui_font())
            .color(skin.t90())
            .into(),
        text(
            "PanDa PE 是免费开源的：没有广告，没有会员，也没有需要付费才能用的功能。\
             如果它帮你省下过一次折腾 U 盘的时间，可以请开发者喝杯咖啡。",
        )
        .size(13)
        .font(skin.ui_font())
        .color(skin.t60())
        .width(Length::Fill)
        .into(),
    ];

    words.push(widgets::action(
        "给开发者捐赠",
        Some(Glyph::Heart),
        Kind::Primary,
        Length::Shrink,
        skin,
        offered.then(|| msg(Core::OpenDonate)),
    ));

    if !offered {
        words.push(widgets::hint("捐赠地址还未发布，这个按钮暂时不可用", skin));
    }

    vec![
        widgets::card(
            Column::with_children(words)
                .spacing(12.0)
                .align_x(Alignment::Start)
                .width(Length::Fill)
                .into(),
            skin,
            [20.0, 22.0],
        ),
        widgets::section("其它方式", skin),
        widgets::card(
            text("把项目分享给同样在做启动盘的人，或者在 GitHub 上点一个 star，也是一样的支持。")
                .size(13)
                .font(skin.ui_font())
                .color(skin.t60())
                .width(Length::Fill)
                .into(),
            skin,
            [16.0, 20.0],
        ),
    ]
}

// --- running / done / failed ------------------------------------------------

fn running<'a>(state: &'a panda_core::session::Running, skin: Skin) -> Element<'a, App> {
    let job = state.job;

    // No icon tile up here: this screen is somewhere the user is put, not
    // somewhere they navigated to, so the glyph that means "navigation target"
    // would be misleading. The headline does not name the job either — the card
    // below does, and two titles would only fight.
    let header = widgets::bare_header(
        panda_core::model::MAKING_HEADLINE,
        panda_core::model::MAKING_NOTE,
        skin,
    );

    // The tile and the big number are what make this screen readable at a
    // glance: the glyph says which job, the number says how far along.
    let tile = container(icons::icon(
        job_glyph(job),
        metrics::JOB_GLYPH,
        skin.on_primary(),
    ))
    .width(Length::Fixed(metrics::JOB_TILE))
    .height(Length::Fixed(metrics::JOB_TILE))
    .center_x(Length::Fixed(metrics::JOB_TILE))
    .center_y(Length::Fixed(metrics::JOB_TILE))
    .style(style::ring(skin.primary(), skin.radius(14.0)));

    // The device and the chosen parameters, folded onto one line under the job
    // title. They are what the run is about to overwrite, so they stay in sight
    // for the whole of it.
    let facts: Vec<String> = state
        .params
        .iter()
        .map(|(_, value)| value.clone())
        .collect();

    let percent = text(format!("{}%", (state.percent * 100.0).round() as i32))
        .size(metrics::JOB_PERCENT)
        .font(skin.ui_font())
        .color(skin.primary());

    let top = row![
        tile,
        Column::with_children(vec![
            text(job.progress_title())
                .size(metrics::JOB_TITLE)
                .font(skin.ui_font())
                .color(skin.t90())
                .into(),
            widgets::meta_line(&facts, skin),
        ])
        .spacing(3.0)
        .width(Length::Fill),
        percent,
    ]
    .spacing(16.0)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    // Only the estimate: the design dropped the byte counters, so there is
    // nothing here for a stalled job to contradict.
    let stat = container(
        Column::with_children(vec![
            text("剩余时间")
                .size(12)
                .font(skin.ui_font())
                .color(skin.t50())
                .into(),
            text(state.remaining.clone())
                .size(16)
                .font(skin.ui_font())
                .color(skin.t90())
                .into(),
        ])
        .spacing(2.0),
    )
    // A fixed width, from the same metric the design uses: the estimate shrinks
    // as the job runs, and the box must not shrink with it.
    .width(Length::Fixed(metrics::STAT_MIN_W))
    .padding(Padding::from([11.0, 16.0]))
    .style(style::stat(skin));

    let inside = Column::with_children(vec![
        top.into(),
        widgets::progress(state.percent, skin),
        stat.into(),
    ])
    .spacing(16.0);

    let bar = container(
        row![
            icons::icon(Glyph::Warn, 15.0, skin.caution()),
            text("制作过程中请不要拔出设备或关闭电源")
                .size(12)
                .font(skin.ui_font())
                .color(skin.caution()),
            Space::new(Length::Fill, Length::Fill),
            widgets::action(
                "完成",
                None,
                Kind::Primary,
                Length::Fixed(150.0),
                skin,
                None,
            ),
        ]
        .spacing(8.0)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(Padding::from([10.0, 12.0]))
    .style(style::actbar(skin));

    shell(
        header,
        vec![widgets::card(inside.into(), skin, 24.0)],
        bar.into(),
    )
}

fn done<'a>(state: &'a panda_core::session::Finished, skin: Skin) -> Element<'a, App> {
    // The disc, then the same colour at 16% in a wrapper eight points larger on
    // every side, which is the halo the design asks for.
    let halo = container(
        container(icons::icon(Glyph::Check, 40.0, Color::WHITE))
            .width(Length::Fixed(metrics::DONE_RING))
            .height(Length::Fixed(metrics::DONE_RING))
            .center_x(Length::Fixed(metrics::DONE_RING))
            .center_y(Length::Fixed(metrics::DONE_RING))
            .style(style::ring(skin.success(), metrics::DONE_RING / 2.0)),
    )
    .width(Length::Fixed(metrics::DONE_RING + 16.0))
    .height(Length::Fixed(metrics::DONE_RING + 16.0))
    .center_x(Length::Fixed(metrics::DONE_RING + 16.0))
    .center_y(Length::Fixed(metrics::DONE_RING + 16.0))
    .style(style::halo(skin.success(), (metrics::DONE_RING + 16.0) / 2.0));

    let mut inside: Vec<Element<'a, App>> = vec![
        halo.into(),
        text(state.title.clone())
            .size(24)
            .font(skin.ui_font())
            .color(skin.title())
            .into(),
        text(state.description.clone())
            .size(14)
            .font(skin.ui_font())
            .color(skin.t60())
            .into(),
    ];

    if !state.badges.is_empty() {
        inside.push(
            row(state
                .badges
                .iter()
                .map(|badge| widgets::pill(badge.clone(), true, skin))
                .collect::<Vec<_>>())
            .spacing(8.0)
            .into(),
        );
    }

    inside.push(Space::new(Length::Fill, Length::Fixed(4.0)).into());

    inside.push(
        widgets::action(
            "返回主页",
            None,
            Kind::Primary,
            Length::Fill,
            skin,
            Some(msg(Core::BackToPage)),
        ),
    );

    let body = Column::with_children(inside)
        .spacing(12.0)
        .align_x(Alignment::Center)
        .width(Length::Fill);

    container(
        container(body)
            .width(Length::Fixed(560.0))
            .padding(Padding::from([36.0, 32.0]))
            .style(style::card(skin)),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .into()
}

fn failed<'a>(state: &'a panda_core::session::Broken, skin: Skin) -> Element<'a, App> {
    let failure = &state.failure;
    let job = state.job;

    let ring = container(icons::icon(Glyph::Warn, 34.0, skin.caution()))
        .width(Length::Fixed(metrics::FAIL_RING))
        .height(Length::Fixed(metrics::FAIL_RING))
        .center_x(Length::Fixed(metrics::FAIL_RING))
        .center_y(Length::Fixed(metrics::FAIL_RING))
        .style(style::halo(skin.caution(), metrics::FAIL_RING / 2.0));

    let mut chips: Vec<Element<'a, App>> = vec![widgets::code_pill(failure.code(), true, skin)];

    if let Some(badge) = failure.win32_badge() {
        chips.push(widgets::code_pill(format!("系统错误 {badge}"), false, skin));
    }

    // --- the detail card ---------------------------------------------------
    let mut detail: Vec<Element<'a, App>> = vec![
        widgets::meta_line(
            &[
                format!("失败阶段 {}", failure.def.stage.label()),
                failure
                    .context
                    .target
                    .clone()
                    .unwrap_or_else(|| "目标对象未知".to_string()),
                failure
                    .context
                    .at
                    .clone()
                    .unwrap_or_else(|| "发生时间未知".to_string()),
            ],
            skin,
        ),
        widgets::divider(skin),
        label_line("错误原因", skin),
    ];

    for reason in failure.def.why {
        detail.push(bullet(reason, skin));
    }

    detail.push(label_line("处理建议", skin));

    for fix in failure.def.fix {
        detail.push(bullet(fix, skin));
    }

    if let Some(note) = &failure.context.detail {
        detail.push(widgets::divider(skin));
        detail.push(
            text(note.clone())
                .size(12)
                .font(skin.mono_or_ui(note))
                .color(skin.t60())
                .into(),
        );
    }

    let detail_card = container(
        Column::with_children(detail)
            .spacing(10.0)
            .width(Length::Fill),
    )
    .width(Length::Fixed(560.0))
    .padding(16.0)
    .style(style::detail(skin));

    let buttons = row![
        widgets::action(
            "复制错误码",
            Some(Glyph::Copy),
            Kind::Regular,
            Length::Fill,
            skin,
            Some(msg(Core::CopyErrorCode)),
        ),
        widgets::action(
            "导出日志",
            Some(Glyph::Export),
            Kind::Regular,
            Length::Fill,
            skin,
            Some(msg(Core::ExportLog)),
        ),
        widgets::action(
            "返回上一页",
            Some(Glyph::Back),
            Kind::Regular,
            Length::Fill,
            skin,
            Some(msg(Core::BackToPage)),
        ),
        widgets::action(
            "重试制作",
            None,
            Kind::Primary,
            Length::Fill,
            skin,
            Some(msg(Core::Retry)),
        ),
    ]
    .spacing(10.0)
    .width(Length::Fill);

    let body = Column::with_children(vec![
        ring.into(),
        text(job.failure_title())
            .size(22)
            .font(skin.ui_font())
            .color(skin.title())
            .into(),
        text(failure.def.title)
            .size(14)
            .font(skin.ui_font())
            .color(skin.t75())
            .into(),
        row(chips).spacing(8.0).into(),
        detail_card.into(),
        buttons.into(),
    ])
    .spacing(14.0)
    .align_x(Alignment::Center)
    .width(Length::Fill);

    container(
        container(body)
            .width(Length::Fixed(600.0))
            .padding(Padding::from([30.0, 28.0]))
            .style(style::card(skin)),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .into()
}

fn label_line<'a>(label: &str, skin: Skin) -> Element<'a, App> {
    text(label.to_owned())
        .size(13)
        .font(skin.ui_font())
        .color(skin.title())
        .into()
}

fn bullet<'a>(body: &str, skin: Skin) -> Element<'a, App> {
    row![
        text("·")
            .size(13)
            .font(skin.ui_font())
            .color(skin.meta()),
        text(body.to_owned())
            .size(13)
            .font(skin.ui_font())
            .color(skin.t75())
            .width(Length::Fill)
    ]
    .spacing(8.0)
    .align_y(Alignment::Start)
    .width(Length::Fill)
    .into()
}

// --- dialogs ----------------------------------------------------------------

/// The dialog currently on top, laid out for the overlay container.
pub fn dialog<'a>(dialog: Option<&'a Dialog>, skin: Skin) -> Element<'a, App> {
    match dialog {
        Some(Dialog::Confirm(confirm)) => confirm_panel(confirm, skin),
        Some(Dialog::Notice(notice)) => notice_panel(notice, skin),
        Some(Dialog::Options(options)) => options_panel(options, skin),
        None => Space::new(Length::Fixed(0.0), Length::Fixed(0.0)).into(),
    }
}

/// The 54px circular icon at the top of every dialog.
fn dialog_icon<'a>(glyph: Glyph, warning: bool, skin: Skin) -> Element<'a, App> {
    let colour = if warning { skin.caution() } else { skin.primary() };

    container(icons::icon(glyph, 26.0, colour))
        .width(Length::Fixed(metrics::DIALOG_ICON))
        .height(Length::Fixed(metrics::DIALOG_ICON))
        .center_x(Length::Fixed(metrics::DIALOG_ICON))
        .center_y(Length::Fixed(metrics::DIALOG_ICON))
        .style(style::halo(colour, metrics::DIALOG_ICON / 2.0))
        .into()
}

fn confirm_panel<'a>(confirm: &'a panda_core::session::Confirm, skin: Skin) -> Element<'a, App> {
    let (glyph, warning) = confirm_glyph(confirm.job);

    let mut inside: Vec<Element<'a, App>> = vec![
        dialog_icon(glyph, warning, skin),
        text(confirm.title.clone())
            .size(20)
            .font(skin.ui_font())
            .color(skin.title())
            .into(),
        text(confirm.description.clone())
            .size(13)
            .font(skin.ui_font())
            .color(skin.t75())
            .into(),
    ];

    if let Some(target) = &confirm.target {
        // The panel's other children are all centred, and this one is too: a
        // bare `row!` here would be `Fill` wide with the chip pinned to its
        // left edge, which is what put the output path under the icon rather
        // than under the title. The width is still `Fill` so a path long enough
        // to wrap wraps inside the dialog instead of widening it.
        inside.push(
            container(widgets::code_pill(target.clone(), true, skin))
                .width(Length::Fill)
                .center_x(Length::Fill)
                .into(),
        );
    }

    if let Some(extra) = &confirm.extra {
        inside.push(row_right(
            extra,
            widgets::switch(
                confirm.extra_on,
                skin,
                msg(Core::ToggleExtraConfig),
            ),
            skin,
        ));
    }

    if let Some(warning_text) = &confirm.warning {
        inside.push(widgets::notice(warning_text.clone(), skin));
    }

    let waiting = confirm.is_waiting();

    let primary_tone = if waiting {
        Kind::Regular
    } else if confirm.job.is_destructive() {
        Kind::Danger
    } else {
        Kind::Primary
    };

    let primary = widgets::action(
        confirm.job.confirm_title(),
        None,
        primary_tone,
        Length::Fill,
        skin,
        if waiting {
            None
        } else {
            Some(msg(Core::Confirmed))
        },
    );

    let buttons = Column::with_children(vec![
        widgets::divider(skin),
        row![
            widgets::action(
                "取消",
                None,
                Kind::Regular,
                Length::Fill,
                skin,
                Some(msg(Core::DismissDialog)),
            ),
            primary
        ]
        .spacing(10.0)
        .width(Length::Fill)
        .into(),
        text(confirm.countdown_text())
            .size(12)
            .font(skin.ui_font())
            .color(skin.t50())
            .into(),
    ])
    .spacing(14.0)
    .width(Length::Fill);

    inside.push(buttons.into());

    Column::with_children(inside)
        .spacing(10.0)
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .padding(Padding::from([26.0, 24.0]))
        .into()
}

fn notice_panel<'a>(notice: &'a Notice, skin: Skin) -> Element<'a, App> {
    let glyph = if notice.is_warning {
        Glyph::Warn
    } else {
        Glyph::Info
    };

    let tone = if notice.is_warning {
        Kind::Danger
    } else {
        Kind::Primary
    };

    let body = Column::with_children(vec![
        dialog_icon(glyph, notice.is_warning, skin),
        text(notice.title.clone())
            .size(20)
            .font(skin.ui_font())
            .color(skin.title())
            .into(),
        text(notice.message.clone())
            .size(13)
            .font(skin.ui_font())
            .color(skin.t75())
            .into(),
        Space::new(Length::Fill, Length::Fixed(2.0)).into(),
        widgets::divider(skin),
        widgets::action(
            "确定",
            None,
            tone,
            Length::Fill,
            skin,
            Some(msg(Core::DismissDialog)),
        ),
    ])
    .spacing(10.0)
    .align_x(Alignment::Center)
    .width(Length::Fill);

    Column::with_children(vec![body.into()])
        .width(Length::Fill)
        .padding(Padding::from([26.0, 24.0]))
        .spacing(14.0)
        .into()
}

fn options_panel<'a>(options: &'a Options, skin: Skin) -> Element<'a, App> {
    let mut inside: Vec<Element<'a, App>> = vec![
        dialog_icon(Glyph::Info, false, skin),
        text(options.title.clone())
            .size(20)
            .font(skin.ui_font())
            .color(skin.title())
            .into(),
        text(options.message.clone())
            .size(13)
            .font(skin.ui_font())
            .color(skin.t75())
            .into(),
        Space::new(Length::Fill, Length::Fixed(2.0)).into(),
    ];

    for (index, (label, outcome)) in options.options.iter().enumerate() {
        let glyph = match outcome {
            panda_core::session::Outcome::Simulate(mode) => match mode {
                panda_core::qemu::BootMode::Bios => Glyph::Drive,
                _ => Glyph::Disc,
            },
            panda_core::session::Outcome::Job(_) => Glyph::ArrowUp,
        };

        inside.push(widgets::action(
            label,
            Some(glyph),
            Kind::Regular,
            Length::Fill,
            skin,
            Some(msg(Core::Choose(index))),
        ));
    }

    inside.push(widgets::divider(skin));
    inside.push(widgets::action(
        "取消",
        None,
        Kind::Plain,
        Length::Fill,
        skin,
        Some(msg(Core::DismissDialog)),
    ));

    Column::with_children(inside)
        .spacing(10.0)
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .padding(Padding::from([26.0, 24.0]))
        .into()
}

/// The icon and tone a confirmation uses, by what it is about to do.
///
/// Only the three that lose data go red. A restart is disruptive, but the red
/// strip inside the dialog is what carries that — matching the design's rule
/// that 卸载 is the one action wearing the danger colour.
fn confirm_glyph(job: JobKind) -> (Glyph, bool) {
    match job {
        JobKind::Create | JobKind::Restore | JobKind::LocalUninstall => (Glyph::Warn, true),
        JobKind::Upgrade
        | JobKind::VentoyUpdate
        | JobKind::Repair
        | JobKind::LocalUpgrade => (Glyph::ArrowUp, false),
        JobKind::BuildIso => (Glyph::Install, false),
        JobKind::Simulate => (Glyph::Play, false),
        JobKind::LocalInstall => (Glyph::Power, false),
        JobKind::LocalReboot => (Glyph::Retry, false),
    }
}

/// The glyph a job wears on the progress and result screens.
fn job_glyph(job: JobKind) -> Glyph {
    match job {
        JobKind::Create => Glyph::Usb,
        JobKind::Upgrade => Glyph::ArrowUp,
        JobKind::Repair => Glyph::Gear,
        JobKind::VentoyUpdate => Glyph::Disc,
        JobKind::Restore => Glyph::Rewind,
        JobKind::BuildIso => Glyph::Disc,
        JobKind::LocalInstall | JobKind::LocalUninstall => Glyph::Drive,
        JobKind::LocalUpgrade => Glyph::ArrowUp,
        JobKind::LocalReboot => Glyph::Retry,
        JobKind::Simulate => Glyph::Play,
    }
}

// --- small layout helpers ---------------------------------------------------

/// A form row whose control sits hard against the right edge.
///
/// The spacer between the label and the control is `Fill` across but `Shrink`
/// down, which matters more than it looks: a spacer that claims the full height
/// of whatever row it lands in asks the renderer for a rectangle whose height
/// comes from a parent that may not have decided one yet, and a `Quad` with a
/// non-finite extent is a `tiny-skia` path that cannot be built. Nothing in the
/// row is taller than the control, so there is nothing to fill.
fn row_right<'a>(label: &str, control: Element<'a, App>, skin: Skin) -> Element<'a, App> {
    row![
        text(label.to_owned())
            .size(14)
            .font(skin.ui_font())
            .color(skin.t90()),
        Space::new(Length::Fill, Length::Shrink),
        control
    ]
    .spacing(12.0)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

/// The form action bar: a floating card, pushed to the right and only as wide
/// as the buttons it holds.
///
/// Right-aligned rather than full width because the design lists the buttons
/// from least to most consequential and lets the primary one land in the corner
/// the eye already goes to.
fn action_bar<'a>(buttons: Vec<Element<'a, App>>, skin: Skin) -> Element<'a, App> {
    let bar = container(row(buttons).spacing(10.0).align_y(Alignment::Center))
        .padding(Padding::from([10.0, 12.0]))
        .style(style::actbar(skin));

    container(bar)
        .width(Length::Fill)
        .align_x(Alignment::End)
        .into()
}
