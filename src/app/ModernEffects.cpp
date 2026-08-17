#include "ModernEffects.hpp"

namespace
{
    struct DwmMargins
    {
        int leftWidth;
        int rightWidth;
        int topHeight;
        int bottomHeight;
    };
}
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
        using DwmExtendFrameIntoClientAreaFn = HRESULT(WINAPI*)(HWND, const DwmMargins*);

        const auto setWindowAttribute = reinterpret_cast<DwmSetWindowAttributeFn>(
            ::GetProcAddress(dwmapi, "DwmSetWindowAttribute"));
        const auto extendFrame = reinterpret_cast<DwmExtendFrameIntoClientAreaFn>(
            ::GetProcAddress(dwmapi, "DwmExtendFrameIntoClientArea"));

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

        if (enabled && extendFrame != nullptr)
        {
            const DwmMargins margins{-1, -1, -1, -1};
            extendFrame(window, &margins);
        }

        ::FreeLibrary(dwmapi);
        return enabled;
    }
}
