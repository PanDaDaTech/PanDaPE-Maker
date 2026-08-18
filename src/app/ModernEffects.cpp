#include "ModernEffects.hpp"

#include <dwmapi.h>

#include <algorithm>

namespace pandape::ui
{
    namespace
    {
        struct AccentPolicy
        {
            int state;
            int flags;
            DWORD gradientColor;
            int animationId;
        };

        struct WindowCompositionAttributeData
        {
            int attribute;
            PVOID data;
            SIZE_T size;
        };

        [[nodiscard]] DWORD currentWindowsBuild()
        {
            using RtlGetVersionFn = LONG(WINAPI*)(OSVERSIONINFOW*);
            HMODULE ntdll = ::GetModuleHandleW(L"ntdll.dll");
            const auto rtlGetVersion = ntdll != nullptr
                ? reinterpret_cast<RtlGetVersionFn>(::GetProcAddress(ntdll, "RtlGetVersion"))
                : nullptr;
            if (rtlGetVersion == nullptr)
            {
                return 0;
            }

            OSVERSIONINFOW version{};
            version.dwOSVersionInfoSize = sizeof(version);
            return rtlGetVersion(&version) == 0 && version.dwMajorVersion == 10
                ? version.dwBuildNumber
                : 0;
        }
    }

    void enableBestDpiAwareness()
    {
        HMODULE user32 = ::GetModuleHandleW(L"user32.dll");
        if (user32 == nullptr)
        {
            return;
        }

        using SetProcessDpiAwarenessContextFn = BOOL(WINAPI*)(HANDLE);
        const auto setDpiContext = reinterpret_cast<SetProcessDpiAwarenessContextFn>(
            ::GetProcAddress(user32, "SetProcessDpiAwarenessContext"));
        if (setDpiContext != nullptr && setDpiContext(reinterpret_cast<HANDLE>(-4)))
        {
            return;
        }

        using SetProcessDPIAwareFn = BOOL(WINAPI*)();
        const auto setDpiAware = reinterpret_cast<SetProcessDPIAwareFn>(
            ::GetProcAddress(user32, "SetProcessDPIAware"));
        if (setDpiAware != nullptr)
        {
            setDpiAware();
        }
    }

    bool enableModernBackdrop(HWND window, int titleBarHeight, int navigationWidth, bool dark)
    {
        HMODULE dwmapi = ::LoadLibraryW(L"dwmapi.dll");
        if (dwmapi == nullptr)
        {
            return false;
        }

        using DwmSetWindowAttributeFn = HRESULT(WINAPI*)(HWND, DWORD, const void*, DWORD);

        const auto setWindowAttribute = reinterpret_cast<DwmSetWindowAttributeFn>(
            ::GetProcAddress(dwmapi, "DwmSetWindowAttribute"));

        const DWORD build = currentWindowsBuild();
        bool enabled = false;
        if (setWindowAttribute != nullptr && build >= 22000)
        {
            constexpr DWORD dwmwaUseImmersiveDarkMode = 20;
            constexpr DWORD dwmwaWindowCornerPreference = 33;
            constexpr DWORD dwmwaSystemBackdropType = 38;
            constexpr DWORD dwmwaMicaEffect = 1029;
            constexpr int roundCorners = 2;
            constexpr int mainWindowBackdrop = 2;
            const BOOL enable = TRUE;
            const BOOL useDarkMode = dark ? TRUE : FALSE;

            setWindowAttribute(
                window,
                dwmwaUseImmersiveDarkMode,
                &useDarkMode,
                sizeof(useDarkMode));

            setWindowAttribute(
                window,
                dwmwaWindowCornerPreference,
                &roundCorners,
                sizeof(roundCorners));

            enabled = SUCCEEDED(setWindowAttribute(
                window,
                dwmwaSystemBackdropType,
                &mainWindowBackdrop,
                sizeof(mainWindowBackdrop)));

            // Windows 11 21H2 exposes the original Mica attribute but not the
            // newer system-backdrop selector used by 22H2 and later.
            if (!enabled)
            {
                enabled = SUCCEEDED(setWindowAttribute(
                    window,
                    dwmwaMicaEffect,
                    &enable,
                    sizeof(enable)));
            }
        }

        // Windows 10 does not implement DWMWA_SYSTEMBACKDROP_TYPE. Its acrylic
        // compositor is reached dynamically to keep XP/Windows 8.1 loadable.
        if (!enabled && build >= 10240)
        {
            using SetWindowCompositionAttributeFn = BOOL(WINAPI*)(HWND, WindowCompositionAttributeData*);
            HMODULE user32 = ::GetModuleHandleW(L"user32.dll");
            const auto setCompositionAttribute = user32 != nullptr
                ? reinterpret_cast<SetWindowCompositionAttributeFn>(
                    ::GetProcAddress(user32, "SetWindowCompositionAttribute"))
                : nullptr;
            if (setCompositionAttribute != nullptr)
            {
                constexpr int windowCompositionAccentPolicy = 19;
                constexpr int accentEnableAcrylicBlurBehind = 4;
                AccentPolicy accent{
                    accentEnableAcrylicBlurBehind,
                    0,
                    dark ? 0xCC202020U : 0xCCF4F7FBU,
                    0};
                WindowCompositionAttributeData data{
                    windowCompositionAccentPolicy,
                    &accent,
                    sizeof(accent)};
                enabled = setCompositionAttribute(window, &data) != FALSE;
            }
        }

        if (enabled)
        {
            using DwmExtendFrameIntoClientAreaFn = HRESULT(WINAPI*)(HWND, const MARGINS*);
            const auto extendFrame = reinterpret_cast<DwmExtendFrameIntoClientAreaFn>(
                ::GetProcAddress(dwmapi, "DwmExtendFrameIntoClientArea"));
            if (extendFrame != nullptr)
            {
                // Only the custom title bar and left navigation are extended.
                // The actual content page remains an opaque white client surface.
                const MARGINS titleAndNavigation{
                    std::max(navigationWidth, 0),
                    0,
                    std::max(titleBarHeight, 0),
                    0};
                extendFrame(window, &titleAndNavigation);
            }
        }

        ::FreeLibrary(dwmapi);
        return enabled;
    }
}
