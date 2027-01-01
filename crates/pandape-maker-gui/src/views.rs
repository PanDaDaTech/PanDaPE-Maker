//! CPUI views mirroring the finalized Iced interface (`632a6cb`) page for page.
//! Every function reads `&PanDaPeApp` and pushes intent into `out`.

use cpui::{Align, Color, IconName, Style, Ui};

use pandape_maker_core::brand;
use pandape_maker_core::custom::{self, Edit as CustomEdit};
use pandape_maker_core::model::{
    BootType, CertPlan, ChecksumAlgorithm, FsType, JobKind, LogLevel, LogLimitMb,
    NoticeTimeout, PartitionMode, Section, ThemeMode, ToastKind,
};
use pandape_maker_core::session::{Broken, Confirm, Dialog, Finished, Message as Core, Running};
use pandape_maker_core::tokens::{HUE_TOLERANCE, MAX_CORNER_SCALE, PRESET_HUES, RADIUS_LARGE, metrics};
use pandape_maker_core::{local, os};

use crate::app::{Action, CustomView, PanDaPeApp};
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
        Section::Custom => Glyph::Palette,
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
        CustomView::Appearance => Glyph::Palette,
        CustomView::Registry => Glyph::Doc,
        CustomView::Drivers => Glyph::Drive,
    }
}

fn custom_title(view: CustomView) -> &'static str {
    match view {
        CustomView::Closed | CustomView::Home => "自定义",
        CustomView::Appearance => "外观与任务栏",
        CustomView::Registry => "自定义注册表",
        CustomView::Drivers => "驱动包",
    }
}

fn custom_subtitle(view: CustomView) -> &'static str {
    match view {
        CustomView::Closed | CustomView::Home => "以原版内核为底本生成新镜像，原版保持不变",
        CustomView::Appearance => "离线写入默认用户注册表，启动后直接生效",
        CustomView::Registry => "导入 data\\reg 目录下的 .reg 文件",
        CustomView::Drivers => "内置集成进内核，外置原包拷入外置 Drivers 目录",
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

pub fn page_header(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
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
            settings_header(ui, app, skin, out);
        }
        Section::Custom => page_header_row(ui, Glyph::Palette, "自定义", Some(Section::Custom.subtitle()), true, skin, out),
        section => {
            page_header_row(ui, section_glyph(section), section.label(), Some(section.subtitle()), true, skin, out);
        }
    }
}

pub fn has_footer(app: &PanDaPeApp) -> bool {
    if app.session.screen != pandape_maker_core::session::Screen::Idle {
        return false;
    }
    if app.custom_view != CustomView::Closed {
        return true;
    }
    matches!(app.session.section, Section::Usb | Section::Iso | Section::Local)
}

pub fn footer_bar(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
    if !has_footer(app) {
        return;
    }
    if app.custom_view != CustomView::Closed {
        let save_ready = app.session.builtin_kernel_present
            && custom::wimlib_tool().is_ok()
            && custom::find_helper("ru.exe").is_some();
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
            ui.text(format!("输出：data\\wim\\{}", app.session.custom.clean_output_name()))
                .text_size(12)
                .text_color(skin.t60())
                .w_fill()
                .truncate();
            if kit::action(ui, "还原默认", None, BtnKind::Regular, BtnWidth::Fixed(kit::BAR_BUTTON_W), true, skin) {
                out.push(Action::Core(Core::ResetCustom));
            }
            if kit::action(ui, "保存到内核", Some(Glyph::Check), BtnKind::Primary, BtnWidth::Fixed(kit::BAR_BUTTON_W), save_ready, skin) {
                out.push(Action::SaveCustomKernel);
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
                bar_core(ui, "开始制作", None, BtnKind::Primary, app.session.builtin_kernel_present, Core::Begin(JobKind::Create), skin, out);
            }
            Section::Iso => {
                // ISO 页撤下「模拟启动」：QEMU 模拟目前只对物理盘 `disk=N`，在 ISO 页会误启 U 盘或报缺设备。
                bar_core(ui, "打开文件位置", Some(Glyph::Folder), BtnKind::Regular, true, Core::OpenOutputFolder, skin, out);
                bar_core(ui, "生成 ISO", None, BtnKind::Primary, app.session.builtin_kernel_present, Core::Begin(JobKind::BuildIso), skin, out);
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

pub fn section_body(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
    match app.session.section {
        Section::Home => home(ui, app, skin, out),
        Section::Usb => usb(ui, app, skin, out),
        Section::Iso => iso(ui, app, skin, out),
        Section::Local => local_view(ui, app, skin, out),
        Section::Custom => custom_body(ui, app, skin, out),
        Section::Settings => settings(ui, app, skin, out),
        Section::About => about(ui, app, skin, out),
    }
}

fn home(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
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
                ui.text("支持单分区、双分区、三分区与 Ventoy 四种布局，内置 2011 与 2023 双证书方案，无需准备安装镜像。")
                    .text_size(13)
                    .text_color(skin.t60())
                    .w_fill()
                    .truncate();
            });
        });
    }

    ui.container(Style::column().w_fill().gap(GAP_SECTION)).children(|ui| {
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

    ui.container(Style::column().w_fill().gap(GAP_SECTION)).children(|ui| {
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

    if app.session.builtin_kernel_present {
        if kit::list_row(ui, Glyph::Palette, "自定义 PE", "自定义内核、注册表与驱动包", true, skin, |ui| {
            if kit::action_inline(ui, "打开", Some(Glyph::Forward), BtnKind::Plain, true, skin) {
                out.push(Action::Navigate(Section::Custom));
            }
        }) {
            out.push(Action::Navigate(Section::Custom));
        }
    } else {
        kit::list_row(ui, Glyph::Palette, "自定义内核", "未找到原版内核 Bin\\boot\\BOOT\\boot.wim，放入后可自定义", false, skin, |ui| {
            kit::chip(ui, "缺原版内核", ChipTone::Caution, skin);
        });
    }
}

fn usb(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
    let session = &app.session;
    let prefs = &session.prefs;

    kernel_source_section(ui, app, skin, out);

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
            ui.container(Style::column().w_fill().gap(GAP_INLINE)).children(|ui| {
                kit::setting_row(ui, Some(Glyph::Shield), "EFI 证书方案", prefs.cert_plan.hint(), skin, |_| {});
                let opts: Vec<(CertPlan, &str)> = CertPlan::ALL.iter().map(|p| (*p, p.label())).collect();
                if let Some(v) = kit::segmented(ui, &opts, prefs.cert_plan, true, skin) {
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

fn iso(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
    let prefs = &app.session.prefs;

    kernel_source_section(ui, app, skin, out);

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

fn local_view(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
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

const SEARCH_BOX_W: f32 = 320.0;
const SEARCH_BOX_H: f32 = 36.0;

/// Header row for Settings: title on the left, search box on the right at rest.
/// While the island occupies the header's right slot the search box glides into
/// the free space between the title and the island; when the island's countdown
/// ends it springs back to its original right-aligned position and full width.
fn settings_header(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
    let (search_dx, search_dy, search_w) = app.search_box_placement(SEARCH_BOX_W, SEARCH_BOX_H);

    ui.container(Style::row().w_fill().h(kit::PAGE_HEADER_H).items_center().gap(12))
        .children(|ui| {
            if kit::icon_button(ui, Glyph::Back, 32.0, 16.0, skin.t60(), skin) {
                out.push(Action::Back);
            }
            ui.container(
                Style::row()
                    .size(kit::HEADER_ICON_TILE, kit::HEADER_ICON_TILE)
                    .items_center()
                    .justify_center()
                    .bg(skin.card())
                    .rounded(skin.radius(11.0)),
            )
            .children(|ui| {
                kit::icon(ui, Glyph::Gear, 20.0, skin.primary());
            });
            ui.container(Style::column().w_fill().justify_center()).children(|ui| {
                ui.text(Section::Settings.label())
                    .text_size(kit::HEADER_TITLE_SIZE)
                    .line_height(kit::HEADER_TITLE_LH)
                    .text_color(skin.t90())
                    .w_fill()
                    .truncate();
            });
            ui.container(
                Style::row()
                    .w(search_w)
                    .items_center()
                    .offset(search_dx, search_dy),
            )
            .children(|ui| {
                let mut text = app.settings_search.borrow().clone();
                let placeholder = if search_w < 270.0 {
                    "搜索设置"
                } else {
                    "搜索设置（如 EFI、日志、圆角）"
                };
                ui.text_input(&mut text)
                    .placeholder(placeholder)
                    .icon(IconName::Search)
                    .clearable()
                    .w_fill()
                    .h(SEARCH_BOX_H)
                    .response();
                if text != app.settings_search.borrow().as_str() {
                    app.settings_search.replace(text);
                }
            });
        });
}

/// Case-insensitive substring match; space-separated keywords must all appear.
fn settings_match(query: &str, haystack: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let h = haystack.to_lowercase();
    q.split_whitespace().all(|kw| h.contains(kw))
}

fn settings(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
    let prefs = &app.session.prefs;
    let query = app.settings_search.borrow().clone();
    let searching = !query.trim().is_empty();
    let mut any_group = false;

    // --- Appearance ---
    let m_preview = settings_match(&query, "主题模式 主题 明暗 浅色 深色 跟随系统 预览 外观 theme dark light auto preview");
    let m_hue = settings_match(&query, "主题色相 色相 颜色 主色 色板 滑条 hue color swatch");
    let m_radius = settings_match(&query, "圆角大小 圆角 弧度 边角 圆角半径 radius corner");
    if m_preview || m_hue || m_radius {
        any_group = true;
        kit::section(ui, "外观", skin);
        kit::card(ui, skin).children(|ui| {
            let mut first = true;
            if m_preview {
                ui.container(Style::row().w_fill().items_center().justify_between()).children(|ui| {
                    ui.text("主题模式").text_size(14).text_color(skin.t90());
                    ui.text("点击预览卡片切换主题明暗")
                        .text_size(12)
                        .text_color(skin.t50());
                });
                ui.grid_cols(3).gap(GAP_CARD_H).children(|ui| {
                    for mode in ThemeMode::ALL {
                        theme_mode_tile(ui, mode, prefs.theme == mode, prefs.hue, prefs.corner_scale, skin, out);
                    }
                });
                first = false;
            }
            if m_hue {
                if !first {
                    kit::divider(ui, skin);
                }
                let hue_desc = format!("当前 {:.0}° · 点色板或拖滑条调整", prefs.hue);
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
                first = false;
            }
            if m_radius {
                if !first {
                    kit::divider(ui, skin);
                }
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
            }
        });
    }

    // --- Maker ---
    let m_engine = settings_match(&query, "分区引擎 制作方案 引擎 分区工具 diskoa diskpart 自动 分区方案");
    let m_all_dev = settings_match(&query, "显示所有设备 所有设备 设备 磁盘 U盘 U 盘 容量 移动设备 256");
    let m_efi = settings_match(&query, "EFI 分区大小 EFI分区 大小 容量 空间 内核 2048 8192 config.json 配置");
    if m_engine || m_all_dev || m_efi {
        any_group = true;
        kit::section(ui, "制作", skin);
        kit::card(ui, skin).children(|ui| {
            let mut first = true;
            if m_engine {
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
                first = false;
            }
            if m_all_dev {
                if !first {
                    kit::divider(ui, skin);
                }
                kit::toggle_row(
                    ui,
                    Some(Glyph::Usb),
                    "显示所有设备",
                    "显示 256G 以上 U 盘和移动硬盘",
                    prefs.show_all_devices,
                    skin,
                    out,
                    |v| Action::Core(Core::SetShowAllDevices(v)),
                );
                first = false;
            }
            if m_efi {
                if !first {
                    kit::divider(ui, skin);
                }
                kit::setting_row(
                    ui,
                    Some(Glyph::Disc),
                    "EFI 分区大小",
                    "2048–8192 MB（重启生效）",
                    skin,
                    |ui| {
                        right_slot(ui, |ui| {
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
            }
        });
    }

    // --- Notifications ---
    let m_timeout = settings_match(&query, "自动收起 通知时长 收起时间 提示时长 秒 通知 timeout");
    let m_kind: Vec<bool> = ToastKind::SWITCHED
        .iter()
        .map(|kind| {
            let hay = format!("{} {} 通知 灵动通知 提示", kind.switch_label(), kind.switch_hint());
            settings_match(&query, &hay)
        })
        .collect();
    if m_timeout || m_kind.iter().any(|&m| m) {
        any_group = true;
        kit::section(ui, "灵动通知", skin);
        kit::card(ui, skin).children(|ui| {
            let mut first = true;
            if m_timeout {
                kit::setting_row(ui, Some(Glyph::Clock), "自动收起", "多久后自动收起灵动通知", skin, |ui| {
                    right_slot(ui, |ui| {
                        let mut value = prefs.notice_timeout;
                        let opts: Vec<(NoticeTimeout, &str)> =
                            NoticeTimeout::ALL.iter().map(|t| (*t, t.label())).collect();
                        if ui.select(&mut value, &opts).w(SETTING_SELECT_W).changed() {
                            out.push(Action::Core(Core::SetNoticeTimeout(value)));
                        }
                    });
                });
                first = false;
            }
            for (kind, &m) in ToastKind::SWITCHED.iter().zip(&m_kind) {
                if !m {
                    continue;
                }
                if !first {
                    kit::divider(ui, skin);
                }
                kit::toggle_row(
                    ui,
                    Some(notice_kind_glyph(*kind)),
                    kind.switch_label(),
                    kind.switch_hint(),
                    prefs.notice_switch(*kind),
                    skin,
                    out,
                    move |v| Action::Core(Core::SetNoticeCategory(*kind, v)),
                );
                first = false;
            }
        });
    }

    // --- Advanced (force-expanded when any advanced item matches search) ---
    let m_log_level = settings_match(&query, "日志级别 日志 级别 详细 调试 log level");
    let m_log_limit = settings_match(&query, "日志上限 日志 上限 大小 容量 log size");
    let m_log_file = settings_match(&query, "日志文件 查看日志 保存日志 打开日志文件夹 默认目录 另存 诊断日志 日志目录 导出 文件夹 export log");
    let m_adv_head = settings_match(&query, "高级选项 高级 更多设置 折叠");
    let any_adv_child = m_log_level || m_log_limit || m_log_file;
    let show_adv = if searching { any_adv_child || m_adv_head } else { true };

    if show_adv {
        any_group = true;
        kit::card(ui, skin).children(|ui| {
            let open = if searching { any_adv_child } else { app.settings_advanced_open };
            let (_, resp) = ui
                .container(Style::row().w_fill().items_center().gap(16))
                .children_with_response(|ui| {
                    kit::icon_tile(ui, Glyph::Gear, 30.0, 17.0, skin);
                    ui.column().w_fill().gap(3).children(|ui| {
                        ui.text("高级选项").text_size(14).text_color(skin.t90()).w_fill().truncate();
                        ui.text("日志级别与日志文件")
                            .text_size(12)
                            .text_color(skin.t50())
                            .w_fill();
                    });
                    if !searching {
                        right_slot(ui, |ui| {
                            ui.row().items_center().gap(6).children(|ui| {
                                ui.text(if open { "收起" } else { "展开" }).text_size(13).text_color(skin.primary());
                                kit::icon(ui, if open { Glyph::ChevronDown } else { Glyph::Forward }, 14.0, skin.primary());
                            });
                        });
                    }
                });
            if resp.hovered() {
                ui.set_cursor(cpui::CursorIcon::Pointer);
            }
            if resp.clicked() && !searching {
                out.push(Action::ToggleSettingsAdvanced);
            }

            if open {
                if m_log_level {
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
                }
                if m_log_limit {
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
                }
                if m_log_file {
                    kit::divider(ui, skin);
                    kit::setting_row(ui, Some(Glyph::FolderOpen), "日志文件", "打开默认日志目录或另存诊断日志", skin, |ui| {
                        right_slot(ui, |ui| {
                            if kit::action(ui, "查看日志", Some(Glyph::FolderOpen), BtnKind::Regular, BtnWidth::Fixed(124.0), true, skin) {
                                out.push(Action::Core(Core::OpenLogFolder));
                            }
                            if kit::action(ui, "保存日志", Some(Glyph::Export), BtnKind::Regular, BtnWidth::Fixed(124.0), true, skin) {
                                out.push(Action::SaveLog);
                            }
                        });
                    });
                }
            }
        });
    }

    if !any_group {
        kit::card(ui, skin).children(|ui| {
            ui.container(Style::row().w_fill().items_center().gap(16)).children(|ui| {
                kit::icon_tile(ui, Glyph::Search, 30.0, 17.0, skin);
                ui.column().w_fill().gap(3).children(|ui| {
                    ui.text("未找到匹配的设置").text_size(14).text_color(skin.t90()).w_fill();
                    ui.text(format!("没有包含「{query}」的设置项，换个关键词试试"))
                        .text_size(12)
                        .text_color(skin.t50())
                        .w_fill();
                });
                if kit::action(ui, "清空搜索", Some(Glyph::Close), BtnKind::Primary, BtnWidth::Fixed(150.0), true, skin) {
                    app.settings_search.replace(String::new());
                }
            });
        });
    }
}

#[cfg(test)]
mod settings_search_tests {
    use super::settings_match;

    #[test]
    fn search_matches_case_insensitively_and_across_keywords() {
        assert!(settings_match("", "主题色相"));
        assert!(settings_match("   ", "主题色相"));
        assert!(settings_match("efi 分区", "EFI 分区大小 2048"));
        assert!(settings_match("DISKOA 引擎", "分区引擎 可选 diskoa 或 diskpart"));
        assert!(!settings_match("日志 圆角", "日志级别 写入诊断日志"));
        assert!(!settings_match("不存在的词", "主题色相 圆角大小"));
    }
}

fn about(ui: &mut Ui<'_>, _app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
    // Single page: brand card -> community links -> sponsor card at the bottom.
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
            ui.text(format!("许可证 {}", brand::LICENSE_NAME))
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

    kit::section(ui, "支持开发", skin);
    kit::card(ui, skin).children(|ui| {
        kit::setting_row(
            ui,
            Some(Glyph::Heart),
            "请作者喝杯咖啡",
            "持续免费开源维护，赞助完全自愿，不影响任何功能与制作结果",
            skin,
            |ui| {
                if kit::action(ui, "前往赞助", Some(Glyph::Heart), BtnKind::Primary, BtnWidth::Fixed(150.0), true, skin) {
                    out.push(Action::Core(Core::OpenDonate));
                }
            },
        );
    });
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

/// Shared 「内核来源」 section for USB and ISO pages: switch 内置原版 / 自定义版,
/// pick a `data\wim` kernel, jump to 自定义, or one-click restore 原版.
fn kernel_source_section(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
    ui.container(Style::column().w_fill().gap(GAP_SECTION)).children(|ui| {
        kit::section(ui, "内核来源", skin);
        kit::card(ui, skin).children(|ui| {
            if !app.session.builtin_kernel_present {
                kit::notice_strip(ui, "未找到 Bin\\boot\\BOOT\\boot.wim，不允许开始制作；请先放入原版内核。", skin);
            }

            kit::setting_row(
                ui,
                Some(Glyph::Drive),
                "使用内核",
                if app.session.prefs.use_custom_kernel {
                    "自定义版（data\\wim 目录）"
                } else {
                    "内置原版 boot.wim"
                },
                skin,
                |ui| {
                    ui.container(Style::row().items_center().gap(GAP_INLINE)).children(|ui| {
                        let opts = [(false, "内置原版"), (true, "自定义版")];
                        if let Some(v) = kit::segmented(ui, &opts, app.session.prefs.use_custom_kernel, false, skin) {
                            out.push(Action::Core(Core::SetUseCustomKernel(v)));
                        }
                        if kit::action_inline(ui, "去自定义", Some(Glyph::Palette), BtnKind::Regular, true, skin) {
                            out.push(Action::Navigate(Section::Custom));
                        }
                        if app.session.prefs.use_custom_kernel
                            && kit::action_inline(ui, "恢复原版", Some(Glyph::Rewind), BtnKind::Plain, true, skin)
                        {
                            out.push(Action::Core(Core::SetUseCustomKernel(false)));
                        }
                    });
                },
            );

            if app.session.prefs.use_custom_kernel {
                kit::divider(ui, skin);
                kit::setting_row(ui, Some(Glyph::Folder), "自定义内核文件", "位于 data\\wim 目录", skin, |ui| {
                    let mut current = app.session.prefs.custom_kernel_name.clone();
                    let names = app.session.custom_wims.clone();
                    if names.is_empty() {
                        ui.text("暂无自定义内核，请先点「去自定义」生成").text_size(12).text_color(skin.caution());
                    } else {
                        let options: Vec<(String, String)> =
                            names.iter().map(|n| (n.clone(), n.clone())).collect();
                        if ui.select(&mut current, &options).w(230).changed() {
                            out.push(Action::Core(Core::SetCustomKernelName(current)));
                        }
                    }
                });
            }
        });
    });
}

// Custom kernel views (sidebar 自定义 Tab)
// ---------------------------------------------------------------------------

const COMPONENT_INPUT_W: f32 = 220.0;

pub fn custom_body(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
    match app.custom_view {
        CustomView::Closed | CustomView::Home => custom_home(ui, app, skin, out),
        CustomView::Appearance => custom_appearance(ui, app, skin, out),
        CustomView::Registry => custom_registry(ui, app, skin, out),
        CustomView::Drivers => custom_drivers(ui, app, skin, out),
    }
}

fn custom_entry_card(ui: &mut Ui<'_>, glyph: Glyph, title: &str, detail: &str, skin: Skin) -> bool {
    let (_, resp) = ui
        .container(
            Style::column()
                .w_fill()
                .px(kit::CARD_PX)
                .py(kit::CARD_PY)
                .gap(8.0)
                .items_start()
                .bg(skin.card())
                .rounded(card_radius(skin)),
        )
        .hover(|s| s.bg(skin.card_hover()))
        .active(|s| s.bg(skin.card_active()))
        .children_with_response(|ui| {
            kit::row_tile(ui, glyph, skin);
            ui.text(title).text_size(15).text_color(skin.t90()).w_fill().truncate();
            ui.text(detail).text_size(12).text_color(skin.t50()).w_fill().truncate();
        });
    if resp.hovered() {
        ui.set_cursor(cpui::CursorIcon::Pointer);
    }
    resp.clicked()
}

fn custom_home(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
    let c = &app.session.custom;

    kit::section(ui, "内核与输出", skin);
    kit::card(ui, skin).children(|ui| {
        kit::setting_row(ui, Some(Glyph::Drive), "原版底本", "Bin\\boot\\BOOT\\boot.wim（只读）", skin, |ui| {
            if app.session.builtin_kernel_present {
                kit::chip(ui, "已就位", ChipTone::Ready, skin);
            } else {
                kit::chip(ui, "未找到", ChipTone::Caution, skin);
            }
        });
        kit::divider(ui, skin);

        let mut name = c.output_name.clone();
        kit::setting_row(ui, Some(Glyph::Folder), "自定义内核文件名", "保存在 data\\wim 目录", skin, |ui| {
            if ui.text_input(&mut name).placeholder("boot_custom.wim").w(COMPONENT_INPUT_W).changed() {
                out.push(Action::Core(Core::EditCustom(CustomEdit::SetOutputName(name))));
            }
        });
    });

    kit::section(ui, "组件写入内核", skin);
    kit::card(ui, skin).children(|ui| {
        component_row(ui, "PowerShell 7", "源目录留空仅注入关联注册表，填目录则一并拷入", c.ps, &c.ps_dir, 0, skin, out);
        kit::divider(ui, skin);
        component_row(ui, "HRime 输入法", "拷入 PanDaPE\\HRime", c.ime, &c.ime_dir, 1, skin, out);
        kit::divider(ui, skin);
        component_row(ui, "屏幕键盘", "拷入 PanDaPE\\HKeyboard", c.keyboard, &c.kbd_dir, 2, skin, out);
        kit::divider(ui, skin);

        let wim_ok = custom::wimlib_tool().is_ok();
        let ru_ok = custom::find_helper("ru.exe").is_some();
        let mut missing = Vec::new();
        if !wim_ok {
            missing.push("wimlib/libwim");
        }
        if !ru_ok {
            missing.push("ru.exe");
        }
        let desc = if missing.is_empty() {
            "wimlib-imagex 与 ru.exe（Bin\\Tools）".to_string()
        } else {
            format!("缺少 {}，放入 Bin\\Tools", missing.join("、"))
        };
        kit::setting_row(ui, Some(Glyph::Gear), "写入工具", &desc, skin, |ui| {
            kit::chip(
                ui,
                if missing.is_empty() { "已就绪" } else { "缺工具" },
                if missing.is_empty() { ChipTone::Ready } else { ChipTone::Caution },
                skin,
            );
        });
    });

    ui.row().w_fill().gap(GAP_CARD_H).items_stretch().children(|ui| {
        ui.container(Style::column().w_fill()).children(|ui| {
            if custom_entry_card(ui, Glyph::Palette, "外观与任务栏", "回收站 · 任务栏居中 · 锁定", skin) {
                out.push(Action::CustomView(CustomView::Appearance));
            }
        });
        ui.container(Style::column().w_fill()).children(|ui| {
            let reg_n = app.session.custom_reg_files.len();
            let detail = format!("{reg_n} 个 .reg 文件");
            if custom_entry_card(ui, Glyph::Doc, "自定义注册表", &detail, skin) {
                out.push(Action::CustomView(CustomView::Registry));
            }
        });
        ui.container(Style::column().w_fill()).children(|ui| {
            let bn = app.session.custom_builtin_packs.len();
            let en = app.session.custom_external_packs.len();
            let detail = format!("内置 {bn} · 外置 {en}");
            if custom_entry_card(ui, Glyph::Drive, "驱动包", &detail, skin) {
                out.push(Action::CustomView(CustomView::Drivers));
            }
        });
    });
}

fn component_row(
    ui: &mut Ui<'_>,
    title: &str,
    target_hint: &str,
    on: bool,
    dir: &str,
    which: u8,
    skin: Skin,
    out: &mut Vec<Action>,
) {
    let glyph = match which {
        0 => Glyph::Terminal,
        1 => Glyph::Type,
        _ => Glyph::Keyboard,
    };
    let exists = if which == 0 {
        dir.trim().is_empty() || std::path::Path::new(dir.trim()).is_dir()
    } else {
        !dir.trim().is_empty() && std::path::Path::new(dir.trim()).is_dir()
    };
    let desc = if on && !exists {
        "源目录不存在，保存时将跳过".to_string()
    } else {
        target_hint.to_string()
    };
    kit::setting_row(ui, Some(glyph), title, &desc, skin, |ui| {
        ui.container(
            Style::row()
                .items_center()
                .justify_end()
                .gap(GAP_INLINE),
        )
        .children(|ui| {
            let mut path = dir.to_string();
            if ui.text_input(&mut path).placeholder("源目录路径").w(COMPONENT_INPUT_W).changed() {
                let edit = match which {
                    0 => CustomEdit::SetPsDir(path),
                    1 => CustomEdit::SetImeDir(path),
                    _ => CustomEdit::SetKbdDir(path),
                };
                out.push(Action::Core(Core::EditCustom(edit)));
            }
            let key = format!("custom_comp_{which}");
            if kit::switch(ui, on, skin, &key) {
                let edit = match which {
                    0 => CustomEdit::TogglePs,
                    1 => CustomEdit::ToggleIme,
                    _ => CustomEdit::ToggleKeyboard,
                };
                out.push(Action::Core(Core::EditCustom(edit)));
            }
        });
    });
}

fn custom_appearance(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
    let c = &app.session.custom;
    kit::card(ui, skin).children(|ui| {
        kit::toggle_row(
            ui,
            Some(Glyph::Trash),
            "显示回收站",
            "写入 Explorer\\HideDesktopIcons 键，关则隐藏回收站",
            c.recycle,
            skin,
            out,
            |_| Action::Core(Core::EditCustom(CustomEdit::ToggleRecycle)),
        );
        kit::divider(ui, skin);
        kit::toggle_row(
            ui,
            Some(Glyph::Panel),
            "任务栏图标居中",
            "写入 Explorer\\Advanced\\TaskbarAl（1 居中 / 0 靠左）",
            c.taskbar_centered,
            skin,
            out,
            |_| Action::Core(Core::EditCustom(CustomEdit::ToggleTaskbarCentered)),
        );
        kit::divider(ui, skin);
        kit::toggle_row(
            ui,
            Some(Glyph::Shield),
            "锁定任务栏",
            "写入 Explorer\\Advanced\\TaskbarSizeMove（0 锁定 / 1 解锁）",
            c.taskbar_locked,
            skin,
            out,
            |_| Action::Core(Core::EditCustom(CustomEdit::ToggleTaskbarLocked)),
        );
    });
}

fn custom_registry(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
    kit::card(ui, skin).children(|ui| {
        ui.row().w_fill().items_center().gap(10).children(|ui| {
            if kit::action(ui, "打开 reg 目录", Some(Glyph::FolderOpen), BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                out.push(Action::RevealPath(app.session.store.directory().join("reg")));
            }
            if kit::action(ui, "刷新列表", Some(Glyph::Retry), BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                out.push(Action::Core(Core::RefreshCustomFiles));
            }
            ui.spacer();
            if kit::action(ui, "恢复内置默认", None, BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                out.push(Action::Core(Core::RestoreDefaultReg));
            }
        });
    });

    kit::section(ui, "注册表文件", skin);
    kit::card(ui, skin).children(|ui| {
        let files = &app.session.custom_reg_files;
        if files.is_empty() {
            ui.container(Style::row().w_fill().h(64).items_center().justify_center()).children(|ui| {
                ui.text("data\\reg 目录下暂无 .reg 文件").text_size(12).text_color(skin.t50());
            });
        } else {
            for (i, item) in files.iter().enumerate() {
                if i > 0 {
                    kit::divider(ui, skin);
                }
                let on = !app.session.custom.disabled_regs.contains(&item.name);
                let desc = format!("{} · 导入时改写键名到离线挂载点", item.size_label());
                kit::toggle_row(
                    ui,
                    Some(Glyph::Doc),
                    &item.name,
                    &desc,
                    on,
                    skin,
                    out,
                    move |_| Action::Core(Core::EditCustom(CustomEdit::ToggleReg(item.name.clone()))),
                );
            }
        }
    });

    ui.text("支持 UTF-16 / UTF-8 / ANSI；导入只作用于离线镜像，不写当前系统注册表。")
        .text_size(12)
        .text_color(skin.t50())
        .w_fill()
        .truncate();
}

fn custom_drivers(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
    use pandape_maker_core::driver_backup::{backup_groups, size_text};

    let c = &app.session.custom;
    let s = &app.session;
    let prefs = &app.session.prefs;

    kit::card(ui, skin).children(|ui| {
        ui.row().w_fill().items_center().gap(10).children(|ui| {
            if kit::action(ui, "添加驱动包", Some(Glyph::FolderUp), BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                out.push(Action::AddDriverPacks);
            }
            if kit::action(ui, "内置目录", Some(Glyph::FolderOpen), BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                out.push(Action::RevealPath(s.store.directory().join("drivers").join("builtin")));
            }
            if kit::action(ui, "外置目录", Some(Glyph::FolderOpen), BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                out.push(Action::RevealPath(s.store.directory().join("drivers").join("external")));
            }
            ui.spacer();
            if kit::action(ui, "刷新列表", Some(Glyph::Retry), BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                out.push(Action::Core(Core::RefreshCustomFiles));
            }
        });
    });

    kit::section(ui, "内置驱动包", skin);
    kit::card(ui, skin).children(|ui| {
        let packs = &s.custom_builtin_packs;
        if packs.is_empty() {
            ui.container(Style::row().w_fill().h(64).items_center().justify_center()).children(|ui| {
                ui.text("data\\drivers\\builtin 暂无驱动包（放入 7z/zip/cab/rar 或含 INF 的文件夹自动识别）")
                    .text_size(12)
                    .text_color(skin.t50())
                    .truncate();
            });
        } else {
            for (i, item) in packs.iter().enumerate() {
                if i > 0 {
                    kit::divider(ui, skin);
                }
                let on = !c.disabled_builtin_drivers.contains(&item.name);
                let kind = if item.is_dir { "驱动文件夹" } else { "压缩包" };
                let desc = format!("{} · {} · 打进内核", item.size_label(), kind);
                kit::toggle_row(
                    ui,
                    Some(Glyph::Drive),
                    &item.name,
                    &desc,
                    on,
                    skin,
                    out,
                    move |_| Action::Core(Core::EditCustom(CustomEdit::ToggleBuiltinDriver(item.name.clone()))),
                );
            }
        }
    });

    kit::section(ui, "外置驱动包", skin);
    kit::card(ui, skin).children(|ui| {
        let packs = &s.custom_external_packs;
        if packs.is_empty() {
            ui.container(Style::row().w_fill().h(64).items_center().justify_center()).children(|ui| {
                ui.text("data\\drivers\\external 暂无驱动包，制作时原包拷入外置 PanDaPE\\Drivers")
                    .text_size(12)
                    .text_color(skin.t50())
                    .truncate();
            });
        } else {
            for (i, item) in packs.iter().enumerate() {
                if i > 0 {
                    kit::divider(ui, skin);
                }
                let on = !prefs.external_drivers_off.split(';').any(|off| off.trim() == item.name);
                let kind = if item.is_dir { "驱动文件夹" } else { "压缩包" };
                let desc = format!("{} · {} · 拷入外置 Drivers", item.size_label(), kind);
                kit::toggle_row(
                    ui,
                    Some(Glyph::Usb),
                    &item.name,
                    &desc,
                    on,
                    skin,
                    out,
                    move |_| Action::Core(Core::ToggleExternalDriver(item.name.clone())),
                );
            }
        }
    });

    kit::section(ui, "本机驱动备份", skin);
    kit::card(ui, skin).children(|ui| {
        if s.driver_backup_running {
            ui.container(Style::column().w_fill().gap(10)).children(|ui| {
                ui.container(Style::row().w_fill().items_center().gap(12)).children(|ui| {
                    ui.text(s.driver_backup_stage.clone()).text_size(13).text_color(skin.t60()).w_fill().truncate();
                    ui.text(format!("{}%", (s.driver_backup_percent * 100.0).round() as i32))
                        .text_size(14)
                        .text_color(skin.primary());
                });
                kit::progress(ui, s.driver_backup_percent, skin);
            });
            return;
        }

        if s.host_drivers_loading {
            ui.container(Style::row().w_fill().h(64).items_center().justify_center()).children(|ui| {
                ui.text("正在读取本机驱动列表（约 10–15 秒）…").text_size(12).text_color(skin.t50());
            });
            return;
        }

        kit::toggle_row(
            ui,
            Some(Glyph::Drive),
            "显示内置驱动",
            "同时包含 Windows 自带驱动并重新读取列表",
            c.backup_include_system,
            skin,
            out,
            |_| Action::Core(Core::EditCustom(CustomEdit::ToggleBackupIncludeSystem)),
        );
        kit::divider(ui, skin);

        let groups = backup_groups(&s.host_drivers);
        if groups.is_empty() {
            let loaded = s.host_drivers_error.is_none() && !s.host_drivers.is_empty();
            let desc = if let Some(err) = s.host_drivers_error.as_deref() {
                err.to_string()
            } else if loaded {
                "本机未找到这几类第三方驱动（可开启上方「显示内置驱动」查看系统自带驱动）".to_string()
            } else {
                "仅整理网卡（有线/无线分开）、磁盘控制器、蓝牙、音频、触摸板驱动，其余不备份".to_string()
            };
            kit::setting_row(ui, Some(Glyph::Drive), "本机驱动列表", &desc, skin, |ui| {
                if kit::action(ui, if loaded { "重新读取" } else { "读取驱动列表" }, None, BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                    out.push(Action::Core(Core::LoadHostDrivers));
                }
            });
            return;
        }

        let mut selected_groups = 0usize;
        for (i, g) in groups.iter().enumerate() {
            let on = !s.backup_unselected_classes.contains(&g.key);
            if on {
                selected_groups += 1;
            }
            if i > 0 {
                kit::divider(ui, skin);
            }
            let desc = format!("{} 个驱动 · {}", g.count, size_text(g.bytes));
            kit::toggle_row(ui, Some(Glyph::Drive), &g.label, &desc, on, skin, out, move |_| {
                Action::Core(Core::ToggleDriverBackupClass(g.key.clone()))
            });
        }

        kit::divider(ui, skin);
        let all_selected = selected_groups == groups.len();
        ui.container(Style::row().w_fill().items_center().gap(10)).children(|ui| {
            ui.text(format!("已选 {selected_groups} / {} 项 · 备份 7z 到内置目录", groups.len()))
                .text_size(12)
                .text_color(skin.t60())
                .w_fill()
                .truncate();
            if kit::action(ui, if all_selected { "取消全选" } else { "全选" }, None, BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                out.push(Action::Core(Core::SelectAllDriverClasses(!all_selected)));
            }
            if kit::action(ui, "重新读取", None, BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                out.push(Action::Core(Core::LoadHostDrivers));
            }
            if kit::action(ui, "备份驱动", Some(Glyph::Export), BtnKind::Primary, BtnWidth::Shrink, selected_groups > 0, skin) {
                out.push(Action::Core(Core::ExportHostDrivers));
            }
        });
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
        let headline = if r.job == JobKind::Customize {
            "正在打包自定义内核"
        } else {
            pandape_maker_core::model::MAKING_HEADLINE
        };
        let note = match r.job {
            JobKind::Customize | JobKind::BuildIso | JobKind::FetchKernel => "请勿关闭程序，完成后会自动返回",
            _ => pandape_maker_core::model::MAKING_NOTE,
        };
        ui.column().w_fill().gap(6).children(|ui| {
            ui.text(headline).text_size(26).text_color(skin.t90());
            ui.text(note).text_size(13).text_color(skin.t60());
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
                    let facts: Vec<String> = r
                        .params
                        .iter()
                        .map(|(_, v)| {
                            if v.contains('\\') || v.contains('/') {
                                std::path::Path::new(v)
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| v.clone())
                            } else {
                                v.clone()
                            }
                        })
                        .collect();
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
                if kit::action(ui, "保存日志", Some(Glyph::Export), BtnKind::Regular, BtnWidth::Shrink, true, skin) {
                    out.push(Action::SaveLog);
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
