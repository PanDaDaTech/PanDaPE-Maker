//! The error catalogue.
//!
//! PanDa PE never shows a bare `GetLastError` value to the user. Every failure
//! is mapped to a stable code of the form `PD-<block><serial>`, and each code
//! carries a short human title, the stage it happened in, the likely causes and
//! the recommended remedies.
//!
//! | Block | Area                     |
//! |-------|--------------------------|
//! | 1xxx  | device detection and writing |
//! | 2xxx  | in-place upgrade         |
//! | 3xxx  | ISO building             |
//! | 4xxx  | restore                  |
//! | 5xxx  | local mode               |

/// Where in a job the failure occurred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Probe,
    Elevation,
    Preflight,
    Partition,
    Format,
    WriteBoot,
    CopyFiles,
    Cleanup,
    BuildImage,
    Verify,
    RegisterBoot,
    External,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Stage::Probe => "设备探测",
            Stage::Elevation => "权限检查",
            Stage::Preflight => "制作前检查",
            Stage::Partition => "分区",
            Stage::Format => "格式化",
            Stage::WriteBoot => "写入引导",
            Stage::CopyFiles => "复制文件",
            Stage::Cleanup => "清理",
            Stage::BuildImage => "生成镜像",
            Stage::Verify => "写入后校验",
            Stage::RegisterBoot => "引导注册",
            Stage::External => "调用外部工具",
        }
    }
}

/// Which part of the product a code belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Block {
    Device,
    Upgrade,
    Iso,
    Restore,
    Local,
    /// 自定义：改一份已经存在的 `boot.wim`。
    Custom,
}

impl Block {
    pub fn label(self) -> &'static str {
        match self {
            Block::Device => "设备与写盘",
            Block::Upgrade => "免格升级",
            Block::Iso => "ISO 生成",
            Block::Restore => "磁盘还原",
            Block::Local => "本地模式",
            Block::Custom => "自定义",
        }
    }
}

/// One entry of the catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErrorDef {
    pub code: &'static str,
    pub title: &'static str,
    pub stage: Stage,
    pub why: &'static [&'static str],
    pub fix: &'static [&'static str],
}

impl ErrorDef {
    pub fn block(&self) -> Block {
        match self.code.as_bytes()[3] {
            b'1' => Block::Device,
            b'2' => Block::Upgrade,
            b'3' => Block::Iso,
            b'4' => Block::Restore,
            b'5' => Block::Local,
            _ => Block::Custom,
        }
    }

    /// Everything the "copy error code" button puts on the clipboard.
    pub fn clipboard_text(&self, extra: &FailureContext) -> String {
        let mut out = String::new();
        out.push_str(&format!("错误码: {}\r\n", self.code));
        out.push_str(&format!("错误名称: {}\r\n", self.title));
        if let Some(win32) = extra.win32 {
            out.push_str(&format!("系统错误码: 0x{win32:08X}\r\n"));
        }
        out.push_str(&format!("失败阶段: {}\r\n", self.stage.label()));
        if let Some(target) = &extra.target {
            out.push_str(&format!("目标对象: {target}\r\n"));
        }
        if let Some(at) = &extra.at {
            out.push_str(&format!("发生时间: {at}\r\n"));
        }
        out.push_str(&format!("程序版本: {}\r\n", crate::brand::VERSION));
        out.push_str(&format!("系统环境: {}\r\n", extra.environment));
        out
    }
}

/// Runtime facts attached to a catalogue entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FailureContext {
    /// Raw `GetLastError` or `HRESULT` value, when there is one.
    pub win32: Option<u32>,
    /// What the job was pointed at, e.g. `金士顿 DTX 32G (E:)`.
    pub target: Option<String>,
    /// Local time the failure was recorded, pre-formatted for display.
    pub at: Option<String>,
    /// e.g. `Windows 11 26200 / x64`.
    pub environment: String,
    /// Extra tool output worth keeping in the log.
    pub detail: Option<String>,
}

/// A failure the user is about to see on the error screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub def: &'static ErrorDef,
    pub context: FailureContext,
}

impl Failure {
    pub fn new(def: &'static ErrorDef) -> Self {
        Self {
            def,
            context: FailureContext {
                environment: crate::os::environment_summary(),
                ..FailureContext::default()
            },
        }
    }

    pub fn with_win32(mut self, value: u32) -> Self {
        self.context.win32 = Some(value);
        self
    }

    pub fn with_target(mut self, target: impl Into<String>) -> Self {
        self.context.target = Some(target.into());
        self
    }

    pub fn with_at(mut self, at: impl Into<String>) -> Self {
        self.context.at = Some(at.into());
        self
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.context.detail = Some(detail.into());
        self
    }

    pub fn code(&self) -> &'static str {
        self.def.code
    }

    /// Windows code rendered the way the design shows it.
    pub fn win32_badge(&self) -> Option<String> {
        self.context.win32.map(|value| format!("0x{value:08X}"))
    }

    pub fn clipboard_text(&self) -> String {
        self.def.clipboard_text(&self.context)
    }
}

/// Every code the application can raise.
pub const CATALOGUE: &[ErrorDef] = &[
    ErrorDef {
        code: "PD-1001",
        title: "未检测到可移动设备",
        stage: Stage::Probe,
        why: &[
            "没有插入 U 盘或读卡器",
            "设备使用了 USB 3.x 扩展坞，未被枚举为可移动磁盘",
            "设备被设置为“显示所有设备”时才会出现的固定磁盘类型",
        ],
        fix: &[
            "重新插拔设备，或换一个 USB 端口",
            "在设置 → 设备中打开“显示所有设备”",
            "重新插拔后点击“更换设备”重新扫描",
        ],
    },
    ErrorDef {
        code: "PD-1002",
        title: "目标设备被占用",
        stage: Stage::Preflight,
        why: &[
            "资源管理器或其他程序正在读写该设备",
            "杀毒软件正在扫描 U 盘",
            "设备上有未关闭的文件或已打开的命令行窗口",
        ],
        fix: &[
            "关闭所有占用该设备的窗口与程序",
            "暂时退出杀毒软件的实时防护",
            "等待几秒后重试，或重新插拔设备",
        ],
    },
    ErrorDef {
        code: "PD-1003",
        title: "需要管理员权限",
        stage: Stage::Elevation,
        why: &[
            "分区、格式化与引导写入需要以管理员身份运行",
            "当前账户受组策略限制，无法提权",
        ],
        fix: &[
            "在提示中选择“是”以管理员身份重新启动",
            "若无法提权，请改用“生成 ISO”并交给有权限的机器写入",
        ],
    },
    ErrorDef {
        code: "PD-1004",
        title: "设备容量不足",
        stage: Stage::Preflight,
        why: &[
            "设备可用空间小于制作所需的最小容量",
            "设备的实际容量与标称容量不符（扩容盘）",
        ],
        fix: &[
            "更换容量不小于 1 GB 的设备",
            "用“还原磁盘”重建分区表后重试",
        ],
    },
    ErrorDef {
        code: "PD-1005",
        title: "分区表写入失败",
        stage: Stage::Partition,
        why: &[
            "设备写保护开关处于开启状态",
            "设备存在坏块，无法写入分区表",
            "磁盘管理或第三方分区工具同时占用了该设备",
        ],
        fix: &[
            "关闭设备上的写保护开关",
            "关闭磁盘管理与所有分区工具后重试",
            "换用“还原磁盘”重建分区表，若仍失败请更换设备",
        ],
    },
    ErrorDef {
        code: "PD-1006",
        title: "数据区格式化失败",
        stage: Stage::Format,
        why: &[
            "所选文件系统与分区容量不匹配（如 FAT32 单分区超过 32 GB）",
            "设备存在坏块",
            "格式化过程中设备被拔出或断电",
        ],
        fix: &[
            "改用 exFAT 或 NTFS，或缩小分区容量",
            "保持设备连接稳定，不要使用前置 USB 面板",
            "重新制作一次",
        ],
    },
    ErrorDef {
        code: "PD-1007",
        title: "引导文件写入失败",
        stage: Stage::WriteBoot,
        why: &[
            "内置引导组件缺失或被安全软件隔离",
            "EFI 分区空间不足",
            "目标分区被其他程序锁定",
        ],
        fix: &[
            "确认程序目录下 Bin 文件夹完整",
            "把该目录加入杀毒软件白名单",
            "关闭占用目标分区的程序后重试",
        ],
    },
    ErrorDef {
        code: "PD-2001",
        title: "未检测到已制作的 PE",
        stage: Stage::Preflight,
        why: &[
            "该设备不是由 PanDa PE 制作的",
            "设备上的 BOOT 目录或内核文件已被删除或改名",
        ],
        fix: &[
            "改用“开始制作”全新制作一次",
            "若确实是自己删除过文件，也请重新制作",
        ],
    },
    ErrorDef {
        code: "PD-2002",
        title: "内核文件替换失败",
        stage: Stage::WriteBoot,
        why: &[
            "EFI 分区空间不足，放不下新的内核",
            "旧内核文件被占用或被设置为只读",
            "设备在写入过程中被拔出",
        ],
        fix: &[
            "重新插拔设备后重试",
            "关闭杀毒软件后重试",
            "若多次失败，改用“开始制作”全新制作",
        ],
    },
    ErrorDef {
        code: "PD-2003",
        title: "外部配置更新失败",
        stage: Stage::CopyFiles,
        why: &[
            "数据区剩余空间不足",
            "外部配置文件正在被编辑器中打开",
        ],
        fix: &["关闭正在编辑该配置的程序后重试", "清理数据区空间后重试"],
    },
    ErrorDef {
        code: "PD-3001",
        title: "输出路径不可写",
        stage: Stage::Preflight,
        why: &[
            "目标目录不存在或没有写入权限",
            "同名文件正被占用或被设置为只读",
            "磁盘剩余空间小于镜像大小",
        ],
        fix: &[
            "换一个可写的目录",
            "关闭占用同名文件的程序",
            "清理磁盘空间后重试",
        ],
    },
    ErrorDef {
        code: "PD-3002",
        title: "镜像生成工具调用失败",
        stage: Stage::BuildImage,
        why: &[
            "Bin\\Tools\\oscdimg.exe 缺失，或被安全软件隔离",
            "启动引导文件（etfsboot.com / efisys.bin）缺失",
            "源目录被其他程序锁定",
        ],
        fix: &[
            "确认 Bin\\tools 下文件完整",
            "把程序目录加入杀毒软件白名单",
            "关闭占用源目录的程序后重试",
        ],
    },
    ErrorDef {
        code: "PD-3003",
        title: "校验文件写入失败",
        stage: Stage::Verify,
        why: &["镜像所在目录不可写", "校验工具无法对镜像取样"],
        fix: &["换一个可写的输出目录", "关闭占用镜像文件的程序后重试"],
    },
    ErrorDef {
        code: "PD-4001",
        title: "未检测到可还原的制作记录",
        stage: Stage::Preflight,
        why: &[
            "该设备不是由 PanDa PE 制作的",
            "设备的分区结构已被其他工具改写",
        ],
        fix: &[
            "确认选择的是正确的设备",
            "直接使用“开始制作”，它会自动清理旧分区",
        ],
    },
    ErrorDef {
        code: "PD-5001",
        title: "安装目录不可写",
        stage: Stage::Preflight,
        why: &[
            "系统盘剩余空间不足",
            "系统盘被写保护或受组策略限制",
            "目标目录已存在且被其他程序占用",
        ],
        fix: &[
            "清理系统盘空间后重试",
            "关闭占用该目录的程序",
            "在设置中改用其他安装位置",
        ],
    },
    ErrorDef {
        code: "PD-6001",
        title: "找不到要修改的内核镜像",
        stage: Stage::Preflight,
        why: &[
            "Data\\wim 下没有 boot.wim",
            "镜像被移动或删除了",
        ],
        fix: &[
            "先把 boot.wim 放进 Data\\wim",
            "或者在这里点“在线获取”下载一份",
        ],
    },
    ErrorDef {
        code: "PD-6002",
        title: "挂载内核镜像失败",
        stage: Stage::External,
        why: &[
            "没有以管理员身份运行",
            "镜像正被另一个 dism 会话挂载",
            "上次的挂载没有清理干净",
        ],
        fix: &[
            "以管理员身份重新打开本程序",
            "用 dism /Cleanup-Wim 清理残留的挂载",
            "确认镜像没有在别处打开",
        ],
    },
    ErrorDef {
        code: "PD-6003",
        title: "文件复制到内核失败",
        stage: Stage::CopyFiles,
        why: &[
            "源目录里有文件正被占用",
            "镜像空间不足",
            "目标路径在镜像里是只读的",
        ],
        fix: &[
            "关掉正在使用该文件的程序",
            "换一份体积小一些的组件",
            "重新挂载后再试一次",
        ],
    },
    ErrorDef {
        code: "PD-6004",
        title: "注册表导入失败",
        stage: Stage::RegisterBoot,
        why: &[
            "注册表文件不是有效的 .reg",
            "文件里的键名与所选 hive 对不上",
            "hive 正被另一个进程加载",
        ],
        fix: &[
            "用记事本打开确认文件头是 Windows Registry Editor",
            "把这一行的 hive 改成文件里实际使用的那个",
            "重启本程序，让上一次的临时 hive 卸载掉",
        ],
    },
    ErrorDef {
        code: "PD-6005",
        title: "驱动集成失败",
        stage: Stage::WriteBoot,
        why: &[
            "驱动包里没有 inf",
            "inf 的架构与内核不一致",
            "驱动包损坏或解包不完整",
        ],
        fix: &[
            "确认这个包装的是 x64 驱动",
            "换一个目录版本的驱动包",
            "重新下载驱动包后再集成",
        ],
    },
    ErrorDef {
        code: "PD-6007",
        title: "找不到 aria2c",
        stage: Stage::Preflight,
        why: &[
            "Bin\\tools 里没有 aria2c.exe",
            "PATH 上也没有 aria2c",
        ],
        fix: &[
            "把 aria2c.exe 放进 Bin\\tools",
            "或者把 aria2 解压目录加进 PATH",
        ],
    },
    ErrorDef {
        code: "PD-6008",
        title: "内核下载失败",
        stage: Stage::External,
        why: &[
            "下载地址没有配置，或者填的不是 http(s) 地址",
            "网络不通，或服务器拒绝连接",
            "服务器返回的不是镜像（比如一个错误页）",
        ],
        fix: &[
            "把一行 https:// 地址写进 data\\online\\kernel.txt",
            "换一个网络环境后重试，aria2c 会接着上次的位置继续",
            "确认地址指向的是 boot.wim 本体",
        ],
    },
    ErrorDef {
        code: "PD-6006",
        title: "内核改动提交失败",
        stage: Stage::Cleanup,
        why: &[
            "镜像文件被占用，无法写回",
            "剩余空间不足以写入新的镜像",
        ],
        fix: &[
            "关闭正在读取该镜像的程序",
            "清理磁盘空间后重试",
        ],
    },
];

/// Looks a code up by its `PD-xxxx` text.
pub fn lookup(code: &str) -> Option<&'static ErrorDef> {
    CATALOGUE.iter().find(|entry| entry.code == code)
}

/// Looks up a code that is known to exist.
///
/// Only ever called with literals that appear in [`CATALOGUE`]; the test suite
/// pins the whole table, so a typo fails the build rather than the user's job.
pub fn require(code: &str) -> &'static ErrorDef {
    lookup(code).unwrap_or_else(|| panic!("error code {code} is missing from the catalogue"))
}

/// Turns a raw `GetLastError` value into a short readable message.
pub fn describe_win32(code: u32) -> String {
    crate::process::format_message(code).unwrap_or_else(|| format!("系统错误 {code}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalogue_has_the_documented_codes() {
        // 15 for the four original blocks, plus the six 自定义 raises when an
        // image cannot be mounted, filled or committed.
        assert_eq!(CATALOGUE.len(), 23, "the design documents exactly 23 codes");
    }

    #[test]
    fn codes_are_unique_and_well_formed() {
        let mut seen = HashSet::new();
        for entry in CATALOGUE {
            assert!(seen.insert(entry.code), "duplicate code {}", entry.code);
            assert_eq!(entry.code.len(), 7, "{}: expected PD-xxxx", entry.code);
            assert!(entry.code.starts_with("PD-"), "{}: bad prefix", entry.code);
            assert!(
                entry.code[3..].chars().all(|c| c.is_ascii_digit()),
                "{}: serial must be digits",
                entry.code
            );
        }
    }

    #[test]
    fn every_code_carries_advice() {
        for entry in CATALOGUE {
            assert!(!entry.title.is_empty(), "{} has no title", entry.code);
            assert!(!entry.why.is_empty(), "{} has no causes", entry.code);
            assert!(!entry.fix.is_empty(), "{} has no remedies", entry.code);
        }
    }

    #[test]
    fn block_is_derived_from_the_leading_digit() {
        assert_eq!(lookup("PD-1002").unwrap().block(), Block::Device);
        assert_eq!(lookup("PD-2002").unwrap().block(), Block::Upgrade);
        assert_eq!(lookup("PD-3002").unwrap().block(), Block::Iso);
        assert_eq!(lookup("PD-4001").unwrap().block(), Block::Restore);
        assert_eq!(lookup("PD-5001").unwrap().block(), Block::Local);
    }

    #[test]
    fn clipboard_payload_lists_the_documented_fields() {
        let failure = Failure::new(lookup("PD-1005").unwrap())
            .with_win32(0x0000_0019)
            .with_target("金士顿 DTX 32G (E:)")
            .with_at("2026-09-13 14:02");
        let text = failure.clipboard_text();
        assert!(text.contains("错误码: PD-1005"));
        assert!(text.contains("系统错误码: 0x00000019"));
        assert!(text.contains("失败阶段: 分区"));
        assert!(text.contains("目标对象: 金士顿 DTX 32G (E:)"));
        assert!(text.contains("发生时间: 2026-09-13 14:02"));
        assert!(text.contains("程序版本: "));
        assert!(text.contains("系统环境: "));
    }
}
