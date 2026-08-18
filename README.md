# PanDaPE Maker

PanDaPE Maker 是一个面向 Windows XP 到 Windows 11 的 U 盘启动盘制作工具骨架，使用 C++20、纯 Win32、GDI/GDI+、YY-Thunks 1.2.2 和 VC-LTL 5.3.1。

项目采用 **Fluent 视觉语言**，但不再依赖 WinUI 3、UWP、WinRT 或 Windows App SDK。这样才能让同一套 x86/x64 源码和可执行程序覆盖 Windows XP 到 Windows 11。

当前版本实现了：

- Fluent 风格标题、卡片、强调色、圆角按钮、状态条和响应式布局
- ISO/IMG 文件选择
- 可移动磁盘发现
- 数据清除确认与管理员权限清单
- Windows 11 DWM 圆角/系统背景能力的运行时探测
- 旧系统 GDI/GDI+ 纯色降级
- GitHub Actions x86/x64 构建与 PE 兼容性检查

原始磁盘写入暂未启用。在系统盘排除、物理磁盘映射、卷锁定和写后校验完成前，程序不会写入真实磁盘。

## 为什么不能使用 WinUI 3

WinUI 3 / Windows App SDK 的运行时最低要求远高于 Windows XP。YY-Thunks 能补齐部分 Win32 API，但不能移植 WinRT、DirectComposition、现代 XAML 或 Windows App Runtime。

因此以下两个要求不能同时成立：

- 使用真正的 WinUI 3 控件和 Mica 运行时
- 同一程序运行在 Windows XP

本项目选择兼容性优先：用 XP 自带的 Win32、Common Controls 和 GDI+ 实现接近 Fluent 的视觉；在 Windows 11 上再通过 `LoadLibrary` / `GetProcAddress` 动态启用 DWM 新特性。XP 加载器不会看到任何新系统 API 的静态导入。

## 系统范围

| 架构 | 最低目标 | PE 子系统 | YY-Thunks 对象 |
|---|---|---:|---|
| x86 | Windows XP | 5.01 | `YY_Thunks_for_WinXP.obj` |
| x64 | Windows XP Professional x64 | 5.02 | `YY_Thunks_for_WinXP.obj` |

建议实际支持基线为 Windows XP SP3 x86 和 Windows XP Professional x64 SP2。Windows 11 的 DWM 效果属于增强项，核心工作流不依赖它。

## 目录结构

```text
PanDaPE-Maker/
├─ .github/workflows/build.yml       # x86/x64 在线构建
├─ scripts/verify-pe.ps1             # 子系统版本和 DLL 导入检查
├─ src/
│  ├─ app/
│  │  ├─ main.cpp                    # Win32/GDI+ 初始化
│  │  ├─ FluentWindow.cpp/.hpp       # Fluent 风格窗口与控件
│  │  ├─ ModernEffects.cpp/.hpp      # 动态 DPI、DWM/Mica 能力探测
│  │  └─ PanDaPEMaker.manifest       # 管理员权限、Common Controls v6
│  └─ core/
│     ├─ include/pandape/core/       # 磁盘领域接口
│     └─ src/UsbDriveService.cpp     # XP 可用的设备枚举
├─ CMakeLists.txt
├─ CMakePresets.json
├─ Directory.Build.props             # YY-Thunks / VC-LTL NuGet 集成
└─ NuGet.config
```

## 依赖与链接方式

依赖精确锁定在 `Directory.Build.props`：

| 包 | 版本 | 用途 |
|---|---:|---|
| YY-Thunks | 1.2.2 | 为旧 Windows 补齐现代 MSVC 可能引用的 Win32 API |
| VC-LTL | 5.3.1 | 使用系统 CRT，避免部署 UCRT/VCRUNTIME DLL 并减小体积 |

YY-Thunks 和 VC-LTL 的 NuGet 包需要导入原生 `.props` / `.targets`，所以项目必须使用 Visual Studio CMake 生成器，并在构建时向 MSBuild 传入 `/restore`。

`CMAKE_MSVC_RUNTIME_LIBRARY` 设置为 `/MT`，VC-LTL 随后替换默认 CRT 链接输入。CI 会拒绝包含以下导入的产物：

- `api-ms-win-crt-*`
- `ucrtbase.dll`
- `vcruntime140*.dll`
- `msvcp140*.dll`
- `concrt140*.dll`

## 本地构建

需要 Visual Studio 2022 的 C++ 桌面工具链、Windows SDK 和 CMake 3.25+。

```powershell
# Windows XP x86 / 32 位
cmake --preset vs2022-x86
cmake --build --preset release-x86

# Windows XP x64 / 64 位
cmake --preset vs2022-x64
cmake --build --preset release-x64
```

输出目录：

```text
out/build/vs2022-x86/Release/PanDaPE-Maker.exe
out/build/vs2022-x64/Release/PanDaPE-Maker.exe
```

## UI 降级策略

| 系统 | 绘制路径 | 效果 |
|---|---|---|
| Windows 11 | Win32 + GDI/GDI+ + 动态 DWM | 圆角窗口、Fluent 卡片和按钮；客户区保持不透明以保证文字清晰 |
| Windows Vista - 10 | Win32 + GDI/GDI+ | Fluent 卡片、圆角控件、强调色、ClearType 字体 |
| Windows XP | Win32 + GDI/GDI+ | 相同布局和交互，系统字体自动回退，纯色背景 |

动态能力探测代码只通过 `LoadLibraryW` 和 `GetProcAddress` 调用新 API。不要在后续代码中直接链接 `dwmapi.lib`、WinRT 或 Windows App SDK，否则会破坏 XP 加载兼容性。

GDI/GDI+ 客户区不能使用 `DwmExtendFrameIntoClientArea(-1)` 扩展全窗口玻璃。该模式会让黑色 GDI 像素参与透明合成，导致浅色模式的标题、标签和状态文字消失。项目只启用不改变客户区 alpha 语义的 DWM 属性。

## GitHub Actions

`.github/workflows/build.yml` 使用矩阵生成：

- `PanDaPE-Maker-windows-x86`
- `PanDaPE-Maker-windows-x64`

每个任务都会：

1. 还原 YY-Thunks 1.2.2 和 VC-LTL 5.3.1。
2. 使用 Visual Studio 2022 Release 构建。
3. 检查 x86 子系统为 5.01、x64 为 5.02。
4. 检查不存在现代 UCRT/VC Runtime 静态导入。
5. 上传单文件 ZIP artifact。

PE 检查只能证明加载器和导入表满足 XP 基线。发布前仍需要在 XP x86、XP x64、Windows 7 和 Windows 11 虚拟机上进行启动、文件选择、U 盘枚举和高 DPI 回归测试。

## 后续写盘模块

```text
src/core/
├─ image/       # ISO/IMG 识别、哈希和流式读取
├─ disk/        # 物理磁盘映射、锁卷、卸载、分区与格式化
├─ boot/        # BIOS/UEFI 引导策略
└─ safety/      # 系统盘排除、容量校验、确认令牌、写后校验
```

所有磁盘 API 必须以 Windows XP 可用接口为基线。新系统增强功能必须动态解析，并提供旧系统回退路径。

## License

MIT
