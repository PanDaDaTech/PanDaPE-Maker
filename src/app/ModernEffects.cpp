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
        // Both the Mica and Acrylic paths must set the compositor's theme before
        // their respective backdrop is selected. Windows 10 exposes this
        // attribute from 1809 onward even though it has no Mica selector.
        constexpr DWORD dwmwaUseImmersiveDarkMode = 20;
        constexpr DWORD dwmwaUseImmersiveDarkModeLegacy = 19;
        if (setWindowAttribute != nullptr && build >= 17763)
        {
            const BOOL useDarkMode = dark ? TRUE : FALSE;
            const HRESULT darkModeResult = setWindowAttribute(
                window,
                dwmwaUseImmersiveDarkMode,
                &useDarkMode,
                sizeof(useDarkMode));
            if (FAILED(darkModeResult))
            {
                // 1809 used the predecessor attribute number.
                setWindowAttribute(
                    window,
                    dwmwaUseImmersiveDarkModeLegacy,
                    &useDarkMode,
                    sizeof(useDarkMode));
            }
        }

        bool enabled = false;
        if (setWindowAttribute != nullptr && build >= 22000)
        {
            constexpr DWORD dwmwaWindowCornerPreference = 33;
            constexpr DWORD dwmwaSystemBackdropType = 38;
            constexpr DWORD dwmwaMicaEffect = 1029;
            constexpr int roundCorners = 2;
            constexpr int mainWindowBackdrop = 2;
            const BOOL enable = TRUE;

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
                constexpr int accentDisabled = 0;
                constexpr int accentEnableAcrylicBlurBehind = 4;

                // SetWindowCompositionAttribute retains its prior alpha surface
                // while a running window changes theme. Clear it first, then
                // recreate Acrylic after DWMWA_USE_IMMERSIVE_DARK_MODE has been
                // synchronized above. This matches the Mica theme-update path
                // and keeps the GDI client area an opaque bitmap.
                AccentPolicy clearAccent{accentDisabled, 0, 0, 0};
                WindowCompositionAttributeData clearData{
                    windowCompositionAccentPolicy,
                    &clearAccent,
                    sizeof(clearAccent)};
                setCompositionAttribute(window, &clearData);

                // AccentPolicy::gradientColor is ABGR, not ARGB. The prior
                // light color swapped red and blue, which made the composited
                // light surface wash out glyphs on Windows 10.
                AccentPolicy accent{
                    accentEnableAcrylicBlurBehind,
                    0,
                    dark ? 0xCC202020U : 0xCCFBF7F4U,
                    0};
                WindowCompositionAttributeData data{
                    windowCompositionAccentPolicy,
                    &accent,
                    sizeof(accent)};
                enabled = setCompositionAttribute(window, &data) != FALSE;
            }
        }

        // Keep the GDI/GDI+ client area opaque. Extending it into DWM glass makes
        // near-black text transparent on some light-theme compositors. The DWM
        // backdrop remains enabled for the native compositor frame and shadow.
        (void)titleBarHeight;
        (void)navigationWidth;

        ::FreeLibrary(dwmapi);
        return enabled;
    }

    void disableLegacyAcrylicBackdrop(HWND window)
    {
        const DWORD build = currentWindowsBuild();
        if (window == nullptr || build < 10240 || build >= 22000)
        {
            return;
        }

        using SetWindowCompositionAttributeFn = BOOL(WINAPI*)(HWND, WindowCompositionAttributeData*);
        HMODULE user32 = ::GetModuleHandleW(L"user32.dll");
        const auto setCompositionAttribute = user32 != nullptr
            ? reinterpret_cast<SetWindowCompositionAttributeFn>(
                ::GetProcAddress(user32, "SetWindowCompositionAttribute"))
            : nullptr;
        if (setCompositionAttribute == nullptr)
        {
            return;
        }

        constexpr int windowCompositionAccentPolicy = 19;
        constexpr int accentDisabled = 0;
        AccentPolicy accent{accentDisabled, 0, 0, 0};
        WindowCompositionAttributeData data{
            windowCompositionAccentPolicy,
            &accent,
            sizeof(accent)};
        setCompositionAttribute(window, &data);
    }
}
