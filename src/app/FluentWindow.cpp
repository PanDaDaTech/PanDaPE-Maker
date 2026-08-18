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

    // The remote-console reference uses a cool, very light chrome with crisp
    // white work surfaces.  Keep the palette deliberately small so the UI
    // stays readable on older Windows themes too.
    constexpr COLORREF backgroundColor = RGB(245, 248, 251);
    constexpr COLORREF sidebarColor = RGB(241, 246, 250);
    constexpr COLORREF toolbarColor = RGB(248, 250, 253);
    constexpr COLORREF cardColor = RGB(255, 255, 255);
    constexpr COLORREF textColor = RGB(24, 26, 28);
    constexpr COLORREF mutedTextColor = RGB(92, 101, 112);
    constexpr COLORREF accentColor = RGB(59, 124, 246);
    constexpr COLORREF borderColor = RGB(222, 226, 231);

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

    void strokeRoundedRectangle(
        Gdiplus::Graphics& graphics,
        const RECT& bounds,
        int radius,
        COLORREF color)
    {
        const Gdiplus::RectF rect{
            static_cast<Gdiplus::REAL>(bounds.left) + 0.5F,
            static_cast<Gdiplus::REAL>(bounds.top) + 0.5F,
            static_cast<Gdiplus::REAL>(bounds.right - bounds.left - 1),
            static_cast<Gdiplus::REAL>(bounds.bottom - bounds.top - 1)};
        Gdiplus::GraphicsPath path;
        addRoundedRectangle(path, rect, static_cast<Gdiplus::REAL>(radius));
        Gdiplus::Pen pen{Gdiplus::Color{255, GetRValue(color), GetGValue(color), GetBValue(color)}, 1.0F};
        graphics.DrawPath(&pen, &path);
    }

    void drawLine(HDC dc, int x1, int y1, int x2, int y2, COLORREF color, int width = 1)
    {
        const HPEN pen = ::CreatePen(PS_SOLID, width, color);
        const HGDIOBJ previous = ::SelectObject(dc, pen);
        ::MoveToEx(dc, x1, y1, nullptr);
        ::LineTo(dc, x2, y2);
        ::SelectObject(dc, previous);
        ::DeleteObject(pen);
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
            1280,
            780,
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
            info->ptMinTrackSize.x = scale(980);
            info->ptMinTrackSize.y = scale(680);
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
            -scale(30), 0, 0, 0, FW_SEMIBOLD, FALSE, FALSE, FALSE,
            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
            DEFAULT_PITCH | FF_DONTCARE, L"Segoe UI");
        m_bodyFont = ::CreateFontW(
            -scale(16), 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
            DEFAULT_PITCH | FF_DONTCARE, L"Segoe UI");
        m_labelFont = ::CreateFontW(
            -scale(16), 0, 0, 0, FW_SEMIBOLD, FALSE, FALSE, FALSE,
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
        const int sidebar = scale(238);
        const int mainLeft = sidebar + scale(42);
        const int mainRight = scale(36);
        const int buttonWidth = scale(92);
        const int fieldHeight = scale(38);
        const int contentWidth = width - mainLeft - mainRight;
        const int fieldWidth = contentWidth - buttonWidth - scale(56);

        ::MoveWindow(m_imagePath, mainLeft + scale(22), scale(265), fieldWidth, fieldHeight, TRUE);
        ::MoveWindow(m_browseButton, mainLeft + scale(22) + fieldWidth + scale(12), scale(265), buttonWidth, fieldHeight, TRUE);
        ::MoveWindow(m_driveSelector, mainLeft + scale(22), scale(392), fieldWidth, fieldHeight, TRUE);
        ::MoveWindow(m_refreshButton, mainLeft + scale(22) + fieldWidth + scale(12), scale(392), buttonWidth, fieldHeight, TRUE);
        ::MoveWindow(m_confirmation, mainLeft + scale(22), scale(439), contentWidth - scale(44), scale(28), TRUE);
        ::MoveWindow(m_progress, mainLeft + scale(22), scale(511), contentWidth - scale(44), scale(6), TRUE);
        ::MoveWindow(m_startButton, mainLeft + contentWidth - scale(126), scale(554), scale(126), scale(40), TRUE);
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

        // Redraw the client area as a compact remote-console inspired workspace.
        // Controls remain native children, so the existing device and image workflow
        // stays accessible while the surrounding chrome is fully custom drawn.
        const int toolbarHeight = scale(70);
        const int sidebarWidth = scale(238);
        const int mainLeft = sidebarWidth + scale(42);
        const int mainRight = scale(36);
        const int mainWidth = client.right - mainLeft - mainRight;
        Gdiplus::SolidBrush toolbarBrush{Gdiplus::Color{255, GetRValue(toolbarColor), GetGValue(toolbarColor), GetBValue(toolbarColor)}};
        Gdiplus::SolidBrush sidebarBrush{Gdiplus::Color{255, GetRValue(sidebarColor), GetGValue(sidebarColor), GetBValue(sidebarColor)}};
        Gdiplus::SolidBrush mainBrush{Gdiplus::Color{255, GetRValue(backgroundColor), GetGValue(backgroundColor), GetBValue(backgroundColor)}};
        graphics.FillRectangle(&toolbarBrush, 0, 0, client.right, toolbarHeight);
        graphics.FillRectangle(&sidebarBrush, 0, toolbarHeight, sidebarWidth, client.bottom - toolbarHeight);
        graphics.FillRectangle(&mainBrush, sidebarWidth, toolbarHeight, client.right - sidebarWidth, client.bottom - toolbarHeight);
        drawLine(memoryDc, 0, toolbarHeight - 1, client.right, toolbarHeight - 1, borderColor);
        drawLine(memoryDc, sidebarWidth - 1, toolbarHeight, sidebarWidth - 1, client.bottom, RGB(232, 236, 241));

        Gdiplus::SolidBrush logoBrush{Gdiplus::Color{255, 0, 139, 255}};
        const int logoX = scale(78);
        const int logoY = scale(21);
        Gdiplus::GraphicsPath logo;
        Gdiplus::Point logoPoints[]{{logoX, logoY + scale(10)}, {logoX + scale(18), logoY}, {logoX + scale(29), logoY + scale(16)}, {logoX + scale(17), logoY + scale(27)}};
        logo.AddPolygon(logoPoints, static_cast<INT>(std::size(logoPoints)));
        graphics.FillPath(&logoBrush, &logo);
        drawLine(memoryDc, scale(28), scale(35), scale(48), scale(35), textColor, scale(2));
        drawLine(memoryDc, scale(28), scale(35), scale(37), scale(26), textColor, scale(2));
        drawLine(memoryDc, scale(28), scale(35), scale(37), scale(44), textColor, scale(2));
        RECT product{scale(122), scale(16), scale(280), scale(54)};
        drawText(memoryDc, L"PanDaPE Maker", product, m_labelFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);

        const int toolX = client.right - scale(232);
        RECT refreshGlyph{toolX, scale(18), toolX + scale(32), scale(52)};
        drawText(memoryDc, L"\u21bb", refreshGlyph, m_titleFont, textColor, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
        RECT windowGlyph{toolX + scale(63), scale(22), toolX + scale(91), scale(48)};
        strokeRoundedRectangle(graphics, windowGlyph, scale(5), textColor);
        RECT menuGlyph{toolX + scale(126), scale(18), toolX + scale(158), scale(52)};
        drawLine(memoryDc, menuGlyph.left, menuGlyph.top + scale(7), menuGlyph.right, menuGlyph.top + scale(7), textColor, scale(2));
        drawLine(memoryDc, menuGlyph.left, menuGlyph.top + scale(17), menuGlyph.right, menuGlyph.top + scale(17), textColor, scale(2));
        drawLine(memoryDc, menuGlyph.left, menuGlyph.top + scale(27), menuGlyph.right, menuGlyph.top + scale(27), textColor, scale(2));

        RECT taskCard{scale(14), scale(88), sidebarWidth - scale(14), scale(205)};
        fillRoundedRectangle(graphics, taskCard, scale(6), accentColor);
        RECT taskTitle{scale(32), scale(110), sidebarWidth - scale(20), scale(143)};
        drawText(memoryDc, L"\u5f53\u524d\u4efb\u52a1", taskTitle, m_labelFont, RGB(255, 255, 255), DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        RECT taskText{scale(32), scale(146), sidebarWidth - scale(18), scale(181)};
        drawText(memoryDc, L"\u521b\u5efa\u53ef\u542f\u52a8\u7684 Windows U \u76d8", taskText, m_smallFont, RGB(235, 245, 255), DT_LEFT | DT_WORDBREAK);
        RECT expandGlyph{sidebarWidth - scale(52), scale(98), sidebarWidth - scale(20), scale(132)};
        drawText(memoryDc, L"\u2197", expandGlyph, m_bodyFont, RGB(255, 255, 255), DT_CENTER | DT_SINGLELINE | DT_VCENTER);

        RECT navHeader{scale(28), scale(235), sidebarWidth - scale(18), scale(269)};
        drawText(memoryDc, L"\u6211\u7684\u5de5\u5177", navHeader, m_labelFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        RECT selected{scale(12), scale(278), sidebarWidth - scale(12), scale(326)};
        fillRoundedRectangle(graphics, selected, scale(6), RGB(225, 235, 250));
        RECT selectedIcon{scale(30), scale(291), scale(50), scale(311)};
        strokeRoundedRectangle(graphics, selectedIcon, scale(4), accentColor);
        RECT selectedText{scale(64), scale(278), sidebarWidth - scale(18), scale(326)};
        drawText(memoryDc, L"\u5236\u4f5c\u542f\u52a8\u76d8", selectedText, m_bodyFont, accentColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        RECT iconOne{scale(30), scale(344), scale(50), scale(364)};
        RECT iconTwo{scale(30), scale(392), scale(50), scale(412)};
        strokeRoundedRectangle(graphics, iconOne, scale(4), mutedTextColor);
        strokeRoundedRectangle(graphics, iconTwo, scale(4), mutedTextColor);
        RECT navOne{scale(64), scale(334), sidebarWidth - scale(18), scale(374)};
        RECT navTwo{scale(64), scale(382), sidebarWidth - scale(18), scale(422)};
        drawText(memoryDc, L"\u955c\u50cf\u7ba1\u7406", navOne, m_bodyFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        drawText(memoryDc, L"\u5e2e\u52a9\u4e0e\u8bbe\u7f6e", navTwo, m_bodyFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);

        RECT mainTitle{mainLeft, scale(98), client.right - mainRight, scale(145)};
        drawText(memoryDc, L"\u5236\u4f5c\u542f\u52a8\u76d8", mainTitle, m_titleFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        RECT mainSubtitle{mainLeft, scale(145), client.right - mainRight, scale(174)};
        drawText(memoryDc, L"\u9009\u62e9\u955c\u50cf\u548c\u53ef\u79fb\u52a8\u8bbe\u5907\uff0c\u5feb\u901f\u521b\u5efa\u53ef\u542f\u52a8\u7684 Windows \u5b89\u88c5\u4ecb\u8d28\u3002", mainSubtitle, m_smallFont, mutedTextColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
        RECT activeTab{mainLeft, scale(184), mainLeft + scale(72), scale(214)};
        drawText(memoryDc, L"\u5e38\u89c4", activeTab, m_bodyFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        fillRoundedRectangle(graphics, RECT{mainLeft + scale(2), scale(211), mainLeft + scale(32), scale(215)}, scale(2), accentColor);
        RECT inactiveTab{mainLeft + scale(112), scale(184), mainLeft + scale(235), scale(214)};
        drawText(memoryDc, L"\u9ad8\u7ea7\u9009\u9879", inactiveTab, m_bodyFont, mutedTextColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);

        RECT imageCard{mainLeft, scale(230), mainLeft + mainWidth, scale(328)};
        RECT driveCard{mainLeft, scale(345), mainLeft + mainWidth, scale(482)};
        RECT newStatusCard{mainLeft, scale(499), mainLeft + mainWidth, scale(535)};
        fillRoundedRectangle(graphics, imageCard, scale(7), cardColor);
        fillRoundedRectangle(graphics, driveCard, scale(7), cardColor);
        fillRoundedRectangle(graphics, newStatusCard, scale(7), cardColor);
        strokeRoundedRectangle(graphics, imageCard, scale(7), borderColor);
        strokeRoundedRectangle(graphics, driveCard, scale(7), borderColor);
        strokeRoundedRectangle(graphics, newStatusCard, scale(7), borderColor);
        RECT imageLabelNew{mainLeft + scale(22), scale(236), mainLeft + mainWidth - scale(22), scale(262)};
        drawText(memoryDc, L"\u542f\u52a8\u955c\u50cf", imageLabelNew, m_labelFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        RECT imageHelp{mainLeft + scale(130), scale(236), mainLeft + mainWidth - scale(22), scale(262)};
        drawText(memoryDc, L"ISO \u6216 IMG \u683c\u5f0f", imageHelp, m_smallFont, mutedTextColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        RECT driveLabelNew{mainLeft + scale(22), scale(352), mainLeft + mainWidth - scale(22), scale(382)};
        drawText(memoryDc, L"\u76ee\u6807 U \u76d8", driveLabelNew, m_labelFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        RECT driveHelp{mainLeft + scale(130), scale(352), mainLeft + mainWidth - scale(22), scale(382)};
        drawText(memoryDc, L"\u4ec5\u663e\u793a\u53ef\u79fb\u52a8\u8bbe\u5907", driveHelp, m_smallFont, mutedTextColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);

        Gdiplus::SolidBrush statusBrush{Gdiplus::Color{255, GetRValue(m_statusAccent), GetGValue(m_statusAccent), GetBValue(m_statusAccent)}};
        graphics.FillRectangle(&statusBrush, mainLeft, scale(499), scale(4), scale(36));
        RECT statusTitleNew{mainLeft + scale(18), scale(499), mainLeft + scale(172), scale(535)};
        drawText(memoryDc, m_statusTitle.c_str(), statusTitleNew, m_smallFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
        RECT statusMessageNew{mainLeft + scale(178), scale(499), mainLeft + mainWidth - scale(22), scale(535)};
        drawText(memoryDc, m_statusMessage.c_str(), statusMessageNew, m_smallFont, mutedTextColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);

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
