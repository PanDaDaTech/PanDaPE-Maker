#include "FluentWindow.hpp"
#include "ModernEffects.hpp"

#include <Windows.h>
#include <commctrl.h>
#include <objidl.h>
#include <gdiplus.h>

int WINAPI wWinMain(HINSTANCE instance, HINSTANCE, PWSTR, int showCommand)
{
    pandape::ui::enableBestDpiAwareness();

    INITCOMMONCONTROLSEX controls{};
    controls.dwSize = sizeof(controls);
    controls.dwICC = ICC_STANDARD_CLASSES | ICC_PROGRESS_CLASS;
    if (!::InitCommonControlsEx(&controls))
    {
        return 1;
    }

    Gdiplus::GdiplusStartupInput gdiplusInput;
    ULONG_PTR gdiplusToken{};
    if (Gdiplus::GdiplusStartup(&gdiplusToken, &gdiplusInput, nullptr) != Gdiplus::Ok)
    {
        return 1;
    }

    pandape::ui::FluentWindow window{instance};
    const int result = window.run(showCommand);

    Gdiplus::GdiplusShutdown(gdiplusToken);
    return result;
}
