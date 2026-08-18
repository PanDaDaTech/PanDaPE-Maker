#include "ModernEffects.hpp"

namespace pandape::ui
{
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

    bool enableModernBackdrop(HWND window)
    {
        HMODULE dwmapi = ::LoadLibraryW(L"dwmapi.dll");
        if (dwmapi == nullptr)
        {
            return false;
        }

        using DwmSetWindowAttributeFn = HRESULT(WINAPI*)(HWND, DWORD, const void*, DWORD);

        const auto setWindowAttribute = reinterpret_cast<DwmSetWindowAttributeFn>(
            ::GetProcAddress(dwmapi, "DwmSetWindowAttribute"));

        bool enabled = false;
        if (setWindowAttribute != nullptr)
        {
            constexpr DWORD dwmwaWindowCornerPreference = 33;
            constexpr DWORD dwmwaSystemBackdropType = 38;
            constexpr int roundCorners = 2;
            constexpr int mainWindowBackdrop = 2;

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
        }

        // Do not call DwmExtendFrameIntoClientArea with negative margins here.
        // Full-client glass treats black GDI pixels as transparent composition
        // data and makes light-theme text disappear. The client stays opaque.

        ::FreeLibrary(dwmapi);
        return enabled;
    }
}
