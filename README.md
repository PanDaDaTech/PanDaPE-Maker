# PanDaPE Maker

PanDaPE Maker 是一个面向 Windows 的现代化 U 盘启动盘制作工具骨架，使用 C++20、Windows App SDK / WinUI 3、Mica 背景与标准 Fluent 控件。当前版本实现了管理员启动、ISO/IMG 文件选择、可移动设备发现、安全确认界面和在线构建；原始磁盘写入仍保持禁用，避免在分区、镜像校验和断电恢复策略完成前误写真实设备。

## 系统兼容性说明

这里存在一个无法由链接器解决的技术边界：**WinUI 3 / Windows App SDK 不能运行在 Windows 7 上**。本项目使用的 Windows App SDK 1.8 最低要求是 Windows 10 1809（build 17763）。YY-Thunks 可以补齐部分旧版 Windows 缺失的 Win32 API，但不能移植 WinUI 3 的合成器、WinRT 类型和系统运行时。

因此当前架构采用以下边界：

- `pandape_core` 仅使用 Windows 7 已有的 Win32 API。
- `PanDaPEWorker` 是实际可面向 Windows 7 SP1+ 构建的隔离进程，并通过 `WindowsTargetPlatformMinVersion=6.1.7601.0` 让 YY-Thunks 选择 `YY_Thunks_for_Win7.obj`。
- `PanDaPEMaker` 使用 WinUI 3，实际运行要求 Windows 10 1809+。
- 最终 EXE 仍精确集成 YY-Thunks 1.2.2 和 VC-LTL 5.3.1，以满足 Win32 API thunk 与轻量 CRT 链接要求，但它们不会降低 WinUI 3 的系统版本要求。

VC-LTL 也不是传统意义上“把全部 CRT 代码静态塞进 EXE”。它会替换 MSVC 的 CRT 链接库并复用系统自带的 `msvcrt.dll` / `ucrtbase.dll`，从而减少体积和运行库部署依赖。本项目按其官方建议使用 `/MT` 编译模型。

## 目录结构

```text
PanDaPE-Maker/
├─ .github/workflows/build.yml       # GitHub Actions：还原、构建、打包
├─ src/
│  ├─ app/
│  │  ├─ main.cpp                    # WinUI 3 / Mica / Fluent UI
│  │  └─ PanDaPEMaker.manifest       # 管理员权限、DPI、系统兼容声明
│  ├─ worker/main.cpp                 # Windows 7+ 兼容的隔离进程入口
│  └─ core/
│     ├─ include/pandape/core/       # 可复用磁盘领域接口
│     └─ src/UsbDriveService.cpp     # 安全的可移动设备枚举
├─ CMakeLists.txt                    # C++20 目标和 MSBuild 属性
├─ CMakePresets.json                 # VS 2022 x64 Debug/Release 预设
├─ Directory.Build.props             # WinAppSDK、YY-Thunks、VC-LTL NuGet 集成
└─ NuGet.config                      # 固定使用 nuget.org v3 源
```

后续写盘模块建议继续拆分为：

```text
src/core/
├─ image/       # ISO/IMG 格式识别、哈希和流式读取
├─ disk/        # 物理磁盘映射、锁卷、卸载、分区与格式化
├─ boot/        # BIOS/UEFI 引导文件和分区策略
└─ safety/      # 系统盘排除、容量校验、确认令牌、写后校验
```

## 核心依赖

所有版本都在 `Directory.Build.props` 中精确锁定：

| 包 | 版本 | 用途 |
|---|---:|---|
| Microsoft.WindowsAppSDK | 1.8.260804001 | WinUI 3 和 Windows App SDK 运行时 |
| Microsoft.Windows.CppWinRT | 2.0.250303.1 | C++/WinRT 投影和构建支持 |
| YY-Thunks | 1.2.2 | 缺失 Win32 API 的 thunk 链接 |
| VC-LTL | 5.3.1 | 轻量 CRT 链接 |

采用 `Directory.Build.props` 是 YY-Thunks 与 VC-LTL 官方文档为 CMake + Visual Studio 生成器推荐的方式。只把库名写进 `target_link_libraries` 并不完整，因为两个 NuGet 包都需要在 MSBuild 阶段导入自己的 `.props` / `.targets`。两个可执行目标都链接 YY-Thunks 与 VC-LTL；只有 UI 目标加载 WinAppSDK。

## 本地构建

需要安装：

- Visual Studio 2022，勾选“使用 C++ 的桌面开发”和 Windows 10/11 SDK
- CMake 3.25 或更新版本（可以使用 Visual Studio 自带版本）
- 网络访问，用于首次还原 NuGet 包

```powershell
cmake --preset vs2022-x64
cmake --build --preset release
```

`release` 预设会向 MSBuild 传入 `/restore`，自动还原 WinAppSDK、YY-Thunks 和 VC-LTL。必须使用 Visual Studio 生成器；Ninja 不会执行原生 NuGet/MSBuild 集成。

## GitHub Actions

`.github/workflows/build.yml` 在以下情况下运行：

- 推送到 `main`
- 创建或更新 Pull Request
- 推送 `v*` 标签
- 手动触发 `workflow_dispatch`

成功后会生成名为 `PanDaPE-Maker-windows-x64` 的可下载 artifact。工作流直接打包 `Release` 输出目录；Windows App SDK 设置为 self-contained，因此压缩包会同时携带所需运行时文件。

## 安全路线图

原始磁盘写入是破坏性操作。在启用“开始制作”前，至少应完成：

1. 从盘符追踪到唯一物理磁盘编号，并排除系统盘、页面文件盘和非 USB 固定磁盘。
2. 验证镜像格式、大小和可选 SHA-256。
3. 使用独占卷锁、卸载卷、分区和格式化 API，并提供可取消的分块写入。
4. 写入后重新读取关键区域校验，记录可诊断日志。
5. 对所有破坏性步骤编写虚拟磁盘集成测试，禁止 CI 接触真实可移动设备。

## License

MIT
