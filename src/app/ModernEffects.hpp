#pragma once

#include <Windows.h>

namespace pandape::ui
{
    void enableBestDpiAwareness();
    [[nodiscard]] bool enableModernBackdrop(HWND window, int titleBarHeight, int navigationWidth, bool dark);
    void disableLegacyAcrylicBackdrop(HWND window);
}
