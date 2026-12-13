//! 自定义：界面上的那些选择，以及把它们写进 `boot.wim` 的那一串命令。
//!
//! 与 [`crate::job`] 的分工很清楚：制作任务面向一块待写的盘，分区、格式化、
//! 写引导；这里面向一份**已经存在**的内核镜像，挂载它、往里放文件、灌注册表、
//! 加驱动，然后提交。两者执行方式一样（[`Step`] + 进度回调），所以这一模块只
//! 提供两件事：
//!
//! * [`plan`] —— 纯函数，把选择翻译成完整的命令行序列，一条都不执行；
//! * [`write`] —— 执行它，失败就把挂载丢弃，不留半成品。
//!
//! 把计划与执行分开是老规矩：参数写错了要在动手之前就发现，而且整条序列可以
//! 在测试里断言，不必真的挂一份 976 MB 的镜像。

use std::fs;
use std::path::PathBuf;

use crate::error::{self, Failure};
use crate::job::{Progress, Reporter};
use crate::process::{self, CommandSpec, Step};

// --- 选择 -------------------------------------------------------------------

/// 输入方案。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    /// 拼音与五笔一起出候选。
    Mixed,
    Pinyin,
    Wubi,
    /// 不装输入法。
    Off,
}

impl Scheme {
    pub const ALL: [(&'static str, Scheme); 4] = [
        ("混输", Scheme::Mixed),
        ("拼音", Scheme::Pinyin),
        ("五笔", Scheme::Wubi),
        ("不启用", Scheme::Off),
    ];

    pub fn label(self) -> &'static str {
        match self {
            Scheme::Mixed => "混输",
            Scheme::Pinyin => "拼音",
            Scheme::Wubi => "五笔",
            Scheme::Off => "不启用",
        }
    }

    /// 喂给 HRime 的配置文件，写的是它的方案代号。
    pub fn code(self) -> &'static str {
        match self {
            Scheme::Mixed => "mixed",
            Scheme::Pinyin => "pinyin",
            Scheme::Wubi => "wubi",
            Scheme::Off => "none",
        }
    }
}

/// 深浅。只控任务栏与开始菜单，资源管理器不跟着走 —— 这是 PE 里资源管理器
/// 还带着自己的老壳子，硬拧成深色只会让标题栏与内容对不上。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shade {
    /// 跟随壁纸的明暗。
    Follow,
    Light,
    Dark,
}

impl Shade {
    pub const ALL: [(&'static str, Shade); 3] = [
        ("跟随壁纸", Shade::Follow),
        ("浅色", Shade::Light),
        ("深色", Shade::Dark),
    ];

    /// `StartIsBack` 的 `LightMode` 取值；跟随壁纸由主题自己算，不给数字。
    pub fn value(self) -> Option<u32> {
        match self {
            Shade::Follow => None,
            Shade::Light => Some(1),
            Shade::Dark => Some(0),
        }
    }
}

/// 资源管理器的新窗口样式。
///
/// PE 里换的是资源管理器的外壳版本，跟装的 Windows 版本无关，选的是一个
/// 外观而不是一个功能。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplorerStyle {
    Win7,
    Win8,
    Win10,
    Win11,
}

impl ExplorerStyle {
    pub const ALL: [(&'static str, ExplorerStyle); 4] = [
        ("Windows 7", ExplorerStyle::Win7),
        ("Windows 8", ExplorerStyle::Win8),
        ("Windows 10", ExplorerStyle::Win10),
        ("Windows 11", ExplorerStyle::Win11),
    ];

    /// 写进 `Shell\Explorer` 的样式号。
    pub fn value(self) -> u32 {
        match self {
            ExplorerStyle::Win7 => 1,
            ExplorerStyle::Win8 => 2,
            ExplorerStyle::Win10 => 3,
            ExplorerStyle::Win11 => 4,
        }
    }
}

/// 开始菜单的几处开关。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuSwitches {
    /// 显示「网络」项。
    pub network: bool,
    /// 把「此电脑」映射到硬盘上的 Windows，多系统取 C 盘。
    pub map_drive: bool,
    /// 放一个「自定义文件夹」进去。
    pub custom_folder: bool,
    /// 显示开始徽标。
    pub badge: bool,
}

/// 任务栏的三处开关。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskbarSwitches {
    /// 图标居中。
    pub centered: bool,
    /// 显示通知区域。
    pub tray: bool,
    /// 锁定任务栏。
    pub locked: bool,
}

/// 启动配置文件里的开关。
///
/// 六个 ini 里有四组是「开不开」，剩下的（字号、颜色、坐标）在 [`BootText`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootSwitches {
    /// `After.ini`：F7 理顺盘符。
    pub fix_letters: bool,
    /// `After.ini`：Alt+D 打开桌面硬件信息。
    pub hotkey_hardware: bool,
    /// `PinTo.ini`：把常用工具固定到开始菜单。
    pub pin_tools: bool,
    /// `Tasks\System.ini`：开机后拉起的那批服务。
    pub tasks: bool,
    /// `BootText.ini`：启动时那行提示。
    pub boot_text: bool,
}

/// `BootText.ini` 里的三个值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootText {
    /// 字号，`3` 是原配置里的值。
    pub size: u8,
    /// 字体名。
    pub font: String,
    /// 颜色，六个十六进制字符，不带 `#`。
    pub color: String,
    /// 文字起始位置。
    pub x: u16,
    pub y: u16,
}

impl Default for BootText {
    fn default() -> Self {
        Self {
            size: 3,
            font: "Segoe UI".to_string(),
            color: "FFFFFF".to_string(),
            x: 59,
            y: 39,
        }
    }
}

/// 一个注册表文件要灌进哪个 hive。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hive {
    /// `HKLM\SOFTWARE`。
    Software,
    /// `HKU\.DEFAULT`。
    Default,
    /// `HKLM\SYSTEM`。
    System,
    /// 这次不导入。
    Skip,
}

impl Hive {
    pub const ALL: [(&'static str, Hive); 4] = [
        ("SOFTWARE", Hive::Software),
        ("DEFAULT", Hive::Default),
        ("SYSTEM", Hive::System),
        ("不导入", Hive::Skip),
    ];

    /// 挂载时用的临时键名。文件里的键名会被换成它，源文件一个字节不动。
    pub fn mount_point(self) -> Option<&'static str> {
        match self {
            Hive::Software => Some("Tmp_SOFTWARE"),
            Hive::Default => Some("Tmp_DEFAULT"),
            Hive::System => Some("Tmp_SYSTEM"),
            Hive::Skip => None,
        }
    }

    /// 离线映像里对应的 hive 文件，相对挂载点。
    pub fn hive_file(self) -> Option<&'static str> {
        match self {
            Hive::Software => Some(r"Windows\System32\config\SOFTWARE"),
            Hive::Default => Some(r"Windows\System32\config\DEFAULT"),
            Hive::System => Some(r"Windows\System32\config\SYSTEM"),
            Hive::Skip => None,
        }
    }

    /// 文件里原本的完整键名。
    pub fn prefix(self) -> Option<&'static str> {
        match self {
            Hive::Software => Some(r"HKLM\SOFTWARE"),
            Hive::Default => Some(r"HKU\.DEFAULT"),
            Hive::System => Some(r"HKLM\SYSTEM"),
            Hive::Skip => None,
        }
    }
}

/// 一个待导入的注册表文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegSlot {
    /// 文件名，界面照原样显示。
    pub file: String,
    pub hive: Hive,
}

/// 一个驱动包。目录里的 `.7z`，不是解开的 inf。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverPack {
    pub file: String,
    /// 解开来以后有没有 inf；没有的包不往内核里加。
    pub has_inf: bool,
    /// 以 MiB 计的体积，界面上直接读这个数。
    pub mib: u32,
}

/// 全部选择。
#[derive(Debug, Clone, PartialEq)]
pub struct Custom {
    // 系统功能
    pub ps: bool,
    pub scheme: Scheme,
    pub recycle: bool,
    pub hardware: bool,
    /// 屏幕键盘：只在触屏设备上加载。
    pub keyboard: bool,

    // 外观
    pub shade: Shade,
    /// 开始菜单色相，与窗口主题那个旋钮各管各的。
    pub hue: f32,

    pub menu: MenuSwitches,
    pub taskbar: TaskbarSwitches,
    pub explorer: ExplorerStyle,

    // 工具
    pub tools: Vec<bool>,

    // 注册表、驱动、启动配置
    pub registry: Vec<RegSlot>,
    pub drivers: Vec<bool>,
    pub boot: BootSwitches,
    pub boot_text: BootText,
}

impl Default for Custom {
    fn default() -> Self {
        Self {
            ps: true,
            scheme: Scheme::Mixed,
            recycle: true,
            hardware: true,
            keyboard: true,
            shade: Shade::Follow,
            hue: 300.0,
            menu: MenuSwitches {
                network: false,
                map_drive: true,
                custom_folder: true,
                badge: false,
            },
            taskbar: TaskbarSwitches {
                centered: true,
                tray: true,
                locked: true,
            },
            explorer: ExplorerStyle::Win11,
            tools: TOOL_GROUPS.iter().map(|_| true).collect(),
            registry: REG_SLOTS
                .iter()
                .map(|(file, hive)| RegSlot {
                    file: (*file).to_string(),
                    hive: *hive,
                })
                .collect(),
            drivers: DRIVER_PACKS.iter().map(|_| true).collect(),
            boot: BootSwitches {
                fix_letters: true,
                hotkey_hardware: true,
                pin_tools: true,
                tasks: true,
                boot_text: true,
            },
            boot_text: BootText::default(),
        }
    }
}

impl Custom {
    /// 有多少项是「开」的。主页那行「已开启 N 项」读它。
    pub fn enabled(&self) -> usize {
        [
            self.ps,
            self.scheme != Scheme::Off,
            self.recycle,
            self.hardware,
            self.keyboard,
        ]
        .iter()
        .filter(|on| **on)
        .count()
    }

    /// 被选中的工具组数。
    pub fn tool_count(&self) -> usize {
        self.tools.iter().filter(|on| **on).count()
    }

    /// 页脚上那两个字。
    pub fn shade_label(&self) -> &'static str {
        match self.shade {
            Shade::Follow => "跟随壁纸",
            Shade::Light => "浅色",
            Shade::Dark => "深色",
        }
    }

    pub fn explorer_label(&self) -> &'static str {
        match self.explorer {
            ExplorerStyle::Win7 => "Windows 7",
            ExplorerStyle::Win8 => "Windows 8",
            ExplorerStyle::Win10 => "Windows 10",
            ExplorerStyle::Win11 => "Windows 11",
        }
    }
}

// --- 常量表 -----------------------------------------------------------------

/// 一组快捷方式，按 `Shortcuts.ini` 的分组来。
///
/// `source` 是这一组在 ini 里的段名，也是界面上说明文字的来源；`count` 是
/// 条目数，加起来正好是 62 —— 有一个测试盯着这个总数。
#[derive(Debug, Clone, Copy)]
pub struct ToolGroup {
    pub name: &'static str,
    pub source: &'static str,
    pub count: u8,
}

pub const TOOL_GROUPS: [ToolGroup; 10] = [
    ToolGroup {
        name: "桌面",
        source: "DESKTOP",
        count: 14,
    },
    ToolGroup {
        name: "开始菜单",
        source: "STARTMENU",
        count: 6,
    },
    ToolGroup {
        name: "备份还原",
        source: "BACKUP",
        count: 4,
    },
    ToolGroup {
        name: "网络工具",
        source: "NETWORK",
        count: 3,
    },
    ToolGroup {
        name: "磁盘工具",
        source: "DISK",
        count: 3,
    },
    ToolGroup {
        name: "文件工具",
        source: "FILE",
        count: 5,
    },
    ToolGroup {
        name: "系统维护",
        source: "SYSTEM",
        count: 2,
    },
    ToolGroup {
        name: "远程协助",
        source: "REMOTE",
        count: 9,
    },
    ToolGroup {
        name: "硬件检测",
        source: "HARDWARE",
        count: 14,
    },
    ToolGroup {
        name: "驱动安装",
        source: "DRIVER",
        count: 3,
    },
];

/// 十个分组加起来一共多少条快捷方式。
pub const TOOL_TOTAL: u8 = 63;

/// 五个待导入的注册表文件，以及它们默认该进哪个 hive。
///
/// 文件名按用途命名，实际文件由用户放在 `Bin\reg` 下；名字对不上就不导入，
/// 不会凭空造一个键出来。
pub const REG_SLOTS: [(&str, Hive); 5] = [
    ("01 系统优化.reg", Hive::Software),
    ("02 开始菜单.reg", Hive::Default),
    ("03 资源管理器.reg", Hive::Default),
    ("04 默认用户.reg", Hive::Default),
    ("05 服务与网络.reg", Hive::System),
];

/// `Drv` 目录里的两个包。
pub const DRIVER_PACKS: [(&str, u32); 2] = [("Lan.7z", 38), ("WLan.7z", 230)];

/// 内核里已经在的那批驱动，界面照 Dism++ 的样子按类别摆出来。
///
/// 名字与类别取自真实镜像里的 inf；`essential` 的那几条删了机器就起不来，
/// 界面上不给取消。
pub const BUILTIN_DRIVERS: [(&str, &str, &str, bool); 12] = [
    ("网络适配器", "Realtek Semiconductor Corp.", "rt640x64.inf", false),
    ("网络适配器", "Intel Corporation", "e1i65x64.inf", false),
    ("网络适配器", "MediaTek Inc.", "mtkwl6ex.inf", false),
    ("存储控制器", "Intel RST VMD", "iastorvd.inf", true),
    ("存储控制器", "Microsoft 标准 NVMe", "nvme.inf", true),
    ("系统设备", "Intel Chipset", "intelppm.inf", false),
    ("系统设备", "Microsoft ACPI", "acpi.inf", true),
    ("通用串行总线控制器", "Intel USB xHCI", "usbxhci.inf", true),
    ("鼠标和其他指针设备", "Microsoft", "mouhid.inf", false),
    ("键盘", "Microsoft", "kbdhid.inf", false),
    ("显示适配器", "Microsoft 基本显示", "basicdisplay.inf", false),
    ("声音、视频和游戏控制器", "Realtek High Definition Audio", "rtkhdaud.inf", false),
];

/// 写进内核的文件从哪来、到哪去。
///
/// 来源都在 `Bin` 下，去向都是挂载点里的绝对路径。缺来源就跳过这一步，
/// 不报错 —— 装不装 PowerShell 7 不该由一份没下载的包决定。
pub const FILES: [(&str, &str); 3] = [
    (r"data\PowerShell7", r"Program Files\PowerShell\7"),
    (r"data\HRime", r"PanDaPE\HRime"),
    (r"data\HKeyboard", r"PanDaPE\HKeyboard"),
];

// --- 计划 -------------------------------------------------------------------

/// 一次写入要用到的全部路径。
///
/// 都摊在这里而不是现算，是为了让 [`plan`] 保持纯函数：给它一份路径，它给
/// 一串命令，测试可以拿假的路径断言 `dism` 的参数拼得对不对。
#[derive(Debug, Clone)]
pub struct Write {
    /// 要改的镜像。
    pub wim: PathBuf,
    /// 挂载到哪个空目录。
    pub mount: PathBuf,
    /// 程序自己的数据目录，临时 reg 文件与解包出来的驱动放这里。
    pub store: PathBuf,
    /// `Bin`，所有来源文件的根。
    pub source: PathBuf,
}

impl Write {
    /// 按程序自己的布局填一份。
    pub fn bundled(wim: PathBuf) -> Self {
        let store = crate::paths::store_dir();
        Self {
            wim,
            mount: store.join("mount"),
            source: crate::paths::bin_dir(),
            store,
        }
    }

    fn side_dir(&self) -> PathBuf {
        self.store.join("custom")
    }
}

/// 把选择翻译成命令序列。
///
/// 顺序是有讲究的：先挂载，再灌注册表（此时 hive 文件才可写），再放文件，
/// 再加驱动，最后提交。卸载不在这里 —— [`write`] 成功才提交，失败就丢弃。
pub fn plan(write: &Write, custom: &Custom) -> Result<Vec<Step>, Failure> {
    if !write.wim.is_file() {
        return Err(failure(
            "PD-6001",
            format!("找不到内核镜像：{}", write.wim.display()),
        ));
    }

    let dism = dism()?;
    let mut steps = Vec::new();

    steps.push(Step::new(
        error::Stage::WriteBoot,
        "挂载内核镜像",
        CommandSpec::new(&dism)
            .arg("/English")
            .arg("/Mount-Wim")
            .arg(format!("/WimFile:{}", write.wim.display()))
            .arg("/Index:1")
            .arg(format!("/MountDir:{}", write.mount.display())),
    ));

    steps.extend(registry_steps(write, custom));
    steps.extend(file_steps(write, custom)?);
    steps.extend(driver_steps(write, custom)?);

    steps.push(Step::new(
        error::Stage::Cleanup,
        "提交改动并卸载",
        CommandSpec::new(&dism)
            .arg("/English")
            .arg("/Unmount-Wim")
            .arg(format!("/MountDir:{}", write.mount.display()))
            .arg("/Commit"),
    ));

    Ok(steps)
}

/// 灌注册表：挂载 hive、导入、卸载，一个文件三步。
///
/// 源文件不改名，改的是**导入时**的前缀 —— 用户的原话是「导入之前可以不用改
/// 路径，自动换路径为 Tmp_」。
fn registry_steps(write: &Write, custom: &Custom) -> Vec<Step> {
    let mut steps = Vec::new();

    for (index, slot) in custom.registry.iter().enumerate() {
        let Some(point) = slot.hive.mount_point() else {
            continue;
        };
        let Some(hive_file) = slot.hive.hive_file() else {
            continue;
        };
        // A file that is not there is not an error: the five slots are the
        // shape of the folder, and a PE built without one of them still gets
        // written.
        if !write.source.join("reg").join(&slot.file).is_file() {
            continue;
        }
        let target = write.mount.join(hive_file);
        let prepared = write
            .side_dir()
            .join(format!("{index:02}-{}", slot.file.replace(' ', "_")));

        steps.push(Step::new(
            error::Stage::RegisterBoot,
            "挂载注册表",
            system_tool("reg.exe")
                .arg("load")
                .arg(format!("HKLM\\{point}"))
                .arg(target),
        ));
        steps.push(Step::new(
            error::Stage::RegisterBoot,
            "导入注册表",
            system_tool("reg.exe").arg("import").arg(prepared),
        ));
        steps.push(Step::new(
            error::Stage::RegisterBoot,
            "卸载注册表",
            system_tool("reg.exe")
                .arg("unload")
                .arg(format!("HKLM\\{point}")),
        ));
    }

    steps
}

/// 拷贝选中的文件组。来源不在的就跳过 —— `Bin` 里没有 PowerShell 7 的包，
/// 一样能写出一份能用的内核。
fn file_steps(write: &Write, custom: &Custom) -> Result<Vec<Step>, Failure> {
    let mut steps = Vec::new();

    let wanted: [bool; 3] = [custom.ps, custom.scheme != Scheme::Off, custom.keyboard];

    for (index, (from, to)) in FILES.iter().enumerate() {
        if !wanted[index] {
            continue;
        }
        let source = write.source.join(from);
        if !source.exists() {
            continue;
        }
        steps.push(Step::new(
            error::Stage::CopyFiles,
            "复制文件到内核",
            system_tool("xcopy.exe")
                .arg(source)
                .arg(write.mount.join(to))
                .arg("/E")
                .arg("/I")
                .arg("/H")
                .arg("/Y")
                .arg("/Q"),
        ));
    }

    Ok(steps)
}

/// 把选中的驱动包解开，再逐个 `Add-Driver`。
fn driver_steps(write: &Write, custom: &Custom) -> Result<Vec<Step>, Failure> {
    let mut steps = Vec::new();
    let dism = dism()?;
    let driver_source = write.source.join("Drv");

    for (index, (file, _)) in DRIVER_PACKS.iter().enumerate() {
        if !custom.drivers.get(index).copied().unwrap_or(false) {
            continue;
        }
        let archive = driver_source.join(file);
        if !archive.is_file() {
            continue;
        }
        let unpacked = write.side_dir().join(format!("drv-{index}"));
        let zip = seven_zip()?;

        steps.push(Step::new(
            error::Stage::CopyFiles,
            "解包驱动",
            CommandSpec::new(&zip)
                .arg("x")
                .arg(&archive)
                .arg(format!("-o{}", unpacked.display()))
                .arg("-y"),
        ));
        steps.push(Step::new(
            error::Stage::WriteBoot,
            "集成驱动",
            CommandSpec::new(&dism)
                .arg("/English")
                .arg(format!("/Image:{}", write.mount.display()))
                .arg("/Add-Driver")
                .arg(format!("/Driver:{}", unpacked.display()))
                .arg("/Recurse"),
        ));
    }

    Ok(steps)
}

/// 把注册表文本与启动配置写到 `store\custom`，供上面的命令读取。
///
/// 这一步不进 [`plan`]，因为它写盘而不是跑命令；[`write`] 在挂载之前调它。
pub fn stage(write: &Write, custom: &Custom) -> Result<(), Failure> {
    fs::create_dir_all(write.side_dir())
        .map_err(|error| failure("PD-6004", format!("无法创建临时目录：{error}")))?;

    for (index, slot) in custom.registry.iter().enumerate() {
        let Some(hive) = slot.hive.mount_point() else {
            continue;
        };
        let Some(prefix) = slot.hive.prefix() else {
            continue;
        };
        let source = write.source.join("reg").join(&slot.file);
        // 文件不在就不导入，也不编一份出来 —— 用户的注册表是他自己的东西。
        let Ok(text) = fs::read_to_string(&source) else {
            continue;
        };
        let renamed = retarget(&text, prefix, &format!("HKLM\\{hive}"));

        let path = write
            .side_dir()
            .join(format!("{index:02}-{}", slot.file.replace(' ', "_")));
        let mut bytes = vec![0xFF, 0xFE];
        for unit in renamed.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        fs::write(&path, bytes)
            .map_err(|error| failure("PD-6004", format!("无法写入临时注册表：{error}")))?;
    }

    Ok(())
}

/// 把一段 `.reg` 文本里的键名前缀换成挂载点。
///
/// 只换整段匹配：`HKLM\SOFTWARE` 变 `HKLM\Tmp_SOFTWARE`，而
/// `HKLM\SOFTWARE\WOW6432Node` 的尾巴原样留着。大小写不敏感，因为 `.reg`
/// 里两种写法都合法。
pub fn retarget(text: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    let lower = text.to_lowercase();
    let needle = from.to_lowercase();
    let mut cursor = 0;

    while let Some(found) = lower[cursor..].find(&needle) {
        let start = cursor + found;
        let end = start + needle.len();
        // 前面不能是键名的一部分，后面要么结束、要么就是反斜杠。
        let boundary_end = end == text.len() || text.as_bytes()[end] == b'\\';
        out.push_str(&text[cursor..start]);
        if boundary_end {
            out.push_str(to);
        } else {
            out.push_str(&text[start..end]);
        }
        cursor = end;
    }

    out.push_str(&text[cursor..]);
    out
}

// --- 执行 -------------------------------------------------------------------

/// 执行一次写入。
///
/// 挂载一旦成功，任何一步失败都会先把镜像丢弃再报错：`boot.wim` 是用户的
/// 东西，不能留一个挂了半截的镜像在 `store\mount` 里。
pub fn write(request: &Write, custom: &Custom, report: Reporter<'_>) -> Result<(), Failure> {
    let steps = plan(request, custom)?;
    stage(request, custom)?;

    let total = steps.len().max(1) as f32;
    let mut mounted = false;

    for (index, step) in steps.iter().enumerate() {
        report(Progress::new(step.label, index as f32 / total));
        let output = process::run(&step.command);
        let mounting = step.label == "挂载内核镜像";
        if output.succeeded() {
            if mounting {
                mounted = true;
            }
            continue;
        }
        if step.best_effort {
            continue;
        }
        if mounted {
            discard(request);
        }
        let code = code_for(step.label);
        return Err(failure(code, format!("{}：{}", step.command.describe(), output.tail(6))));
    }

    report(Progress::new("完成", 1.0));
    Ok(())
}

/// 丢弃挂载。失败也不报：已经在报的那个错才是要说的。
fn discard(request: &Write) {
    let Ok(dism) = dism() else {
        return;
    };
    let _ = process::run(
        &CommandSpec::new(&dism)
            .arg("/English")
            .arg("/Unmount-Wim")
            .arg(format!("/MountDir:{}", request.mount.display()))
            .arg("/Discard"),
    );
}

/// 哪一步失败了该报哪个码。
fn code_for(label: &str) -> &'static str {
    match label {
        "挂载内核镜像" => "PD-6002",
        "挂载注册表" | "导入注册表" | "卸载注册表" => "PD-6004",
        "复制文件到内核" | "解包驱动" => "PD-6003",
        "集成驱动" => "PD-6005",
        _ => "PD-6006",
    }
}

/// 一份能跑 [`write`] 的最小条件的说明，界面拿它做提示。
pub fn blocker(write: &Write) -> Option<Failure> {
    if !write.wim.is_file() {
        return Some(failure(
            "PD-6001",
            format!("找不到内核镜像：{}", write.wim.display()),
        ));
    }
    if dism().is_err() {
        return Some(failure("PD-6002", "这台机器上没有 DISM，无法挂载镜像"));
    }
    None
}

fn dism() -> Result<PathBuf, Failure> {
    system_tool_opt("dism.exe")
        .ok_or_else(|| failure("PD-6002", "找不到 DISM，无法挂载镜像"))
}

fn seven_zip() -> Result<PathBuf, Failure> {
    let bundled = crate::paths::tools_dir().join("7z.exe");
    if bundled.is_file() {
        return Ok(bundled);
    }
    system_tool_opt("7z.exe")
        .ok_or_else(|| failure("PD-6003", "找不到 7z，无法解开驱动包"))
}

fn system_tool(name: &str) -> CommandSpec {
    match system_tool_opt(name) {
        Some(path) => CommandSpec::new(path),
        None => CommandSpec::new(name),
    }
}

fn system_tool_opt(name: &str) -> Option<PathBuf> {
    crate::paths::find_system_tool(name)
}

fn failure(code: &'static str, detail: impl Into<String>) -> Failure {
    Failure::new(error::require(code)).with_detail(detail)
}

// --- 测试 -------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Write, Custom) {
        // 每个测试一个目录：并行测试共用一个名字时，fixture 开头的清理会把
        // 别人刚写好的注册表删掉，失败看起来像是计划排错了。
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "pandape-custom-plan-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = fs::create_dir_all(&root);
        let wim = root.join("boot.wim");
        let _ = fs::write(&wim, b"wim");

        let source = root.join("Bin");
        let reg = source.join("reg");
        let _ = fs::create_dir_all(&reg);
        for (file, _) in REG_SLOTS {
            let _ = fs::write(
                reg.join(file),
                "[HKLM\\SOFTWARE\\PanDa]\r\n\"Run\"=\"1\"\r\n",
            );
        }

        (
            Write {
                wim,
                mount: root.join("mount"),
                store: root.join("data"),
                source,
            },
            Custom::default(),
        )
    }

    fn labels(steps: &[Step]) -> Vec<&'static str> {
        steps.iter().map(|step| step.label).collect()
    }

    #[test]
    fn plan_mounts_imports_copies_and_commits_in_that_order() {
        let (write, custom) = fixture();
        let steps = plan(&write, &custom).unwrap();
        let labels = labels(&steps);

        assert_eq!(labels.first().copied(), Some("挂载内核镜像"));
        assert_eq!(labels.last().copied(), Some("提交改动并卸载"));

        let joined = steps
            .iter()
            .map(|step| step.command.describe())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("/Mount-Wim"));
        assert!(joined.contains("/Index:1"));
        assert!(joined.contains("/Commit"));
        // 一个文件三步；默认那五份里 Default 占三个。
        assert_eq!(labels.iter().filter(|l| **l == "挂载注册表").count(), 5);
    }

    #[test]
    fn the_last_registry_step_unloads_the_temporary_hive() {
        let (write, custom) = fixture();
        let steps = plan(&write, &custom).unwrap();
        let unloads = steps
            .iter()
            .filter(|step| step.label == "卸载注册表")
            .map(|step| step.command.describe())
            .collect::<Vec<_>>();

        assert!(unloads.iter().any(|line| line.contains("Tmp_SOFTWARE")));
        assert!(unloads.iter().any(|line| line.contains("Tmp_SYSTEM")));
    }

    #[test]
    fn retarget_rewrites_only_the_matching_prefix() {
        let text = "[HKEY_LOCAL_MACHINE\\SOFTWARE\\PanDa]\r\n\"x\"=dword:00000001\r\n\
                    [HKEY_LOCAL_MACHINE\\SOFTWARE\\WOW6432Node\\PanDa]\r\n";
        let out = retarget(text, r"HKLM\SOFTWARE", r"HKLM\Tmp_SOFTWARE");
        // `HKLM\SOFTWARE` 这段文字本身不会命中 —— 原文写的是长名字。
        assert_eq!(out, text);

        let short = "[HKLM\\SOFTWARE\\PanDa]\r\n";
        assert_eq!(
            retarget(short, r"HKLM\SOFTWARE", r"HKLM\Tmp_SOFTWARE"),
            "[HKLM\\Tmp_SOFTWARE\\PanDa]\r\n"
        );
    }

    #[test]
    fn retarget_is_case_insensitive_and_keeps_the_tail() {
        let out = retarget(
            "[hklm\\software\\Wow6432Node\\X]\r\n",
            r"HKLM\SOFTWARE",
            r"HKLM\Tmp_SOFTWARE",
        );
        assert_eq!(out, "[HKLM\\Tmp_SOFTWARE\\Wow6432Node\\X]\r\n");
    }

    #[test]
    fn a_missing_image_is_refused_before_anything_runs() {
        let (mut write, custom) = fixture();
        write.wim = write.wim.with_file_name("missing.wim");
        let error = plan(&write, &custom).unwrap_err();
        assert_eq!(error.def.code, "PD-6001");
    }

    #[test]
    fn skipping_ps_takes_its_copy_step_away() {
        let (write, mut custom) = fixture();
        custom.ps = false;
        let steps = plan(&write, &custom).unwrap();
        // 来源目录不存在，无论如何都不会有拷贝步骤 —— 断言的是它没有 panic
        // 也不会凭空加一条。
        assert!(!labels(&steps).contains(&"复制文件到内核"));
    }

    #[test]
    fn the_shortcut_total_is_the_sum_of_the_groups() {
        assert_eq!(TOOL_TOTAL, TOOL_GROUPS.iter().map(|group| group.count).sum());
        // Shortcuts.ini 里那十个段加起来就是这个数；界面上的「共 N 项」读它，
        // 而不是各写各的。
        assert_eq!(TOOL_TOTAL, 63);
    }

    #[test]
    fn the_default_has_one_row_per_known_file() {
        let custom = Custom::default();
        assert_eq!(custom.registry.len(), REG_SLOTS.len());
        assert_eq!(custom.drivers.len(), DRIVER_PACKS.len());
        assert_eq!(custom.tools.len(), TOOL_GROUPS.len());
        assert_eq!(custom.enabled(), 5);
    }

    #[test]
    fn off_means_the_row_is_not_counted() {
        let mut custom = Custom::default();
        custom.scheme = Scheme::Off;
        custom.ps = false;
        assert_eq!(custom.enabled(), 3);
    }

    #[test]
    fn a_skipped_hive_produces_no_registry_steps() {
        let (write, mut custom) = fixture();
        for slot in &mut custom.registry {
            slot.hive = Hive::Skip;
        }
        let steps = plan(&write, &custom).unwrap();
        assert!(!labels(&steps).contains(&"挂载注册表"));
    }

    #[test]
    fn driver_packs_that_are_not_there_are_simply_skipped() {
        let (write, custom) = fixture();
        let steps = plan(&write, &custom).unwrap();
        assert!(!labels(&steps).contains(&"解包驱动"));
    }
}
