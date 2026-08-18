#include "ModernEffects.hpp"

#include <dwmapi.h>

namespace pandape::ui
{
    namespace
    {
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

        // A whole-HWND ACCENT_ENABLE_ACRYLICBLURBEHIND surface is incompatible
        // with the required native edit, combo box and checkbox children: on
        // Windows 10 it treats their GDI glyphs as translucent and stalls while
        // dragging. The Fluent color layers painted by FluentWindow therefore
        // provide the stable Acrylic-style fallback on Windows 10 and below.
        // Windows 11 continues to use the native Mica branch above.
        (void)titleBarHeight;
        (void)navigationWidth;

        ::FreeLibrary(dwmapi);
        return enabled;
    }

}
