# PanDa PE

PanDa PE 启动盘制作工具 —— 用 Rust + CPUI 编写的 WinPE U 盘 / ISO 制作工具，最低支持 Windows 7 SP1。

## 功能

- **U 盘制作**：单分区 / 双分区 / 三分区 / Ventoy，免格升级、还原磁盘；EFI 证书支持 2011、2023 或双证书；分区引擎可选自动 / `diskoa` / `diskpart`（后处理统一走 `diskoa` 与 `fbinst`，不依赖 BOOTICE / fatio）。
- **ISO 制作**：`oscdimg` 打包，可选 2023 证书与 SHA256 / SHA1 / MD5 校验文件。
- **本地模式**：写入系统启动项（`%SystemDrive%\PanDaTech\PE`）；证书状态由 Win32 API 内嵌读取固件 `db`/`dbx` 实现（无需 `efi_status.exe`，仅在 UEFI 且开启安全启动时显示）。
- **模拟启动**：调用样本 QEMU-PE-Boot（`ram=<MiB> boot=bios|efi32|efi64 accel=tcg disk=<盘号>`，固件自动释放，物理盘快照保护）。
- **自定义 PE 内核**：自定义页配置组件与菜单并写回内核；内核与 Ventoy 组件支持在线更新；失败诊断带 `PD-xxxx` 错误码。

## 运行要求与 Win7 兼容

- 最低 **Windows 7 SP1**，不支持 XP / Vista（启动时拦截并打开官网）；需管理员权限运行。
- 提供 `x64`（`x86_64-pc-windows-msvc`）与 `x86`（`i686-pc-windows-msvc`）独立安装包。
- Win7 兼容定案：**稳定版 Rust + 普通 MSVC target + YY-Thunks**（禁 nightly / `*-win7-*` 目标 / `-Z build-std`）；`YY_THUNKS_OBJ` 指向对应架构 `YY_Thunks_for_Win7.obj`。
- 界面使用 CPUI 软件渲染（`softbuffer` + GDI BitBlt），不引入 `wgpu` / D3D12，Win7 无显卡驱动也能跑。

## 目录结构

```text
crates/
├── pandape-maker-core/    # 引擎、分区规划、状态机、配置与固件查询（零第三方依赖）
└── pandape-maker-gui/     # CPUI 界面（app / views / kit / icons / theme / motion）
scripts/
└── subset_font.py         # 按源码用到的字符重新生成内嵌字体子集
bin/                       # 运行时资源源目录（CI 打包进 Bin\）
```

## Bin 资源（exe 同级 `Bin\`）

- `Bin\Tools\`：单架构包内平铺 `diskoa.exe`、`fbinst.exe`、`oscdimg.exe`、`qemu.exe` 4 个工具；查找时优先 `Tools\<arch>` 再回退 `Tools\<文件名>`，兼容未来双架构合并包。
- `Bin\Pack\`：仅 `bootmgfw.efi`、`.mui` 与 `bootmgfw_EX.efi`、`.mui` 共 4 个文件，不带 `Store` 模板或 Grub。
- `Bin\boot\`：BIOS 引导文件，按样本原样打包。
- `Bin\data\PanDaPE\`：外置工具目录（用户自行放入，制作时安装到数据区 `\PanDaPE`；仓库与 CI 包不携带）。
- 缺少必需文件会在制作开始前以 `PD-3002` 拦截。

## 配置文件 `data\config.json`

- 位于 `PanDaPE-Maker.exe` 同级 `data\` 下（目录不可写时回退 `%APPDATA%\PanDaPE`）。首次启动自动生成带单行中文 `//` 注释与 UTF-8 BOM 的默认配置，已存在不覆盖。
- 解析支持 `//` 与块注释、尾随逗号；被另存为 ANSI/GBK 时容错解码不丢配置。
- 手改 `efiSizeMib`（2048–8192 MB，默认 2048）保存后重启生效；界面修改自动写回并保留注释。窗口为固定尺寸（无 `windowWidth`/`windowHeight`）。

## 构建与 CI

```powershell
cargo test -p pandape-maker-core
cargo build --release -p pandape-maker-gui   # -> target\release\PanDaPE-Maker.exe
```

本地要出 Win7 包：设 `YY_THUNKS_OBJ` 后构建，再执行 `editbin /SUBSYSTEM:WINDOWS,6.01 target\release\PanDaPE-Maker.exe`，并把 `bin/` 复制为 exe 同级 `Bin/`。

GitHub Actions（`.github/workflows/build.yml`，所有 cargo 命令带 `--locked`）：

01、`core`：core 全目标测试、x86 target check、GUI dev 测试（`PANDAPE_SKIP_WIN7_LINK=1`）及 workspace clippy；
02、`app`（x64 / x86）：链接 YY-Thunks 构建 release（thin LTO），写入 PE 版本 6.1，跑 `check_win7_imports.py` 审计导入表与 `Machine` 字段；
03、打包上传 `PanDaPE-Maker-windows-x64` / `PanDaPE-Maker-windows-x86`（扁平 `Tools`、4 文件 `Pack`、无 `Config.ini`）。

## 维护备忘

- **字体补字**：`assets/MiSans-Medium.ttf` 为子集字体；新增界面文案后运行 `python scripts/subset_font.py` 自动补齐新字。
- **临时调试参数**：`PanDaPE-Maker.exe --custom-preview` 直接进入自定义 UI 并跳过内核下载（不触发 aria2c），待自定义 UI 定稿后移除。

## License

MIT
