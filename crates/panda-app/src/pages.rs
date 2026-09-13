//! The six pages, the dialog layer, and the three job states.
//!
//! Every string comes from the core: labels, hints, error text and the
//! completion copy are all defined next to the logic that produces them, so the
//! interface never keeps a second copy of the wording.

use iced::widget::{container, row, slider, text, text_input, Column, Space};
use iced::{Alignment, Color, Element, Length, Padding};

use panda_core::brand;
use panda_core::device::DriveInfo;
use panda_core::model::{
    BootType, CertPlan, ChecksumAlgorithm, FsType, JobKind, PartitionMode, Section,
    SidebarStyle, ThemeMode,
};
use panda_core::session::{Dialog, Message as Core, Notice, Options, Screen, Session};
use panda_core::tokens::metrics;

use crate::app::App;
use crate::icons::{self, Glyph};
use crate::style::{self, Kind};
use crate::theme::Skin;
use crate::widgets;

/// Shorthand: a session message wrapped in the application message.
fn msg(message: Core) -> App {
    App::Session(message)
}

// --- the workspace ----------------------------------------------------------

/// Whatever the content area should show.
pub fn workspace<'a>(session: &'a Session, skin: Skin) -> Element<'a, App> {
    match &session.screen {
        Screen::Idle => page(session, skin),
        Screen::Running(state) => running(state, skin),
        Screen::Done(state) => done(state, skin),
        Screen::Failed(state) => failed(state, skin),
    }
}

fn page<'a>(session: &'a Session, skin: Skin) -> Element<'a, App> {
    match session.section {
        Section::Home => home(session, skin),
        Section::Usb => usb(session, skin),
        Section::Iso => iso(session, skin),
        Section::Local => local(session, skin),
        Section::Settings => settings(session, skin),
        Section::About => about(session, skin),
    }
}

/// The common shape of a page: header, blocks, then the action bar at the
/// bottom of the column.
fn shell<'a>(
    header: Element<'a, App>,
    blocks: Vec<Element<'a, App>>,
    bar: Element<'a, App>,
) -> Element<'a, App> {
    let mut children = vec![header];
    children.extend(blocks);
    children.push(Space::new(Length::Fill, Length::Fill).into());
    children.push(bar);

    Column::with_children(children)
        .spacing(14.0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn blocks<'a>(items: Vec<Element<'a, App>>) -> Element<'a, App> {
    Column::with_children(items)
        .spacing(12.0)
        .width(Length::Fill)
        .into()
}

// --- home -------------------------------------------------------------------

fn home<'a>(session: &'a Session, skin: Skin) -> Element<'a, App> {
    let header = widgets::page_header(
        Glyph::Panda,
        &session.greeting(),
        None,
        skin,
    );

    let mut items: Vec<Element<'a, App>> = Vec::new();

    if session.shows_home_banner() {
        items.push(hero(skin));
    }

    if session.shows_completed_card() {
        items.push(completed(session, skin));
    }

    shell(
        header,
        vec![blocks(items)],
        container(Space::new(Length::Fill, Length::Fill))
            .height(Length::Fixed(1.0))
            .into(),
    )
}

/// The first-run invitation.
fn hero<'a>(skin: Skin) -> Element<'a, App> {
    let body = Column::with_children(vec![
        row![
            icons::icon(Glyph::Usb, 20.0, skin.primary()),
            text("还没有制作过启动盘")
                .size(18)
                .font(skin.ui_font())
                .color(skin.title())
        ]
        .spacing(10.0)
        .align_y(Alignment::Center)
        .into(),
        text("把 U 盘制作成 PanDa PE 维护盘，或在本地生成一个可写入光盘的 ISO 映像。")
            .size(13)
            .font(skin.ui_font())
            .color(skin.t60())
            .into(),
        row![
            widgets::action(
                "制作 U 盘",
                Some(Glyph::Usb),
                Kind::Primary,
                Length::Fixed(160.0),
                skin,
                Some(msg(Core::Navigate(Section::Usb))),
            ),
            widgets::action(
                "生成 ISO",
                Some(Glyph::Disc),
                Kind::Regular,
                Length::Fixed(160.0),
                skin,
                Some(msg(Core::Navigate(Section::Iso))),
            ),
        ]
        .spacing(10.0)
        .into(),
    ])
    .spacing(14.0)
    .width(Length::Fill);

    widgets::card(body.into(), skin, 20.0)
}

/// The card that appears once a PE exists on a drive.
fn completed<'a>(session: &'a Session, skin: Skin) -> Element<'a, App> {
    let state = &session.state;

    let target = if state.prepared_target.is_empty() {
        "已制作的 U 盘".to_string()
    } else {
        state.prepared_target.clone()
    };

    let mode = state
        .prepared_mode
        .map(|mode| mode.label().to_string())
        .unwrap_or_else(|| "单分区".to_string());

    let mut details: Vec<Element<'a, App>> = vec![
        text("已完成")
            .size(18)
            .font(skin.ui_font())
            .color(skin.primary())
            .into(),
        text(target)
            .size(14)
            .font(skin.ui_font())
            .color(skin.title())
            .into(),
    ];

    let mut meta: Vec<String> = vec![mode];

    if !state.prepared_kernel.is_empty() {
        meta.push(format!("内核 {}", state.prepared_kernel));
    }

    if !state.ventoy_installed.is_empty() {
        meta.push(format!("Ventoy {}", state.ventoy_installed));
    }

    details.push(widgets::meta_line(&meta, skin));

    let actions = row![
        widgets::action(
            "免格升级",
            Some(Glyph::ArrowUp),
            Kind::Regular,
            Length::Fixed(140.0),
            skin,
            Some(msg(Core::Begin(JobKind::Upgrade))),
        ),
        widgets::action(
            "自定义外部配置",
            Some(Glyph::Gear),
            Kind::Plain,
            Length::Fill,
            skin,
            Some(msg(Core::OpenExternalConfig)),
        ),
    ]
    .spacing(10.0)
    .width(Length::Fill);

    details.push(actions.into());

    let content = Column::with_children(details).spacing(10.0).width(Length::Fill);

    // A 168px tick bleeding out of the bottom-right corner.
    let watermark = container(
        container(icons::icon(Glyph::Check, 96.0, skin.primary_alpha(0.14)))
            .width(Length::Fixed(168.0))
            .height(Length::Fixed(168.0))
            .align_y(Alignment::End)
            .align_x(Alignment::End),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_y(Alignment::End)
    .align_x(Alignment::End);

    let stacked: Element<'a, App> = iced::widget::Stack::new()
        .push(container(content).width(Length::Fill).height(Length::Fill))
        .push(watermark)
        .into();

    let surface = container(stacked)
        .width(Length::Fill)
        .height(Length::Fixed(184.0))
        .padding(20.0)
        .style(style::accent_card(skin));

    surface.into()
}

// --- usb --------------------------------------------------------------------

fn usb<'a>(session: &'a Session, skin: Skin) -> Element<'a, App> {
    let prefs = &session.prefs;

    let header = widgets::page_header(
        Glyph::Usb,
        Section::Usb.label(),
        Some(Section::Usb.subtitle()),
        skin,
    );

    let mut rows: Vec<Element<'a, App>> = vec![
        widgets::section("制作参数", skin),
        cert_row(prefs.cert_plan, skin),
        mode_row(prefs.partition_mode, skin),
    ];

    if prefs.exposes_boot_type() {
        rows.push(boot_row(prefs.boot_type, skin));
    }

    if prefs.exposes_file_system() {
        rows.push(fs_row(prefs.partition_mode, prefs.effective_fs(), skin));
    }

    rows.push(widgets::field(
        "U 盘卷标",
        text_input("PanDaPE-USB", &prefs.usb_label)
            .on_input(|value| msg(Core::SetUsbLabel(value)))
            .size(14)
            .font(skin.ui_font())
            .padding(Padding::from([9.0, 12.0]))
            .style(style::input(skin))
            .width(Length::Fixed(320.0))
            .into(),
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
            widgets::card(device_picker(session, skin), skin, 16.0),
            widgets::card(
                Column::with_children(rows).spacing(14.0).into(),
                skin,
                16.0,
            ),
        ],
        bar,
    )
}

fn device_picker<'a>(session: &'a Session, skin: Skin) -> Element<'a, App> {
    let mut rows: Vec<Element<'a, App>> = vec![row![
        widgets::section("目标设备", skin),
        Space::new(Length::Fill, Length::Fill),
        widgets::action(
            "更换设备",
            Some(Glyph::Swap),
            Kind::Plain,
            Length::Shrink,
            skin,
            Some(msg(Core::ChangeDevice)),
        ),
    ]
    .spacing(8.0)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()];

    if session.devices.is_empty() {
        rows.push(
            container(
                row![
                    icons::icon(Glyph::Warn, 15.0, skin.caution()),
                    text("未检测到可移动设备，请插入 U 盘后点击“更换设备”重新扫描")
                        .size(13)
                        .font(skin.ui_font())
                        .color(skin.t60())
                ]
                .spacing(8.0)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([10.0, 12.0]))
            .style(style::notice(skin))
            .into(),
        );
    }

    for (index, device) in session.devices.iter().enumerate() {
        rows.push(device_row(
            device,
            session.selected == Some(index),
            index,
            skin,
        ));
    }

    Column::with_children(rows).spacing(10.0).into()
}

fn device_row<'a>(
    device: &DriveInfo,
    chosen: bool,
    index: usize,
    skin: Skin,
) -> Element<'a, App> {
    let colour = if chosen { skin.primary() } else { skin.t60() };

    let tile = container(icons::icon(Glyph::Usb, 20.0, colour))
        .width(Length::Fixed(40.0))
        .height(Length::Fixed(40.0))
        .center_x(Length::Fixed(40.0))
        .center_y(Length::Fixed(40.0))
        .style(style::icon_tile(chosen, skin));

    let content = row![
        tile,
        Column::with_children(vec![
            text(device.display_name())
                .size(14)
                .font(skin.ui_font())
                .color(skin.title())
                .into(),
            widgets::meta_line(
                &[
                    device.letter_text(),
                    device.capacity_text(),
                    device.free_text(),
                ],
                skin,
            ),
        ])
        .spacing(3.0)
        .width(Length::Fill),
    ]
    .spacing(12.0)
    .align_y(Alignment::Center)
    .into();

    widgets::card_row(
        content,
        chosen,
        Padding::from([10.0, 12.0]),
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

    widgets::field("制作模式", control.into(), skin)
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

fn iso<'a>(session: &'a Session, skin: Skin) -> Element<'a, App> {
    let prefs = &session.prefs;

    let header = widgets::page_header(
        Glyph::Disc,
        Section::Iso.label(),
        Some(Section::Iso.subtitle()),
        skin,
    );

    let output = widgets::card(
        Column::with_children(vec![
            widgets::section("输出", skin),
            widgets::field(
                "输出位置",
                row![
                    text_input("D:\\输出\\PanDaPE.iso", &prefs.iso_output)
                        .on_input(|value| msg(Core::SetIsoOutput(value)))
                        .size(14)
                        .font(skin.ui_font())
                        .padding(Padding::from([9.0, 12.0]))
                        .style(style::input(skin))
                        .width(Length::Fill),
                    widgets::action(
                        "浏览",
                        Some(Glyph::Folder),
                        Kind::Regular,
                        Length::Fixed(110.0),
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
        ])
        .spacing(14.0)
        .into(),
        skin,
        16.0,
    );

    let algorithms: Vec<(&'static str, ChecksumAlgorithm)> = ChecksumAlgorithm::ALL
        .iter()
        .map(|value| (value.label(), *value))
        .collect();

    let params = widgets::card(
        Column::with_children(vec![
            widgets::section("制作参数", skin),
            widgets::field(
                "ISO 卷标",
                text_input("PanDaPE-ISO", &prefs.iso_label)
                    .on_input(|value| msg(Core::SetIsoLabel(value)))
                    .size(14)
                    .font(skin.ui_font())
                    .padding(Padding::from([9.0, 12.0]))
                    .style(style::input(skin))
                    .width(Length::Fixed(320.0))
                    .into(),
                skin,
            ),
            row_right(
                "2023 证书",
                widgets::switch(
                    prefs.iso_cert_2023,
                    skin,
                    msg(Core::SetIsoCert2023(!prefs.iso_cert_2023)),
                ),
                skin,
            ),
            row_right(
                "生成校验文件",
                widgets::switch(
                    prefs.iso_write_checksum,
                    skin,
                    msg(Core::SetIsoWriteChecksum(!prefs.iso_write_checksum)),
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
        ])
        .spacing(14.0)
        .into(),
        skin,
        16.0,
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

    shell(header, vec![output, params], bar)
}

// --- local mode -------------------------------------------------------------

fn local<'a>(session: &'a Session, skin: Skin) -> Element<'a, App> {
    let prefs = &session.prefs;

    let header = widgets::page_header(
        Glyph::Drive,
        Section::Local.label(),
        Some(Section::Local.subtitle()),
        skin,
    );

    // There is no "installed" flag to read: an installation is present exactly
    // when its state file is. Asking the disk keeps the page honest after the
    // user deletes the folder by hand.
    let installed = panda_core::local::state_file(
        &panda_core::local::default_install_directory(),
    )
    .is_file();

    let status = if installed {
        // The same non-breaking-space separator the metadata lines use, so the
        // dot can never be left stranded if the name is long.
        format!("已安装\u{a0}· {}", prefs.local_menu_name)
    } else {
        "未安装".to_string()
    };

    let mut status_rows: Vec<Element<'a, App>> = vec![
        row![
            icons::icon(Glyph::Info, 15.0, if installed {
                skin.success()
            } else {
                skin.t50()
            }),
            text(status)
                .size(13)
                .font(skin.ui_font())
                .color(skin.t75())
        ]
        .spacing(8.0)
        .align_y(Alignment::Center)
        .into(),
    ];

    if installed {
        status_rows.push(widgets::meta_line(
            &[session.local_install_display()],
            skin,
        ));
    }

    if let Some(signature) = &session.signature {
        // `from_ref` rather than a one-element slice literal: the string is
        // already borrowed, so no clone is needed to hand it over.
        status_rows.push(widgets::meta_line(std::slice::from_ref(signature), skin));
    }

    status_rows.push(
        row![
            widgets::action(
                "查询签名状态",
                Some(Glyph::Shield),
                Kind::Plain,
                Length::Shrink,
                skin,
                Some(msg(Core::QuerySignature)),
            )
        ]
        .width(Length::Fill)
        .into(),
    );

    let card = widgets::card(
        Column::with_children(vec![
            widgets::section("本地模式", skin),
            widgets::field(
                "菜单名称",
                text_input("PanDa PE", &prefs.local_menu_name)
                    .on_input(|value| msg(Core::SetLocalMenuName(value)))
                    .size(14)
                    .font(skin.ui_font())
                    .padding(Padding::from([9.0, 12.0]))
                    .style(style::input(skin))
                    .width(Length::Fixed(320.0))
                    .into(),
                skin,
            ),
            widgets::field(
                "等待时间",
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
                skin,
            ),
            widgets::field(
                "当前状态",
                Column::with_children(status_rows).spacing(10.0).into(),
                skin,
            ),
        ])
        .spacing(14.0)
        .into(),
        skin,
        16.0,
    );

    let bar = action_bar(
        vec![
            widgets::action(
                "打开外置配置",
                Some(Glyph::External),
                Kind::Regular,
                Length::Fixed(170.0),
                skin,
                Some(msg(Core::OpenExternalConfig)),
            ),
            widgets::action(
                "卸载",
                Some(Glyph::Trash),
                Kind::DangerSoft,
                Length::Fixed(130.0),
                skin,
                Some(msg(Core::Begin(JobKind::LocalUninstall))),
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

    shell(header, vec![card], bar)
}

// --- settings ---------------------------------------------------------------

fn settings<'a>(session: &'a Session, skin: Skin) -> Element<'a, App> {
    let prefs = &session.prefs;

    let header = widgets::page_header(Glyph::Gear, Section::Settings.label(), None, skin);

    let appearance = widgets::card(
        Column::with_children(vec![
            widgets::section("外观", skin),
            widgets::field(
                "明暗",
                widgets::segmented(
                    &[("浅色", ThemeMode::Light), ("深色", ThemeMode::Dark)],
                    prefs.theme,
                    skin,
                    |value| msg(Core::SetTheme(value)),
                ),
                skin,
            ),
            widgets::field(
                "主色色相",
                row![
                    slider(0.0..=360.0, prefs.hue, |value| msg(Core::SetHue(value)))
                        .step(1.0)
                        .width(Length::Fixed(280.0)),
                    text(format!("{:.0}°", prefs.hue))
                        .size(13)
                        .font(skin.mono_font())
                        .color(skin.t60())
                ]
                .spacing(12.0)
                .align_y(Alignment::Center)
                .into(),
                skin,
            ),
            widgets::field(
                "圆角",
                row![
                    slider(0.0..=2.0, prefs.corner_scale, |value| msg(
                        Core::SetCornerScale(value)
                    ))
                    .step(0.05)
                    .width(Length::Fixed(280.0)),
                    text(format!("{:.2}×", prefs.corner_scale))
                        .size(13)
                        .font(skin.mono_font())
                        .color(skin.t60())
                ]
                .spacing(12.0)
                .align_y(Alignment::Center)
                .into(),
                skin,
            ),
        ])
        .spacing(14.0)
        .into(),
        skin,
        16.0,
    );

    let interface = widgets::card(
        Column::with_children(vec![
            widgets::section("界面", skin),
            widgets::field(
                "侧栏样式",
                widgets::segmented(
                    &[("卡片", SidebarStyle::Card), ("通栏", SidebarStyle::Plain)],
                    prefs.sidebar,
                    skin,
                    |value| msg(Core::SetSidebarStyle(value)),
                ),
                skin,
            ),
            widgets::field(
                "折叠后文本",
                widgets::segmented(
                    &[
                        ("显示", panda_core::model::FoldText::Show),
                        ("隐藏", panda_core::model::FoldText::Hide),
                    ],
                    prefs.fold_text,
                    skin,
                    |value| msg(Core::SetFoldText(value)),
                ),
                skin,
            ),
            row_right(
                "启动时折叠侧栏",
                widgets::switch(
                    prefs.sidebar_folded,
                    skin,
                    msg(Core::ToggleSidebarFold),
                ),
                skin,
            ),
            row_right(
                "界面动画",
                widgets::switch(prefs.animate, skin, msg(Core::SetAnimate(!prefs.animate))),
                skin,
            ),
        ])
        .spacing(14.0)
        .into(),
        skin,
        16.0,
    );

    let device = widgets::card(
        Column::with_children(vec![
            widgets::section("设备", skin),
            row_right(
                "显示所有设备",
                widgets::switch(
                    prefs.show_all_devices,
                    skin,
                    msg(Core::SetShowAllDevices(!prefs.show_all_devices)),
                ),
                skin,
            ),
            widgets::hint("关闭时只列出容量不超过 256 GB 的可移动设备。", skin),
        ])
        .spacing(14.0)
        .into(),
        skin,
        16.0,
    );

    let levels: Vec<(&'static str, panda_core::model::LogLevel)> =
        panda_core::model::LogLevel::ALL
            .iter()
            .map(|value| (value.label(), *value))
            .collect();

    let limits: Vec<(&'static str, panda_core::model::LogLimitMb)> =
        panda_core::model::LogLimitMb::ALL
            .iter()
            .map(|value| (value.label(), *value))
            .collect();

    let logging = widgets::card(
        Column::with_children(vec![
            widgets::section("日志", skin),
            widgets::field(
                "级别",
                widgets::segmented(&levels, prefs.log_level, skin, |value| {
                    msg(Core::SetLogLevel(value))
                }),
                skin,
            ),
            widgets::field(
                "单文件上限",
                widgets::segmented(&limits, prefs.log_limit, skin, |value| {
                    msg(Core::SetLogLimit(value))
                }),
                skin,
            ),
            widgets::action(
                "导出日志",
                Some(Glyph::Export),
                Kind::Regular,
                Length::Shrink,
                skin,
                Some(msg(Core::ExportLog)),
            ),
        ])
        .spacing(14.0)
        .into(),
        skin,
        16.0,
    );

    let bar = action_bar(
        vec![
            widgets::action(
                "反馈问题",
                Some(Glyph::External),
                Kind::Regular,
                Length::Fixed(150.0),
                skin,
                Some(msg(Core::OpenIssues)),
            ),
            widgets::action(
                "访问官网",
                Some(Glyph::External),
                Kind::Regular,
                Length::Fixed(150.0),
                skin,
                Some(msg(Core::OpenOfficialSite)),
            ),
        ],
        skin,
    );

    shell(
        header,
        vec![appearance, interface, device, logging],
        bar,
    )
}

// --- about ------------------------------------------------------------------

fn about<'a>(session: &'a Session, skin: Skin) -> Element<'a, App> {
    let header = widgets::page_header(Glyph::Info, Section::About.label(), None, skin);

    let mark = container(icons::brand(
        metrics::ABOUT_GLYPH,
        skin.primary(),
        skin.card(),
    ))
    .width(Length::Fixed(metrics::ABOUT_TILE))
    .height(Length::Fixed(metrics::ABOUT_TILE))
    .center_x(Length::Fixed(metrics::ABOUT_TILE))
    .center_y(Length::Fixed(metrics::ABOUT_TILE))
    .style(style::icon_tile(true, skin));

    let mut facts: Vec<String> = vec![format!("版本 {}", brand::VERSION)];

    if !session.state.prepared_kernel.is_empty() {
        facts.push(format!("PE 内核 {}", session.state.prepared_kernel));
    }

    if !session.state.ventoy_installed.is_empty() {
        facts.push(format!("Ventoy {}", session.state.ventoy_installed));
    }

    facts.push(panda_core::os::environment_summary());

    let card = widgets::card(
        Column::with_children(vec![
            row![
                mark,
                Column::with_children(vec![
                    text(brand::PRODUCT_NAME)
                        .size(22)
                        .font(skin.ui_font())
                        .color(skin.title())
                        .into(),
                    text(brand::PRODUCT_TAGLINE)
                        .size(13)
                        .font(skin.ui_font())
                        .color(skin.t60())
                        .into(),
                    widgets::meta_line(&facts, skin),
                ])
                .spacing(6.0)
                .width(Length::Fill),
            ]
            .spacing(16.0)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into(),
            widgets::divider(skin),
            text("PanDa PE 制作工具用于把 U 盘、本地硬盘或 ISO 映像制作成可启动的维护环境。\
                  引导组件已集成在程序内部，无需另行准备安装源。")
                .size(13)
                .font(skin.ui_font())
                .color(skin.t75())
                .into(),
        ])
        .spacing(16.0)
        .into(),
        skin,
        20.0,
    );

    let bar = action_bar(
        vec![
            widgets::action(
                "许可证",
                Some(Glyph::External),
                Kind::Regular,
                Length::Fixed(140.0),
                skin,
                Some(msg(Core::OpenLicense)),
            ),
            widgets::action(
                "反馈问题",
                Some(Glyph::External),
                Kind::Regular,
                Length::Fixed(140.0),
                skin,
                Some(msg(Core::OpenIssues)),
            ),
            widgets::action(
                "访问官网",
                Some(Glyph::External),
                Kind::Primary,
                Length::Fixed(140.0),
                skin,
                Some(msg(Core::OpenOfficialSite)),
            ),
        ],
        skin,
    );

    shell(header, vec![card], bar)
}

// --- running / done / failed ------------------------------------------------

fn running<'a>(state: &'a panda_core::session::Running, skin: Skin) -> Element<'a, App> {
    let job = state.job;

    let header = widgets::page_header(job_glyph(job), job.progress_title(), None, skin);

    let stat = container(
        Column::with_children(vec![
            text("剩余时间")
                .size(11)
                .font(skin.ui_font())
                .color(skin.t50())
                .into(),
            text(state.remaining.clone())
                .size(15)
                .font(skin.mono_font())
                .color(skin.primary())
                .into(),
        ])
        .spacing(2.0)
        .align_x(Alignment::End),
    )
    // A fixed width, from the same metric the design uses: the estimate shrinks
    // as the job runs, and the box must not shrink with it.
    .width(Length::Fixed(metrics::STAT_MIN_W))
    .padding(Padding::from([8.0, 14.0]))
    .style(style::stat(skin));

    let mut inside: Vec<Element<'a, App>> = vec![
        row![
            text(job.progress_title())
                .size(15)
                .font(skin.ui_font())
                .color(skin.title()),
            Space::new(Length::Fill, Length::Fill),
            // Passed bare: the `row!` macro already converts each element, and
            // an explicit `.into()` there leaves the conversion target open —
            // a container could become either itself or an element.
            stat
        ]
        .spacing(12.0)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into(),
        widgets::progress(state.percent, skin),
    ];

    if !state.params.is_empty() {
        inside.push(widgets::divider(skin));

        for (key, value) in &state.params {
            inside.push(
                row![
                    text(key.clone())
                        .size(13)
                        .font(skin.ui_font())
                        .color(skin.t60())
                        .width(Length::Fixed(150.0)),
                    text(value.clone())
                        .size(13)
                        .font(skin.ui_font())
                        .color(skin.t90())
                ]
                .spacing(12.0)
                .align_y(Alignment::Center)
                .into(),
            );
        }
    }

    let bar = Column::with_children(vec![
        widgets::divider(skin),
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
        .width(Length::Fill)
        .into(),
    ])
    .spacing(14.0)
    .width(Length::Fill);

    shell(
        header,
        vec![widgets::card(
            Column::with_children(inside).spacing(14.0).into(),
            skin,
            20.0,
        )],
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
                .font(skin.mono_font())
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
        inside.push(
            row![widgets::code_pill(target.clone(), true, skin)]
                .width(Length::Fill)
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
fn confirm_glyph(job: JobKind) -> (Glyph, bool) {
    match job {
        JobKind::Create | JobKind::Restore | JobKind::LocalUninstall => (Glyph::Warn, true),
        JobKind::Upgrade | JobKind::VentoyUpdate | JobKind::Repair => (Glyph::ArrowUp, false),
        JobKind::BuildIso => (Glyph::Install, false),
        JobKind::Simulate => (Glyph::Play, false),
        JobKind::LocalInstall => (Glyph::Power, false),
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
        JobKind::Simulate => Glyph::Play,
    }
}

// --- small layout helpers ---------------------------------------------------

/// A form row whose control sits hard against the right edge.
fn row_right<'a>(label: &str, control: Element<'a, App>, skin: Skin) -> Element<'a, App> {
    row![
        text(label.to_owned())
            .size(14)
            .font(skin.ui_font())
            .color(skin.t90()),
        Space::new(Length::Fill, Length::Fill),
        control
    ]
    .spacing(12.0)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

/// The form action bar: a rule, then the buttons pushed to the right.
fn action_bar<'a>(buttons: Vec<Element<'a, App>>, skin: Skin) -> Element<'a, App> {
    let mut items: Vec<Element<'a, App>> = vec![Space::new(Length::Fill, Length::Fill).into()];
    items.extend(buttons);

    Column::with_children(vec![
        widgets::divider(skin),
        row(items).spacing(10.0).align_y(Alignment::Center).into(),
    ])
    .spacing(14.0)
    .width(Length::Fill)
    .into()
}
