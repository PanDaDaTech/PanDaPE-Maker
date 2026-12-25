//! CPUI views. Every function here reads `&PandaApp` and pushes intent into
//! `out`; nothing mutates application state mid-frame, which keeps layout and
//! dialog callbacks borrow-free.

use cpui::{IconName, Style, Ui};

use panda_core::brand;
use panda_core::custom::{
    self, Hive, Scheme, Shade, ExplorerStyle, BUILTIN_DRIVERS, DRIVER_PACKS, TOOL_GROUPS, TOOL_TOTAL,
};
use panda_core::model::{
    BootPlan, BootType, CertPlan, ChecksumAlgorithm, FsType, JobKind, LogLevel, LogLimitMb,
    NoticeTimeout, PartitionMode, Section, SettingsGroup, SidebarStyle, ThemeMode, ToastKind,
};
use panda_core::partition::{
    EFI_SIZE_MAX_MIB, EFI_SIZE_MIN_MIB, EFI_SIZE_STEP_MIB,
};
use panda_core::session::{
    Broken, Confirm, Dialog, Finished, Message as Core, Running,
};
use panda_core::tokens::{MAX_CORNER_SCALE, PRESET_HUES, RADIUS_LARGE, metrics};
use panda_core::{kernel, local, os};

use crate::app::{AboutTab, Action, CustomEdit, CustomView, PandaApp};
use crate::icons::Glyph;
use crate::kit::{self, GAP_INLINE, GAP_ROW, GAP_SECTION};
use crate::theme::Skin;

// ---------------------------------------------------------------------------
// Header & footer chrome
// ---------------------------------------------------------------------------

pub fn page_header(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    if app.session.screen != panda_core::session::Screen::Idle {
        return;
    }

    ui.row()
        .w_fill()
        .min_h(48)
        .items_center()
        .gap(kit::GAP_ROW)
        .children(|ui| {
            if app.can_go_back() {
                let back = ui
                    .button("")
                    .icon(Glyph::Back.icon())
                    .ghost()
                    .icon_only()
                    .tooltip("返回");
                if back.clicked() {
                    out.push(Action::Back);
                }
            }

            if app.custom_view != CustomView::Closed {
                icon_tile(ui, custom_glyph(app.custom_view), skin);
                ui.column().gap(2).children(|ui| {
                    ui.text("自定义 PE").text_size(20).font_semibold().text_color(skin.title());
                    ui.text(custom_subtitle(app.custom_view))
                        .text_size(12)
                        .text_color(skin.t60());
                });
                ui.spacer();
                if app.custom_view != CustomView::Home {
                    if ui.button("全部入口").ghost().small().icon(IconName::Home).w(110).clicked() {
                        out.push(Action::CustomView(CustomView::Home));
                    }
                }
                return;
            }

            let section = app.session.section;
            icon_tile(ui, section_glyph(section), skin);
            ui.column().gap(2).children(|ui| {
                ui.text(section.label())
                    .text_size(20)
                    .font_semibold()
                    .text_color(skin.title());
                let subtitle = section.subtitle();
                if !subtitle.is_empty() {
                    ui.text(subtitle).text_size(12).text_color(skin.t60());
                }
            });
        });
}

fn custom_glyph(view: CustomView) -> Glyph {
    match view {
        CustomView::Menu => Glyph::Palette,
        CustomView::Taskbar => Glyph::Panel,
        CustomView::Explorer => Glyph::FolderOpen,
        CustomView::Tools => Glyph::Panel,
        CustomView::Boot => Glyph::Bolt,
        CustomView::Registry => Glyph::Doc,
        CustomView::Drivers => Glyph::Drive,
        CustomView::Closed | CustomView::Home => Glyph::Palette,
    }
}

fn custom_subtitle(view: CustomView) -> &'static str {
    match view {
        CustomView::Closed | CustomView::Home => "开始菜单 · 任务栏 · 资源管理器 · 工具 · 驱动",
        CustomView::Menu => "开始菜单设置",
        CustomView::Taskbar => "任务栏布局与锁定",
        CustomView::Explorer => "资源管理器窗口样式与桌面图标",
        CustomView::Tools => "快捷方式分组",
        CustomView::Boot => "开机 ini 与热键配置",
        CustomView::Registry => "离线导入 .reg 的 hive 目标",
        CustomView::Drivers => "外置驱动包与内核自带驱动",
    }
}

fn section_glyph(section: Section) -> Glyph {
    match section {
        Section::Home => Glyph::Home,
        Section::Usb => Glyph::Usb,
        Section::Iso => Glyph::Disc,
        Section::Local => Glyph::Drive,
        Section::Settings => Glyph::Gear,
        Section::About => Glyph::Info,
    }
}

fn icon_tile(ui: &mut Ui<'_>, glyph: Glyph, skin: Skin) {
    ui.container(
        Style::row()
            .size(metrics::PAGE_ICON_TILE, metrics::PAGE_ICON_TILE)
            .rounded(skin.radius(10.0))
            .bg(skin.regular())
            .items_center()
            .justify_center(),
    )
    .children(|ui| kit::icon(ui, glyph, 19.0, skin.primary()));
}

pub fn footer_bar(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    if app.session.screen != panda_core::session::Screen::Idle {
        return;
    }

    if app.custom_view != CustomView::Closed {
        ui.row()
            .w_fill()
            .h(52)
            .px(4)
            .items_center()
            .justify_end()
            .gap(GAP_ROW)
            .children(|ui| {
                ui.text(format!(
                    "{} 项已启用 · 写入时一次生效",
                    app.session.custom.enabled()
                ))
                .text_size(12)
                .text_color(skin.t60());

                ui.spacer();

                let reset = ui
                    .button("还原默认")
                    .outline()
                    .w(120)
                    .icon(IconName::RotateCcw);
                if reset.clicked() {
                    out.push(Action::Custom(CustomEdit::Reset));
                }
                let save = ui
                    .button("保存到内核")
                    .primary()
                    .w(150)
                    .icon(IconName::Save);
                if save.clicked() {
                    out.push(Action::Custom(CustomEdit::Save));
                }
            });
        return;
    }

    let section = app.session.section;
    let show = matches!(section, Section::Usb | Section::Iso | Section::Local);
    if !show {
        return;
    }

    ui.row()
        .w_fill()
        .h(56)
        .px(4)
        .items_center()
        .justify_end()
        .gap(GAP_ROW)
        .children(|ui| match section {
            Section::Usb => {
                action_btn(ui, "模拟启动", Glyph::Play, false, 150, Core::Begin(JobKind::Simulate), out);
                action_btn(ui, "还原磁盘", Glyph::Rewind, false, 150, Core::Begin(JobKind::Restore), out);
                action_btn(ui, "免格升级", Glyph::ArrowUp, false, 150, Core::Begin(JobKind::Upgrade), out);
                action_btn(ui, "开始制作", Glyph::Play, true, 150, Core::Begin(JobKind::Create), out);
            }
            Section::Iso => {
                action_btn(ui, "模拟启动", Glyph::Play, false, 150, Core::Begin(JobKind::Simulate), out);
                action_btn(ui, "打开文件位置", Glyph::Folder, false, 170, Core::OpenOutputFolder, out);
                action_btn(ui, "生成 ISO", Glyph::Disc, true, 150, Core::Begin(JobKind::BuildIso), out);
            }
            Section::Local => {
                let installed = local_installed();
                action_btn_if(ui, "重启进入 PE", Glyph::Retry, false, 160, Core::Begin(JobKind::LocalReboot), installed, out);
                action_btn_if(ui, "卸载", Glyph::Trash, false, 130, Core::Begin(JobKind::LocalUninstall), installed, out);
                action_btn_if(ui, "升级", Glyph::ArrowUp, false, 130, Core::Begin(JobKind::LocalUpgrade), installed, out);
                action_btn(ui, "安装", Glyph::Install, true, 130, Core::Begin(JobKind::LocalInstall), out);
            }
            _ => {}
        });
}

fn action_btn(
    ui: &mut Ui<'_>,
    label: &str,
    glyph: Glyph,
    primary: bool,
    width: impl Into<cpui::Sizing>,
    msg: Core,
    out: &mut Vec<Action>,
) {
    action_btn_if(ui, label, glyph, primary, width, msg, true, out);
}

fn action_btn_if(
    ui: &mut Ui<'_>,
    label: &str,
    glyph: Glyph,
    primary: bool,
    width: impl Into<cpui::Sizing>,
    msg: Core,
    enabled: bool,
    out: &mut Vec<Action>,
) {
    let btn = if primary {
        ui.button(label).primary().icon(glyph.icon())
    } else {
        ui.button(label).outline().icon(glyph.icon())
    };
    if btn.w(width).disabled(!enabled).clicked() {
        out.push(Action::Core(msg));
    }
}

// ---------------------------------------------------------------------------
// Section pages
// ---------------------------------------------------------------------------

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

fn local_installed() -> bool {
    local::state_file(&local::default_install_directory()).is_file()
}

fn home(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    let session = &app.session;
    let prefs = &session.prefs;

    // Greeting / first-run banner.
    if session.shows_home_banner() {
        kit::card(ui, skin).children(|ui| {
            ui.text(session.greeting()).text_size(15).text_color(skin.t75());
            ui.text("制作专属于你的 PanDa PE 启动盘")
                .text_size(20)
                .font_semibold()
                .text_color(skin.title());
            ui.row().w_fill().gap(GAP_ROW).children(|ui| {
                ui.spacer();
                if ui.button("ISO 制作").outline().w(140).icon(Glyph::Disc.icon()).clicked() {
                    out.push(Action::Navigate(Section::Iso));
                }
                if ui.button("开始制作").primary().w(140).icon(Glyph::Usb.icon()).clicked() {
                    out.push(Action::Navigate(Section::Usb));
                }
            });
        });
    } else {
        ui.row().w_fill().px(4).items_center().h(28).children(|ui| {
            ui.text(session.greeting()).text_size(15).text_color(skin.t75());
        });
    }

    if session.shows_completed_card() {
        kit::card(ui, skin).children(|ui| {
            ui.row().w_fill().items_center().justify_between().children(|ui| {
                ui.text(format!("已完成 · {}", session.state.prepared_target))
                    .text_size(16)
                    .font_semibold()
                    .text_color(skin.title());
                kit::ready_chip(ui, "已就绪", skin);
            });
            ui.row().w_fill().gap(GAP_ROW).children(|ui| {
                if let Some(mode) = session.state.prepared_mode {
                    kit::chip(ui, mode.label(), skin.regular(), skin.content());
                }
                if let Some(cert) = session.state.prepared_cert {
                    kit::chip(ui, cert.badge(), skin.regular(), skin.content());
                }
                if !session.state.prepared_kernel.is_empty() {
                    ui.text(format!("内核 {}", session.state.prepared_kernel))
                        .text_size(12)
                        .text_color(skin.t60());
                }
            });
            ui.row().w_fill().gap(GAP_ROW).justify_end().children(|ui| {
                if ui.button("自定义外部配置").outline().icon(IconName::FolderOpen).w(170).clicked() {
                    out.push(Action::Core(Core::OpenExternalConfig));
                }
            });
        });
    }

    kit::section_title(ui, "当前设备", skin);
    kit::rows_card(ui, skin).children(|ui| {
        let current = session.selected_device().or_else(|| session.devices.first());
        match current {
            Some(device) => {
                let selected = session.selected_device().is_some();
                ui.row().w_fill().items_center().justify_between().gap(GAP_SECTION).children(|ui| {
                    ui.row().w_fill().items_center().gap(GAP_ROW).children(|ui| {
                        kit::icon(ui, Glyph::Usb, 22.0, skin.primary());
                        ui.column().gap(4).children(|ui| {
                            ui.text(device.display_name()).text_size(14).text_color(skin.text()).truncate();
                            ui.text(device.meta_text()).text_size(12).text_color(skin.t60());
                        });
                    });
                    ui.row().items_center().gap(GAP_INLINE).children(|ui| {
                        if selected {
                            kit::ready_chip(ui, "已就绪", skin);
                        }
                        if ui.button("刷新").outline().small().icon(IconName::Refresh).w(96).clicked() {
                            out.push(Action::Core(Core::RefreshDevices));
                        }
                    });
                });
            }
            None => {
                ui.text("未检测到可移动设备，请插入 U 盘后点击“刷新”")
                    .text_size(13)
                    .text_color(skin.t60());
                ui.row().w_fill().gap(GAP_ROW).children(|ui| {
                    ui.spacer();
                    if !prefs.show_all_devices {
                        if ui.button("显示所有设备").outline().small().w(130).clicked() {
                            out.push(Action::Core(Core::SetShowAllDevices(true)));
                        }
                    }
                    if ui.button("刷新").outline().small().icon(IconName::Refresh).w(96).clicked() {
                        out.push(Action::Core(Core::RefreshDevices));
                    }
                });
            }
        }
    });

    kit::section_title(ui, "快捷开始", skin);
    ui.row().w_fill().gap(GAP_SECTION).items_stretch().children(|ui| {
        if kit::tile(ui, Glyph::Usb, "U 盘制作", "写入物理 U 盘，支持多证书与多分区", skin, |_| {}) {
            out.push(Action::Navigate(Section::Usb));
        }
        if kit::tile(ui, Glyph::Disc, "ISO 制作", "不写物理设备，生成可引导 ISO", skin, |_| {}) {
            out.push(Action::Navigate(Section::Iso));
        }
        if kit::tile(ui, Glyph::Drive, "本地模式", "装到本机硬盘，开机菜单直接进 PE", skin, |_| {}) {
            out.push(Action::Navigate(Section::Local));
        }
    });

    kit::section_title(ui, "自定义 PE", skin);
    match kernel::probe() {
        Some(k) => {
            kit::card(ui, skin).children(|ui| {
                let (_, resp) = ui
                    .row()
                    .w_fill()
                    .h(44)
                    .items_center()
                    .justify_between()
                    .children_with_response(|ui| {
                        ui.row().w_fill().items_center().gap(GAP_ROW).children(|ui| {
                            kit::icon(ui, Glyph::Palette, 22.0, skin.primary());
                            ui.column().gap(4).children(|ui| {
                                ui.text("自定义 PE").text_size(14).text_color(skin.text());
                                ui.text(format!(
                                    "{} MB · 开始菜单 工具 驱动 注册表",
                                    k.mib()
                                ))
                                .text_size(12)
                                .text_color(skin.t60());
                            });
                        });
                        ui.row().items_center().gap(GAP_INLINE).children(|ui| {
                            ui.text("打开").text_size(13).text_color(skin.primary());
                            ui.icon(IconName::ChevronRight).size(16).text_color(skin.primary());
                        });
                    });
                if resp.hovered() {
                    ui.set_cursor(cpui::CursorIcon::Pointer);
                }
                if resp.clicked() {
                    out.push(Action::CustomView(CustomView::Home));
                }
            });
        }
        None => {
            kit::rows_card(ui, skin).children(|ui| {
                ui.row().w_fill().items_center().justify_between().gap(GAP_SECTION).children(|ui| {
                    ui.column().w_fill().gap(4).children(|ui| {
                        ui.text("未下载内核").text_size(14).text_color(skin.text());
                        ui.text("自定义要改的就是内核本身；先取一份，或者把 boot.wim 放进 data\\wim")
                            .text_size(12)
                            .text_color(skin.t60())
                            .w_fill();
                    });
                    ui.row().items_center().gap(GAP_INLINE).children(|ui| {
                        kit::chip(ui, "未就位", skin.caution_tint(0.14), skin.caution());
                        if ui.button("在线获取").primary().small().w(110).icon(IconName::Download).clicked() {
                            out.push(Action::Core(Core::Begin(JobKind::FetchKernel)));
                        }
                    });
                });
            });
        }
    }
}

fn usb(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    let session = &app.session;
    let prefs = &session.prefs;

    kit::section_title(ui, "目标设备", skin);
    kit::rows_card(ui, skin).children(|ui| {
        if session.devices.is_empty() {
            ui.text("未检测到可移动设备，请插入 U 盘后点击“刷新”重新扫描")
                .text_size(13)
                .text_color(skin.t60())
                .w_fill();
            ui.row().w_fill().gap(GAP_ROW).justify_end().children(|ui| {
                if !prefs.show_all_devices {
                    if ui.button("显示所有设备").outline().w(140).clicked() {
                        out.push(Action::Core(Core::SetShowAllDevices(true)));
                    }
                }
                if ui.button("刷新").outline().icon(IconName::Refresh).w(110).clicked() {
                    out.push(Action::Core(Core::RefreshDevices));
                }
            });
        } else {
            for (index, device) in session.devices.iter().enumerate() {
                let selected = session.selected == Some(index);
                let bg = if selected { skin.regular() } else { skin.card() };
                let meta = device.meta_text();
                let name = device.display_name();
                let chip_text = if selected { "已就绪" } else { "可制作" };

                let (_, resp) = ui
                    .row()
                    .w_fill()
                    .h(60)
                    .px(12)
                    .items_center()
                    .justify_between()
                    .rounded(skin.radius(10.0))
                    .bg(bg)
                    .when(!selected, |s| s.hover(|s| s.bg(skin.plain_hover())))
                    .children_with_response(|ui| {
                        ui.row().w_fill().items_center().gap(GAP_ROW).children(|ui| {
                            kit::icon(ui, Glyph::Usb, 20.0, if selected { skin.primary() } else { skin.t60() });
                            ui.column().gap(3).children(|ui| {
                                ui.text(name).text_size(14).text_color(skin.text()).truncate();
                                ui.text(meta).text_size(12).text_color(skin.t60());
                            });
                        });
                        ui.row().items_center().gap(GAP_INLINE).children(|ui| {
                            if selected {
                                kit::ready_chip(ui, chip_text, skin);
                            } else {
                                kit::chip(ui, chip_text, skin.regular(), skin.t75());
                            }
                        });
                    });
                if resp.hovered() {
                    ui.set_cursor(cpui::CursorIcon::Pointer);
                }
                if resp.clicked() {
                    out.push(Action::Core(Core::SelectDevice(index)));
                }
            }

            ui.row().w_fill().gap(GAP_ROW).justify_end().items_center().children(|ui| {
                if !prefs.show_all_devices {
                    if ui.button("显示所有设备").ghost().small().w(140).clicked() {
                        out.push(Action::Core(Core::SetShowAllDevices(true)));
                    }
                }
                if session.selected.is_some() {
                    if ui.button("更换设备").outline().small().w(120).clicked() {
                        out.push(Action::Core(Core::ChangeDevice));
                    }
                }
                if ui.button("刷新").outline().small().icon(IconName::Refresh).w(96).clicked() {
                    out.push(Action::Core(Core::RefreshDevices));
                }
            });
        }
    });

    kit::section_title(ui, "制作参数", skin);
    kit::rows_card(ui, skin).children(|ui| {
        // EFI 证书方案
        kit::field(ui, "EFI 证书方案", Some(prefs.cert_plan.hint()), skin, |ui| {
            let mut chosen = prefs.cert_plan;
            let changed = ui.segmented(&mut chosen).w_fill().children(|g| {
                for plan in CertPlan::ALL {
                    g.item(plan, plan.label());
                }
            });
            if changed {
                out.push(Action::Core(Core::SetCertPlan(chosen)));
            }
        });

        // 分区方案
        kit::field(ui, "分区方案", Some(prefs.partition_mode.hint()), skin, |ui| {
            let mut chosen = prefs.partition_mode;
            let changed = ui.segmented(&mut chosen).w_fill().children(|g| {
                for mode in PartitionMode::ALL {
                    g.item(mode, mode.label());
                }
            });
            if changed {
                out.push(Action::Core(Core::SetPartitionMode(chosen)));
            }
        });

        // 启动方案（多 EFI 卷时）
        if prefs.exposes_boot_plan() {
            let plan = prefs.effective_boot_plan();
            kit::field(ui, "启动方案", Some(plan.hint()), skin, |ui| {
                let mut chosen = plan;
                let changed = ui.segmented(&mut chosen).w_fill().children(|g| {
                    for p in BootPlan::ALL {
                        g.item(p, p.label());
                    }
                });
                if changed {
                    out.push(Action::Core(Core::SetBootPlan(chosen)));
                }
            });
        }

        // 引导方式
        if prefs.exposes_boot_type() {
            kit::field(ui, "引导方式", None, skin, |ui| {
                let mut chosen = prefs.boot_type;
                let changed = ui.segmented(&mut chosen).w_fill().children(|g| {
                    for b in BootType::ALL {
                        g.item(b, b.label());
                    }
                });
                if changed {
                    out.push(Action::Core(Core::SetBootType(chosen)));
                }
            });
        }

        // 文件系统
        if prefs.exposes_file_system() {
            let mode = prefs.partition_mode;
            let hint = if mode == PartitionMode::Single {
                "单分区固定使用 FAT32（UEFI 引导要求）"
            } else {
                ""
            };
            kit::field(ui, "文件系统", if hint.is_empty() { None } else { Some(hint) }, skin, |ui| {
                let mut chosen = prefs.effective_fs();
                let changed = ui.segmented(&mut chosen).w_fill().children(|g| {
                    if mode == PartitionMode::Single {
                        g.item(FsType::Fat32, FsType::Fat32.label());
                    } else {
                        for fs in FsType::ALL {
                            g.item(fs, fs.label());
                        }
                    }
                });
                if changed {
                    out.push(Action::Core(Core::SetFileSystem(chosen)));
                }
            });
        }

        // U 盘卷标
        let mut label = prefs.usb_label.clone();
        kit::field(
            ui,
            "U 盘卷标",
            Some("非 NTFS 数据分区的卷标不超过 11 字节（约 11 个英文字母或 5 个汉字）"),
            skin,
            |ui| {
                let changed = ui
                    .text_input(&mut label)
                    .placeholder("PanDaPE-USB")
                    .w(320)
                    .changed();
                if changed {
                    out.push(Action::Core(Core::SetUsbLabel(label)));
                }
            },
        );
    });
}

fn iso(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    let prefs = &app.session.prefs;

    kit::section_title(ui, "输出", skin);
    kit::rows_card(ui, skin).children(|ui| {
        kit::field(ui, "输出位置", None, skin, |ui| {
            ui.row().w_fill().items_center().gap(GAP_ROW).children(|ui| {
                let mut value = prefs.iso_output.clone();
                let changed = ui
                    .text_input(&mut value)
                    .placeholder("D:\\输出\\PanDaPE.iso")
                    .w_fill()
                    .changed();
                if changed {
                    out.push(Action::Core(Core::SetIsoOutput(value)));
                }
                if ui.button("浏览").outline().w(96).clicked() {
                    out.push(Action::BrowseIso);
                }
            });
        });
    });

    kit::section_title(ui, "制作参数", skin);
    kit::rows_card(ui, skin).children(|ui| {
        kit::field(ui, "ISO 卷标", None, skin, |ui| {
            let mut value = prefs.iso_label.clone();
            let changed = ui.text_input(&mut value).placeholder("PanDaPE-ISO").w(320).changed();
            if changed {
                out.push(Action::Core(Core::SetIsoLabel(value)));
            }
        });

        kit::toggle_row(
            ui,
            Some(Glyph::Shield),
            "2023 证书",
            "在 ISO 中启用 CA 2023 新证书签名链",
            prefs.iso_cert_2023,
            skin,
            out,
            |v| Action::Core(Core::SetIsoCert2023(v)),
        );
        kit::toggle_row(
            ui,
            Some(Glyph::Doc),
            "生成校验文件",
            "生成 ISO 的同时在同级目录写出校验和文件",
            prefs.iso_write_checksum,
            skin,
            out,
            |v| Action::Core(Core::SetIsoWriteChecksum(v)),
        );

        kit::field(ui, "校验算法", None, skin, |ui| {
            let mut chosen = prefs.iso_checksum;
            let changed = ui.segmented(&mut chosen).children(|g| {
                for alg in ChecksumAlgorithm::ALL {
                    g.item(alg, alg.label());
                }
            });
            if changed {
                out.push(Action::Core(Core::SetChecksum(chosen)));
            }
        });
    });
}

fn local_view(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    let prefs = &app.session.prefs;
    let installed = local_installed();

    kit::section_title(ui, "当前状态", skin);
    kit::rows_card(ui, skin).children(|ui| {
        ui.row().w_fill().items_center().justify_between().gap(GAP_SECTION).children(|ui| {
            ui.column().w_fill().gap(4).children(|ui| {
                let title = if installed {
                    format!("已安装 · {}", prefs.local_menu_name)
                } else {
                    "未安装".to_string()
                };
                ui.text(title).text_size(14).text_color(skin.text()).truncate();
                ui.text("启动方式: UEFI (系统引导)").text_size(12).text_color(skin.t60());
                if installed {
                    ui.text(format!("安装位置: {}", app.session.local_install_display()))
                        .text_size(12)
                        .text_color(skin.t60())
                        .w_fill();
                }
                if let Some(sig) = &app.session.signature {
                    ui.text(sig).text_size(12).text_color(skin.t60()).w_fill();
                }
            });
            ui.row().items_center().gap(GAP_INLINE).children(|ui| {
                if installed {
                    kit::chip(ui, "运行正常", skin.success_tint(0.16), skin.success());
                } else {
                    kit::chip(ui, "未安装", skin.on_card(0.12), skin.primary());
                }
                if ui.button("查询签名状态").outline().small().w(136).clicked() {
                    out.push(Action::Core(Core::QuerySignature));
                }
            });
        });
    });

    kit::section_title(ui, "PE 安装配置", skin);
    kit::rows_card(ui, skin).children(|ui| {
        kit::field(ui, "菜单名称", Some("写入启动菜单后显示的名称"), skin, |ui| {
            let mut value = prefs.local_menu_name.clone();
            let changed = ui.text_input(&mut value).placeholder("PanDa PE").w(320).changed();
            if changed {
                out.push(Action::Core(Core::SetLocalMenuName(value)));
            }
        });

        kit::field(ui, "等待时间", Some("开机菜单等待秒数，0 表示直接启动"), skin, |ui| {
            ui.row().w_fill().items_center().gap(GAP_ROW).children(|ui| {
                let mut secs = prefs.local_wait_seconds;
                let changed = ui.slider(&mut secs, 0u32..=30u32).step(1u32).w(240).changed();
                if changed {
                    out.push(Action::Core(Core::SetLocalWait(secs)));
                }
                ui.text(format!("{} 秒", prefs.local_wait_seconds))
                    .text_size(13)
                    .text_color(skin.t60());
            });
        });
    });
}

fn settings(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    let mut group = app.settings_group;
    let changed = ui.segmented(&mut group).w_fill().children(|g| {
        for item in SettingsGroup::ALL {
            g.item(item, item.label());
        }
    });
    if changed {
        out.push(Action::SettingsGroup(group));
    }

    let prefs = &app.session.prefs;

    match app.settings_group {
        SettingsGroup::General => {
            kit::rows_card(ui, skin).children(|ui| {
                let choices = prefs.engine_choices();
                let mut options: Vec<(Option<panda_core::model::Engine>, &'static str)> =
                    vec![(None, "自动")];
                for e in &choices {
                    options.push((Some(*e), e.label()));
                }
                let shown = prefs.engine.filter(|e| choices.contains(e));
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

                kit::setting_row(ui, Some(Glyph::Bolt), "制作方案", &hint, skin, |ui| {
                    let mut value = shown;
                    let changed = ui.select(&mut value, &options).w(200).changed();
                    if changed {
                        out.push(Action::Core(Core::SetEngine(value)));
                    }
                });
            });
        }

        SettingsGroup::Appearance => {
            kit::rows_card(ui, skin).children(|ui| {
                kit::setting_row(
                    ui,
                    Some(Glyph::Contrast),
                    "明暗模式",
                    "跟随系统时按桌面当前明暗自动切换",
                    skin,
                    |ui| {
                        let mut mode = prefs.theme;
                        let changed = ui.segmented(&mut mode).children(|g| {
                            for m in ThemeMode::ALL {
                                g.item(m, m.label());
                            }
                        });
                        if changed {
                            out.push(Action::Core(Core::SetTheme(mode)));
                        }
                    },
                );

                kit::setting_row(
                    ui,
                    Some(Glyph::Panel),
                    "侧栏样式",
                    "圆角卡片悬浮或通栏平面贴边",
                    skin,
                    |ui| {
                        let mut style = prefs.sidebar;
                        let changed = ui.segmented(&mut style).children(|g| {
                            g.item(SidebarStyle::Card, "圆角卡片");
                            g.item(SidebarStyle::Plain, "通栏平面");
                        });
                        if changed {
                            out.push(Action::Core(Core::SetSidebarStyle(style)));
                        }
                    },
                );

                kit::toggle_row(
                    ui,
                    Some(Glyph::FoldBack),
                    "启动时折叠侧栏",
                    "折叠后图标与名称并排收纳成窄侧栏",
                    prefs.sidebar_folded,
                    skin,
                    out,
                    |_| Action::Core(Core::ToggleSidebarFold),
                );

                kit::toggle_row(
                    ui,
                    Some(Glyph::Bolt),
                    "动画效果",
                    "控件与弹窗过渡动画",
                    prefs.animate,
                    skin,
                    out,
                    |v| Action::Core(Core::SetAnimate(v)),
                );
            });

            kit::card(ui, skin).children(|ui| {
                kit::section_title(ui, "主题色相", skin);
                ui.row().w_fill().items_center().gap(GAP_ROW).children(|ui| {
                    for hue in PRESET_HUES {
                        let color = skin.primary_at(hue);
                        let selected = (prefs.hue - hue).abs() < panda_core::tokens::HUE_TOLERANCE;
                        let (_, resp) = ui
                            .container(
                                Style::row()
                                    .size(32, 32)
                                    .rounded(16.0)
                                    .bg(color)
                                    .items_center()
                                    .justify_center(),
                            )
                            .children_with_response(|ui| {
                                if selected {
                                    ui.icon(IconName::Check).size(16).text_color(skin.on_primary());
                                }
                            });
                        if resp.hovered() {
                            ui.set_cursor(cpui::CursorIcon::Pointer);
                        }
                        if resp.clicked() {
                            out.push(Action::Core(Core::SetHue(hue)));
                        }
                    }
                    ui.spacer();
                    ui.text(format!("{:.0}°", prefs.hue)).text_size(13).text_color(skin.t60());
                });

                ui.row().w_fill().items_center().gap(GAP_ROW).children(|ui| {
                    let mut hue = prefs.hue;
                    let changed = ui.slider(&mut hue, 0.0..=359.0f32).step(1.0).w_fill().changed();
                    if changed {
                        out.push(Action::Core(Core::SetHue(hue)));
                    }
                });
            });

            kit::rows_card(ui, skin).children(|ui| {
                kit::field(
                    ui,
                    "圆角大小",
                    Some("作用于卡片、按钮与输入框圆角，跟随圆角缩放比例"),
                    skin,
                    |ui| {
                        ui.row().w_fill().items_center().gap(GAP_ROW).children(|ui| {
                            let mut scale = prefs.corner_scale;
                            let changed = ui
                                .slider(&mut scale, 0.0..=MAX_CORNER_SCALE)
                                .step(0.05f32)
                                .w_fill()
                                .changed();
                            if changed {
                                out.push(Action::Core(Core::SetCornerScale(scale)));
                            }
                            ui.text(format!("{:.0} px", RADIUS_LARGE * prefs.corner_scale))
                                .text_size(13)
                                .text_color(skin.t60());
                        });
                    },
                );
            });
        }

        SettingsGroup::Device => {
            kit::rows_card(ui, skin).children(|ui| {
                kit::toggle_row(
                    ui,
                    Some(Glyph::Usb),
                    "显示所有设备",
                    "打开后列出所有容量的可移动设备，不只看 256 GB 以下的 U 盘",
                    prefs.show_all_devices,
                    skin,
                    out,
                    |v| Action::Core(Core::SetShowAllDevices(v)),
                );
            });

            kit::rows_card(ui, skin).children(|ui| {
                kit::field(
                    ui,
                    "EFI 分区大小",
                    Some("只作用于第一个 EFI 分区，修改后下次制作时生效（2048–8192 MiB）"),
                    skin,
                    |ui| {
                        ui.row().w_fill().items_center().gap(GAP_ROW).children(|ui| {
                            let mut size = prefs.efi_size_mib;
                            let changed = ui
                                .slider(
                                    &mut size,
                                    EFI_SIZE_MIN_MIB..=EFI_SIZE_MAX_MIB,
                                )
                                .step(EFI_SIZE_STEP_MIB)
                                .w_fill()
                                .changed();
                            if changed {
                                out.push(Action::Core(Core::SetEfiSize(size)));
                            }
                            ui.text(format!("{} MiB", prefs.efi_size_mib))
                                .text_size(13)
                                .text_color(skin.t60());
                        });
                    },
                );
            });
        }

        SettingsGroup::Notification => {
            kit::rows_card(ui, skin).children(|ui| {
                kit::toggle_row(
                    ui,
                    Some(Glyph::Bell),
                    "系统通知",
                    "任务结束时在 Windows 通知区域弹出气泡",
                    prefs.native_notices,
                    skin,
                    out,
                    |v| Action::Core(Core::SetNativeNotices(v)),
                );
                kit::toggle_row(
                    ui,
                    Some(Glyph::Panel),
                    "任务栏进度",
                    "制作过程中在任务栏按钮上显示进度条",
                    prefs.taskbar_progress,
                    skin,
                    out,
                    |v| Action::Core(Core::SetTaskbarProgress(v)),
                );
                kit::toggle_row(
                    ui,
                    Some(Glyph::Bell),
                    "灵动通知",
                    "总开关：关闭后不显示任何窗口内通知",
                    prefs.island_notices,
                    skin,
                    out,
                    |v| Action::Core(Core::SetIslandNotices(v)),
                );

                kit::field(ui, "自动收起", Some("窗口内通知停留多久后收起"), skin, |ui| {
                    let mut timeout = prefs.notice_timeout;
                    let changed = ui.segmented(&mut timeout).children(|g| {
                        for t in NoticeTimeout::ALL {
                            g.item(t, t.label());
                        }
                    });
                    if changed {
                        out.push(Action::Core(Core::SetNoticeTimeout(timeout)));
                    }
                });
            });

            kit::rows_card(ui, skin).children(|ui| {
                for kind in ToastKind::SWITCHED {
                    kit::toggle_row(
                        ui,
                        None,
                        kind.switch_label(),
                        kind.switch_hint(),
                        prefs.notice_switch(kind),
                        skin,
                        out,
                        move |v| Action::Core(Core::SetNoticeCategory(kind, v)),
                    );
                }
            });
        }

        SettingsGroup::Logging => {
            kit::rows_card(ui, skin).children(|ui| {
                kit::field(ui, "日志级别", None, skin, |ui| {
                    let mut level = prefs.log_level;
                    let changed = ui.segmented(&mut level).children(|g| {
                        for l in LogLevel::ALL {
                            g.item(l, l.label());
                        }
                    });
                    if changed {
                        out.push(Action::Core(Core::SetLogLevel(level)));
                    }
                });
                kit::field(ui, "日志上限", None, skin, |ui| {
                    let mut limit = prefs.log_limit;
                    let changed = ui.segmented(&mut limit).children(|g| {
                        for l in LogLimitMb::ALL {
                            g.item(l, l.label());
                        }
                    });
                    if changed {
                        out.push(Action::Core(Core::SetLogLimit(limit)));
                    }
                });
                ui.row().w_fill().gap(GAP_ROW).justify_end().children(|ui| {
                    if ui.button("导出日志").outline().icon(IconName::Download).w(140).clicked() {
                        out.push(Action::Core(Core::ExportLog));
                    }
                    if ui.button("打开存储目录").outline().icon(IconName::FolderOpen).w(160).clicked() {
                        out.push(Action::Core(Core::OpenStoreFolder));
                    }
                });
            });
        }
    }
}

fn about(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    let mut tab = app.about_tab;
    let changed = ui.segmented(&mut tab).children(|g| {
        g.item(AboutTab::About, "关于");
        g.item(AboutTab::Sponsor, "赞助");
    });
    if changed {
        out.push(Action::AboutTab(tab));
    }

    match app.about_tab {
        AboutTab::About => {
            kit::card(ui, skin).children(|ui| {
                ui.row().w_fill().items_center().gap(GAP_SECTION).children(|ui| {
                    ui.image(&app.brand).size(56, 56);
                    ui.column().gap(4).children(|ui| {
                        ui.text(brand::PRODUCT_NAME).text_size(20).font_semibold().text_color(skin.title());
                        ui.text(brand::PRODUCT_TAGLINE).text_size(13).text_color(skin.t60());
                    });
                    ui.spacer();
                    kit::chip(ui, &brand::version_tag(), skin.regular(), skin.primary());
                });
            });

            kit::rows_card(ui, skin).children(|ui| {
                link_row(ui, Glyph::Globe, "官方网站", brand::WEBSITE_URL, skin, Core::OpenOfficialSite, out);
                kit_divider(ui, skin);
                link_row(ui, Glyph::Github, "问题反馈", "GitHub Issues", skin, Core::OpenIssues, out);
                kit_divider(ui, skin);
                link_row(ui, Glyph::Bilibili, "哔哩哔哩", "PanDa Tech 频道", skin, Core::OpenBilibili, out);
                kit_divider(ui, skin);
                link_row(
                    ui,
                    Glyph::Doc,
                    "许可协议",
                    &format!("{} License", brand::LICENSE_NAME),
                    skin,
                    Core::OpenLicense,
                    out,
                );
            });

            kit::rows_card(ui, skin).children(|ui| {
                ui.text(format!("构建环境 · {}", os::environment_summary()))
                    .text_size(12)
                    .text_color(skin.t50());
            });
        }
        AboutTab::Sponsor => {
            kit::card(ui, skin).children(|ui| {
                kit::icon(ui, Glyph::Heart, 36.0, skin.caution());
                ui.text("请作者喝杯咖啡").text_size(18).font_semibold().text_color(skin.title());
                ui.text(
                    "PanDa PE 与制作工具持续免费维护。赞助完全自愿，不影响任何功能与制作结果。",
                )
                .text_size(13)
                .text_color(skin.t60())
                .w_fill();
                let enabled = !brand::DONATE_URL.is_empty();
                if ui
                    .button("前往赞助")
                    .primary()
                    .w(160)
                    .icon(Glyph::Heart.icon())
                    .disabled(!enabled)
                    .clicked()
                {
                    out.push(Action::Core(Core::OpenDonate));
                }
                if !enabled {
                    ui.text("赞助入口尚未开放").text_size(12).text_color(skin.t40());
                }
            });
        }
    }
}

fn kit_divider(ui: &mut Ui<'_>, skin: Skin) {
    ui.container(Style::row().w_fill().h(1).bg(skin.divider())).children(|_| {});
}

fn link_row(
    ui: &mut Ui<'_>,
    glyph: Glyph,
    title: &str,
    desc: &str,
    skin: Skin,
    msg: Core,
    out: &mut Vec<Action>,
) {
    ui.row().w_fill().h(40).items_center().gap(GAP_SECTION).children(|ui| {
        ui.row().w_fill().items_center().gap(GAP_INLINE).children(|ui| {
            kit::icon(ui, glyph, 18.0, skin.primary());
            ui.text(title).text_size(14).text_color(skin.text());
        });
        ui.text(desc).text_size(12).text_color(skin.t50());
        if ui.button("打开").ghost().small().icon(Glyph::External.icon()).w(86).clicked() {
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
            kit::rows_card(ui, skin).children(|ui| {
                kit::toggle_row(ui, None, "图标居中", "关掉就靠左，和旧版一样", c.taskbar.centered, skin, out, |_| Action::Custom(CustomEdit::TaskbarCentered));
                kit::toggle_row(ui, None, "通知区域", "时钟、音量与网络这一块", c.taskbar.tray, skin, out, |_| Action::Custom(CustomEdit::TaskbarTray));
                kit::toggle_row(ui, None, "锁定任务栏", "锁定后不能拖动，PE 里一般锁着", c.taskbar.locked, skin, out, |_| Action::Custom(CustomEdit::TaskbarLocked));
            });
            kit::rows_card(ui, skin).children(|ui| {
                ui.text("三处都写进 StartAllBack 的注册表").text_size(12).text_color(skin.t60());
            });
        }
        CustomView::Explorer => {
            kit::rows_card(ui, skin).children(|ui| {
                kit::setting_row(ui, Some(Glyph::Folder), "新窗口样式", "按外观挑一个，与装的 Windows 版本无关", skin, |ui| {
                    let mut current = c.explorer;
                    let options: Vec<(ExplorerStyle, &'static str)> = ExplorerStyle::ALL
                        .iter()
                        .map(|(label, value)| (*value, *label))
                        .collect();
                    if ui.select(&mut current, &options).w(180).changed() {
                        out.push(Action::Custom(CustomEdit::Explorer(current)));
                    }
                });
                kit::toggle_row(ui, None, "显示回收站", "与主页那个开关是同一件事", c.recycle, skin, out, |_| Action::Custom(CustomEdit::Recycle));
            });
            kit::rows_card(ui, skin).children(|ui| {
                ui.text(format!("样式：{} · 资源管理器不跟深浅走：PE 里的外壳还带着自己的标题栏", c.explorer_label()))
                    .text_size(12)
                    .text_color(skin.t60())
                    .w_fill();
            });
        }
        CustomView::Tools => {
            kit::rows_card(ui, skin).children(|ui| {
                for (i, group) in TOOL_GROUPS.iter().enumerate() {
                    let on = c.tools.get(i).copied().unwrap_or(true);
                    let title = format!("{} · {} 项", group.name, group.count);
                    let desc = format!("Shortcuts.ini 的 [{}] 段", group.source);
                    kit::toggle_row(ui, None, &title, &desc, on, skin, out, move |_| Action::Custom(CustomEdit::Tool(i)));
                }
            });
            kit::rows_card(ui, skin).children(|ui| {
                ui.text("路径在制作时逐个核对：源文件不在的那一条不建快捷方式，也不会在核心里留一个点不开的图标。")
                    .text_size(12)
                    .text_color(skin.t60())
                    .w_fill();
            });
        }
        CustomView::Boot => {
            kit::rows_card(ui, skin).children(|ui| {
                kit::toggle_row(ui, None, "F7 理顺盘符", "After.ini · 开机把盘符按物理顺序排一遍", c.boot.fix_letters, skin, out, |_| Action::Custom(CustomEdit::BootFixLetters));
                kit::toggle_row(ui, None, "Alt+D 打开硬件信息", "After.ini · 热键", c.boot.hotkey_hardware, skin, out, |_| Action::Custom(CustomEdit::BootHotkey));
                kit::toggle_row(ui, None, "固定到开始菜单", "PinTo.ini · 资源管理器、截图、分区工具等五项", c.boot.pin_tools, skin, out, |_| Action::Custom(CustomEdit::BootPin));
                kit::toggle_row(ui, None, "开机拉起服务", "Tasks\\System.ini · SERV 列表", c.boot.tasks, skin, out, |_| Action::Custom(CustomEdit::BootTasks));
                let bt_desc = format!(
                    "BootText.ini · {}pt {} {} · x={} y={}",
                    c.boot_text.size, c.boot_text.font, c.boot_text.color, c.boot_text.x, c.boot_text.y
                );
                kit::toggle_row(ui, None, "启动文字", &bt_desc, c.boot.boot_text, skin, out, |_| Action::Custom(CustomEdit::BootText));
            });
            kit::rows_card(ui, skin).children(|ui| {
                ui.text("六个 ini 都在覆盖层的 Setup 下；这里改的是它们的内容，不是换文件。改动写回内核，重启即生效。")
                    .text_size(12)
                    .text_color(skin.t60())
                    .w_fill();
            });
        }
        CustomView::Registry => {
            kit::rows_card(ui, skin).children(|ui| {
                for (i, slot) in c.registry.iter().enumerate() {
                    let file = slot.file.clone();
                    let hive = slot.hive;
                    let hint = match hive {
                        Hive::Skip => "这次不导入".to_string(),
                        _ => format!("→ HKLM\\{}", hive.mount_point().unwrap_or_default()),
                    };
                    kit::setting_row(ui, None, &file, &hint, skin, |ui| {
                        let mut current = hive;
                        let options: Vec<(Hive, &'static str)> = Hive::ALL
                            .iter()
                            .map(|(label, h)| (*h, *label))
                            .collect();
                        if ui.select(&mut current, &options).w(150).changed() {
                            out.push(Action::Custom(CustomEdit::Hive(i, current)));
                        }
                    });
                }
            });
            kit::rows_card(ui, skin).children(|ui| {
                ui.text("HKLM\\SOFTWARE → HKLM\\Tmp_SOFTWARE\nHKU\\.DEFAULT → HKU\\Tmp_DEFAULT\nHKLM\\SYSTEM → HKLM\\Tmp_SYSTEM")
                    .text_size(12)
                    .text_color(skin.t60())
                    .w_fill();
                ui.text("源文件一个字节不动：导入那一刻才把键名换成 Tmp_，灌完卸载临时 hive。")
                    .text_size(12)
                    .text_color(skin.t40())
                    .w_fill();
            });
        }
        CustomView::Drivers => {
            kit::rows_card(ui, skin).children(|ui| {
                for (i, (name, mib)) in DRIVER_PACKS.iter().enumerate() {
                    let on = c.drivers.get(i).copied().unwrap_or(true);
                    let title = format!("{name}（{mib} MB 驱动量）");
                    kit::toggle_row(ui, Some(Glyph::Download), &title, "解到临时目录再逐个 Add-Driver", on, skin, out, move |_| Action::Custom(CustomEdit::Driver(i)));
                }
            });
            kit::card(ui, skin).children(|ui| {
                kit::section_title(ui, "内核里已有", skin);
                for (class, vendor, inf, essential) in BUILTIN_DRIVERS {
                    ui.row().w_fill().min_h(32).items_center().gap(GAP_INLINE).children(|ui| {
                        ui.column().w_fill().gap(2).children(|ui| {
                            ui.text(format!("{vendor} · {class}")).text_size(13).text_color(skin.text()).truncate();
                            ui.text(inf).text_size(11).text_color(skin.t40());
                        });
                        if essential {
                            kit::chip(ui, "必需", skin.caution_tint(0.14), skin.caution());
                        } else {
                            kit::chip(ui, "可删", skin.regular(), skin.t60());
                        }
                    });
                }
            });
        }
    }
}

fn custom_home(ui: &mut Ui<'_>, c: &custom::Custom, skin: Skin, out: &mut Vec<Action>) {
    kit::rows_card(ui, skin).children(|ui| {
        ui.row().w_fill().items_center().justify_between().gap(GAP_SECTION).children(|ui| {
            ui.column().w_fill().gap(4).children(|ui| {
                ui.text("Data\\wim\\boot.wim").text_size(12).text_color(skin.t60());
                match kernel::probe() {
                    Some(k) => ui.text(format!("Windows 11 PE 网络版 · {} MB", k.mib())).text_size(14).text_color(skin.text()),
                    None => ui.text("还没有内核").text_size(14).text_color(skin.text()),
                };
            });
            ui.row().items_center().gap(GAP_INLINE).children(|ui| {
                if kernel::probe().is_some() {
                    kit::chip(ui, "已就位", skin.success_tint(0.16), skin.success());
                } else {
                    kit::chip(ui, "未就位", skin.caution_tint(0.14), skin.caution());
                    if ui.button("在线获取").primary().small().w(110).clicked() {
                        out.push(Action::Core(Core::Begin(JobKind::FetchKernel)));
                    }
                }
            });
        });
    });

    kit::rows_card(ui, skin).children(|ui| {
        kit::toggle_row(ui, None, "PowerShell 7", "绿色版 · 文件关联一起写进内核", c.ps, skin, out, |_| Action::Custom(CustomEdit::Ps));
        kit::setting_row(ui, None, "HRime 输入法", &format!("当前：{} · 选“不启用”则不装输入法", c.scheme.label()), skin, |ui| {
            let mut scheme = c.scheme;
            let changed = ui.segmented(&mut scheme).children(|g| {
                for (label, value) in Scheme::ALL {
                    g.item(value, label);
                }
            });
            if changed {
                out.push(Action::Custom(CustomEdit::Scheme(scheme)));
            }
        });
        kit::toggle_row(ui, None, "显示回收站", "PE 桌面上的系统图标只剩它一个", c.recycle, skin, out, |_| Action::Custom(CustomEdit::Recycle));
        kit::toggle_row(ui, None, "硬件信息", "HSpec 面板 · 桌面右下角常驻", c.hardware, skin, out, |_| Action::Custom(CustomEdit::Hardware));
        kit::toggle_row(ui, None, "屏幕键盘", "只在触屏设备上加载 · 无触控不进自启", c.keyboard, skin, out, |_| Action::Custom(CustomEdit::Keyboard));
    });

    ui.row().w_fill().gap(GAP_SECTION).items_stretch().children(|ui| {
        if kit::tile(ui, Glyph::Panel, "自定义工具", &format!("{TOOL_TOTAL} 项 · 缺文件的自动隐藏"), skin, |_| {}) {
            out.push(Action::CustomView(CustomView::Tools));
        }
        if kit::tile(ui, Glyph::Bolt, "启动配置", "6 个 ini · 热键与固定项", skin, |_| {}) {
            out.push(Action::CustomView(CustomView::Boot));
        }
        if kit::tile(ui, Glyph::Doc, "注册表", "5 个 .reg · 离线导入", skin, |_| {}) {
            out.push(Action::CustomView(CustomView::Registry));
        }
    });
    ui.row().w_fill().gap(GAP_SECTION).items_stretch().children(|ui| {
        if kit::tile(ui, Glyph::Panel, "任务栏", "居中 · 通知区域 · 锁定", skin, |_| {}) {
            out.push(Action::CustomView(CustomView::Taskbar));
        }
        if kit::tile(ui, Glyph::FolderOpen, "资源管理器", "新窗口样式 · 桌面图标", skin, |_| {}) {
            out.push(Action::CustomView(CustomView::Explorer));
        }
        if kit::tile(ui, Glyph::Palette, "开始菜单", &format!("{} · 色相 {:.0}°", c.shade_label(), c.hue), skin, |_| {}) {
            out.push(Action::CustomView(CustomView::Menu));
        }
    });
    ui.row().w_fill().gap(GAP_SECTION).items_stretch().children(|ui| {
        if kit::tile(ui, Glyph::Drive, "内置驱动", &format!("2 个驱动包 · {} 项内置 INF", BUILTIN_DRIVERS.len()), skin, |_| {}) {
            out.push(Action::CustomView(CustomView::Drivers));
        }
        ui.spacer();
        ui.spacer();
    });
}

fn custom_menu(ui: &mut Ui<'_>, c: &custom::Custom, skin: Skin, out: &mut Vec<Action>) {
    kit::card(ui, skin).children(|ui| {
        kit::section_title(ui, "外观与颜色", skin);
        kit::field(ui, "深浅", Some("只控任务栏与开始菜单，资源管理器不跟着走"), skin, |ui| {
            let mut shade = c.shade;
            let changed = ui.segmented(&mut shade).children(|g| {
                for (label, value) in Shade::ALL {
                    g.item(value, label);
                }
            });
            if changed {
                out.push(Action::Custom(CustomEdit::Shade(shade)));
            }
        });
        kit::field(ui, "开始菜单颜色", Some(&format!("色相 {:.0}°", c.hue)), skin, |ui| {
            let mut hue = c.hue;
            let changed = ui.slider(&mut hue, 0.0..=359.0f32).step(1.0).w_fill().changed();
            if changed {
                out.push(Action::Custom(CustomEdit::Hue(hue)));
            }
        });
    });

    kit::rows_card(ui, skin).children(|ui| {
        kit::toggle_row(ui, None, "网络项", "开始菜单右侧那个网络按钮", c.menu.network, skin, out, |_| Action::Custom(CustomEdit::MenuNetwork));
        kit::toggle_row(ui, None, "映射硬盘", "「此电脑」指向硬盘上的 Windows，多系统取 C 盘", c.menu.map_drive, skin, out, |_| Action::Custom(CustomEdit::MenuMapDrive));
        kit::toggle_row(ui, None, "自定义文件夹", "在开始菜单里放一个自己的入口", c.menu.custom_folder, skin, out, |_| Action::Custom(CustomEdit::MenuFolder));
        kit::toggle_row(ui, None, "开始徽标", "显示开始按钮上的徽标", c.menu.badge, skin, out, |_| Action::Custom(CustomEdit::MenuBadge));
    });
}

// ---------------------------------------------------------------------------
// Job progress / result screens
// ---------------------------------------------------------------------------

pub fn running(ui: &mut Ui<'_>, r: &Running, skin: Skin, _out: &mut Vec<Action>) {
    ui.column().w_fill().h_fill().items_center().justify_center().py(24).children(|ui| {
        ui.column().w_fill().max_w(680).p(32).gap(GAP_SECTION).bg(skin.card()).rounded(skin.card_radius()).children(|ui| {
            kit::icon(ui, Glyph::Usb, 36.0, skin.primary());
            ui.text(r.job.progress_title()).text_size(22).font_semibold().text_color(skin.title());
            ui.text(panda_core::model::MAKING_NOTE).text_size(13).text_color(skin.caution());

            ui.progress(r.percent as f64).w_fill();

            ui.row().w_fill().items_center().justify_between().children(|ui| {
                ui.text(r.remaining.clone()).text_size(13).text_color(skin.t60()).w_fill().truncate();
                ui.text(format!("{:.0}%", r.percent * 100.0)).text_size(22).font_semibold().text_color(skin.primary());
            });

            kit_divider(ui, skin);

            for (label, value) in &r.params {
                ui.row().w_fill().h(28).items_center().gap(GAP_SECTION).children(|ui| {
                    ui.text(label).text_size(13).text_color(skin.t60()).w(140);
                    ui.text(value).text_size(13).text_color(skin.text()).w_fill().truncate();
                });
            }
        });
    });
}

pub fn done(ui: &mut Ui<'_>, d: &Finished, skin: Skin, out: &mut Vec<Action>) {
    ui.column().w_fill().h_fill().items_center().justify_center().py(24).children(|ui| {
        ui.column().w_fill().max_w(620).p(32).gap(GAP_SECTION).items_center().bg(skin.card()).rounded(skin.card_radius()).children(|ui| {
            ui.container(Style::row().size(72, 72).rounded(36).bg(skin.success_tint(0.2)).items_center().justify_center())
                .children(|ui| kit::icon(ui, Glyph::Check, 34.0, skin.success()));

            ui.text(&d.title).text_size(22).font_semibold().text_color(skin.title());
            ui.text(&d.description).text_size(13).text_color(skin.t60()).text_align(cpui::Align::Center).w_fill();

            if !d.badges.is_empty() {
                ui.row().items_center().justify_center().gap(GAP_INLINE).flex_wrap().children(|ui| {
                    for badge in &d.badges {
                        kit::chip(ui, badge, skin.regular(), skin.content());
                    }
                });
            }

            ui.row().w_fill().gap(GAP_ROW).justify_center().children(|ui| {
                if ui.button("返回主页").primary().w(160).icon(IconName::Home).clicked() {
                    out.push(Action::Core(Core::BackToPage));
                }
            });
        });
    });
}

pub fn failed(ui: &mut Ui<'_>, b: &Broken, skin: Skin, out: &mut Vec<Action>) {
    let failure = &b.failure;
    ui.column().w_fill().py(12).items_center().children(|ui| {
        ui.column().w_fill().max_w(640).gap(GAP_SECTION).children(|ui| {
            ui.column().w_fill().p(28).gap(GAP_ROW).items_center().bg(skin.card()).rounded(skin.card_radius()).children(|ui| {
                ui.container(Style::row().size(64, 64).rounded(32).bg(skin.caution_tint(0.18)).items_center().justify_center())
                    .children(|ui| kit::icon(ui, Glyph::Warn, 30.0, skin.caution()));

                ui.text(b.job.failure_title()).text_size(22).font_semibold().text_color(skin.title());

                ui.row().gap(GAP_INLINE).children(|ui| {
                    kit::chip(ui, failure.code(), skin.caution_tint(0.14), skin.caution());
                    if let Some(badge) = failure.win32_badge() {
                        kit::chip(ui, &format!("系统错误 {badge}"), skin.regular(), skin.t75());
                    }
                });
            });

            kit::rows_card(ui, skin).children(|ui| {
                ui.text(format!("失败阶段 {}", failure.def.stage.label()))
                    .text_size(12)
                    .text_color(skin.t60());
                if let Some(target) = &failure.context.target {
                    ui.text(target).text_size(12).text_color(skin.t60()).w_fill();
                }
                if let Some(at) = &failure.context.at {
                    ui.text(at).text_size(12).text_color(skin.t40());
                }

                kit_divider(ui, skin);
                ui.text("错误原因").text_size(13).font_semibold().text_color(skin.text());
                for reason in failure.def.why {
                    ui.text(format!("· {reason}")).text_size(13).text_color(skin.t75()).w_fill();
                }

                ui.text("处理建议").text_size(13).font_semibold().text_color(skin.text());
                for fix in failure.def.fix {
                    ui.text(format!("· {fix}")).text_size(13).text_color(skin.t75()).w_fill();
                }

                if let Some(detail) = &failure.context.detail {
                    kit_divider(ui, skin);
                    ui.text(detail).text_size(12).text_color(skin.t60()).w_fill().line_clamp(6);
                }
            });

            ui.row().w_fill().gap(GAP_ROW).justify_end().children(|ui| {
                action_btn(ui, "复制错误码", Glyph::Copy, false, 136, Core::CopyErrorCode, out);
                action_btn(ui, "导出日志", Glyph::Export, false, 120, Core::ExportLog, out);
                action_btn(ui, "返回上一页", Glyph::Back, false, 130, Core::BackToPage, out);
                action_btn(ui, "重试", Glyph::Retry, true, 110, Core::Retry, out);
            });
        });
    });
}

// ---------------------------------------------------------------------------
// Dialog content
// ---------------------------------------------------------------------------

pub fn dialog_body(ui: &mut Ui<'_>, dialog: &Dialog, _app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    ui.column().w_fill().gap(GAP_SECTION).children(|ui| match dialog {
        Dialog::Confirm(c) => confirm_body(ui, c, skin, out),
        Dialog::Notice(n) => {
            ui.text(&n.message)
                .text_size(14)
                .text_color(if n.is_warning { skin.caution() } else { skin.t75() })
                .w_fill();
            ui.row().w_fill().justify_end().children(|ui| {
                if ui.button("确定").primary().w(110).clicked() {
                    out.push(Action::Core(Core::DismissDialog));
                }
            });
        }
        Dialog::Options(o) => {
            ui.text(&o.message).text_size(13).text_color(skin.t60()).w_fill();
            ui.column().w_fill().gap(GAP_ROW).children(|ui| {
                for (index, (label, _)) in o.options.iter().enumerate() {
                    if ui.button(label).outline().w_fill().large().clicked() {
                        out.push(Action::Core(Core::Choose(index)));
                    }
                }
            });
            ui.row().w_fill().justify_end().children(|ui| {
                if ui.button("取消").ghost().w(100).clicked() {
                    out.push(Action::Core(Core::DismissDialog));
                }
            });
        }
    });
}

fn confirm_body(ui: &mut Ui<'_>, c: &Confirm, skin: Skin, out: &mut Vec<Action>) {
    if !c.description.is_empty() {
        ui.text(&c.description).text_size(14).text_color(skin.t75()).w_fill();
    }

    if let Some(target) = &c.target {
        ui.container(Style::row().w_fill().p(10).px(12).bg(skin.regular()).rounded(skin.radius(8.0)))
            .children(|ui| {
                ui.text(target).text_size(13).text_color(skin.text()).w_fill();
            });
    }

    if let Some(warning) = &c.warning {
        ui.row()
            .w_fill()
            .p(10)
            .px(12)
            .items_start()
            .gap(GAP_INLINE)
            .bg(skin.caution_tint(0.12))
            .rounded(skin.radius(8.0))
            .children(|ui| {
                kit::icon(ui, Glyph::Warn, 17.0, skin.caution());
                ui.text(warning).text_size(12).text_color(skin.caution()).w_fill();
            });
    }

    if let Some(label) = &c.extra {
        let mut on = c.extra_on;
        if ui.switch(&mut on, label).min_h(32).changed() {
            out.push(Action::Core(Core::ToggleExtraConfig));
        }
    }

    if c.is_waiting() {
        ui.text(c.countdown_text()).text_size(12).text_color(skin.t60());
    }

    ui.row().w_fill().h(44).items_center().justify_end().gap(GAP_ROW).children(|ui| {
        if ui.button("取消").outline().w(110).clicked() {
            out.push(Action::Core(Core::DismissDialog));
        }

        let confirm_label = if c.is_waiting() {
            format!("{} ({})", c.job.confirm_title(), c.remaining.unwrap_or(0))
        } else {
            c.job.confirm_title().to_string()
        };
        let btn = if c.job.is_destructive() {
            ui.button(confirm_label).danger().w(170)
        } else {
            ui.button(confirm_label).primary().w(170)
        };
        if btn.disabled(c.is_waiting()).clicked() {
            out.push(Action::Core(Core::Confirmed));
        }
    });
}
