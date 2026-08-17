#pragma once

#include "pandape/core/UsbDriveService.hpp"

#include <Windows.h>

#include <string>
#include <vector>

namespace pandape::ui
{
    class FluentWindow final
    {
    public:
        explicit FluentWindow(HINSTANCE instance);
        ~FluentWindow();

        FluentWindow(const FluentWindow&) = delete;
        FluentWindow& operator=(const FluentWindow&) = delete;

        int run(int showCommand);

    private:
        static LRESULT CALLBACK windowProcedure(HWND window, UINT message, WPARAM wParam, LPARAM lParam);
        LRESULT handleMessage(UINT message, WPARAM wParam, LPARAM lParam);

        bool registerWindowClass() const;
        bool createWindowInstance(int showCommand);
        void createControls();
        void recreateFonts();
        void applyFonts() const;
        void layoutControls();
        void paintWindow() const;
        void drawOwnerItem(const DRAWITEMSTRUCT& item) const;
        void refreshDrives();
        void chooseImage();
        void updateStartButton();
        void showStatus(std::wstring title, std::wstring message, COLORREF accent);

        [[nodiscard]] int scale(int value) const;
        [[nodiscard]] int currentDpi() const;

        HINSTANCE m_instance{};
        HWND m_window{};
        HWND m_imagePath{};
        HWND m_browseButton{};
        HWND m_driveSelector{};
        HWND m_refreshButton{};
        HWND m_confirmation{};
        HWND m_progress{};
        HWND m_startButton{};

        HFONT m_titleFont{};
        HFONT m_bodyFont{};
        HFONT m_labelFont{};
        HFONT m_smallFont{};
        HBRUSH m_backgroundBrush{};
        HBRUSH m_cardBrush{};

        int m_dpi{96};
        bool m_hasModernBackdrop{false};
        std::wstring m_statusTitle{L"准备就绪"};
        std::wstring m_statusMessage{L"请选择启动镜像和目标 U 盘。"};
        COLORREF m_statusAccent{RGB(0, 103, 192)};

        pandape::core::UsbDriveService m_driveService;
        std::vector<pandape::core::DriveInfo> m_drives;
    };
}
