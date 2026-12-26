# PanDa PE

PanDa PE 启动盘制作工具 —— 把 U 盘或一张 ISO 变成可以引导的 WinPE 维护盘。

项目已从 C++/Win32 迁移到 **Rust**：引擎（`pandape-maker-core`）与界面（`pandape-maker-gui`）分离，界面用
**CPUI** 的软件渲染后端（softbuffer，Windows 上走 GDI BitBlt）绘制，因此同一个可执行文件
不依赖显卡驱动、也不需要 D3D 运行时。

## 系统范围

- 64 位版：`x86_64-pc-windows-msvc` + YY-Thunks，最低 Windows 7 SP1，使用 `Bin\Tools\x64`；
- 32 位版：`i686-pc-windows-msvc` + YY-Thunks，最低 Windows 7 SP1，使用 `Bin\Tools\x86`；
- 两个架构由 CI 分别出包，同一架构包内只保留对应 `Tools\<arch>` 工具目录。

Windows 7 SP1 兼容来自 YY-Thunks（`build.rs` 通过 `YY_THUNKS_OBJ` 以 `rustc-link-arg` 传入对应架构的
`YY_Thunks_for_Win7.obj` 裸路径，CI 再用 `.github/scripts/link_wrapper.py` 包装 `link.exe` 把这个 `.obj` 移到链接命令行
最前面，抢在 `user32.lib` 与 API-set 导入库之前绑定 `__imp_*`，并在构建前 `cargo clean -p pandape-maker-gui` 强制重链；链接后 CI 写入
子系统版本 6.1，等价于 `editbin /SUBSYSTEM:WINDOWS,6.01`，并用 `.github/scripts/check_win7_imports.py` 审计导入表），
**不使用** nightly 编译器、`x86_64-win7-windows-msvc` Tier 3 目标或 `-Z build-std`。

Windows XP **不受支持**：程序启动时即检测系统版本，弹出「PanDa PE 制作工具不支持 XP 系统」，
点击「确定」后打开官网，不会进入主界面。判定逻辑在 `pandape_maker_core::os`，由
`os::tests::xp_and_vista_are_rejected` 与 `os::tests::the_xp_message_matches_the_approved_wording` 守住。

## 架构

```text
crates/
├── pandape-maker-core/   引擎：零第三方依赖
└── pandape-maker-gui/    CPUI 界面：只依赖 cpui 与本机引擎
```

`pandape-maker-core` **没有任何第三方依赖**，这不是洁癖而是工程约束：

* 所有 Win32 入口（`user32`、`kernel32`、`setupapi`、`comdlg32` …）都在 `cfg(windows)` 模块里
  手工声明，不引入 bindings crate；
* 结果是整个引擎可以用一条 `cargo test -p pandape-maker-core` 在任何机器上验证，不需要 C 工具链、
  不需要链接器，也不挑目标平台；
* 它同时是 Windows 7 构建的可行性基础：目标平台越弱，依赖越少越好。

纯逻辑部分（分区规划、命令行拼装、输出解析、色彩计算、配置读写）与平台无关，随处在任意
宿主上编译与单测；只有真正调用 Windows API 的模块被 `cfg(windows)` 收口。

### 为什么界面用软件渲染

`pandape-maker-gui` 使用 CPUI 自带的 CPU 软件渲染（`softbuffer`），不引入 `wgpu`：

`wgpu-hal` 会静态导入 `d3d12.dll`，而 Windows 7 上不存在这个动态库，进程会在**加载期**直接
失败 —— 这发生在任何运行时代码之前，所以「先试 GPU、失败再回退」这种策略根本来不及生效。
纯 CPU 光栅化配合 GDI 呈现，在没有可用 GPU 或显卡驱动的机器上也能跑起来。

界面视觉、布局与图标同步自 Iced 时期定型的版式：图标在 `pandape_maker_gui::icons` 中以 SVG 矢量路径自绘
（CPUI 内置图标只用于局部勾号等通用符号）；品牌图标由 `pandape_maker_core::icon::ico` 提取 128×128 帧转为 RGBA
位图，保证任务栏与窗口标题栏一致。通知沿用灵动岛胶囊：主页居中、U 盘 / ISO / 本地模式放在页头右侧不挡底部按钮，
超时后折叠进侧栏头盒，接入设备通知点击即显示全部设备。动画用自研墙钟缓动（`motion::Ease`）驱动，弹窗遮罩淡入而面板保持不透明。

### 主题

界面不硬编码任何一个十六进制色值。`pandape_maker_core::tokens` 把设计基线（Ethereal 风格）换算成
一组令牌，`pandape_maker_gui::theme::Skin` 再桥接到 CPUI 的 `Color` 与 `Theme`。改一个色相值，整窗重绘。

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
│   └── build.yml                 # 测试、lint、x64/x86 构建、Win7 导入审计并打包
├── .github/scripts/
│   └── check_win7_imports.py     # PE 导入表审计：拦截 Win8+ API 与 api-ms-* 泄漏
├── crates/
│   ├── pandape-maker-core/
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
│   └── pandape-maker-gui/
│       └── src/
│           ├── main.rs           # 入口与 XP 拦截
│           ├── app.rs            # CPUI 程序、状态桥接、后台作业线程与侧栏
│           ├── views.rs          # 各页面、进度/完成/失败页与弹窗正文
│           ├── kit.rs            # 间距常量与共享卡片/设置行组件
│           ├── icons.rs          # Iced 定型的 SVG 矢量图标自绘与品牌位图
│           ├── motion.rs         # 墙钟指数缓动 Ease（折叠、切页、通知、弹窗）
│           └── theme.rs          # 令牌 → CPUI 颜色、主题与字体
├── bin/                          # 随程序分发的资源（见下）
└── rust-toolchain.toml
```

### `bin/` 是运行时资源，不是源码

程序是可移植布局：`Bin\Boot`、`Bin\Tools`、`Bin\local`、`Bin\Pack` 与外部配置目录都在
exe 同级目录下按名字查找（`pandape_maker_core::paths`）。缺了它们，制作流程会在启动前就被拦下并报
`PD-3002`，而不是写到一半才失败。

- `Bin\Tools\`：安装包里**直接平铺**本包架构的 4 个工具（`diskoa.exe`、`fbinst.exe`、`oscdimg.exe`、`qemu.exe`），不加 `x64`/`x86` 子目录；证书状态查询已改为 Win32 API 内嵌实现（直接读固件 `db`/`dbx`），**不再依赖 `efi_status.exe`**，x64/x86 包均无需附带该工具。仅在本机为 UEFI 启动且已启用安全启动（非 Setup Mode）时显示本地模式的「查询签名状态」；BIOS 启动或 UEFI 未开启安全启动时自动隐藏，U 盘「EFI 证书方案」与 ISO「2023 证书」选项不受影响。已移除 `BOOTICE.exe`、`fatio.exe` 以及旧的 `bios.bin` / `efi32.bin` / `efi64.bin` / `vgabios` 固件文件。
  - 程序查找上述 4 个架构工具时**优先查 `Tools\<arch>`（编译架构对应的 `x64` 或 `x86`）**，文件存在就用，否则回退 `Tools\<文件名>`。因此现在的单架构扁平包和未来合并的 x64+x86 双架构包（带 `Tools\x64`、`Tools\x86` 子目录）用同一份二进制都能自动选对架构工具。
  - 仓库源码里的 `bin/Tools/x64` 与 `bin/Tools/x86` 是 CI 给两种架构分别打包用的源目录，打包时由 CI 拍平进包内 `Tools` 根。
- `Bin\Pack\`：与样本一致，仅平铺 `bootmgfw.efi`（PCA 2011）、`bootmgfw_EX.efi`（CA 2023）及各自 `.mui` 共 4 个文件，没有 `Store` 子目录，也没有 Grub/shim。EFI 卷只写引导管理器、`.mui` 和布局内核，**不再附带 `bcd` / `boot.sdi` / `boot.stl` 模板存储**（启动存储交由用户后续替换自己的 ISO 壳 `Bin\boot` 提供）。
- `Bin\Data\PanDaPE\`：外置工具目录（`PanDaPE.ini` 等外置配置也放这里），由使用者自行在本机创建和复制内容，`.gitignore` 已忽略，仓库与 CI 包都不携带外置工具；制作时若存在会安装到 U 盘数据区 `\PanDaPE`。之前误建的 `Bin\Tools\PanDaPE` 已删除。
- 单分区 EFI 引导不使用 Grub2 双证书菜单：把所选链引导管理器写为 `EFI\BOOT\BOOTX64.EFI` 并附带 `.mui`。
- 模拟启动调用样本的 **QEMU-PE-Boot** `qemu.exe`（非标准 `qemu-system` 参数）：`ram=<MiB> boot=bios|efi64|efi32 accel=tcg disk=<物理盘号>`。EDK2 固件与 BIOS ROM 由 `qemu.exe` 内嵌资源自动释放（不需要外部 `bios.bin`/`efi*.bin`/`vgabios`），且内部对物理盘使用 `snapshot=on,copy-on-read=on` 快照覆盖保护真实介质。
- **分区后处理（无 BOOTICE / 无 fatio）**：完全对齐样本的 diskpart 制作模式，无论分区布局由 `diskoa` 还是 `diskpart` 引擎创建，后处理统一调用 `diskoa` 子命令——写卷标 `label`、写主引导记录 `mbr nt6`、激活分区 `active`、写引导扇区 `pbr bootmgr`、隐藏 EFI 分区 `hide`；UD 隐藏区仍由 `fbinst` 写入 `ud.fba`。设备识别同样可由 `diskoa list disk`（输出总线号与媒体类型，USB 总线可据此识别）完成。

## 构建

需要 Rust 1.99.1（`rust-toolchain.toml` 已锁定，最低 `rust-version` 1.89）。本地直接构建不带
YY-Thunks；设置环境变量 `YY_THUNKS_OBJ` 指向 `YY_Thunks_for_Win7.obj` 后会链接 Win7 垫片，
再执行 `editbin /SUBSYSTEM:WINDOWS,6.01 target\release\PanDaPE-Maker.exe` 即与 CI 一致。

```powershell
# 引擎测试（无需任何系统组件）
cargo test -p pandape-maker-core

# 界面
cargo build --release -p pandape-maker-gui
# → target\release\PanDaPE-Maker.exe
```

发布产物需要带上 `bin/`，即把 `bin` 目录复制成 exe 同级的 `Bin`。

## GitHub Actions

`build.yml` 在每次 push、PR 与手工触发时运行：

01、`core` 任务：跑 `cargo test -p pandape-maker-core --all-targets`、`cargo check -p pandape-maker-core --target i686-pc-windows-msvc` 与 `cargo clippy`（引擎与界面）；
02、`app` 矩阵任务：分别用 `x86_64-pc-windows-msvc` 与 `i686-pc-windows-msvc` 执行 `cargo test --release -p pandape-maker-gui --target ...`（测试跳过 YY-Thunks 链接以保留控制台输出）；
03、下载 YY-Thunks v1.2.3 的 `YY-Thunks-Objs.zip`，按架构用 `YY_THUNKS_OBJ` 指向 `objs/x64/` 或 `objs/x86/` 执行 `cargo build --release`；
04、写入 PE 可选头 6.1（OS / SubsystemVersion），跑 `.github/scripts/check_win7_imports.py` 审计导入表（拒绝 `GetPointerType`、`WaitOnAddress` 系、`ProcessPrng`、非 CRT 的 `api-ms-win-*` 与 `bcryptprimitives.dll` 等泄漏），并校验 exe 图标像素与 `Machine` 字段（x64 `0x8664` / x86 `0x14c`）；
05、连同 `bin/` 打包上传 `PanDaPE-Maker-windows-x64` 与 `PanDaPE-Maker-windows-x86` 两个 artifact：包内 `Bin\Tools` 直接扁平放本架构 4 个 exe（无架构子目录、无 BOOTICE/fatio、无外置包下载），`Bin\Pack` 只含 4 个引导管理器文件，`Bin\boot` 按样本原样打包（不附带额外 Store 模板），不附带 `Config.ini`，不再运行独立的 Win7 POC 工作流。

### `data\config.json` 与设置页约定

- **`data\config.json`（用户偏好，支持中文注释）**：存放在 `PanDaPE-Maker.exe` 同级 `data` 文件夹（目录不可写时回退 `%APPDATA%\PanDaPE`）。启动时若不存在会自动生成带中文 `//` 单行注释与 UTF-8 BOM 的默认配置（已存在则不覆盖）；解析器支持 `//` 行注释、`/* ... */` 块注释、尾随逗号与 BOM，即使被旧编辑器另存为 ANSI/GBK 也不会丢配置。手动修改 `efiSizeMib`（范围 **2048–8192 MB**，默认 2048，越界自动收拢）后保存、重启程序生效；界面里修改设置时自动写回本文件且保留中文注释。已移除 `Config.ini` 及死配置键 `bootPlan` / `windowWidth` / `windowHeight`；窗口为固定尺寸，不可手动拖拽改大小。
- **临时调试参数 `--custom-preview`**（后续将移除）：以 `PanDaPE-Maker.exe --custom-preview` 启动后直接进入自定义 UI 首页；该模式下在自定义各子页之间切换不会自动触发 `FetchKernel` 内核下载，手动点「在线获取」也会被拦截并提示跳过 aria2c，方便在尚未放入 `aria2c.exe` 和 pedownload 列表时调整自定义页版式。
- **设置页为单层双 Tab**（常规 / 通知与日志），不加二级侧边栏。「常规」内含外观（3 张可点击主题预览：跟随系统半浅半深 / 浅色 / 深色，原「明暗模式」分段行已移除）与制作（分区引擎、EFI 分区大小），色相行色板+滑条与圆角滑条+数值统一收进 300 DIP 右槽对齐；「显示所有设备」挪入「高级选项」折叠面板。灵动通知全页统一放在标题栏右侧空白带（最小化按钮左侧，纵向 5–59 DIP，不碰页头 64 DIP 起的标题或设置/关于 Tab）。动画固定开启、侧栏固定圆角卡片样式（折叠只用标题栏按钮）；系统通知、任务栏进度与灵动通知本体固定开启（无总开关，避免误关后漏看劣质 U 盘等提醒）；`PE 内核新版本`、`签名检测结果` 两个分类开关及其灵动通知已移除（内核升级入口仍在侧栏与 U 盘页，签名结果仍显示在本地模式状态卡）；日志级别 / 日志上限 / 日志文件收进默认收起的「高级选项」折叠面板。

### 内嵌字体子集

- `assets/MiSans-Medium.ttf` 仅保留程序源码用到的字形（约 192 KiB）；新增界面文案后运行 `python scripts/subset_font.py` 会从原字体按最新源码字符重新生成。

## License

MIT
