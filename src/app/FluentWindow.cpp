#include "FluentWindow.hpp"

#include "ModernEffects.hpp"

#include <commctrl.h>
#include <commdlg.h>
#include <objidl.h>
#include <gdiplus.h>

#include <algorithm>
#include <array>
#include <exception>
#include <iterator>
#include <string>
#include <utility>

namespace
{
    constexpr wchar_t windowClassName[] = L"PanDaPEMaker.FluentWindow";

    constexpr int imagePathId = 1001;
    constexpr int browseButtonId = 1002;
    constexpr int driveSelectorId = 1003;
    constexpr int refreshButtonId = 1004;
    constexpr int confirmationId = 1005;
    constexpr int progressId = 1006;
    constexpr int startButtonId = 1007;

    constexpr COLORREF backgroundColor = RGB(243, 243, 243);
    constexpr COLORREF cardColor = RGB(255, 255, 255);
    constexpr COLORREF textColor = RGB(31, 31, 31);
    constexpr COLORREF mutedTextColor = RGB(96, 96, 96);
    constexpr COLORREF accentColor = RGB(0, 103, 192);
    constexpr COLORREF borderColor = RGB(218, 218, 218);

    void addRoundedRectangle(Gdiplus::GraphicsPath& path, const Gdiplus::RectF& rect, float radius)
    {
        const float diameter = radius * 2.0F;
        path.AddArc(rect.X, rect.Y, diameter, diameter, 180.0F, 90.0F);
        path.AddArc(rect.GetRight() - diameter, rect.Y, diameter, diameter, 270.0F, 90.0F);
        path.AddArc(rect.GetRight() - diameter, rect.GetBottom() - diameter, diameter, diameter, 0.0F, 90.0F);
        path.AddArc(rect.X, rect.GetBottom() - diameter, diameter, diameter, 90.0F, 90.0F);
        path.CloseFigure();
    }

    void fillRoundedRectangle(
        Gdiplus::Graphics& graphics,
        const RECT& bounds,
        int radius,
        COLORREF color)
    {
        const Gdiplus::RectF rect{
            static_cast<Gdiplus::REAL>(bounds.left),
            static_cast<Gdiplus::REAL>(bounds.top),
            static_cast<Gdiplus::REAL>(bounds.right - bounds.left),
            static_cast<Gdiplus::REAL>(bounds.bottom - bounds.top)};
        Gdiplus::GraphicsPath path;
        addRoundedRectangle(path, rect, static_cast<Gdiplus::REAL>(radius));
        Gdiplus::SolidBrush brush{Gdiplus::Color{255, GetRValue(color), GetGValue(color), GetBValue(color)}};
        graphics.FillPath(&brush, &path);
    }

    void drawText(
        HDC dc,
        const wchar_t* text,
        RECT bounds,
        HFONT font,
        COLORREF color,
        UINT format)
    {
        const HGDIOBJ oldFont = ::SelectObject(dc, font);
        ::SetBkMode(dc, TRANSPARENT);
        ::SetTextColor(dc, color);
        ::DrawTextW(dc, text, -1, &bounds, format);
        ::SelectObject(dc, oldFont);
    }

    std::wstring getWindowText(HWND window)
    {
        const int length = ::GetWindowTextLengthW(window);
        std::wstring text(static_cast<std::size_t>(length) + 1U, L'\0');
        ::GetWindowTextW(window, text.data(), length + 1);
        text.resize(static_cast<std::size_t>(length));
        return text;
    }

    std::wstring widenAnsi(const char* text)
    {
        if (text == nullptr || *text == '\0')
        {
            return {};
        }

        const int required = ::MultiByteToWideChar(CP_ACP, 0, text, -1, nullptr, 0);
        if (required <= 1)
        {
            return L"未知错误";
        }

        std::wstring result(static_cast<std::size_t>(required), L'\0');
        ::MultiByteToWideChar(CP_ACP, 0, text, -1, result.data(), required);
        result.resize(static_cast<std::size_t>(required - 1));
        return result;
    }

    HMENU controlId(int id)
    {
        return reinterpret_cast<HMENU>(static_cast<INT_PTR>(id));
    }
}

namespace pandape::ui
{
    FluentWindow::FluentWindow(HINSTANCE instance)
        : m_instance(instance),
          m_backgroundBrush(::CreateSolidBrush(backgroundColor)),
          m_cardBrush(::CreateSolidBrush(cardColor))
    {
    }

    FluentWindow::~FluentWindow()
    {
        ::DeleteObject(m_titleFont);
        ::DeleteObject(m_bodyFont);
        ::DeleteObject(m_labelFont);
        ::DeleteObject(m_smallFont);
        ::DeleteObject(m_backgroundBrush);
        ::DeleteObject(m_cardBrush);
    }

    int FluentWindow::run(int showCommand)
    {
        if (!registerWindowClass() || !createWindowInstance(showCommand))
        {
            return 1;
        }

        MSG message{};
        while (::GetMessageW(&message, nullptr, 0, 0) > 0)
        {
            if (!::IsDialogMessageW(m_window, &message))
            {
                ::TranslateMessage(&message);
                ::DispatchMessageW(&message);
            }
        }
        return static_cast<int>(message.wParam);
    }

    bool FluentWindow::registerWindowClass() const
    {
        WNDCLASSEXW windowClass{};
        windowClass.cbSize = sizeof(windowClass);
        windowClass.style = CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS;
        windowClass.lpfnWndProc = &FluentWindow::windowProcedure;
        windowClass.hInstance = m_instance;
        windowClass.hIcon = ::LoadIconW(nullptr, IDI_APPLICATION);
        windowClass.hCursor = ::LoadCursorW(nullptr, IDC_ARROW);
        windowClass.hbrBackground = nullptr;
        windowClass.lpszClassName = windowClassName;
        windowClass.hIconSm = windowClass.hIcon;

        return ::RegisterClassExW(&windowClass) != 0 || ::GetLastError() == ERROR_CLASS_ALREADY_EXISTS;
    }

    bool FluentWindow::createWindowInstance(int showCommand)
    {
        m_window = ::CreateWindowExW(
            WS_EX_CONTROLPARENT,
            windowClassName,
            L"PanDaPE Maker",
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            920,
            690,
            nullptr,
            nullptr,
            m_instance,
            this);
        if (m_window == nullptr)
        {
            return false;
        }

        m_hasModernBackdrop = enableModernBackdrop(m_window);
        ::ShowWindow(m_window, showCommand);
        ::UpdateWindow(m_window);
        return true;
    }

    LRESULT CALLBACK FluentWindow::windowProcedure(HWND window, UINT message, WPARAM wParam, LPARAM lParam)
    {
        FluentWindow* self = reinterpret_cast<FluentWindow*>(::GetWindowLongPtrW(window, GWLP_USERDATA));
        if (message == WM_NCCREATE)
        {
            const auto create = reinterpret_cast<const CREATESTRUCTW*>(lParam);
            self = static_cast<FluentWindow*>(create->lpCreateParams);
            self->m_window = window;
            ::SetWindowLongPtrW(window, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(self));
        }

        return self != nullptr
            ? self->handleMessage(message, wParam, lParam)
            : ::DefWindowProcW(window, message, wParam, lParam);
    }

    LRESULT FluentWindow::handleMessage(UINT message, WPARAM wParam, LPARAM lParam)
    {
        switch (message)
        {
        case WM_CREATE:
            m_dpi = currentDpi();
            recreateFonts();
            createControls();
            layoutControls();
            refreshDrives();
            return 0;

        case WM_SIZE:
            layoutControls();
            ::InvalidateRect(m_window, nullptr, FALSE);
            return 0;

        case WM_GETMINMAXINFO:
        {
            auto info = reinterpret_cast<MINMAXINFO*>(lParam);
            info->ptMinTrackSize.x = scale(760);
            info->ptMinTrackSize.y = scale(660);
            return 0;
        }

        case WM_PAINT:
            paintWindow();
            return 0;

        case WM_ERASEBKGND:
            return 1;

        case WM_CTLCOLORSTATIC:
            ::SetBkMode(reinterpret_cast<HDC>(wParam), TRANSPARENT);
            ::SetTextColor(reinterpret_cast<HDC>(wParam), textColor);
            return reinterpret_cast<LRESULT>(m_cardBrush);

        case WM_CTLCOLOREDIT:
        case WM_CTLCOLORLISTBOX:
            ::SetBkColor(reinterpret_cast<HDC>(wParam), cardColor);
            ::SetTextColor(reinterpret_cast<HDC>(wParam), textColor);
            return reinterpret_cast<LRESULT>(m_cardBrush);

        case WM_DRAWITEM:
            drawOwnerItem(*reinterpret_cast<const DRAWITEMSTRUCT*>(lParam));
            return TRUE;

        case WM_COMMAND:
            switch (LOWORD(wParam))
            {
            case browseButtonId:
                if (HIWORD(wParam) == BN_CLICKED)
                {
                    chooseImage();
                }
                return 0;
            case refreshButtonId:
                if (HIWORD(wParam) == BN_CLICKED)
                {
                    refreshDrives();
                }
                return 0;
            case driveSelectorId:
            case confirmationId:
                updateStartButton();
                return 0;
            case startButtonId:
                if (HIWORD(wParam) == BN_CLICKED)
                {
                    ::MessageBoxW(
                        m_window,
                        L"当前版本完成了跨系统 UI、设备发现和安全确认骨架。\n\n原始磁盘写入将在物理磁盘映射、系统盘排除和写后校验完成后启用。",
                        L"写盘引擎尚未启用",
                        MB_OK | MB_ICONWARNING);
                }
                return 0;
            default:
                break;
            }
            break;

        case 0x02E0: // WM_DPICHANGED, absent on XP but delivered by newer systems.
        {
            m_dpi = HIWORD(wParam);
            const auto suggested = reinterpret_cast<const RECT*>(lParam);
            ::SetWindowPos(
                m_window,
                nullptr,
                suggested->left,
                suggested->top,
                suggested->right - suggested->left,
                suggested->bottom - suggested->top,
                SWP_NOZORDER | SWP_NOACTIVATE);
            recreateFonts();
            applyFonts();
            layoutControls();
            ::InvalidateRect(m_window, nullptr, TRUE);
            return 0;
        }

        case WM_DESTROY:
            ::PostQuitMessage(0);
            return 0;

        default:
            break;
        }
        return ::DefWindowProcW(m_window, message, wParam, lParam);
    }

    void FluentWindow::createControls()
    {
        m_imagePath = ::CreateWindowExW(
            WS_EX_CLIENTEDGE,
            L"EDIT",
            L"",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL | ES_READONLY,
            0, 0, 0, 0,
            m_window,
            controlId(imagePathId),
            m_instance,
            nullptr);

        m_browseButton = ::CreateWindowExW(
            0,
            L"BUTTON",
            L"浏览...",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            0, 0, 0, 0,
            m_window,
            controlId(browseButtonId),
            m_instance,
            nullptr);

        m_driveSelector = ::CreateWindowExW(
            0,
            L"COMBOBOX",
            L"",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED | CBS_HASSTRINGS,
            0, 0, 0, 0,
            m_window,
            controlId(driveSelectorId),
            m_instance,
            nullptr);

        m_refreshButton = ::CreateWindowExW(
            0,
            L"BUTTON",
            L"刷新",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            0, 0, 0, 0,
            m_window,
            controlId(refreshButtonId),
            m_instance,
            nullptr);

        m_confirmation = ::CreateWindowExW(
            0,
            L"BUTTON",
            L"我了解目标 U 盘上的全部数据将被清除",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX,
            0, 0, 0, 0,
            m_window,
            controlId(confirmationId),
            m_instance,
            nullptr);

        m_progress = ::CreateWindowExW(
            0,
            PROGRESS_CLASSW,
            L"",
            WS_CHILD | WS_VISIBLE | PBS_SMOOTH,
            0, 0, 0, 0,
            m_window,
            controlId(progressId),
            m_instance,
            nullptr);
        ::SendMessageW(m_progress, PBM_SETRANGE32, 0, 100);

        m_startButton = ::CreateWindowExW(
            0,
            L"BUTTON",
            L"开始制作",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            0, 0, 0, 0,
            m_window,
            controlId(startButtonId),
            m_instance,
            nullptr);

        applyFonts();
        ::SendMessageW(m_driveSelector, CB_SETITEMHEIGHT, static_cast<WPARAM>(-1), scale(34));
        ::EnableWindow(m_startButton, FALSE);
    }

    void FluentWindow::recreateFonts()
    {
        ::DeleteObject(m_titleFont);
        ::DeleteObject(m_bodyFont);
        ::DeleteObject(m_labelFont);
        ::DeleteObject(m_smallFont);

        m_titleFont = ::CreateFontW(
            -scale(28), 0, 0, 0, FW_SEMIBOLD, FALSE, FALSE, FALSE,
            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
            DEFAULT_PITCH | FF_DONTCARE, L"Segoe UI");
        m_bodyFont = ::CreateFontW(
            -scale(15), 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
            DEFAULT_PITCH | FF_DONTCARE, L"Segoe UI");
        m_labelFont = ::CreateFontW(
            -scale(14), 0, 0, 0, FW_SEMIBOLD, FALSE, FALSE, FALSE,
            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
            DEFAULT_PITCH | FF_DONTCARE, L"Segoe UI");
        m_smallFont = ::CreateFontW(
            -scale(12), 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
            DEFAULT_PITCH | FF_DONTCARE, L"Segoe UI");
    }

    void FluentWindow::applyFonts() const
    {
        const std::array<HWND, 7> controls{
            m_imagePath,
            m_browseButton,
            m_driveSelector,
            m_refreshButton,
            m_confirmation,
            m_progress,
            m_startButton};
        for (const HWND control : controls)
        {
            if (control != nullptr)
            {
                ::SendMessageW(control, WM_SETFONT, reinterpret_cast<WPARAM>(m_bodyFont), TRUE);
            }
        }
    }

    void FluentWindow::layoutControls()
    {
        if (m_window == nullptr || m_imagePath == nullptr)
        {
            return;
        }

        RECT client{};
        ::GetClientRect(m_window, &client);
        const int width = client.right - client.left;
        const int margin = scale(48);
        const int buttonWidth = scale(104);
        const int fieldHeight = scale(38);
        const int contentWidth = width - margin * 2;

        ::MoveWindow(m_imagePath, margin, scale(232), contentWidth - buttonWidth - scale(12), fieldHeight, TRUE);
        ::MoveWindow(m_browseButton, width - margin - buttonWidth, scale(232), buttonWidth, fieldHeight, TRUE);
        ::MoveWindow(m_driveSelector, margin, scale(315), contentWidth - buttonWidth - scale(12), scale(240), TRUE);
        ::MoveWindow(m_refreshButton, width - margin - buttonWidth, scale(315), buttonWidth, fieldHeight, TRUE);
        ::MoveWindow(m_confirmation, margin, scale(378), contentWidth, scale(28), TRUE);
        ::MoveWindow(m_progress, margin, scale(423), contentWidth, scale(8), TRUE);
        ::MoveWindow(m_startButton, width - margin - scale(142), client.bottom - scale(64), scale(142), scale(40), TRUE);
    }

    void FluentWindow::paintWindow() const
    {
        PAINTSTRUCT paint{};
        HDC windowDc = ::BeginPaint(m_window, &paint);

        RECT client{};
        ::GetClientRect(m_window, &client);
        HDC memoryDc = ::CreateCompatibleDC(windowDc);
        HBITMAP bitmap = ::CreateCompatibleBitmap(windowDc, client.right, client.bottom);
        const HGDIOBJ oldBitmap = ::SelectObject(memoryDc, bitmap);

        ::FillRect(memoryDc, &client, m_backgroundBrush);

        Gdiplus::Graphics graphics{memoryDc};
        graphics.SetSmoothingMode(Gdiplus::SmoothingModeAntiAlias);

        RECT introCard{scale(32), scale(112), client.right - scale(32), scale(178)};
        fillRoundedRectangle(graphics, introCard, scale(8), RGB(230, 243, 255));
        RECT formCard{scale(32), scale(190), client.right - scale(32), scale(453)};
        fillRoundedRectangle(graphics, formCard, scale(8), cardColor);
        RECT statusCard{scale(32), scale(470), client.right - scale(32), scale(548)};
        fillRoundedRectangle(graphics, statusCard, scale(8), cardColor);

        RECT title{scale(48), scale(28), client.right - scale(48), scale(68)};
        drawText(memoryDc, L"制作启动 U 盘", title, m_titleFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);

        RECT subtitle{scale(48), scale(70), client.right - scale(48), scale(98)};
        drawText(
            memoryDc,
            L"同一程序兼容 Windows XP 到 Windows 11，并在新系统上启用可用的视觉增强。",
            subtitle,
            m_bodyFont,
            mutedTextColor,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);

        RECT infoTitle{scale(52), scale(122), client.right - scale(52), scale(145)};
        drawText(memoryDc, L"跨系统 Fluent 模式", infoTitle, m_labelFont, accentColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        RECT infoText{scale(52), scale(145), client.right - scale(52), scale(170)};
        drawText(
            memoryDc,
            m_hasModernBackdrop
                ? L"已启用 Windows 11 DWM 圆角；客户区保持不透明 GDI/GDI+ 绘制，确保浅色模式文字清晰。"
                : L"当前系统使用 GDI/GDI+ 纯色 Fluent 降级，不依赖 WinRT、UWP 或 Windows App SDK。",
            infoText,
            m_smallFont,
            mutedTextColor,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);

        RECT imageLabel{scale(48), scale(202), client.right - scale(48), scale(228)};
        drawText(memoryDc, L"启动镜像", imageLabel, m_labelFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        RECT driveLabel{scale(48), scale(285), client.right - scale(48), scale(311)};
        drawText(memoryDc, L"目标 U 盘", driveLabel, m_labelFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);

        RECT accentBar{scale(48), scale(485), scale(52), scale(533)};
        Gdiplus::SolidBrush accentBrush{
            Gdiplus::Color{255, GetRValue(m_statusAccent), GetGValue(m_statusAccent), GetBValue(m_statusAccent)}};
        const Gdiplus::Rect accentRectangle{
            accentBar.left,
            accentBar.top,
            accentBar.right - accentBar.left,
            accentBar.bottom - accentBar.top};
        graphics.FillRectangle(&accentBrush, accentRectangle);

        RECT statusTitle{scale(64), scale(480), client.right - scale(52), scale(505)};
        drawText(memoryDc, m_statusTitle.c_str(), statusTitle, m_labelFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        RECT statusMessage{scale(64), scale(505), client.right - scale(52), scale(536)};
        drawText(memoryDc, m_statusMessage.c_str(), statusMessage, m_smallFont, mutedTextColor, DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS);

        const std::wstring footer = std::wstring{L"PanDaPE Maker "} + PANDAPE_VERSION +
            L"  |  C++20  |  YY-Thunks 1.2.2  |  VC-LTL 5.3.1";
        RECT footerBounds{scale(48), client.bottom - scale(58), client.right - scale(210), client.bottom - scale(28)};
        drawText(memoryDc, footer.c_str(), footerBounds, m_smallFont, mutedTextColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);

        ::BitBlt(windowDc, 0, 0, client.right, client.bottom, memoryDc, 0, 0, SRCCOPY);
        ::SelectObject(memoryDc, oldBitmap);
        ::DeleteObject(bitmap);
        ::DeleteDC(memoryDc);
        ::EndPaint(m_window, &paint);
    }

    void FluentWindow::drawOwnerItem(const DRAWITEMSTRUCT& item) const
    {
        if (item.CtlType == ODT_BUTTON)
        {
            const bool primary = item.CtlID == startButtonId;
            const bool disabled = (item.itemState & ODS_DISABLED) != 0;
            const bool pressed = (item.itemState & ODS_SELECTED) != 0;

            COLORREF fill = primary ? accentColor : cardColor;
            COLORREF foreground = primary ? RGB(255, 255, 255) : textColor;
            if (disabled)
            {
                fill = RGB(225, 225, 225);
                foreground = RGB(145, 145, 145);
            }
            else if (pressed)
            {
                fill = primary ? RGB(0, 82, 154) : RGB(232, 232, 232);
            }

            Gdiplus::Graphics graphics{item.hDC};
            graphics.SetSmoothingMode(Gdiplus::SmoothingModeAntiAlias);
            fillRoundedRectangle(graphics, item.rcItem, scale(5), fill);

            if (!primary && !pressed)
            {
                const HPEN pen = ::CreatePen(PS_SOLID, 1, borderColor);
                const HGDIOBJ oldPen = ::SelectObject(item.hDC, pen);
                const HGDIOBJ oldBrush = ::SelectObject(item.hDC, ::GetStockObject(HOLLOW_BRUSH));
                ::RoundRect(
                    item.hDC,
                    item.rcItem.left,
                    item.rcItem.top,
                    item.rcItem.right,
                    item.rcItem.bottom,
                    scale(10),
                    scale(10));
                ::SelectObject(item.hDC, oldBrush);
                ::SelectObject(item.hDC, oldPen);
                ::DeleteObject(pen);
            }

            wchar_t text[64]{};
            ::GetWindowTextW(item.hwndItem, text, static_cast<int>(std::size(text)));
            RECT textBounds = item.rcItem;
            drawText(item.hDC, text, textBounds, m_bodyFont, foreground, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
            return;
        }

        if (item.CtlType == ODT_COMBOBOX)
        {
            const bool selected = (item.itemState & ODS_SELECTED) != 0;
            const HBRUSH selectionBrush = selected ? ::CreateSolidBrush(RGB(229, 241, 251)) : nullptr;
            ::FillRect(item.hDC, &item.rcItem, selected ? selectionBrush : m_cardBrush);
            if (item.itemID != static_cast<UINT>(-1))
            {
                const LRESULT length = ::SendMessageW(m_driveSelector, CB_GETLBTEXTLEN, item.itemID, 0);
                std::wstring text(static_cast<std::size_t>(length) + 1U, L'\0');
                ::SendMessageW(m_driveSelector, CB_GETLBTEXT, item.itemID, reinterpret_cast<LPARAM>(text.data()));
                text.resize(static_cast<std::size_t>(length));
                RECT textBounds = item.rcItem;
                textBounds.left += scale(10);
                drawText(item.hDC, text.c_str(), textBounds, m_bodyFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
            }
            if ((item.itemState & ODS_FOCUS) != 0)
            {
                ::DrawFocusRect(item.hDC, &item.rcItem);
            }
            if (selectionBrush != nullptr)
            {
                ::DeleteObject(selectionBrush);
            }
        }
    }

    void FluentWindow::refreshDrives()
    {
        try
        {
            m_drives = m_driveService.enumerateRemovableDrives();
            ::SendMessageW(m_driveSelector, CB_RESETCONTENT, 0, 0);
            for (const auto& drive : m_drives)
            {
                const std::wstring label = drive.displayName();
                ::SendMessageW(m_driveSelector, CB_ADDSTRING, 0, reinterpret_cast<LPARAM>(label.c_str()));
            }

            if (m_drives.empty())
            {
                showStatus(
                    L"未检测到 U 盘",
                    L"请插入可移动设备后点击刷新。固定磁盘类型的 USB 硬盘不会被当前安全策略列出。",
                    RGB(116, 83, 0));
            }
            else
            {
                ::SendMessageW(m_driveSelector, CB_SETCURSEL, 0, 0);
                showStatus(
                    L"设备列表已更新",
                    L"已检测到 " + std::to_wstring(m_drives.size()) + L" 个可移动设备。",
                    RGB(16, 124, 16));
            }
        }
        catch (std::exception const& error)
        {
            showStatus(L"设备枚举失败", widenAnsi(error.what()), RGB(196, 43, 28));
        }
        updateStartButton();
    }

    void FluentWindow::chooseImage()
    {
        std::vector<wchar_t> path(32768, L'\0');
        constexpr wchar_t filter[] =
            L"启动镜像 (*.iso;*.img)\0*.iso;*.img\0"
            L"ISO 镜像 (*.iso)\0*.iso\0"
            L"磁盘镜像 (*.img)\0*.img\0"
            L"所有文件 (*.*)\0*.*\0\0";

        OPENFILENAMEW dialog{};
        dialog.lStructSize = sizeof(dialog);
        dialog.hwndOwner = m_window;
        dialog.lpstrFilter = filter;
        dialog.lpstrFile = path.data();
        dialog.nMaxFile = static_cast<DWORD>(path.size());
        dialog.lpstrTitle = L"选择启动镜像";
        dialog.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY;

        if (::GetOpenFileNameW(&dialog))
        {
            ::SetWindowTextW(m_imagePath, path.data());
            showStatus(L"镜像已选择", path.data(), accentColor);
            updateStartButton();
        }
    }

    void FluentWindow::updateStartButton()
    {
        const bool hasImage = !getWindowText(m_imagePath).empty();
        const bool hasDrive = ::SendMessageW(m_driveSelector, CB_GETCURSEL, 0, 0) != CB_ERR;
        const bool confirmed = ::SendMessageW(m_confirmation, BM_GETCHECK, 0, 0) == BST_CHECKED;
        ::EnableWindow(m_startButton, hasImage && hasDrive && confirmed);
        ::InvalidateRect(m_startButton, nullptr, TRUE);
    }

    void FluentWindow::showStatus(std::wstring title, std::wstring message, COLORREF accent)
    {
        m_statusTitle = std::move(title);
        m_statusMessage = std::move(message);
        m_statusAccent = accent;
        ::InvalidateRect(m_window, nullptr, FALSE);
    }

    int FluentWindow::scale(int value) const
    {
        return ::MulDiv(value, m_dpi, 96);
    }

    int FluentWindow::currentDpi() const
    {
        HDC dc = ::GetDC(m_window);
        const int dpi = dc != nullptr ? ::GetDeviceCaps(dc, LOGPIXELSX) : 96;
        if (dc != nullptr)
        {
            ::ReleaseDC(m_window, dc);
        }
        return dpi > 0 ? dpi : 96;
    }
}
