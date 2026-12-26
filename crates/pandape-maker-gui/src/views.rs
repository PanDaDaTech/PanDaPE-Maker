//! CPUI views mirroring the finalized Iced interface (`632a6cb`) page for page.
//! Every function reads `&PandaApp` and pushes intent into `out`.

use cpui::{Align, Color, IconName, Style, Ui};

use pandape_maker_core::brand;
use pandape_maker_core::custom::{
    self, BUILTIN_DRIVERS, DRIVER_PACKS, ExplorerStyle, Hive, Scheme, Shade, TOOL_GROUPS, TOOL_TOTAL,
};
use pandape_maker_core::model::{
    BootType, CertPlan, ChecksumAlgorithm, FsType, JobKind, LogLevel, LogLimitMb,
    NoticeTimeout, PartitionMode, Section, SettingsGroup, ThemeMode, ToastKind,
};
use pandape_maker_core::session::{Broken, Confirm, Dialog, Finished, Message as Core, Running};
use pandape_maker_core::tokens::{HUE_TOLERANCE, MAX_CORNER_SCALE, PRESET_HUES, RADIUS_LARGE, metrics};
use pandape_maker_core::{kernel, local, os};

use crate::app::{AboutTab, Action, CustomEdit, CustomView, PandaApp};
use crate::icons::Glyph;
use crate::kit::{self, BtnKind, BtnWidth, ChipTone, GAP_CARD_H, GAP_INLINE, GAP_ROW, GAP_SECTION};
use crate::theme::Skin;

const META_SEP: &str = "\u{a0}·\u{a0}";

pub fn section_glyph(section: Section) -> Glyph {
    match section {
        Section::Home => Glyph::Home,
        Section::Usb => Glyph::Usb,
        Section::Iso => Glyph::Disc,
        Section::Local => Glyph::Drive,
        Section::Settings => Glyph::Gear,
        Section::About => Glyph::Info,
    }
}

fn greeting_glyph() -> Glyph {
    match os::hour_now() {
        5..=10 => Glyph::Sunrise,
        11..=17 => Glyph::Sun,
        18..=22 => Glyph::Sunset,
        _ => Glyph::Moon,
    }
}

pub fn custom_glyph(view: CustomView) -> Glyph {
    match view {
        CustomView::Closed | CustomView::Home => Glyph::Palette,
        CustomView::Menu => Glyph::Panel,
        CustomView::Taskbar => Glyph::Panel,
        CustomView::Explorer | CustomView::Tools => Glyph::Folder,
        CustomView::Boot => Glyph::Clock,
        CustomView::Registry => Glyph::Doc,
        CustomView::Drivers => Glyph::Drive,
    }
}

fn custom_title(view: CustomView) -> &'static str {
    match view {
        CustomView::Closed | CustomView::Home => "自定义",
        CustomView::Menu => "开始菜单",
        CustomView::Taskbar => "任务栏",
        CustomView::Explorer => "资源管理器",
        CustomView::Tools => "自定义工具",
        CustomView::Boot => "启动配置",
        CustomView::Registry => "注册表",
        CustomView::Drivers => "驱动",
    }
}

fn custom_subtitle(view: CustomView) -> &'static str {
    match view {
        CustomView::Closed | CustomView::Home => "写入之前，先改好 PE 里的样子",
        CustomView::Menu => "外观、颜色，以及菜单里放什么",
        CustomView::Taskbar => "图标、通知区域、锁定",
        CustomView::Explorer => "新窗口样式与桌面图标",
        CustomView::Tools => "按 Shortcuts.ini 的分组，缺文件的自动隐藏",
        CustomView::Boot => "六个开机用的 ini，改的是热键与固定项",
        CustomView::Registry => "离线灌进内核，导入那一刻才换前缀",
        CustomView::Drivers => "外置包按需带上，内建的直接改镜像",
    }
}

fn local_installed() -> bool {
    local::state_file(&local::default_install_directory()).is_file()
}

fn card_radius(skin: Skin) -> f32 {
    kit::card_radius(skin)
}

fn page_header_row(
    ui: &mut Ui<'_>,
    glyph: Glyph,
    title: &str,
    subtitle: Option<&str>,
    back: bool,
    skin: Skin,
    out: &mut Vec<Action>,
) {
    ui.container(Style::row().w_fill().h(kit::PAGE_HEADER_H).items_center().gap(12))
        .children(|ui| {
            if back && kit::icon_button(ui, Glyph::Back, 32.0, 16.0, skin.t60(), skin) {
                out.push(Action::Back);
            }
            // White tile on the lavender page background, vertically centred
            // against the whole title+subtitle block.
            ui.container(
                Style::row()
                    .size(kit::HEADER_ICON_TILE, kit::HEADER_ICON_TILE)
                    .items_center()
                    .justify_center()
                    .bg(skin.card())
                    .rounded(skin.radius(11.0)),
            )
            .children(|ui| {
                kit::icon(ui, glyph, 20.0, skin.primary());
            });
            // Explicit line heights keep the two-line block at 28+4+18 = 50 DIP
            // inside the 56 DIP band; default line boxes used to push the
            // subtitle below the icon tile and right against the first card.
            ui.container(Style::column().w_fill().gap(4)).children(|ui| {
                ui.text(title)
                    .text_size(kit::HEADER_TITLE_SIZE)
                    .line_height(kit::HEADER_TITLE_LH)
                    .text_color(skin.t90())
                    .w_fill()
                    .truncate();
                if let Some(sub) = subtitle {
                    if !sub.is_empty() {
                        ui.text(sub)
                            .text_size(kit::HEADER_SUB_SIZE)
                            .line_height(kit::HEADER_SUB_LH)
                            .text_color(skin.t60())
                            .w_fill()
                            .truncate();
                    }
                }
            });
        });
}

pub fn page_header(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    if app.session.screen != pandape_maker_core::session::Screen::Idle {
        return;
    }
    if app.custom_view != CustomView::Closed {
        let view = app.custom_view;
        page_header_row(ui, custom_glyph(view), custom_title(view), Some(custom_subtitle(view)), true, skin, out);
        return;
    }

    match app.session.section {
        Section::Home => {
            page_header_row(ui, greeting_glyph(), &app.session.greeting(), None, false, skin, out);
        }
        Section::Settings => {
            ui.container(Style::column().w_fill().gap(GAP_SECTION)).children(|ui| {
                page_header_row(ui, Glyph::Gear, Section::Settings.label(), None, true, skin, out);
                let opts: Vec<(&'static str, SettingsGroup)> =
                    SettingsGroup::ALL.iter().map(|g| (g.label(), *g)).collect();
                if let Some(g) = kit::tabs(ui, &opts, app.settings_group, skin) {
                    out.push(Action::SettingsGroup(g));
                }
            });
        }
        Section::About => {
            ui.container(Style::column().w_fill().gap(GAP_SECTION)).children(|ui| {
                page_header_row(ui, Glyph::Info, Section::About.label(), None, true, skin, out);
                let opts = [("关于", AboutTab::About), ("赞助", AboutTab::Sponsor)];
                if let Some(t) = kit::tabs(ui, &opts, app.about_tab, skin) {
                    out.push(Action::AboutTab(t));
                }
            });
        }
        section => {
            page_header_row(ui, section_glyph(section), section.label(), Some(section.subtitle()), true, skin, out);
        }
    }
}

pub fn has_footer(app: &PandaApp) -> bool {
    if app.session.screen != pandape_maker_core::session::Screen::Idle {
        return false;
    }
    if app.custom_view != CustomView::Closed {
        return true;
    }
    matches!(app.session.section, Section::Usb | Section::Iso | Section::Local)
}

pub fn footer_bar(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    if !has_footer(app) {
        return;
    }
    if app.custom_view != CustomView::Closed {
        ui.container(
            Style::row()
                .w_fill()
                .h(60)
                .px(12)
                .items_center()
                .gap(10)
                .bg(skin.card())
                .rounded(card_radius(skin))
                .shadow(14, 2, skin.primary_alpha(0.10)),
        )
        .children(|ui| {
            ui.text(format!("{} 项已启用 · 写入时一次生效", app.session.custom.enabled()))
                .text_size(12)
                .text_color(skin.t60())
                .w_fill();
            if kit::action(ui, "还原默认", None, BtnKind::Plain, BtnWidth::Fixed(kit::BAR_BUTTON_W), true, skin) {
                out.push(Action::Custom(CustomEdit::Reset));
            }
            if kit::action(ui, "保存到内核", Some(Glyph::Check), BtnKind::Primary, BtnWidth::Fixed(kit::BAR_BUTTON_W), true, skin) {
                out.push(Action::Custom(CustomEdit::Save));
            }
        });
        return;
    }

    // Full-width action bar aligned with the cards above (matches custom footer):
    // status summary on the left, buttons on the right.
    let prefs = &app.session.prefs;
    let summary = match app.session.section {
        Section::Usb => match app.session.selected_device() {
            Some(d) => format!("目标设备：{}", d.display_name()),
            None => "未选择目标设备 · 插入 U 盘后刷新列表".to_string(),
        },
        Section::Iso => format!("输出：{}", prefs.iso_output),
        Section::Local => {
            if local_installed() {
                format!("已安装 · {}", prefs.local_menu_name)
            } else {
                "尚未安装到本机硬盘".to_string()
            }
        }
        _ => String::new(),
    };
    ui.container(
        Style::row()
            .w_fill()
            .h(60)
            .px(16)
            .items_center()
            .gap(10)
            .bg(skin.card())
            .rounded(card_radius(skin))
            .shadow(14, 2, skin.primary_alpha(0.10)),
    )
    .children(|ui| {
        ui.text(summary).text_size(12).text_color(skin.t60()).w_fill().truncate();
        match app.session.section {
            Section::Usb => {
                bar_core(ui, "模拟启动", Some(Glyph::Play), BtnKind::Regular, true, Core::Begin(JobKind::Simulate), skin, out);
                bar_core(ui, "还原磁盘", Some(Glyph::Rewind), BtnKind::Regular, true, Core::Begin(JobKind::Restore), skin, out);
                bar_core(ui, "免格升级", Some(Glyph::ArrowUp), BtnKind::Regular, true, Core::Begin(JobKind::Upgrade), skin, out);
                bar_core(ui, "开始制作", None, BtnKind::Primary, true, Core::Begin(JobKind::Create), skin, out);
            }
            Section::Iso => {
                // ISO 页撤下「模拟启动」：QEMU 模拟目前只对物理盘 `disk=N`，在 ISO 页会误启 U 盘或报缺设备。
                bar_core(ui, "打开文件位置", Some(Glyph::Folder), BtnKind::Regular, true, Core::OpenOutputFolder, skin, out);
                bar_core(ui, "生成 ISO", None, BtnKind::Primary, true, Core::Begin(JobKind::BuildIso), skin, out);
            }
            Section::Local => {
                let installed = local_installed();
                bar_core(ui, "重启进入 PE", Some(Glyph::Power), BtnKind::Regular, installed, Core::Begin(JobKind::LocalReboot), skin, out);
                bar_core(ui, "卸载", Some(Glyph::Trash), BtnKind::DangerSoft, installed, Core::Begin(JobKind::LocalUninstall), skin, out);
                bar_core(ui, "升级", Some(Glyph::ArrowUp), BtnKind::Regular, installed, Core::Begin(JobKind::LocalUpgrade), skin, out);
                bar_core(ui, "安装", None, BtnKind::Primary, true, Core::Begin(JobKind::LocalInstall), skin, out);
            }
            _ => {}
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn bar_core(ui: &mut Ui<'_>, label: &str, glyph: Option<Glyph>, kind: BtnKind, enabled: bool, msg: Core, skin: Skin, out: &mut Vec<Action>) {
    if kit::action(ui, label, glyph, kind, BtnWidth::Fixed(kit::BAR_BUTTON_W), enabled, skin) {
        out.push(Action::Core(msg));
    }
}

pub fn section_body(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    match app.session.section {
        Section::Home => home(ui, app, skin, out),
        Section::Usb => usb(ui, app, skin, out),
        Section::Iso => iso(ui, app, skin, out),
        Section::Local => local_view(ui, app, skin, out),
        Section::Settings => settings(ui, app, skin, out),
        Section::About => about(ui, app, skin, out),
    }
}

fn home(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    let session = &app.session;
    let prefs = &session.prefs;

    if session.shows_completed_card() {
        ui.container(
            Style::column()
                .w_fill()
                .px(26)
                .py(22)
                .gap(12)
                .bg(skin.on_card(0.10))
                .rounded(card_radius(skin)),
        )
        .children(|ui| {
            let target = session.state.prepared_target.clone();
            let headline = if target.is_empty() { "已完成".to_string() } else { format!("已完成 <{target}>") };
            ui.text(headline).text_size(20).text_color(skin.t90()).w_fill();
            let mut meta = vec![format!("版本: {} {}", brand::PRODUCT_NAME, brand::version_tag())];
            if let Some(mode) = session.state.prepared_mode {
                meta.push(mode.label().to_string());
            }
            if let Some(cert) = session.state.prepared_cert {
                meta.push(cert.badge().to_string());
            }
            if !session.state.prepared_kernel.is_empty() {
                meta.push(format!("内核 {}", session.state.prepared_kernel));
            }
            ui.text(meta.join(META_SEP)).text_size(12).text_color(skin.t60()).w_fill();
            ui.row().w_fill().children(|ui| {
                if kit::action(ui, "自定义外部配置", Some(Glyph::FolderUp), BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                    out.push(Action::Core(Core::OpenExternalConfig));
                }
            });
        });
    }

    if session.shows_home_banner() {
        ui.container(
            Style::row()
                .w_fill()
                .px(26)
                .py(24)
                .items_center()
                .gap(20)
                .bg(skin.on_card(0.08))
                .rounded(card_radius(skin)),
        )
        .children(|ui| {
            ui.container(Style::column().w_fill().gap(6)).children(|ui| {
                ui.text("制作专属于你的 PanDa PE 启动盘").text_size(20).text_color(skin.t90()).w_fill();
                ui.text(
                    "四种分区布局可选：单分区最省事；双分区按证书链各配一个 EFI 卷；\
                     三分区多留一段 UD 区给老主板；Ventoy 则把镜像拖进数据盘即用。\
                     EFI 证书可用默认 2011、新 2023 或两者并存，全程无需准备安装镜像。",
                )
                .text_size(13)
                .text_color(skin.t60())
                .w_fill();
            });
            ui.row().items_center().gap(10).children(|ui| {
                if kit::action(ui, "ISO 制作", None, BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                    out.push(Action::Navigate(Section::Iso));
                }
                if kit::action(ui, "开始制作", None, BtnKind::Primary, BtnWidth::Shrink, true, skin) {
                    out.push(Action::Navigate(Section::Usb));
                }
            });
        });
    }

    ui.container(Style::column().w_fill().gap(10)).children(|ui| {
        kit::section(ui, "当前设备", skin);
        match session.selected_device().or_else(|| session.devices.first()) {
            Some(device) => {
                kit::list_row(ui, Glyph::Usb, device.display_name(), device.meta_text(), false, skin, |ui| {
                    kit::chip(ui, "已就绪", ChipTone::Ready, skin);
                    if kit::action_inline(ui, "刷新", None, BtnKind::Regular, true, skin) {
                        out.push(Action::Core(Core::RefreshDevices));
                    }
                });
            }
            None => {
                ui.container(
                    Style::row()
                        .w_fill()
                        .px(12)
                        .py(10)
                        .items_center()
                        .gap(10)
                        .bg(skin.caution_tint(0.10))
                        .rounded(skin.radius(12.0)),
                )
                .children(|ui| {
                    kit::icon(ui, Glyph::Warn, 15.0, skin.caution());
                    ui.text("未检测到可移动设备，请插入 U 盘后刷新列表").text_size(12).text_color(skin.caution()).w_fill();
                    if !prefs.show_all_devices {
                        if kit::action_inline(ui, "显示所有设备", None, BtnKind::Regular, true, skin) {
                            out.push(Action::Core(Core::SetShowAllDevices(true)));
                        }
                    }
                    if kit::action_inline(ui, "刷新", None, BtnKind::Regular, true, skin) {
                        out.push(Action::Core(Core::RefreshDevices));
                    }
                });
            }
        }
    });

    ui.container(Style::column().w_fill().gap(10)).children(|ui| {
        kit::section(ui, "快捷开始", skin);
        ui.row().w_fill().gap(GAP_CARD_H).items_stretch().children(|ui| {
            ui.container(Style::column().w_fill()).children(|ui| {
                if kit::quick_card(ui, Glyph::Usb, Section::Usb.label(), "写入可引导 PE 维护盘", skin) {
                    out.push(Action::Navigate(Section::Usb));
                }
            });
            ui.container(Style::column().w_fill()).children(|ui| {
                if kit::quick_card(ui, Glyph::Disc, Section::Iso.label(), "不写设备，生成可引导镜像", skin) {
                    out.push(Action::Navigate(Section::Iso));
                }
            });
            ui.container(Style::column().w_fill()).children(|ui| {
                if kit::quick_card(ui, Glyph::Drive, Section::Local.label(), "装到本机硬盘，走系统引导", skin) {
                    out.push(Action::Navigate(Section::Local));
                }
            });
        });
    });

    match kernel::probe() {
        Some(k) => {
            if kit::list_row(ui, Glyph::Palette, "自定义 PE", format!("{} MB · 开始菜单 工具 驱动 注册表", k.mib()), true, skin, |ui| {
                if kit::action_inline(ui, "打开", Some(Glyph::Forward), BtnKind::Plain, true, skin) {
                    out.push(Action::CustomView(CustomView::Home));
                }
            }) {
                out.push(Action::CustomView(CustomView::Home));
            }
        }
        None => {
            kit::list_row(ui, Glyph::Drive, "未下载内核", "自定义要改的就是内核本身；先取一份，或者把 boot.wim 放进 data\\wim", false, skin, |ui| {
                kit::chip(ui, "未就位", ChipTone::Caution, skin);
                if kit::action_inline(ui, "在线获取", Some(Glyph::Export), BtnKind::Primary, true, skin) {
                    out.push(Action::Core(Core::Begin(JobKind::FetchKernel)));
                }
            });
        }
    }
}

fn usb(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    let session = &app.session;
    let prefs = &session.prefs;

    ui.container(Style::column().w_fill().gap(GAP_SECTION)).children(|ui| {
        kit::section(ui, "目标设备", skin);
        kit::card(ui, skin).children(|ui| {
            if session.devices.is_empty() {
                ui.container(
                    Style::row()
                        .w_fill()
                        .px(12)
                        .py(10)
                        .items_center()
                        .gap(10)
                        .bg(skin.caution_tint(0.10))
                        .rounded(skin.radius(12.0)),
                )
                .children(|ui| {
                    kit::icon(ui, Glyph::Warn, 15.0, skin.caution());
                    ui.text("未检测到可移动设备，请插入 U 盘后点击“刷新”重新扫描").text_size(12).text_color(skin.caution()).w_fill();
                    if !prefs.show_all_devices {
                        if kit::action_inline(ui, "显示所有设备", None, BtnKind::Regular, true, skin) {
                            out.push(Action::Core(Core::SetShowAllDevices(true)));
                        }
                    }
                    if kit::action_inline(ui, "刷新", None, BtnKind::Regular, true, skin) {
                        out.push(Action::Core(Core::RefreshDevices));
                    }
                });
            } else {
                for (index, device) in session.devices.iter().enumerate() {
                    let chosen = session.selected == Some(index);
                    let show_change = session.selected.is_none() && index == 0;
                    let bg = if chosen { skin.on_card(0.08) } else { skin.card() };
                    let border_color = if chosen { skin.primary_alpha(0.55) } else { skin.primary_alpha(0.15) };
                    let name = device.display_name();
                    let meta = device.meta_text();
                    let (_, resp) = ui
                        .container(
                            Style::row()
                                .w_fill()
                                .px(16)
                                .py(14)
                                .items_center()
                                .gap(14)
                                .bg(bg)
                                .border(1, border_color)
                                .rounded(card_radius(skin)),
                        )
                        .hover(|s| s.bg(skin.card_hover()))
                        .children_with_response(|ui| {
                            kit::row_tile(ui, Glyph::Usb, skin);
                            ui.container(Style::column().w_fill().gap(2)).children(|ui| {
                                ui.text(name).text_size(14).text_color(skin.t90()).w_fill().truncate();
                                ui.text(meta).text_size(12).text_color(skin.t50()).w_fill();
                            });
                            kit::chip(ui, if chosen { "已就绪" } else { "可制作" }, if chosen { ChipTone::Ready } else { ChipTone::Accent }, skin);
                            if show_change {
                                if kit::action_inline(ui, "更换设备", None, BtnKind::Regular, true, skin) {
                                    out.push(Action::Core(Core::ChangeDevice));
                                }
                            }
                        });
                    if resp.hovered() {
                        ui.set_cursor(cpui::CursorIcon::Pointer);
                    }
                    if resp.clicked() {
                        out.push(Action::Core(Core::SelectDevice(index)));
                    }
                }
                ui.row().w_fill().gap(GAP_INLINE).justify_end().items_center().children(|ui| {
                    if !prefs.show_all_devices {
                        if kit::action_inline(ui, "显示所有设备", None, BtnKind::Regular, true, skin) {
                            out.push(Action::Core(Core::SetShowAllDevices(true)));
                        }
                    }
                    if kit::action_inline(ui, "刷新", None, BtnKind::Regular, true, skin) {
                        out.push(Action::Core(Core::RefreshDevices));
                    }
                });
            }
        });
    });

    ui.container(Style::column().w_fill().gap(GAP_SECTION)).children(|ui| {
        kit::section(ui, "制作参数", skin);
        kit::card(ui, skin).children(|ui| {
            kit::setting_row(ui, Some(Glyph::Shield), "EFI 证书方案", prefs.cert_plan.hint(), skin, |ui| {
                let opts: Vec<(CertPlan, &str)> = CertPlan::ALL.iter().map(|p| (*p, p.label())).collect();
                if let Some(v) = kit::segmented(ui, &opts, prefs.cert_plan, false, skin) {
                    out.push(Action::Core(Core::SetCertPlan(v)));
                }
            });
            kit::divider(ui, skin);
            kit::setting_row(ui, Some(Glyph::Panel), "分区方案", prefs.partition_mode.hint(), skin, |ui| {
                let opts: Vec<(PartitionMode, &str)> = PartitionMode::ALL.iter().map(|m| (*m, m.label())).collect();
                if let Some(v) = kit::segmented(ui, &opts, prefs.partition_mode, false, skin) {
                    out.push(Action::Core(Core::SetPartitionMode(v)));
                }
            });

            if prefs.exposes_boot_type() {
                kit::divider(ui, skin);
                kit::setting_row(ui, Some(Glyph::Power), "引导方式", "目标固件启动方式", skin, |ui| {
                    let opts: Vec<(BootType, &str)> = BootType::ALL.iter().map(|b| (*b, b.label())).collect();
                    if let Some(v) = kit::segmented(ui, &opts, prefs.boot_type, false, skin) {
                        out.push(Action::Core(Core::SetBootType(v)));
                    }
                });
            }

            if prefs.exposes_file_system() {
                kit::divider(ui, skin);
                let mode = prefs.partition_mode;
                let hint = if mode == PartitionMode::Single { "单分区固定使用 FAT32（UEFI 引导要求）" } else { "" };
                kit::setting_row(ui, Some(Glyph::Folder), "文件系统", hint, skin, |ui| {
                    if mode == PartitionMode::Single {
                        let opts = [(FsType::Fat32, FsType::Fat32.label())];
                        let _ = kit::segmented(ui, &opts, FsType::Fat32, false, skin);
                    } else {
                        let opts: Vec<(FsType, &str)> = FsType::ALL.iter().map(|f| (*f, f.label())).collect();
                        if let Some(v) = kit::segmented(ui, &opts, prefs.effective_fs(), false, skin) {
                            out.push(Action::Core(Core::SetFileSystem(v)));
                        }
                    }
                });
            }

            kit::divider(ui, skin);
            let mut label = prefs.usb_label.clone();
            kit::setting_row(ui, Some(Glyph::Usb), "U 盘卷标", "写入后显示的名称；非 NTFS 不超过 11 字节", skin, |ui| {
                if ui.text_input(&mut label).placeholder("PanDaPE-USB").w(220).changed() {
                    out.push(Action::Core(Core::SetUsbLabel(label)));
                }
            });
        });
    });
}

fn iso(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    let prefs = &app.session.prefs;

    ui.container(Style::column().w_fill().gap(GAP_SECTION)).children(|ui| {
        kit::section(ui, "输出", skin);
        kit::card(ui, skin).children(|ui| {
            kit::setting_row(ui, Some(Glyph::FolderOpen), "输出位置", "ISO 文件的保存路径", skin, |ui| {
                let mut value = prefs.iso_output.clone();
                if ui.text_input(&mut value).placeholder("D://输出//PanDaPE.iso").w(340).changed() {
                    out.push(Action::Core(Core::SetIsoOutput(value)));
                }
                if kit::action(ui, "浏览", None, BtnKind::Regular, BtnWidth::Fixed(88.0), true, skin) {
                    out.push(Action::BrowseIso);
                }
            });
        });
    });

    ui.container(Style::column().w_fill().gap(GAP_SECTION)).children(|ui| {
        kit::section(ui, "制作参数", skin);
        kit::card(ui, skin).children(|ui| {
            kit::setting_row(ui, Some(Glyph::Doc), "ISO 卷标", "写入后 ISO 在资源管理器中显示的卷标", skin, |ui| {
                let mut value = prefs.iso_label.clone();
                if ui.text_input(&mut value).placeholder("PanDaPE-ISO").w(220).changed() {
                    out.push(Action::Core(Core::SetIsoLabel(value)));
                }
            });
            kit::divider(ui, skin);
            kit::toggle_row(ui, Some(Glyph::Shield), "2023 证书", "在 ISO 中启用 CA 2023 新证书签名链", prefs.iso_cert_2023, skin, out, |v| Action::Core(Core::SetIsoCert2023(v)));
            kit::divider(ui, skin);
            kit::toggle_row(ui, Some(Glyph::Check), "校验文件", "生成 ISO 的同时在同级目录写出校验和文件", prefs.iso_write_checksum, skin, out, |v| Action::Core(Core::SetIsoWriteChecksum(v)));
            kit::divider(ui, skin);
            kit::setting_row(ui, Some(Glyph::Doc), "校验算法", "校验和文件使用的哈希算法", skin, |ui| {
                let opts: Vec<(ChecksumAlgorithm, &str)> = ChecksumAlgorithm::ALL.iter().map(|a| (*a, a.label())).collect();
                if let Some(v) = kit::segmented(ui, &opts, prefs.iso_checksum, false, skin) {
                    out.push(Action::Core(Core::SetChecksum(v)));
                }
            });
        });
    });
}

fn local_view(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    let prefs = &app.session.prefs;
    let installed = local_installed();

    // Old order: PE 安装配置 first, then 当前状态.
    ui.container(Style::column().w_fill().gap(GAP_SECTION)).children(|ui| {
        kit::section(ui, "PE 安装配置", skin);
        kit::card(ui, skin).children(|ui| {
            kit::setting_row(ui, Some(Glyph::Doc), "菜单名称", "写入启动菜单后显示的名称", skin, |ui| {
                let mut value = prefs.local_menu_name.clone();
                if ui.text_input(&mut value).placeholder("PanDa PE").w(220).changed() {
                    out.push(Action::Core(Core::SetLocalMenuName(value)));
                }
            });
            kit::divider(ui, skin);
            kit::setting_row(ui, Some(Glyph::Clock), "等待时间", "开机菜单等待秒数，0 表示直接启动", skin, |ui| {
                let mut secs = prefs.local_wait_seconds;
                if ui.slider(&mut secs, 0u32..=30u32).step(1u32).w(180).changed() {
                    out.push(Action::Core(Core::SetLocalWait(secs)));
                }
                ui.container(Style::row().w(48.0).justify_end()).children(|ui| {
                    ui.text(format!("{} 秒", prefs.local_wait_seconds)).text_size(13).text_color(skin.t60());
                });
            });
        });
    });

    ui.container(Style::column().w_fill().gap(GAP_SECTION)).children(|ui| {
        kit::section(ui, "当前状态", skin);
        let mut detail = vec![format!("启动方式: {}", app.secure_boot.label())];
        if installed {
            detail.push(format!("安装位置: {}", app.session.local_install_display()));
        }
        if app.secure_boot.supports_cert_query() {
            if let Some(sig) = &app.session.signature {
                detail.push(sig.clone());
            }
        }
        let title = if installed {
            format!("已安装{sep}{}", prefs.local_menu_name, sep = META_SEP)
        } else {
            "未安装".to_string()
        };
        kit::list_row(ui, Glyph::Drive, title, detail.join(META_SEP), false, skin, |ui| {
            // Uninstalled title already says 未安装; avoid a duplicate 未安装 chip.
            if installed {
                kit::chip(ui, "运行正常", ChipTone::Ready, skin);
            }
            if app.secure_boot.supports_cert_query()
                && kit::action_inline(ui, "查询签名状态", None, BtnKind::Regular, true, skin)
            {
                out.push(Action::Core(Core::QuerySignature));
            }
        });
    });
}

fn notice_kind_glyph(kind: ToastKind) -> Glyph {
    match kind {
        ToastKind::Device => Glyph::UsbDown,
        ToastKind::Ventoy => Glyph::Disc,
        ToastKind::Maker => Glyph::Install,
        ToastKind::General => Glyph::Bell,
    }
}

const THEME_PREVIEW_W: f32 = 216.0;
const THEME_PREVIEW_H: f32 = 122.0;

fn mini_bar(p: &mut cpui::Painter<'_>, x: f32, y: f32, w: f32, h: f32, color: Color) {
    p.rounded(cpui::Rect::new(x, y, w, h), h * 0.5, color);
}

/// Draws window chrome (title bar buttons + brand) that sits wholly inside one side of a half-split window.
fn mini_titlebar_side(
    p: &mut cpui::Painter<'_>,
    sk: Skin,
    ox: f32,
    oy: f32,
    w: f32,
    win_r: f32,
    left_half: bool,
) {
    let radii = if left_half {
        [win_r, 0.0, 0.0, 0.0]
    } else {
        [0.0, win_r, 0.0, 0.0]
    };
    p.rounded(cpui::Rect::new(ox, oy, w, 19.0), radii, sk.card());
    if left_half {
        p.rounded(cpui::Rect::new(ox + 8.0, oy + 6.0, 7.0, 7.0), 2.5, sk.primary());
        mini_bar(p, ox + 19.0, oy + 8.0, 28.0, 3.0, sk.t50());
    } else {
        for i in 0..3 {
            mini_bar(p, ox + w - 28.0 + i as f32 * 8.0, oy + 8.5, 4.5, 2.0, sk.t50());
        }
    }
}

fn mini_switch(p: &mut cpui::Painter<'_>, sk: Skin, x: f32, y: f32) {
    p.rounded(cpui::Rect::new(x, y, 20.0, 11.0), 5.5, sk.primary());
    p.rounded(cpui::Rect::new(x + 11.0, y + 2.0, 7.0, 7.0), 3.5, sk.on_primary());
}

/// Full single-palette mini window (no half-split).
fn draw_mini_full(p: &mut cpui::Painter<'_>, sk: Skin, ox: f32, oy: f32, w: f32, h: f32, win_r: f32) {
    p.rounded(cpui::Rect::new(ox, oy, w, h), win_r, sk.page());
    p.rounded(cpui::Rect::new(ox, oy, w, 19.0), [win_r, win_r, 0.0, 0.0], sk.card());
    p.rounded(cpui::Rect::new(ox + 8.0, oy + 6.0, 7.0, 7.0), 2.5, sk.primary());
    mini_bar(p, ox + 19.0, oy + 8.0, 28.0, 3.0, sk.t50());
    for i in 0..3 {
        mini_bar(p, ox + w - 28.0 + i as f32 * 8.0, oy + 8.5, 4.5, 2.0, sk.t50());
    }

    let sr = (win_r * 0.6).max(3.0);
    let sx = ox + 6.0;
    let sy = oy + 23.0;
    let sw = 36.0;
    let sh = h - 29.0;
    p.rounded(cpui::Rect::new(sx, sy, sw, sh), sr, sk.card());
    mini_bar(p, sx + 6.0, sy + 7.0, 23.0, 6.0, sk.primary());
    mini_bar(p, sx + 6.0, sy + 18.0, 21.0, 4.5, sk.t40());
    mini_bar(p, sx + 6.0, sy + 28.0, 21.0, 4.5, sk.t40());
    mini_bar(p, sx + 5.0, sy + sh - 13.0, 26.0, 8.0, sk.regular());

    let cx = sx + sw + 7.0;
    let rx = ox + w - 7.0;
    let cw = rx - cx;
    mini_bar(p, cx + 1.0, oy + 25.0, 36.0, 4.5, sk.t50());
    p.rounded(cpui::Rect::new(cx, oy + 34.0, cw, 30.0), sr, sk.card());
    mini_bar(p, cx + 9.0, oy + 44.0, 32.0, 10.0, sk.primary());
    mini_bar(p, cx + 46.0, oy + 46.0, 24.0, 6.0, sk.regular());

    p.rounded(cpui::Rect::new(cx, oy + 69.0, cw, h - 75.0), sr, sk.card());
    mini_bar(p, cx + 8.0, oy + 83.0, 30.0, 4.5, sk.t40());
    mini_switch(p, sk, rx - 29.0, oy + 80.0);
}

/// Half Light (left) / half Dark (right) preview for `ThemeMode::Auto`.
/// All sub-shapes are placed inside their own half so no canvas clip is needed.
fn draw_mini_auto(p: &mut cpui::Painter<'_>, light: Skin, dark: Skin, ox: f32, oy: f32, w: f32, h: f32, win_r: f32) {
    let mid = ox + w * 0.5;
    let half = w * 0.5;
    p.rounded(cpui::Rect::new(ox, oy, half, h), [win_r, 0.0, 0.0, win_r], light.page());
    p.rounded(cpui::Rect::new(mid, oy, half, h), [0.0, win_r, win_r, 0.0], dark.page());
    mini_titlebar_side(p, light, ox, oy, half, win_r, true);
    mini_titlebar_side(p, dark, mid, oy, half, win_r, false);

    let sr = (win_r * 0.6).max(3.0);
    // Left half: narrow sidebar + light card column.
    let sx = ox + 6.0;
    let sy = oy + 23.0;
    let sh = h - 29.0;
    p.rounded(cpui::Rect::new(sx, sy, 32.0, sh), sr, light.card());
    mini_bar(p, sx + 5.0, sy + 7.0, 20.0, 6.0, light.primary());
    mini_bar(p, sx + 5.0, sy + 18.0, 18.0, 4.5, light.t40());
    mini_bar(p, sx + 5.0, sy + 28.0, 18.0, 4.5, light.t40());

    let lx = sx + 37.0;
    let lcw = (mid - 5.0) - lx;
    p.rounded(cpui::Rect::new(lx, oy + 23.0, lcw, 33.0), sr, light.card());
    mini_bar(p, lx + 6.0, oy + 31.0, 24.0, 9.0, light.primary());
    mini_bar(p, lx + 6.0, oy + 44.0, 28.0, 4.0, light.t40());
    p.rounded(cpui::Rect::new(lx, oy + 61.0, lcw, h - 67.0), sr, light.card());
    mini_bar(p, lx + 6.0, oy + 73.0, 24.0, 4.0, light.t40());
    mini_switch(p, light, lx + 6.0, oy + 83.0);

    // Right half: dark header + hero card + switch card.
    let dx = mid + 6.0;
    let rx = ox + w - 7.0;
    let dcw = rx - dx;
    mini_bar(p, dx + 1.0, oy + 25.0, 28.0, 4.5, dark.t50());
    p.rounded(cpui::Rect::new(dx, oy + 34.0, dcw, 30.0), sr, dark.card());
    mini_bar(p, dx + 7.0, oy + 44.0, 28.0, 10.0, dark.primary());
    mini_bar(p, dx + 39.0, oy + 46.0, 20.0, 6.0, dark.regular());
    p.rounded(cpui::Rect::new(dx, oy + 69.0, dcw, h - 75.0), sr, dark.card());
    mini_bar(p, dx + 7.0, oy + 83.0, 22.0, 4.0, dark.t40());
    mini_switch(p, dark, rx - 27.0, oy + 80.0);
}

/// One clickable theme preview tile (mini window canvas + label underneath).
fn theme_mode_tile(
    ui: &mut Ui<'_>,
    mode: ThemeMode,
    selected: bool,
    hue: f32,
    corner_scale: f32,
    skin: Skin,
    out: &mut Vec<Action>,
) {
    let (_, resp) = ui
        .container(Style::column().w_fill().items_center().gap(8.0).py(4.0))
        .children_with_response(|ui| {
            ui.canvas(THEME_PREVIEW_W, THEME_PREVIEW_H)
                .rounded(16.0)
                .pointer_events_none()
                .paint(move |p| {
                    let outer_ring = if selected { skin.primary() } else { skin.divider() };
                    p.rounded(cpui::Rect::new(0.0, 0.0, THEME_PREVIEW_W, THEME_PREVIEW_H), 14.0, outer_ring);
                    let ring = if selected { 2.5 } else { 1.0 };
                    let ox = ring;
                    let oy = ring;
                    let w = THEME_PREVIEW_W - ring * 2.0;
                    let h = THEME_PREVIEW_H - ring * 2.0;
                    let corner = |sk: Skin| sk.radius(RADIUS_LARGE).clamp(3.0, 16.0);
                    match mode {
                        ThemeMode::Auto => {
                            let light = Skin::new(ThemeMode::Light, hue, corner_scale);
                            let dark = Skin::new(ThemeMode::Dark, hue, corner_scale);
                            draw_mini_auto(p, light, dark, ox, oy, w, h, corner(light));
                        }
                        ThemeMode::Light => {
                            let sk = Skin::new(ThemeMode::Light, hue, corner_scale);
                            draw_mini_full(p, sk, ox, oy, w, h, corner(sk));
                        }
                        ThemeMode::Dark => {
                            let sk = Skin::new(ThemeMode::Dark, hue, corner_scale);
                            draw_mini_full(p, sk, ox, oy, w, h, corner(sk));
                        }
                    }
                });
            ui.container(Style::row().h(20.0).items_center().justify_center().gap(6.0)).children(|ui| {
                if selected {
                    ui.container(Style::row().size(6.0, 6.0).rounded(3.0).bg(skin.primary()))
                        .children(|_| {});
                }
                ui.text(mode.label())
                    .text_size(13)
                    .text_color(if selected { skin.primary() } else { skin.t75() });
            });
        });
    if resp.hovered() {
        ui.set_cursor(cpui::CursorIcon::Pointer);
    }
    if resp.clicked() && !selected {
        out.push(Action::Core(Core::SetTheme(mode)));
    }
}

const SETTING_RIGHT_SLOT_W: f32 = 300.0;
const SETTING_SELECT_W: f32 = 200.0;

/// Fixed-width right-hand slot inside `kit::setting_row` so multi-control rows
/// (swatches + slider, slider + readout, two buttons) all align on one edge.
fn right_slot(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>)) {
    ui.container(
        Style::row()
            .w(SETTING_RIGHT_SLOT_W)
            .items_center()
            .justify_end()
            .gap(10),
    )
    .children(f);
}

fn settings(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    let prefs = &app.session.prefs;

    match app.settings_group {
        SettingsGroup::Appearance => {
            // --- Appearance ---
            kit::section(ui, "外观", skin);
            kit::card(ui, skin).children(|ui| {
                ui.container(Style::row().w_fill().items_center().justify_between()).children(|ui| {
                    ui.text("主题模式").text_size(14).text_color(skin.t90());
                    ui.text("点击预览图切换；跟随系统时按桌面当前明暗自动调整")
                        .text_size(12)
                        .text_color(skin.t50());
                });
                ui.grid_cols(3).gap(GAP_CARD_H).children(|ui| {
                    for mode in ThemeMode::ALL {
                        theme_mode_tile(ui, mode, prefs.theme == mode, prefs.hue, prefs.corner_scale, skin, out);
                    }
                });
                kit::divider(ui, skin);

                let hue_desc = format!("当前 {:.0}° · 拖动滑条或点右侧色板调整主色", prefs.hue);
                kit::setting_row(ui, Some(Glyph::Palette), "主题色相", &hue_desc, skin, |ui| {
                    right_slot(ui, |ui| {
                        ui.row().items_center().gap(8).children(|ui| {
                            for hue in PRESET_HUES {
                                let color = skin.primary_at(hue);
                                let selected = (prefs.hue - hue).abs() < HUE_TOLERANCE;
                                let (_, resp) = ui
                                    .container(
                                        Style::row()
                                            .size(24, 24)
                                            .rounded(12.0)
                                            .bg(color)
                                            .items_center()
                                            .justify_center(),
                                    )
                                    .children_with_response(|ui| {
                                        if selected {
                                            ui.icon(IconName::Check).size(12).text_color(skin.on_primary());
                                        }
                                    });
                                if resp.hovered() {
                                    ui.set_cursor(cpui::CursorIcon::Pointer);
                                }
                                if resp.clicked() {
                                    out.push(Action::Core(Core::SetHue(hue)));
                                }
                            }
                        });
                        let mut hue = prefs.hue;
                        if ui.slider(&mut hue, 0.0..=359.0f32).step(1.0).w(112.0).changed() {
                            out.push(Action::Core(Core::SetHue(hue)));
                        }
                    });
                });
                kit::divider(ui, skin);

                kit::setting_row(ui, Some(Glyph::Radius), "圆角大小", "作用于卡片、按钮与输入框圆角", skin, |ui| {
                    right_slot(ui, |ui| {
                        let mut scale = prefs.corner_scale;
                        if ui.slider(&mut scale, 0.0..=MAX_CORNER_SCALE).step(0.05f32).w(180.0).changed() {
                            out.push(Action::Core(Core::SetCornerScale(scale)));
                        }
                        ui.container(Style::row().w(60.0).justify_end()).children(|ui| {
                            ui.text(format!("{:.0} px", RADIUS_LARGE * prefs.corner_scale))
                                .text_size(13)
                                .text_color(skin.t60());
                        });
                    });
                });
            });

            // --- Maker ---
            kit::section(ui, "制作", skin);
            kit::card(ui, skin).children(|ui| {
                let choices = prefs.engine_choices();
                let mut options: Vec<(Option<pandape_maker_core::model::Engine>, &'static str)> =
                    vec![(None, "自动")];
                for e in &choices {
                    options.push((Some(*e), e.label()));
                }
                let shown = prefs.engine.filter(|e| choices.contains(e));
                let effective = prefs.effective_engine();
                let hint = match prefs.engine {
                    Some(stored) if stored != effective => {
                        format!("当前环境运行不了 {}，实际使用 {}", stored.label(), effective.label())
                    }
                    _ if prefs.engine.is_none() => {
                        format!("按系统自动识别，当前使用 {}", effective.label())
                    }
                    _ => effective.hint().to_owned(),
                };
                kit::setting_row(ui, Some(Glyph::Bolt), "分区引擎", &hint, skin, |ui| {
                    right_slot(ui, |ui| {
                        let mut value = shown;
                        if ui.select(&mut value, &options).w(SETTING_SELECT_W).changed() {
                            out.push(Action::Core(Core::SetEngine(value)));
                        }
                    });
                });
                kit::divider(ui, skin);
                kit::setting_row(
                    ui,
                    Some(Glyph::Disc),
                    "EFI 分区大小",
                    "范围 2048–8192 MB；也可手改 data\\config.json（重启生效）",
                    skin,
                    |ui| {
                        right_slot(ui, |ui| {
                            // Digits-only draft keeps typing smooth, caps at 4 digits, and snaps to
                            // the 2048–8192 range on Enter or focus loss.
                            let mut text = app.efi_draft.borrow().clone();
                            let resp = ui
                                .text_input(&mut text)
                                .placeholder("2048")
                                .w(124.0)
                                .max_length(4)
                                .response();
                            if resp.changed() {
                                let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
                                app.efi_draft.replace(digits.clone());
                                app.efi_draft_dirty.set(true);
                                if let Ok(v) = digits.parse::<u32>() {
                                    out.push(Action::Core(Core::SetEfiSize(v)));
                                }
                            } else if resp.submitted() || resp.lost_focus() {
                                app.efi_draft_dirty.set(false);
                                let clamped = pandape_maker_core::partition::clamp_efi_size_mib(
                                    text.parse::<u32>().unwrap_or(0),
                                );
                                app.efi_draft.replace(clamped.to_string());
                                out.push(Action::Core(Core::SetEfiSize(clamped)));
                            } else if !app.efi_draft_dirty.get() {
                                let cur = prefs.efi_size_mib.to_string();
                                if app.efi_draft.borrow().as_str() != cur {
                                    app.efi_draft.replace(cur);
                                }
                            }
                            ui.text("MB").text_size(13).text_color(skin.t60());
                        });
                    },
                );
            });
        }

        SettingsGroup::Notification => {
            kit::section(ui, "灵动通知", skin);
            kit::card(ui, skin).children(|ui| {
                kit::setting_row(ui, Some(Glyph::Clock), "自动收起", "通知停留多久后收起（常驻提示会折叠进侧栏）", skin, |ui| {
                    right_slot(ui, |ui| {
                        let mut value = prefs.notice_timeout;
                        let opts: Vec<(NoticeTimeout, &str)> =
                            NoticeTimeout::ALL.iter().map(|t| (*t, t.label())).collect();
                        if ui.select(&mut value, &opts).w(SETTING_SELECT_W).changed() {
                            out.push(Action::Core(Core::SetNoticeTimeout(value)));
                        }
                    });
                });
                for kind in ToastKind::SWITCHED {
                    kit::divider(ui, skin);
                    kit::toggle_row(
                        ui,
                        Some(notice_kind_glyph(kind)),
                        kind.switch_label(),
                        kind.switch_hint(),
                        prefs.notice_switch(kind),
                        skin,
                        out,
                        move |v| Action::Core(Core::SetNoticeCategory(kind, v)),
                    );
                }
            });

            // Low-frequency options (device filter + diagnostic logs) live in a
            // collapsed-by-default Advanced panel.
            kit::card(ui, skin).children(|ui| {
                let open = app.settings_advanced_open;
                let (_, resp) = ui
                    .container(Style::row().w_fill().items_center().gap(16))
                    .children_with_response(|ui| {
                        kit::icon_tile(ui, Glyph::Gear, 30.0, 17.0, skin);
                        ui.column().w_fill().gap(3).children(|ui| {
                            ui.text("高级选项").text_size(14).text_color(skin.t90()).w_fill().truncate();
                            ui.text("设备显示过滤、日志级别与诊断日志导出（一般无需修改）")
                                .text_size(12)
                                .text_color(skin.t50())
                                .w_fill();
                        });
                        right_slot(ui, |ui| {
                            ui.row().items_center().gap(6).children(|ui| {
                                ui.text(if open { "收起" } else { "展开" }).text_size(13).text_color(skin.primary());
                                kit::icon(ui, if open { Glyph::ChevronDown } else { Glyph::Forward }, 14.0, skin.primary());
                            });
                        });
                    });
                if resp.hovered() {
                    ui.set_cursor(cpui::CursorIcon::Pointer);
                }
                if resp.clicked() {
                    out.push(Action::ToggleSettingsAdvanced);
                }

                if open {
                    kit::divider(ui, skin);
                    kit::toggle_row(
                        ui,
                        Some(Glyph::Usb),
                        "显示所有设备",
                        "列出所有容量的可移动磁盘，不只看 256 GB 以下的 U 盘",
                        prefs.show_all_devices,
                        skin,
                        out,
                        |v| Action::Core(Core::SetShowAllDevices(v)),
                    );
                    kit::divider(ui, skin);
                    kit::setting_row(ui, Some(Glyph::Doc), "日志级别", "写入诊断日志的详细程度", skin, |ui| {
                        right_slot(ui, |ui| {
                            let mut value = prefs.log_level;
                            let opts: Vec<(LogLevel, &str)> = LogLevel::ALL.iter().map(|l| (*l, l.label())).collect();
                            if ui.select(&mut value, &opts).w(SETTING_SELECT_W).changed() {
                                out.push(Action::Core(Core::SetLogLevel(value)));
                            }
                        });
                    });
                    kit::divider(ui, skin);
                    kit::setting_row(ui, Some(Glyph::Doc), "日志上限", "单个日志文件的最大体积", skin, |ui| {
                        right_slot(ui, |ui| {
                            let mut value = prefs.log_limit;
                            let opts: Vec<(LogLimitMb, &str)> = LogLimitMb::ALL.iter().map(|l| (*l, l.label())).collect();
                            if ui.select(&mut value, &opts).w(SETTING_SELECT_W).changed() {
                                out.push(Action::Core(Core::SetLogLimit(value)));
                            }
                        });
                    });
                    kit::divider(ui, skin);
                    kit::setting_row(ui, Some(Glyph::FolderOpen), "日志文件", "导出当前诊断日志或打开存储目录", skin, |ui| {
                        right_slot(ui, |ui| {
                            if kit::action(ui, "导出日志", Some(Glyph::Export), BtnKind::Regular, BtnWidth::Fixed(124.0), true, skin) {
                                out.push(Action::Core(Core::ExportLog));
                            }
                            if kit::action(ui, "打开目录", Some(Glyph::FolderOpen), BtnKind::Regular, BtnWidth::Fixed(124.0), true, skin) {
                                out.push(Action::Core(Core::OpenStoreFolder));
                            }
                        });
                    });
                }
            });
        }
    }
}

fn about(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    match app.about_tab {
        AboutTab::About => {
            // One solid brand identity card instead of a lone logo strip.
            kit::card(ui, skin).children(|ui| {
                ui.container(Style::row().w_fill().items_center().gap(18)).children(|ui| {
                    ui.container(
                        Style::row()
                            .size(60, 60)
                            .items_center()
                            .justify_center()
                            .bg(skin.primary())
                            .rounded(skin.radius(15.0)),
                    )
                    .children(|ui| {
                        kit::two_tone_icon(ui, Glyph::Panda, 34.0, skin.on_primary(), skin.primary());
                    });
                    ui.column().w_fill().gap(6).children(|ui| {
                        ui.row().items_center().gap(10).children(|ui| {
                            ui.text(brand::PRODUCT_NAME)
                                .text_size(22)
                                .line_height(28)
                                .text_color(skin.title());
                            kit::chip(ui, &brand::version_tag(), ChipTone::Accent, skin);
                        });
                        ui.text(format!("{} · 支持 U 盘与 ISO 镜像制作", brand::PRODUCT_TAGLINE))
                            .text_size(12)
                            .text_color(skin.t60());
                    });
                });
                kit::divider(ui, skin);
                ui.row().w_fill().items_center().justify_between().children(|ui| {
                    ui.text(format!("许可证 {} · 构建 {}", brand::LICENSE_NAME, brand::BUILD))
                        .text_size(12)
                        .text_color(skin.t50());
                    ui.row().items_center().gap(10).children(|ui| {
                        if kit::action_inline(ui, "许可协议", Some(Glyph::Doc), BtnKind::Regular, true, skin) {
                            out.push(Action::Core(Core::OpenLicense));
                        }
                        if kit::action_inline(ui, "开源仓库", Some(Glyph::Github), BtnKind::Primary, true, skin) {
                            out.push(Action::Core(Core::OpenRepository));
                        }
                    });
                });
            });

            kit::section(ui, "社区与支持", skin);
            kit::card(ui, skin).children(|ui| {
                link_setting_row(ui, Glyph::Globe, "官方网站", "产品主页，版本公告与使用说明", skin, Core::OpenOfficialSite, out);
                kit::divider(ui, skin);
                link_setting_row(ui, Glyph::Github, "问题反馈", "遇到 Bug 或有建议，到 GitHub Issues 提交", skin, Core::OpenIssues, out);
                kit::divider(ui, skin);
                link_setting_row(ui, Glyph::Bilibili, "哔哩哔哩", "PanDa Tech 视频频道，制作教程与更新演示", skin, Core::OpenBilibili, out);
            });

            ui.text(format!("构建环境 · {}", os::environment_summary()))
                .text_size(12)
                .text_color(skin.t50())
                .w_fill();
        }
        AboutTab::Sponsor => {
            kit::section(ui, "支持开发", skin);
            kit::card(ui, skin).children(|ui| {
                ui.container(Style::row().w_fill().items_center().gap(16)).children(|ui| {
                    ui.container(
                        Style::row()
                            .size(52, 52)
                            .rounded(26.0)
                            .bg(skin.caution_tint(0.14))
                            .items_center()
                            .justify_center(),
                    )
                    .children(|ui| kit::icon(ui, Glyph::Heart, 24.0, skin.caution()));
                    ui.column().w_fill().gap(4).children(|ui| {
                        ui.text("请作者喝杯咖啡").text_size(16).text_color(skin.title());
                        ui.text("持续免费开源维护，赞助完全自愿，不影响任何功能与制作结果。")
                            .text_size(12)
                            .text_color(skin.t60());
                    });
                });
                kit::divider(ui, skin);
                let enabled = !brand::DONATE_URL.is_empty();
                ui.row().w_fill().items_center().justify_between().children(|ui| {
                    ui.text(if enabled { "感谢每一份自愿的支持" } else { "赞助渠道暂未开放，欢迎用右侧方式支持" })
                        .text_size(12)
                        .text_color(skin.t60());
                    if kit::action(ui, "前往赞助", Some(Glyph::Heart), BtnKind::Primary, BtnWidth::Fixed(150.0), enabled, skin) {
                        out.push(Action::Core(Core::OpenDonate));
                    }
                });
            });

            kit::section(ui, "不花钱的支持方式", skin);
            kit::card(ui, skin).children(|ui| {
                link_setting_row(ui, Glyph::Github, "GitHub 仓库", "给开源项目点个 Star，或关注后续版本更新", skin, Core::OpenRepository, out);
                kit::divider(ui, skin);
                link_setting_row(ui, Glyph::Bilibili, "哔哩哔哩", "关注频道，获取制作教程与新版本动态", skin, Core::OpenBilibili, out);
            });
        }
    }
}

fn link_setting_row(ui: &mut Ui<'_>, glyph: Glyph, title: &str, desc: &str, skin: Skin, msg: Core, out: &mut Vec<Action>) {
    kit::setting_row(ui, Some(glyph), title, desc, skin, |ui| {
        if kit::action_inline(ui, "打开", Some(Glyph::External), BtnKind::Regular, true, skin) {
            out.push(Action::Core(msg));
        }
    });
}

// ---------------------------------------------------------------------------
// Custom PE pages
// ---------------------------------------------------------------------------

pub fn custom_body(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    let c = &app.session.custom;
    match app.custom_view {
        CustomView::Closed => {}
        CustomView::Home => custom_home(ui, c, skin, out),
        CustomView::Menu => custom_menu(ui, c, skin, out),
        CustomView::Taskbar => {
            kit::card(ui, skin).children(|ui| {
                kit::toggle_row(ui, None, "图标居中", "关掉就靠左，和旧版一样", c.taskbar.centered, skin, out, |_| Action::Custom(CustomEdit::TaskbarCentered));
                kit::divider(ui, skin);
                kit::toggle_row(ui, None, "通知区域", "时钟、音量与网络这一块", c.taskbar.tray, skin, out, |_| Action::Custom(CustomEdit::TaskbarTray));
                kit::divider(ui, skin);
                kit::toggle_row(ui, None, "锁定任务栏", "锁定后不能拖动，PE 里一般锁着", c.taskbar.locked, skin, out, |_| Action::Custom(CustomEdit::TaskbarLocked));
            });
            kit::card(ui, skin).children(|ui| {
                ui.text("三处都写进 StartAllBack 的注册表").text_size(12).text_color(skin.t60()).w_fill();
            });
        }
        CustomView::Explorer => {
            kit::card(ui, skin).children(|ui| {
                kit::setting_row(ui, Some(Glyph::Folder), "新窗口样式", "按外观挑一个，与装的 Windows 版本无关", skin, |ui| {
                    let mut current = c.explorer;
                    let options: Vec<(ExplorerStyle, &'static str)> = ExplorerStyle::ALL.iter().map(|(label, value)| (*value, *label)).collect();
                    if ui.select(&mut current, &options).w(180).changed() {
                        out.push(Action::Custom(CustomEdit::Explorer(current)));
                    }
                });
                kit::divider(ui, skin);
                kit::toggle_row(ui, None, "显示回收站", "与主页那个开关是同一件事", c.recycle, skin, out, |_| Action::Custom(CustomEdit::Recycle));
            });
            kit::card(ui, skin).children(|ui| {
                ui.text(format!("样式：{} · 资源管理器不跟深浅走：PE 里的外壳还带着自己的标题栏", c.explorer_label()))
                    .text_size(12)
                    .text_color(skin.t60())
                    .w_fill();
            });
        }
        CustomView::Tools => {
            kit::card(ui, skin).children(|ui| {
                for (i, group) in TOOL_GROUPS.iter().enumerate() {
                    if i > 0 { kit::divider(ui, skin); }
                    let on = c.tools.get(i).copied().unwrap_or(true);
                    let title = format!("{} · {} 项", group.name, group.count);
                    let desc = format!("Shortcuts.ini 的 [{}] 段", group.source);
                    kit::toggle_row(ui, None, &title, &desc, on, skin, out, move |_| Action::Custom(CustomEdit::Tool(i)));
                }
            });
            kit::card(ui, skin).children(|ui| {
                ui.text("路径在制作时逐个核对：源文件不在的那一条不建快捷方式，也不会在核心里留一个点不开的图标。")
                    .text_size(12).text_color(skin.t60()).w_fill();
            });
        }
        CustomView::Boot => {
            kit::card(ui, skin).children(|ui| {
                kit::toggle_row(ui, None, "F7 理顺盘符", "After.ini · 开机把盘符按物理顺序排一遍", c.boot.fix_letters, skin, out, |_| Action::Custom(CustomEdit::BootFixLetters));
                kit::divider(ui, skin);
                kit::toggle_row(ui, None, "Alt+D 打开硬件信息", "After.ini · 热键", c.boot.hotkey_hardware, skin, out, |_| Action::Custom(CustomEdit::BootHotkey));
                kit::divider(ui, skin);
                kit::toggle_row(ui, None, "固定到开始菜单", "PinTo.ini · 资源管理器、截图、分区工具等五项", c.boot.pin_tools, skin, out, |_| Action::Custom(CustomEdit::BootPin));
                kit::divider(ui, skin);
                kit::toggle_row(ui, None, "开机拉起服务", "Tasks\\System.ini · SERV 列表", c.boot.tasks, skin, out, |_| Action::Custom(CustomEdit::BootTasks));
                kit::divider(ui, skin);
                let bt_desc = format!("BootText.ini · {}pt {} {} · x={} y={}", c.boot_text.size, c.boot_text.font, c.boot_text.color, c.boot_text.x, c.boot_text.y);
                kit::toggle_row(ui, None, "启动文字", &bt_desc, c.boot.boot_text, skin, out, |_| Action::Custom(CustomEdit::BootText));
            });
            kit::card(ui, skin).children(|ui| {
                ui.text("六个 ini 都在覆盖层的 Setup 下；这里改的是它们的内容，不是换文件。改动写回内核，重启即生效。")
                    .text_size(12).text_color(skin.t60()).w_fill();
            });
        }
        CustomView::Registry => {
            kit::card(ui, skin).children(|ui| {
                for (i, slot) in c.registry.iter().enumerate() {
                    if i > 0 { kit::divider(ui, skin); }
                    let file = slot.file.clone();
                    let hive = slot.hive;
                    let hint = match hive {
                        Hive::Skip => "这次不导入".to_string(),
                        _ => format!("→ HKLM\\{}", hive.mount_point().unwrap_or_default()),
                    };
                    kit::setting_row(ui, None, &file, &hint, skin, |ui| {
                        let mut current = hive;
                        let options: Vec<(Hive, &'static str)> = Hive::ALL.iter().map(|(label, h)| (*h, *label)).collect();
                        if ui.select(&mut current, &options).w(150).changed() {
                            out.push(Action::Custom(CustomEdit::Hive(i, current)));
                        }
                    });
                }
            });
            kit::card(ui, skin).children(|ui| {
                ui.text("HKLM\\SOFTWARE → HKLM\\Tmp_SOFTWARE\nHKU\\.DEFAULT → HKU\\Tmp_DEFAULT\nHKLM\\SYSTEM → HKLM\\Tmp_SYSTEM")
                    .text_size(12).text_color(skin.t60()).w_fill();
                ui.text("源文件一个字节不动：导入那一刻才把键名换成 Tmp_，灌完卸载临时 hive。")
                    .text_size(12).text_color(skin.t40()).w_fill();
            });
        }
        CustomView::Drivers => {
            kit::card(ui, skin).children(|ui| {
                for (i, (name, mib)) in DRIVER_PACKS.iter().enumerate() {
                    if i > 0 { kit::divider(ui, skin); }
                    let on = c.drivers.get(i).copied().unwrap_or(true);
                    let title = format!("{name}（{mib} MB 驱动量）");
                    kit::toggle_row(ui, Some(Glyph::Install), &title, "解到临时目录再逐个 Add-Driver", on, skin, out, move |_| Action::Custom(CustomEdit::Driver(i)));
                }
            });
            kit::card(ui, skin).children(|ui| {
                kit::section(ui, "内核里已有", skin);
                for (class, vendor, inf, essential) in BUILTIN_DRIVERS {
                    ui.container(Style::row().w_fill().h(36).items_center().gap(GAP_INLINE)).children(|ui| {
                        ui.container(Style::column().w_fill().gap(2)).children(|ui| {
                            ui.text(format!("{vendor} · {class}")).text_size(13).text_color(skin.t90()).truncate();
                            ui.text(inf).text_size(11).text_color(skin.t40());
                        });
                        if essential {
                            kit::chip(ui, "必需", ChipTone::Caution, skin);
                        } else {
                            kit::chip(ui, "可删", ChipTone::Plain, skin);
                        }
                    });
                }
            });
        }
    }
}

fn custom_home(ui: &mut Ui<'_>, c: &custom::Custom, skin: Skin, out: &mut Vec<Action>) {
    match kernel::probe() {
        Some(k) => {
            kit::list_row(ui, Glyph::Drive, "Data\\wim\\boot.wim", format!("Windows 11 PE 网络版 · {} MB", k.mib()), false, skin, |ui| {
                kit::chip(ui, "已就位", ChipTone::Ready, skin);
            });
        }
        None => {
            kit::list_row(ui, Glyph::Drive, "Data\\wim\\boot.wim", "Windows 11 PE 网络版 · 还没有内核", false, skin, |ui| {
                kit::chip(ui, "未就位", ChipTone::Caution, skin);
                if kit::action_inline(ui, "在线获取", Some(Glyph::Export), BtnKind::Primary, true, skin) {
                    out.push(Action::Core(Core::Begin(JobKind::FetchKernel)));
                }
            });
        }
    }

    if kit::list_row(ui, Glyph::Panel, "开始菜单设置", "开始菜单 · 任务栏 · 资源管理器", true, skin, |ui| {
        if kit::action_inline(ui, "打开", Some(Glyph::Forward), BtnKind::Plain, true, skin) {
            out.push(Action::CustomView(CustomView::Menu));
        }
    }) {
        out.push(Action::CustomView(CustomView::Menu));
    }

    kit::card(ui, skin).children(|ui| {
        kit::section(ui, "系统功能", skin);
        kit::setting_row(ui, Some(Glyph::Doc), "HRime 输入法", &format!("{} · PE 里直接打中文", c.scheme.label()), skin, |ui| {
            let mut scheme = c.scheme;
            let opts: Vec<(Scheme, &str)> = Scheme::ALL.iter().map(|(l, v)| (*v, *l)).collect();
            if ui.select(&mut scheme, &opts).w(140).changed() {
                out.push(Action::Custom(CustomEdit::Scheme(scheme)));
            }
        });
        kit::divider(ui, skin);
        // Four switches in a balanced 2x2 grid with fixed-height cells so every
        // switch on the same side shares one vertical line.
        ui.row().w_fill().gap(18).items_center().children(|ui| {
            ui.container(Style::column().w_fill().h(52).justify_center()).children(|ui| {
                kit::toggle_row(ui, Some(Glyph::Bolt), "PowerShell 7", "绿色版 · 文件关联一起写进内核", c.ps, skin, out, |_| Action::Custom(CustomEdit::Ps));
            });
            ui.container(Style::column().w_fill().h(52).justify_center()).children(|ui| {
                kit::toggle_row(ui, Some(Glyph::Trash), "显示回收站", "PE 桌面上的系统图标只剩它一个", c.recycle, skin, out, |_| Action::Custom(CustomEdit::Recycle));
            });
        });
        ui.row().w_fill().gap(18).items_center().children(|ui| {
            ui.container(Style::column().w_fill().h(52).justify_center()).children(|ui| {
                kit::toggle_row(ui, Some(Glyph::Panel), "屏幕键盘", "只在触屏设备上加载 · 无触控不进自启", c.keyboard, skin, out, |_| Action::Custom(CustomEdit::Keyboard));
            });
            ui.container(Style::column().w_fill().h(52).justify_center()).children(|ui| {
                kit::toggle_row(ui, Some(Glyph::Info), "硬件信息", "HSpec 面板 · 桌面右下角常驻", c.hardware, skin, out, |_| Action::Custom(CustomEdit::Hardware));
            });
        });
    });

    let cells = [
        [(Glyph::Folder, "自定义工具", format!("{TOOL_TOTAL} 项 · 缺文件的自动隐藏"), CustomView::Tools),
         (Glyph::Clock, "启动配置", "6 个 ini · 热键与固定项".to_string(), CustomView::Boot),
         (Glyph::Doc, "注册表", "5 个 .reg · 离线导入".to_string(), CustomView::Registry)],
        [(Glyph::Drive, "驱动", "2 个包 · 按需带上".to_string(), CustomView::Drivers),
         (Glyph::Panel, "任务栏", "居中 · 通知区域 · 锁定".to_string(), CustomView::Taskbar),
         (Glyph::FolderOpen, "资源管理器", "新窗口样式 · 桌面图标".to_string(), CustomView::Explorer)],
    ];
    for row_cells in cells {
        ui.row().w_fill().gap(GAP_CARD_H).items_stretch().children(|ui| {
            for (g, title, detail, view) in row_cells {
                ui.container(Style::column().w_fill()).children(|ui| {
                    if kit::quick_card(ui, g, title, &detail, skin) {
                        out.push(Action::CustomView(view));
                    }
                });
            }
        });
    }
}

fn custom_menu(ui: &mut Ui<'_>, c: &custom::Custom, skin: Skin, out: &mut Vec<Action>) {
    kit::card(ui, skin).children(|ui| {
        kit::section(ui, "外观与颜色", skin);
        kit::field(ui, "深浅", Some("只控任务栏与开始菜单，资源管理器不跟着走"), skin, |ui| {
            let opts: Vec<(Shade, &str)> = Shade::ALL.iter().map(|(l, v)| (*v, *l)).collect();
            if let Some(v) = kit::segmented(ui, &opts, c.shade, false, skin) {
                out.push(Action::Custom(CustomEdit::Shade(v)));
            }
        });
        kit::divider(ui, skin);
        kit::field(ui, "开始菜单颜色", Some(&format!("色相 {:.0}°", c.hue)), skin, |ui| {
            let mut hue = c.hue;
            if ui.slider(&mut hue, 0.0..=359.0f32).step(1.0).w_fill().changed() {
                out.push(Action::Custom(CustomEdit::Hue(hue)));
            }
        });
    });

    kit::card(ui, skin).children(|ui| {
        kit::toggle_row(ui, None, "网络项", "开始菜单右侧那个网络按钮", c.menu.network, skin, out, |_| Action::Custom(CustomEdit::MenuNetwork));
        kit::divider(ui, skin);
        kit::toggle_row(ui, None, "映射硬盘", "「此电脑」指向硬盘上的 Windows，多系统取 C 盘", c.menu.map_drive, skin, out, |_| Action::Custom(CustomEdit::MenuMapDrive));
        kit::divider(ui, skin);
        kit::toggle_row(ui, None, "自定义文件夹", "在开始菜单里放一个自己的入口", c.menu.custom_folder, skin, out, |_| Action::Custom(CustomEdit::MenuFolder));
        kit::divider(ui, skin);
        kit::toggle_row(ui, None, "开始徽标", "显示开始按钮上的徽标", c.menu.badge, skin, out, |_| Action::Custom(CustomEdit::MenuBadge));
    });
}

// ---------------------------------------------------------------------------
// Job progress / result screens (old pages.rs layouts)
// ---------------------------------------------------------------------------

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
        JobKind::Customize => Glyph::Palette,
        JobKind::FetchKernel => Glyph::Export,
    }
}

fn confirm_glyph(job: JobKind) -> (Glyph, bool) {
    match job {
        JobKind::Create | JobKind::Restore | JobKind::LocalUninstall => (Glyph::Warn, true),
        JobKind::Upgrade | JobKind::VentoyUpdate | JobKind::Repair | JobKind::LocalUpgrade => (Glyph::ArrowUp, false),
        JobKind::BuildIso => (Glyph::Install, false),
        JobKind::Simulate => (Glyph::Play, false),
        JobKind::LocalInstall => (Glyph::Power, false),
        JobKind::LocalReboot => (Glyph::Retry, false),
        JobKind::Customize => (Glyph::Palette, false),
        JobKind::FetchKernel => (Glyph::Export, false),
    }
}

fn dialog_icon(ui: &mut Ui<'_>, glyph: Glyph, warning: bool, skin: Skin) {
    let colour = if warning { skin.caution() } else { skin.primary() };
    ui.container(
        Style::row()
            .size(metrics::DIALOG_ICON, metrics::DIALOG_ICON)
            .rounded(metrics::DIALOG_ICON / 2.0)
            .bg(if warning { skin.caution_tint(0.16) } else { skin.on_card(0.14) })
            .items_center()
            .justify_center(),
    )
    .children(|ui| kit::icon(ui, glyph, 26.0, colour));
}

pub fn running(ui: &mut Ui<'_>, r: &Running, skin: Skin, _out: &mut Vec<Action>) {
    ui.column().w_fill().gap(14).pt(8).children(|ui| {
        ui.column().w_fill().gap(6).children(|ui| {
            ui.text(pandape_maker_core::model::MAKING_HEADLINE).text_size(26).text_color(skin.t90());
            ui.text(pandape_maker_core::model::MAKING_NOTE).text_size(13).text_color(skin.t60());
        });

        kit::card(ui, skin).children(|ui| {
            ui.container(Style::row().w_fill().items_center().gap(16)).children(|ui| {
                ui.container(
                    Style::row()
                        .size(metrics::JOB_TILE, metrics::JOB_TILE)
                        .items_center()
                        .justify_center()
                        .bg(skin.primary())
                        .rounded(skin.radius(14.0)),
                )
                .children(|ui| kit::icon(ui, job_glyph(r.job), metrics::JOB_GLYPH, skin.on_primary()));

                ui.container(Style::column().w_fill().gap(3)).children(|ui| {
                    ui.text(r.job.progress_title()).text_size(metrics::JOB_TITLE).text_color(skin.t90()).w_fill();
                    let facts: Vec<String> = r.params.iter().map(|(_, v)| v.clone()).collect();
                    ui.text(facts.join(META_SEP)).text_size(12).text_color(skin.t50()).w_fill().truncate();
                });
                ui.text(format!("{}%", (r.percent * 100.0).round() as i32))
                    .text_size(metrics::JOB_PERCENT)
                    .text_color(skin.primary());
            });

            ui.container(Style::column().w_fill().gap(6)).children(|ui| {
                kit::progress(ui, r.percent, skin);
            });

            ui.row().w_fill().items_center().gap(GAP_ROW).children(|ui| {
                ui.text(r.remaining.clone()).text_size(13).text_color(skin.t60()).w_fill().truncate();
            });

            kit::divider(ui, skin);
            for (label, value) in &r.params {
                ui.container(Style::row().w_fill().h(28).items_center().gap(16)).children(|ui| {
                    ui.text(label).text_size(13).text_color(skin.t60()).w(140);
                    ui.text(value).text_size(13).text_color(skin.text()).w_fill().truncate();
                });
            }
        });
    });
}

pub fn done(ui: &mut Ui<'_>, d: &Finished, skin: Skin, out: &mut Vec<Action>) {
    ui.column().w_fill().h_fill().items_center().justify_center().children(|ui| {
        ui.container(
            Style::column()
                .w(560)
                .p(32)
                .gap(12)
                .items_center()
                .bg(skin.card())
                .rounded(card_radius(skin)),
        )
        .children(|ui| {
            ui.container(
                Style::row()
                    .size(metrics::DONE_RING + 16.0, metrics::DONE_RING + 16.0)
                    .rounded((metrics::DONE_RING + 16.0) / 2.0)
                    .bg(skin.success_tint(0.16))
                    .items_center()
                    .justify_center(),
            )
            .children(|ui| {
                ui.container(
                    Style::row()
                        .size(metrics::DONE_RING, metrics::DONE_RING)
                        .rounded(metrics::DONE_RING / 2.0)
                        .bg(skin.success())
                        .items_center()
                        .justify_center(),
                )
                .children(|ui| kit::icon(ui, Glyph::Check, 40.0, Color::hex(0xFFFFFF)));
            });

            ui.text(&d.title).text_size(24).text_color(skin.title()).w_fill().text_align(Align::Center);
            ui.text(&d.description).text_size(14).text_color(skin.t60()).w_fill().text_align(Align::Center);

            if !d.badges.is_empty() {
                ui.row().justify_center().items_center().gap(GAP_INLINE).flex_wrap().children(|ui| {
                    for badge in &d.badges {
                        kit::pill(ui, badge, true, skin);
                    }
                });
            }

            ui.row().w_fill().pt(4).children(|ui| {
                if kit::action(ui, "返回主页", None, BtnKind::Primary, BtnWidth::Fill, true, skin) {
                    out.push(Action::Core(Core::BackToPage));
                }
            });
        });
    });
}

pub fn failed(ui: &mut Ui<'_>, b: &Broken, skin: Skin, out: &mut Vec<Action>) {
    let failure = &b.failure;
    ui.column().w_fill().items_center().py(12).children(|ui| {
        ui.container(Style::column().w(560).gap(14).items_center()).children(|ui| {
            ui.container(Style::row().size(metrics::FAIL_RING, metrics::FAIL_RING).rounded(metrics::FAIL_RING / 2.0).bg(skin.caution_tint(0.14)).items_center().justify_center())
                .children(|ui| kit::icon(ui, Glyph::Warn, 34.0, skin.caution()));
            ui.text(b.job.failure_title()).text_size(24).text_color(skin.title()).w_fill().text_align(Align::Center);
            ui.row().items_center().gap(GAP_INLINE).children(|ui| {
                kit::code_pill(ui, failure.code(), true, skin);
                if let Some(badge) = failure.win32_badge() {
                    kit::code_pill(ui, &format!("系统错误 {badge}"), false, skin);
                }
            });

            ui.container(Style::column().w_fill().p(16).gap(10).bg(skin.regular()).rounded(skin.radius(12.0))).children(|ui| {
                let stage = format!("失败阶段 {}", failure.def.stage.label());
                let target = failure.context.target.clone().unwrap_or_else(|| "目标对象未知".to_string());
                let at = failure.context.at.clone().unwrap_or_else(|| "发生时间未知".to_string());
                ui.text(format!("{stage}{META_SEP}{target}{META_SEP}{at}")).text_size(12).text_color(skin.t50()).w_fill();
                kit::divider(ui, skin);
                ui.text("错误原因").text_size(13).font_semibold().text_color(skin.text());
                for reason in failure.def.why {
                    ui.text(format!("· {reason}")).text_size(13).text_color(skin.t75()).w_fill();
                }
                ui.text("处理建议").text_size(13).font_semibold().text_color(skin.text());
                for fix in failure.def.fix {
                    ui.text(format!("· {fix}")).text_size(13).text_color(skin.t75()).w_fill();
                }
                if let Some(detail) = &failure.context.detail {
                    kit::divider(ui, skin);
                    ui.text(detail).text_size(12).text_color(skin.t60()).w_fill().line_clamp(6);
                }
            });

            ui.row().w_fill().gap(10).justify_center().children(|ui| {
                if kit::action(ui, "复制错误码", Some(Glyph::Copy), BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                    out.push(Action::Core(Core::CopyErrorCode));
                }
                if kit::action(ui, "导出日志", Some(Glyph::Export), BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                    out.push(Action::Core(Core::ExportLog));
                }
                if kit::action(ui, "返回上一页", Some(Glyph::Back), BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                    out.push(Action::Core(Core::BackToPage));
                }
                if kit::action(ui, "重试", None, BtnKind::Primary, BtnWidth::Shrink, true, skin) {
                    out.push(Action::Core(Core::Retry));
                }
            });
        });
    });
}

// ---------------------------------------------------------------------------
// Custom dialog panel (inside our 520px centered card; no CPUI title bar)
// ---------------------------------------------------------------------------

pub fn dialog_panel(ui: &mut Ui<'_>, dialog: &Dialog, skin: Skin, out: &mut Vec<Action>) {
    match dialog {
        Dialog::Confirm(c) => confirm_panel(ui, c, skin, out),
        Dialog::Notice(n) => {
            ui.column().w_fill().gap(10).items_center().children(|ui| {
                dialog_icon(ui, if n.is_warning { Glyph::Warn } else { Glyph::Info }, n.is_warning, skin);
                ui.text(&n.title).text_size(20).text_color(skin.title()).w_fill().text_align(Align::Center);
                ui.text(&n.message).text_size(13).text_color(skin.t75()).w_fill().text_align(Align::Center);
                kit::divider(ui, skin);
                if kit::action(ui, "确定", None, if n.is_warning { BtnKind::Danger } else { BtnKind::Primary }, BtnWidth::Fill, true, skin) {
                    out.push(Action::Core(Core::DismissDialog));
                }
            });
        }
        Dialog::Options(o) => {
            ui.column().w_fill().gap(10).items_center().children(|ui| {
                dialog_icon(ui, Glyph::Info, false, skin);
                ui.text(&o.title).text_size(20).text_color(skin.title()).w_fill().text_align(Align::Center);
                ui.text(&o.message).text_size(13).text_color(skin.t75()).w_fill().text_align(Align::Center);
                for (index, (label, outcome)) in o.options.iter().enumerate() {
                    let glyph = match outcome {
                        pandape_maker_core::session::Outcome::Simulate(mode) => match mode {
                            pandape_maker_core::qemu::BootMode::Bios => Glyph::Drive,
                            _ => Glyph::Disc,
                        },
                        pandape_maker_core::session::Outcome::Job(_) => Glyph::ArrowUp,
                    };
                    if kit::action(ui, label.as_str(), Some(glyph), BtnKind::Regular, BtnWidth::Fill, true, skin) {
                        out.push(Action::Core(Core::Choose(index)));
                    }
                }
                kit::divider(ui, skin);
                if kit::action(ui, "取消", None, BtnKind::Plain, BtnWidth::Fill, true, skin) {
                    out.push(Action::Core(Core::DismissDialog));
                }
            });
        }
    }
}

fn confirm_panel(ui: &mut Ui<'_>, c: &Confirm, skin: Skin, out: &mut Vec<Action>) {
    let (glyph, warning) = confirm_glyph(c.job);
    ui.column().w_fill().gap(10).items_center().children(|ui| {
        dialog_icon(ui, glyph, warning, skin);
        ui.text(&c.title).text_size(20).text_color(skin.title()).w_fill().text_align(Align::Center);
        ui.text(&c.description).text_size(13).text_color(skin.t75()).w_fill().text_align(Align::Center);

        if let Some(target) = &c.target {
            ui.container(Style::row().w_fill().justify_center()).children(|ui| {
                ui.container(Style::row().px(10).py(6).bg(skin.regular()).rounded(skin.radius(8.0))).children(|ui| {
                    ui.text(target).text_size(12).text_color(skin.text()).mono();
                });
            });
        }

        if let Some(extra) = &c.extra {
            kit::setting_row(ui, None, extra, "", skin, |ui| {
                if kit::switch(ui, c.extra_on, skin, "dialog_extra") {
                    out.push(Action::Core(Core::ToggleExtraConfig));
                }
            });
        }

        if let Some(warning) = &c.warning {
            kit::notice_strip(ui, warning, skin);
        }

        kit::divider(ui, skin);
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            ui.container(Style::column().w_fill()).children(|ui| {
                if kit::action(ui, "取消", None, BtnKind::Regular, BtnWidth::Fill, true, skin) {
                    out.push(Action::Core(Core::DismissDialog));
                }
            });
            ui.container(Style::column().w_fill()).children(|ui| {
                let waiting = c.is_waiting();
                let tone = if waiting {
                    BtnKind::Regular
                } else if c.job.is_destructive() {
                    BtnKind::Danger
                } else {
                    BtnKind::Primary
                };
                if kit::action(ui, &c.job.confirm_title(), None, tone, BtnWidth::Fill, !waiting, skin) {
                    out.push(Action::Core(Core::Confirmed));
                }
            });
        });
        let cd = c.countdown_text();
        if !cd.is_empty() {
            ui.text(cd).text_size(12).text_color(skin.t50()).w_fill().text_align(Align::Center);
        }
    });
}
