#pragma once

#include "MainViewModel.hpp"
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
        enum class Page
        {
            Home,
            UsbMaker,
            IsoMaker,
            LocalMode,
            Settings
        };

        enum class Theme
        {
            System,
            Light,
            Dark
        };

        enum class CaptionButton
        {
            None,
            Back,
            Minimize,
            Close
        };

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
        void restorePreferences();
        void savePreferences();
        void startPartitionCreation();
        void setActivePage(Page page);
        void updatePageVisibility() const;
        void showStatus(std::wstring title, std::wstring message, COLORREF accent);
        void applyTheme();

        [[nodiscard]] RECT captionButtonBounds(CaptionButton button) const;
        [[nodiscard]] CaptionButton hitCaptionButton(int x, int y) const;
        [[nodiscard]] int scale(int value) const;
        [[nodiscard]] int currentDpi() const;

        HINSTANCE m_instance{};
        HWND m_window{};
        HWND m_imagePath{};
        HWND m_browseButton{};
        HWND m_driveSelector{};
        HWND m_refreshButton{};
        HWND m_partitionSelector{};
        HWND m_fileSystemSelector{};
        HWND m_bootModeSelector{};
        HWND m_efiSignatureSelector{};
        HWND m_volumeLabel{};
        HWND m_openToolsButton{};
        HWND m_externalSettingsButton{};
        HWND m_moduleStartButton{};
        HWND m_restoreButton{};
        HWND m_upgradeButton{};
        HWND m_confirmation{};
        HWND m_certificateSupport{};
        HWND m_progress{};
        HWND m_startButton{};

        HFONT m_titleFont{};
        HFONT m_bodyFont{};
        HFONT m_labelFont{};
        HFONT m_smallFont{};
        HFONT m_iconFont{};
        HFONT m_headerFont{};
        HFONT m_headerIconFont{};
        HBRUSH m_backgroundBrush{};
        HBRUSH m_cardBrush{};

        int m_dpi{96};
        bool m_hasModernBackdrop{false};
        Page m_activePage{Page::Home};
        Theme m_theme{Theme::System};
        CaptionButton m_hoveredCaptionButton{CaptionButton::None};
        CaptionButton m_pressedCaptionButton{CaptionButton::None};
        std::wstring m_statusTitle{L"\u51c6\u5907\u5c31\u7eea"};
        std::wstring m_statusMessage{L"\u8bf7\u9009\u62e9 ISO \u6587\u4ef6\u548c\u76ee\u6807 U \u76d8\u3002"};
        COLORREF m_statusAccent{RGB(59, 124, 246)};
        bool m_partitionOperationActive{false};

        pandape::app::MainViewModel m_viewModel;
        pandape::core::UsbDriveService m_driveService;
        std::vector<pandape::core::DriveInfo> m_drives;
    };
}
