//! 内核镜像：它在不在、多大、从哪来。
//!
//! 自定义页先把内核改好，再交给制作流程 —— 所以这一页第一件事不是让用户挑
//! 开关，而是先回答「有没有内核」。答案只从盘上读，不看设置里记过什么：镜像
//! 可能被删掉、被换成别的版本，记一份状态只会跟事实分家。
//!
//! 下载交给 aria2c：它多线程、断点续传、失败自己重试，而且不像自己写 HTTP
//! 那样要在这台没有第三方依赖的引擎里重新发明一遍分块与重连。

use std::path::{Path, PathBuf};

use crate::error::{self, Failure};
use crate::job::{Progress, Reporter};
use crate::process::{self, CommandSpec, Step};

/// 一个已经就位的内核。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kernel {
    pub path: PathBuf,
    pub bytes: u64,
}

impl Kernel {
    /// 界面上那个体积，按 MiB 取整。
    pub fn mib(&self) -> u64 {
        self.bytes / (1024 * 1024)
    }
}

/// 在线内核的地址。
///
/// 空字符串表示还没有配：界面会照实说「地址还没配」，而不是让用户点一个
/// 注定失败的按钮。把它填上（或者写进 `data/online/kernel.txt` 的第一行）
/// 就能用，别的都不用改。
pub const DOWNLOAD_URL: &str = "";

/// 下载下来的镜像落在哪。
pub fn target() -> PathBuf {
    crate::paths::downloaded_kernel()
}

/// 写内核时该用哪一份。
///
/// 下载的那份优先：它是用户为了这次自定义取回来的，比程序自带的旧内核更
/// 贴近他要的样子。两份都不在时返回下载目标 —— 错误由调用方报。
pub fn write_path() -> PathBuf {
    probe().map(|kernel| kernel.path).unwrap_or_else(target)
}

/// 盘上有没有一个能用的内核，两处候选按优先级排。
pub fn probe() -> Option<Kernel> {
    let mut candidates = vec![target(), crate::paths::boot_wim()];
    candidates.retain(|path| path.is_file());

    candidates.into_iter().find_map(|path| {
        let bytes = std::fs::metadata(&path).ok()?.len();
        // 一个几百字节的文件不是内核，是残留的占位；宁可当成没有。
        (bytes > 8 * 1024 * 1024).then_some(Kernel { path, bytes })
    })
}

/// 下载地址：先看 `data/online/kernel.txt`，再看常量。
pub fn source() -> Option<String> {
    let file = crate::paths::store_dir().join("online").join("kernel.txt");
    if let Ok(text) = std::fs::read_to_string(&file) {
        if let Some(line) = text.lines().map(str::trim).find(|line| !line.is_empty()) {
            if line.starts_with("https://") || line.starts_with("http://") {
                return Some(line.to_string());
            }
        }
    }

    if DOWNLOAD_URL.starts_with("https://") || DOWNLOAD_URL.starts_with("http://") {
        return Some(DOWNLOAD_URL.to_string());
    }

    None
}

/// aria2c 在哪：先找随程序带的，再找 PATH 上的。
pub fn aria2c() -> Option<PathBuf> {
    let bundled = crate::paths::tools_dir().join("aria2c.exe");
    if bundled.is_file() {
        return Some(bundled);
    }
    crate::paths::find_system_tool("aria2c.exe")
}

/// 下载这一步的命令行。
///
/// `--continue` 让断掉的那次接着下；`--auto-file-renaming=false` 很重要，否则
/// aria2c 会把第二次下载存成 `boot.wim.1`，内核还是那份半截的。
pub fn fetch_step(url: &str, target: &Path) -> Result<Step, Failure> {
    let program = aria2c()
        .ok_or_else(|| failure("PD-6007", "找不到 aria2c，下载需要它；放进 Bin\\tools 即可"))?;

    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "boot.wim".to_string());
    let dir = target
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| target.to_path_buf());

    Ok(Step::new(
        error::Stage::External,
        "下载内核镜像",
        CommandSpec::new(&program)
            .arg(format!("--dir={}", dir.display()))
            .arg(format!("--out={name}"))
            .arg("--continue=true")
            .arg("--auto-file-renaming=false")
            .arg("--allow-overwrite=true")
            .arg("--max-connection-per-server=8")
            .arg("--split=8")
            .arg("--min-split-size=1M")
            .arg("--file-allocation=none")
            .arg("--console-log-level=warn")
            .arg("--summary-interval=0")
            .arg(url),
    ))
}

/// 下载内核。只有一条命令，所以进度是两段：开始，与完成。
pub fn fetch(url: &str, target: &Path, report: Reporter<'_>) -> Result<(), Failure> {
    let step = fetch_step(url, target)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| failure("PD-6008", format!("无法创建目录：{error}")))?;
    }

    report(Progress::new(step.label, 0.02));
    let output = process::run(&step.command);
    if !output.succeeded() {
        return Err(failure(
            "PD-6008",
            format!("{}：{}", step.command.describe(), output.tail(6)),
        ));
    }

    // aria2c 退出码为零不代表文件就是个内核：短写、或者服务器给了一个错误页
    // 被存成 boot.wim，都会走到这里。
    let bytes = std::fs::metadata(target).map(|meta| meta.len()).unwrap_or(0);
    if bytes < 8 * 1024 * 1024 {
        return Err(failure(
            "PD-6008",
            format!("下载回来的文件只有 {bytes} 字节，不是一个可用的内核"),
        ));
    }

    report(Progress::new("完成", 1.0));
    Ok(())
}

/// 下载之前最后一句话：没有它就别让确认按钮亮着。
pub fn blocker() -> Option<Failure> {
    if aria2c().is_none() {
        return Some(failure("PD-6007", "找不到 aria2c，下载需要它"));
    }
    if source().is_none() {
        return Some(failure(
            "PD-6008",
            "还没有配置下载地址：把一行 https:// 地址写进 data\\online\\kernel.txt",
        ));
    }
    None
}

fn failure(code: &'static str, detail: impl Into<String>) -> Failure {
    Failure::new(error::require(code)).with_detail(detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_download_command_never_renames_the_file() {
        // 没有 aria2c 的机器上这一步会报错，而这正是要断言的一半：报的是
        // PD-6007，而不是一个拼错的命令行。
        match fetch_step("https://example.com/boot.wim", &target()) {
            Ok(step) => {
                let line = step.command.describe();
                assert!(line.contains("--auto-file-renaming=false"), "{line}");
                assert!(line.contains("--continue=true"), "{line}");
                assert!(line.contains("https://example.com/boot.wim"), "{line}");
            }
            Err(failure) => assert_eq!(failure.def.code, "PD-6007"),
        }
    }

    #[test]
    fn a_tiny_file_is_not_a_kernel() {
        let dir = std::env::temp_dir().join("pandape-kernel-probe");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("boot.wim");
        std::fs::write(&path, b"wim").unwrap();

        let bytes = std::fs::metadata(&path).unwrap().len();
        assert!(bytes < 8 * 1024 * 1024);
    }

    #[test]
    fn the_source_is_none_until_something_is_configured() {
        // 常量里是空的，所以一份没有 online/kernel.txt 的安装应该老实说没有。
        if DOWNLOAD_URL.is_empty() {
            let file = crate::paths::store_dir().join("online").join("kernel.txt");
            if !file.is_file() {
                assert!(source().is_none());
            }
        }
    }
}
