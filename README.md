# PanDa PE

PanDa PE 启动盘制作工具 —— 把 U 盘或一张 ISO 变成可以引导的 WinPE 维护盘。

项目已从 C++/Win32 迁移到 **Rust**：引擎（`panda-core`）与界面（`panda-app`）分离，界面用
**iced** 的软件渲染后端绘制，因此同一个可执行文件不依赖显卡驱动、也不需要 D3D 运行时。

## 系统范围

| 构建 | 目标三元组 | 最低系统 |
|---|---|---|
| 默认（CI 产出） | `x86_64-pc-windows-msvc` | Windows 10 |
| Windows 7 SP1 | `x86_64-win7-windows-msvc`（Tier 3，实验性） | Windows 7 SP1 |

Windows XP **不受支持**：程序启动时即检测系统版本，弹出「PanDa PE 制作工具不支持 XP 系统」，
点击「确定」后打开官网，不会进入主界面。判定逻辑在 `panda-core::os`，由
`os::tests::xp_and_vista_are_rejected` 与 `os::tests::the_xp_message_matches_the_approved_wording` 守住。

## 架构

```text
crates/
├── panda-core/   引擎：零第三方依赖
└── panda-app/    iced 界面：只依赖 iced 与本机引擎
```

`panda-core` **没有任何第三方依赖**，这不是洁癖而是工程约束：

* 所有 Win32 入口（`user32`、`kernel32`、`setupapi`、`comdlg32` …）都在 `cfg(windows)` 模块里
  手工声明，不引入 bindings crate；
* 结果是整个引擎可以用一条 `cargo test -p panda-core` 在任何机器上验证，不需要 C 工具链、
  不需要链接器，也不挑目标平台；
* 它同时是 Windows 7 构建的可行性基础：目标平台越弱，依赖越少越好。

纯逻辑部分（分区规划、命令行拼装、输出解析、色彩计算、配置读写）与平台无关，随处在任意
宿主上编译与单测；只有真正调用 Windows API 的模块被 `cfg(windows)` 收口。

### 为什么界面用软件渲染

`panda-app` 只打开 iced 的 `tiny-skia` 后端，**刻意关掉默认的 `wgpu`**：

`wgpu-hal` 会静态导入 `d3d12.dll`，而 Windows 7 上不存在这个动态库，进程会在**加载期**直接
失败 —— 这发生在任何运行时代码之前，所以「先试 GPU、失败再回退」这种策略根本来不及生效。
只留纯 CPU 光栅化，配合 `softbuffer` 窗口后端，在没有可用 GPU 的机器上也能跑起来。

图标同样受这条约束影响：界面里所有图形都是 `canvas::Program` 在运行时画出来的矢量路径，
而不是内联 SVG —— 软件后端只会把整张图压成一个颜色，`iced_widget::Svg` 并没有暴露这个参数，
所以图标无法跟随主题色，只能自己画。

### 主题

界面不硬编码任何一个十六进制色值。`panda-core::tokens` 把设计基线（Ethereal 风格）换算成
一组令牌，`panda-app::theme::Skin` 再桥接到 iced 的 `Color`。改一个色相值，整窗重绘。

## 功能

- **U 盘制作** —— 单分区 / 双分区 / 三分区 / Ventoy；引导方式（USB-HDD、ZIP、CHS、ZIP-CHS，
  仅三分区）；文件系统随布局收敛（单分区固定 FAT32、Ventoy 固定 exFAT）
- **EFI 证书方案** —— 默认 PCA 2011 / 仅 CA 2023 / 多证书（2011 + 2023 双启动）
- **免格升级** —— 只替换 PE 内核，保留数据区内容；可选同时刷新外部配置
- **还原磁盘** —— 把制作过的 U 盘恢复成单个普通卷
- **ISO 制作** —— `oscdimg` 打包，可选 2023 证书与校验文件（SHA256 / SHA1 / MD5）
- **本地模式** —— 给当前系统添加启动项，安装到 `%SystemDrive%\PanDaTech\PE`
- **模拟启动** —— QEMU 验证 BIOS / UEFI (x64)
- **Ventoy 组件更新** —— 独立的更新通道，不与普通免格升级共用流程
- **失败诊断** —— 15 条错误码（`PD-xxxx`），每条带原因、处理建议与 Windows 错误码，可一键复制或导出日志

## 目录结构

```text
PanDaPE-Maker/
├── .github/workflows/
│   ├── build.yml                 # 测试、lint、构建并打包
│   └── win7-poc.yml              # 手工触发的 Windows 7 兼容性验证
├── crates/
│   ├── panda-core/
│   │   └── src/
│   │       ├── model.rs          # 领域枚举：布局、文件系统、证书、作业、分区
│   │       ├── session.rs        # 界面状态机与消息
│   │       ├── job.rs            # 作业规划与执行
│   │       ├── partition.rs      # 分区方案（diskpart / BOOTICE / fbinst）
│   │       ├── payload.rs        # 内置组件拷贝
│   │       ├── ventoy.rs         # Ventoy 组件安装与升级
│   │       ├── iso.rs            # oscdimg 打包与校验
│   │       ├── local.rs          # 本地模式启动项注册
│   │       ├── device.rs         # 可移动磁盘枚举
│   │       ├── qemu.rs           # 模拟启动参数
│   │       ├── error.rs          # 错误码目录
│   │       ├── tokens.rs         # 设计令牌
│   │       └── paths.rs          # Bin\ 资源定位
│   └── panda-app/
│       └── src/
│           ├── main.rs           # 入口与 XP 拦截
│           ├── app.rs            # iced 程序、窗口、侧栏
│           ├── pages.rs          # 六个页面与弹窗
│           ├── widgets.rs        # 共享版式
│           ├── icons.rs          # 矢量图标
│           ├── style.rs          # 控件样式
│           ├── theme.rs          # 令牌 → iced 颜色
│           ├── runner.rs         # 作业线程
│           └── dialog.rs         # 原生 Win32 对话框
├── bin/                          # 随程序分发的资源（见下）
└── rust-toolchain.toml
```

### `bin/` 是运行时资源，不是源码

程序是可移植布局：`Bin\boot`、`Bin\tools`、`Bin\local`、`Bin\pack` 与外部配置文件都在
exe 同级目录下按名字查找（`panda-core::paths`）。缺了它们，制作流程会在启动前就被拦下并报
`PD-3002`，而不是写到一半才失败。

## 构建

需要 Rust 1.90（`rust-toolchain.toml` 已锁定）。

```powershell
# 引擎测试（无需任何系统组件）
cargo test -p panda-core

# 界面
cargo build --release -p panda-app
# → target\release\PanDaPE-Maker.exe
```

发布产物需要带上 `bin/`，即把 `bin` 目录复制成 exe 同级的 `Bin`。

## GitHub Actions

`build.yml` 在每次 push、PR 与手工触发时运行：

1. `cargo test -p panda-core --all-targets`
2. `cargo clippy`（引擎与界面）
3. `cargo build --release -p panda-app`
4. 校验 exe 已生成，连同 `bin/` 打包为 `PanDaPE-Maker-windows-x64.zip` 上传

`win7-poc.yml` 是独立的手工工作流：用 nightly 加 Tier 3 目标与 `-Z build-std` 构建
Windows 7 版本。它是可行性验证，允许失败，不参与默认流水线。

## License

MIT
