#include "FluentWindow.hpp"

#include "ModernEffects.hpp"

#include <commctrl.h>
#include <commdlg.h>
#include <objidl.h>
#include <windowsx.h>
#include <gdiplus.h>

#include <algorithm>
#include <array>
#include <exception>
#include <iterator>
#include <memory>
#include <string>
#include <thread>
#include <utility>
#include <vector>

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
    constexpr int partitionSelectorId = 1008;
    constexpr int certificateSupportId = 1009;
    constexpr int fileSystemSelectorId = 1010;
    constexpr int bootModeSelectorId = 1011;
    constexpr int efiSignatureSelectorId = 1012;
    constexpr int volumeLabelId = 1013;
    constexpr int openToolsButtonId = 1014;
    constexpr int externalSettingsButtonId = 1015;
    constexpr int moduleStartButtonId = 1016;
    constexpr int restoreButtonId = 1017;
    constexpr int upgradeButtonId = 1018;
    constexpr UINT partitionTaskCompletedMessage = WM_APP + 1U;

    struct PartitionTaskResult
    {
        bool succeeded{};
        std::wstring message;
    };

    COLORREF backgroundColor = RGB(255, 255, 255);
    COLORREF sidebarColor = RGB(246, 249, 253);
    COLORREF toolbarColor = RGB(244, 247, 251);
    COLORREF cardColor = RGB(255, 255, 255);
    COLORREF textColor = RGB(22, 28, 36);
    COLORREF mutedTextColor = RGB(94, 106, 122);
    COLORREF accentColor = RGB(58, 124, 246);
    COLORREF borderColor = RGB(224, 230, 237);
    COLORREF selectionColor = RGB(225, 235, 252);

    [[nodiscard]] DWORD currentWindowsBuild()
    {
        using RtlGetVersionFn = LONG(WINAPI*)(OSVERSIONINFOW*);
        const HMODULE ntdll = ::GetModuleHandleW(L"ntdll.dll");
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

    [[nodiscard]] bool systemPrefersDarkMode()
    {
        HKEY key{};
        constexpr wchar_t personalizeKey[] = L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
        if (::RegOpenKeyExW(HKEY_CURRENT_USER, personalizeKey, 0, KEY_QUERY_VALUE, &key) != ERROR_SUCCESS)
        {
            return false;
        }

        DWORD appsUseLightTheme = 1;
        DWORD size = sizeof(appsUseLightTheme);
        const LSTATUS result = ::RegQueryValueExW(
            key,
            L"AppsUseLightTheme",
            nullptr,
            nullptr,
            reinterpret_cast<BYTE*>(&appsUseLightTheme),
            &size);
        ::RegCloseKey(key);
        return result == ERROR_SUCCESS && appsUseLightTheme == 0;
    }

    void setColors(bool dark)
    {
        if (dark)
        {
            backgroundColor = RGB(31, 31, 31);
            sidebarColor = RGB(37, 37, 37);
            toolbarColor = RGB(43, 43, 43);
            cardColor = RGB(45, 45, 45);
            textColor = RGB(245, 245, 245);
            mutedTextColor = RGB(185, 185, 185);
            accentColor = RGB(92, 158, 255);
            borderColor = RGB(74, 74, 74);
            selectionColor = RGB(49, 75, 112);
            return;
        }

        backgroundColor = RGB(255, 255, 255);
        sidebarColor = RGB(246, 249, 253);
        toolbarColor = RGB(244, 247, 251);
        cardColor = RGB(255, 255, 255);
        textColor = RGB(22, 28, 36);
        mutedTextColor = RGB(94, 106, 122);
        accentColor = RGB(58, 124, 246);
        borderColor = RGB(224, 230, 237);
        selectionColor = RGB(225, 235, 252);
    }

    [[nodiscard]] Gdiplus::Color makeGdiPlusColor(COLORREF color)
    {
        const auto value = static_cast<Gdiplus::ARGB>(
            0xFF000000U |
            (static_cast<DWORD>(GetRValue(color)) << 16U) |
            (static_cast<DWORD>(GetGValue(color)) << 8U) |
            static_cast<DWORD>(GetBValue(color)));
        return Gdiplus::Color{value};
    }

    HMENU controlId(int id)
    {
        return reinterpret_cast<HMENU>(static_cast<INT_PTR>(id));
    }

    void addRoundedRectangle(Gdiplus::GraphicsPath& path, const Gdiplus::RectF& rect, float radius)
    {
        const float diameter = radius * 2.0F;
        path.AddArc(rect.X, rect.Y, diameter, diameter, 180.0F, 90.0F);
        path.AddArc(rect.GetRight() - diameter, rect.Y, diameter, diameter, 270.0F, 90.0F);
        path.AddArc(rect.GetRight() - diameter, rect.GetBottom() - diameter, diameter, diameter, 0.0F, 90.0F);
        path.AddArc(rect.X, rect.GetBottom() - diameter, diameter, diameter, 90.0F, 90.0F);
        path.CloseFigure();
    }

    void fillRoundedRectangle(Gdiplus::Graphics& graphics, const RECT& bounds, int radius, COLORREF color)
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

    void strokeRoundedRectangle(Gdiplus::Graphics& graphics, const RECT& bounds, int radius, COLORREF color)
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

    void drawText(HDC dc, const wchar_t* text, RECT bounds, HFONT font, COLORREF color, UINT format)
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
        std::wstring result(static_cast<std::size_t>(length) + 1U, L'\0');
        ::GetWindowTextW(window, result.data(), length + 1);
        result.resize(static_cast<std::size_t>(length));
        return result;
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
            return L"Unknown error";
        }

        std::wstring result(static_cast<std::size_t>(required), L'\0');
        ::MultiByteToWideChar(CP_ACP, 0, text, -1, result.data(), required);
        result.resize(static_cast<std::size_t>(required - 1));
        return result;
    }
}

namespace pandape::ui
{
    FluentWindow::FluentWindow(HINSTANCE instance)
        : m_instance(instance)
    {
        setColors(systemPrefersDarkMode());
        m_backgroundBrush = ::CreateSolidBrush(backgroundColor);
        m_cardBrush = ::CreateSolidBrush(cardColor);
    }

    FluentWindow::~FluentWindow()
    {
        ::DeleteObject(m_titleFont);
        ::DeleteObject(m_bodyFont);
        ::DeleteObject(m_labelFont);
        ::DeleteObject(m_smallFont);
        ::DeleteObject(m_iconFont);
        ::DeleteObject(m_headerFont);
        ::DeleteObject(m_headerIconFont);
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
        // Use the screen DPI for the first window size.  The later
        // WM_DPICHANGED path keeps this logical layout stable between monitors.
        m_dpi = currentDpi();
        m_window = ::CreateWindowExW(
            WS_EX_CONTROLPARENT,
            windowClassName,
            L"PanDaPE Maker",
            // Keep the native overlapped frame for DWM transitions, while
            // explicitly removing the maximize box from this fixed workflow.
            (WS_OVERLAPPEDWINDOW & ~WS_MAXIMIZEBOX) | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            // At 175% this produces a compact window close to the UU Remote
            // reference instead of expanding beyond the working area.
            scale(920),
            scale(690),
            nullptr,
            nullptr,
            m_instance,
            this);
        if (m_window == nullptr)
        {
            return false;
        }

        ::ShowWindow(m_window, showCommand);
        m_hasModernBackdrop = enableModernBackdrop(m_window, scale(36), scale(240), systemPrefersDarkMode());
        ::InvalidateRect(m_window, nullptr, TRUE);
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

        return self != nullptr ? self->handleMessage(message, wParam, lParam)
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
            restorePreferences();
            layoutControls();
            refreshDrives();
            updatePageVisibility();
            return 0;

        case WM_NCCALCSIZE:
            // Keep WS_OVERLAPPEDWINDOW for DWM animations and shadows, but reserve
            // the full client rectangle for the custom rounded title bar.
            return 0;

        case WM_SIZE:
            layoutControls();
            ::InvalidateRect(m_window, nullptr, FALSE);
            return 0;

        case WM_GETMINMAXINFO:
        {
            auto info = reinterpret_cast<MINMAXINFO*>(lParam);
            info->ptMinTrackSize.x = scale(860);
            info->ptMinTrackSize.y = scale(650);
            return 0;
        }

        case WM_PAINT:
            paintWindow();
            return 0;

        case WM_ERASEBKGND:
            return 1;

        case WM_CTLCOLORSTATIC:
        case WM_CTLCOLORBTN:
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
            case partitionSelectorId:
            case fileSystemSelectorId:
            case bootModeSelectorId:
            case efiSignatureSelectorId:
                // CBN_DROPDOWN/CBN_CLOSEUP are emitted while the popup list is
                // being shown. Do not invalidate or enable/disable the primary
                // action during that transient phase; it causes visible button
                // flicker/jitter on classic Win32 combo boxes.
                if (HIWORD(wParam) == CBN_SELCHANGE)
                {
                    updateStartButton();
                    savePreferences();
                }
                return 0;
            case volumeLabelId:
                if (HIWORD(wParam) == EN_KILLFOCUS)
                {
                    savePreferences();
                }
                return 0;
            case openToolsButtonId:
            case externalSettingsButtonId:
            case moduleStartButtonId:
            case restoreButtonId:
            case upgradeButtonId:
                // These controls intentionally remain visual-only until the
                // external-tool workflow is connected to the UI.
                return 0;
            case startButtonId:
                if (HIWORD(wParam) == BN_CLICKED)
                {
                    startPartitionCreation();
                }
                return 0;
            default:
                break;
            }
            break;

        case WM_NCHITTEST:
        {
            POINT point{GET_X_LPARAM(lParam), GET_Y_LPARAM(lParam)};
            ::ScreenToClient(m_window, &point);
            RECT client{};
            ::GetClientRect(m_window, &client);
            const int x = point.x;
            const int y = point.y;
            const int border = scale(7);
            const int toolbarHeight = scale(36);
            if (x < border && y < border) return HTTOPLEFT;
            if (x >= client.right - border && y < border) return HTTOPRIGHT;
            if (x < border && y >= client.bottom - border) return HTBOTTOMLEFT;
            if (x >= client.right - border && y >= client.bottom - border) return HTBOTTOMRIGHT;
            if (y < border) return HTTOP;
            if (y >= client.bottom - border) return HTBOTTOM;
            if (x < border) return HTLEFT;
            if (x >= client.right - border) return HTRIGHT;

            if (y < toolbarHeight && x >= scale(6) && x < scale(34))
            {
                return HTCLIENT;
            }
            if (hitCaptionButton(x, y) != CaptionButton::None)
            {
                return HTCLIENT;
            }
            if (y < toolbarHeight)
            {
                return HTCAPTION;
            }
            return HTCLIENT;
        }

        case WM_LBUTTONDOWN:
        {
            const CaptionButton button = hitCaptionButton(GET_X_LPARAM(lParam), GET_Y_LPARAM(lParam));
            if (button != CaptionButton::None)
            {
                // Mirror Hydrogen-Keyboard's header handling: capture the press
                // and perform the action only if the mouse is released on the
                // same button. This avoids accidental close/minimize while the
                // pointer is being dragged across the custom title bar.
                m_pressedCaptionButton = button;
                m_hoveredCaptionButton = button;
                ::SetCapture(m_window);
                ::InvalidateRect(m_window, nullptr, FALSE);
                return 0;
            }
            break;
        }

        case WM_LBUTTONUP:
        {
            const int x = GET_X_LPARAM(lParam);
            const int y = GET_Y_LPARAM(lParam);
            if (m_pressedCaptionButton != CaptionButton::None)
            {
                const CaptionButton pressed = m_pressedCaptionButton;
                m_pressedCaptionButton = CaptionButton::None;
                if (::GetCapture() == m_window)
                {
                    ::ReleaseCapture();
                }

                if (pressed == hitCaptionButton(x, y))
                {
                    if (pressed == CaptionButton::Back)
                    {
                        m_hoveredCaptionButton = CaptionButton::None;
                        setActivePage(Page::Home);
                        return 0;
                    }

                    // Dispatch through the shell's standard command handler.
                    // WS_OVERLAPPEDWINDOW is deliberately retained, so DWM owns
                    // minimize and close transitions even with a custom caption.
                    const WPARAM command = pressed == CaptionButton::Minimize
                        ? SC_MINIMIZE
                        : SC_CLOSE;
                    ::PostMessageW(m_window, WM_SYSCOMMAND, command, 0);
                }
                ::InvalidateRect(m_window, nullptr, FALSE);
                return 0;
            }

            RECT client{};
            ::GetClientRect(m_window, &client);
            if (y < scale(36))
            {
                if (x >= scale(6) && x < scale(34))
                {
                    setActivePage(Page::Home);
                    return 0;
                }
            }

            const int navTop = scale(96);
            const int navHeight = scale(44);
            if (x < scale(240) && y >= navTop && y < navTop + navHeight * 4)
            {
                const int selected = (y - navTop) / navHeight;
                setActivePage(static_cast<Page>(selected));
            }
            else if (x < scale(240) && y >= client.bottom - scale(64))
            {
                setActivePage(Page::Settings);
            }
            else if (m_activePage == Page::Settings && x >= scale(280))
            {
                const int themeTop = scale(236);
                const int themeRowHeight = scale(66);
                if (y >= themeTop && y < themeTop + themeRowHeight * 3)
                {
                    m_theme = static_cast<Theme>((y - themeTop) / themeRowHeight);
                    applyTheme();
                    savePreferences();
                }
            }
            return 0;
        }

        case WM_CAPTURECHANGED:
        case WM_CANCELMODE:
            m_pressedCaptionButton = CaptionButton::None;
            ::InvalidateRect(m_window, nullptr, FALSE);
            return 0;

        case WM_MOUSEMOVE:
        {
            const CaptionButton hovered = hitCaptionButton(GET_X_LPARAM(lParam), GET_Y_LPARAM(lParam));
            if (hovered != m_hoveredCaptionButton)
            {
                m_hoveredCaptionButton = hovered;
                ::InvalidateRect(m_window, nullptr, FALSE);
            }
            TRACKMOUSEEVENT tracking{sizeof(tracking), TME_LEAVE, m_window, 0};
            ::TrackMouseEvent(&tracking);
            return 0;
        }

        case WM_MOUSELEAVE:
            if (m_hoveredCaptionButton != CaptionButton::None)
            {
                m_hoveredCaptionButton = CaptionButton::None;
                ::InvalidateRect(m_window, nullptr, FALSE);
            }
            return 0;

        case WM_NCLBUTTONDBLCLK:
        {
            if (wParam == HTCAPTION)
            {
                return 0;
            }
            break;
        }

        case WM_SYSCOMMAND:
            if ((wParam & 0xFFF0U) == SC_MAXIMIZE)
            {
                return 0;
            }
            break;

        case 0x02E0: // WM_DPICHANGED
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
            const bool dark = m_theme == Theme::Dark ||
                (m_theme == Theme::System && systemPrefersDarkMode());
            m_hasModernBackdrop = enableModernBackdrop(m_window, scale(36), scale(240), dark);
            layoutControls();
            ::InvalidateRect(m_window, nullptr, TRUE);
            return 0;
        }

        case WM_SETTINGCHANGE:
            if (m_theme == Theme::System)
            {
                applyTheme();
            }
            break;

        case partitionTaskCompletedMessage:
        {
            std::unique_ptr<PartitionTaskResult> result{reinterpret_cast<PartitionTaskResult*>(lParam)};
            m_partitionOperationActive = false;
            ::SendMessageW(m_progress, PBM_SETPOS, result->succeeded ? 100 : 0, 0);
            showStatus(
                result->succeeded ? L"U \u76d8\u5236\u4f5c\u5b8c\u6210" : L"U \u76d8\u5236\u4f5c\u5931\u8d25",
                result->message,
                result->succeeded ? RGB(25, 135, 84) : RGB(201, 61, 49));
            updateStartButton();
            return 0;
        }

        case WM_DESTROY:
            savePreferences();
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
            WS_EX_CLIENTEDGE, L"EDIT", L"",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL | ES_READONLY,
            0, 0, 0, 0, m_window, controlId(imagePathId), m_instance, nullptr);

        m_browseButton = ::CreateWindowExW(
            0, L"BUTTON", L"\u6d4f\u89c8...",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            0, 0, 0, 0, m_window, controlId(browseButtonId), m_instance, nullptr);

        m_driveSelector = ::CreateWindowExW(
            0, L"COMBOBOX", L"",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST | CBS_HASSTRINGS,
            0, 0, 0, 0, m_window, controlId(driveSelectorId), m_instance, nullptr);

        m_refreshButton = ::CreateWindowExW(
            0, L"BUTTON", L"\u5237\u65b0",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            0, 0, 0, 0, m_window, controlId(refreshButtonId), m_instance, nullptr);

        m_partitionSelector = ::CreateWindowExW(
            0, L"COMBOBOX", L"",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST | CBS_HASSTRINGS,
            0, 0, 0, 0, m_window, controlId(partitionSelectorId), m_instance, nullptr);
        ::SendMessageW(m_partitionSelector, CB_ADDSTRING, 0, reinterpret_cast<LPARAM>(L"\u5355\u5206\u533a"));
        ::SendMessageW(m_partitionSelector, CB_ADDSTRING, 0, reinterpret_cast<LPARAM>(L"\u53cc\u5206\u533a"));
        ::SendMessageW(m_partitionSelector, CB_ADDSTRING, 0, reinterpret_cast<LPARAM>(L"\u4e09\u5206\u533a"));
        ::SendMessageW(m_partitionSelector, CB_SETCURSEL, 1, 0);

        m_fileSystemSelector = ::CreateWindowExW(
            0, L"COMBOBOX", L"",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST | CBS_HASSTRINGS,
            0, 0, 0, 0, m_window, controlId(fileSystemSelectorId), m_instance, nullptr);
        ::SendMessageW(m_fileSystemSelector, CB_ADDSTRING, 0, reinterpret_cast<LPARAM>(L"NTFS"));
        ::SendMessageW(m_fileSystemSelector, CB_ADDSTRING, 0, reinterpret_cast<LPARAM>(L"FAT32"));
        ::SendMessageW(m_fileSystemSelector, CB_SETCURSEL, 0, 0);

        m_bootModeSelector = ::CreateWindowExW(
            0, L"COMBOBOX", L"",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST | CBS_HASSTRINGS,
            0, 0, 0, 0, m_window, controlId(bootModeSelectorId), m_instance, nullptr);
        ::SendMessageW(m_bootModeSelector, CB_ADDSTRING, 0, reinterpret_cast<LPARAM>(L"USB-HDD"));
        ::SendMessageW(m_bootModeSelector, CB_ADDSTRING, 0, reinterpret_cast<LPARAM>(L"USB-ZIP"));
        ::SendMessageW(m_bootModeSelector, CB_SETCURSEL, 0, 0);

        m_efiSignatureSelector = ::CreateWindowExW(
            0, L"COMBOBOX", L"",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST | CBS_HASSTRINGS,
            0, 0, 0, 0, m_window, controlId(efiSignatureSelectorId), m_instance, nullptr);
        ::SendMessageW(m_efiSignatureSelector, CB_ADDSTRING, 0, reinterpret_cast<LPARAM>(L"\u53cc\u8bc1\u4e66"));
        ::SendMessageW(m_efiSignatureSelector, CB_ADDSTRING, 0, reinterpret_cast<LPARAM>(L"\u5355\u8bc1\u4e66"));
        ::SendMessageW(m_efiSignatureSelector, CB_SETCURSEL, 0, 0);

        m_volumeLabel = ::CreateWindowExW(
            WS_EX_CLIENTEDGE, L"EDIT", L"PanDaPE_USB",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL,
            0, 0, 0, 0, m_window, controlId(volumeLabelId), m_instance, nullptr);

        m_openToolsButton = ::CreateWindowExW(
            0, L"BUTTON", L"\u6253\u5f00\u6587\u4ef6\u5939",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            0, 0, 0, 0, m_window, controlId(openToolsButtonId), m_instance, nullptr);
        m_externalSettingsButton = ::CreateWindowExW(
            0, L"BUTTON", L"\u5916\u7f6e\u8bbe\u7f6e",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            0, 0, 0, 0, m_window, controlId(externalSettingsButtonId), m_instance, nullptr);
        m_moduleStartButton = ::CreateWindowExW(
            0, L"BUTTON", L"\u6a21\u5757\u542f\u52a8",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            0, 0, 0, 0, m_window, controlId(moduleStartButtonId), m_instance, nullptr);
        m_restoreButton = ::CreateWindowExW(
            0, L"BUTTON", L"\u8fd8\u539f\u78c1\u76d8",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            0, 0, 0, 0, m_window, controlId(restoreButtonId), m_instance, nullptr);
        m_upgradeButton = ::CreateWindowExW(
            0, L"BUTTON", L"\u514d\u683c\u5347\u7ea7",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            0, 0, 0, 0, m_window, controlId(upgradeButtonId), m_instance, nullptr);

        m_confirmation = ::CreateWindowExW(
            0, L"BUTTON", L"\u6211\u5df2\u77e5\u6653\u76ee\u6807 U \u76d8\u4e0a\u7684\u5168\u90e8\u6570\u636e\u5c06\u88ab\u6e05\u9664",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX,
            0, 0, 0, 0, m_window, controlId(confirmationId), m_instance, nullptr);

        m_certificateSupport = ::CreateWindowExW(
            0, L"BUTTON", L"\u542f\u7528\u53cc\u8bc1\u4e66\u652f\u6301 (CA2023)",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX,
            0, 0, 0, 0, m_window, controlId(certificateSupportId), m_instance, nullptr);

        m_progress = ::CreateWindowExW(
            0, PROGRESS_CLASSW, L"",
            WS_CHILD | WS_VISIBLE | PBS_SMOOTH,
            0, 0, 0, 0, m_window, controlId(progressId), m_instance, nullptr);
        ::SendMessageW(m_progress, PBM_SETRANGE32, 0, 100);

        m_startButton = ::CreateWindowExW(
            0, L"BUTTON", L"\u5168\u65b0\u5236\u4f5c",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            0, 0, 0, 0, m_window, controlId(startButtonId), m_instance, nullptr);

        applyFonts();
        ::EnableWindow(m_startButton, FALSE);
    }

    void FluentWindow::recreateFonts()
    {
        ::DeleteObject(m_titleFont);
        ::DeleteObject(m_bodyFont);
        ::DeleteObject(m_labelFont);
        ::DeleteObject(m_smallFont);
        ::DeleteObject(m_iconFont);
        ::DeleteObject(m_headerFont);
        ::DeleteObject(m_headerIconFont);

        m_titleFont = ::CreateFontW(
            -scale(28), 0, 0, 0, FW_BOLD, FALSE, FALSE, FALSE,
            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
            DEFAULT_PITCH | FF_DONTCARE, L"Segoe UI");
        m_bodyFont = ::CreateFontW(
            -scale(15), 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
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
        m_iconFont = ::CreateFontW(
            -scale(20), 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY,
            DEFAULT_PITCH | FF_DONTCARE,
            currentWindowsBuild() >= 22000 ? L"Segoe Fluent Icons" : L"Segoe MDL2 Assets");
        m_headerFont = ::CreateFontW(
            -scale(13), 0, 0, 0, FW_SEMIBOLD, FALSE, FALSE, FALSE,
            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
            DEFAULT_PITCH | FF_DONTCARE, L"Segoe UI");
        m_headerIconFont = ::CreateFontW(
            -scale(16), 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY,
            DEFAULT_PITCH | FF_DONTCARE,
            currentWindowsBuild() >= 22000 ? L"Segoe Fluent Icons" : L"Segoe MDL2 Assets");
    }

    void FluentWindow::applyFonts() const
    {
        const std::array<HWND, 18> controls{
            m_imagePath, m_browseButton, m_driveSelector, m_refreshButton, m_partitionSelector,
            m_fileSystemSelector, m_bootModeSelector, m_efiSignatureSelector, m_volumeLabel,
            m_openToolsButton, m_externalSettingsButton, m_moduleStartButton, m_restoreButton,
            m_upgradeButton, m_confirmation, m_certificateSupport, m_progress, m_startButton};
        for (HWND control : controls)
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
        const int sidebarWidth = scale(240);
        const int mainLeft = sidebarWidth + scale(40);
        const int mainRight = scale(40);
        const int contentWidth = client.right - mainLeft - mainRight;
        const int fieldHeight = scale(34);
        const int labelWidth = scale(90);
        const int rowGap = scale(14);
        const int formTop = scale(154);
        const int firstColumnWidth = (contentWidth - scale(24)) / 2;
        const int secondColumnLeft = mainLeft + firstColumnWidth + scale(24);
        const int compactFieldWidth = firstColumnWidth - labelWidth;
        const int refreshWidth = scale(88);
        const int driveWidth = contentWidth - labelWidth - refreshWidth - scale(12);
        const int toolLabelWidth = scale(76);
        const int volumeCaptionWidth = scale(78);
        const int volumeFieldWidth = scale(108);
        const int toolButtonWidth = (contentWidth - toolLabelWidth - volumeCaptionWidth - volumeFieldWidth - scale(36)) / 2;
        const int actionGap = scale(12);
        const int actionWidth = (contentWidth - actionGap * 3) / 4;
        const int actionTop = formTop + (fieldHeight + rowGap) * 4 + scale(4);
        const int statusY = actionTop + scale(66);

        // The ISO selector belongs to the future ISO workflow. Keep the HWNDs
        // alive for that page, but do not show them in the compact USB layout.
        ::MoveWindow(m_imagePath, 0, 0, 0, 0, FALSE);
        ::MoveWindow(m_browseButton, 0, 0, 0, 0, FALSE);
        ::MoveWindow(m_driveSelector, mainLeft + labelWidth, formTop, driveWidth, fieldHeight, TRUE);
        ::MoveWindow(m_refreshButton, mainLeft + labelWidth + driveWidth + scale(12), formTop, refreshWidth, fieldHeight, TRUE);
        ::MoveWindow(m_fileSystemSelector, mainLeft + labelWidth, formTop + fieldHeight + rowGap, compactFieldWidth, fieldHeight, TRUE);
        ::MoveWindow(m_partitionSelector, secondColumnLeft + labelWidth, formTop + fieldHeight + rowGap, compactFieldWidth, fieldHeight, TRUE);
        ::MoveWindow(m_bootModeSelector, mainLeft + labelWidth, formTop + (fieldHeight + rowGap) * 2, compactFieldWidth, fieldHeight, TRUE);
        ::MoveWindow(m_efiSignatureSelector, secondColumnLeft + labelWidth, formTop + (fieldHeight + rowGap) * 2, compactFieldWidth, fieldHeight, TRUE);
        ::MoveWindow(m_openToolsButton, mainLeft + toolLabelWidth, formTop + (fieldHeight + rowGap) * 3, toolButtonWidth, fieldHeight, TRUE);
        ::MoveWindow(m_externalSettingsButton, mainLeft + toolLabelWidth + toolButtonWidth + scale(12), formTop + (fieldHeight + rowGap) * 3, toolButtonWidth, fieldHeight, TRUE);
        const int volumeLabelLeft = mainLeft + toolLabelWidth + toolButtonWidth * 2 + scale(28);
        ::MoveWindow(m_volumeLabel, volumeLabelLeft + volumeCaptionWidth, formTop + (fieldHeight + rowGap) * 3, volumeFieldWidth, fieldHeight, TRUE);
        ::MoveWindow(m_moduleStartButton, mainLeft, actionTop, actionWidth, scale(50), TRUE);
        ::MoveWindow(m_restoreButton, mainLeft + actionWidth + actionGap, actionTop, actionWidth, scale(50), TRUE);
        ::MoveWindow(m_upgradeButton, mainLeft + (actionWidth + actionGap) * 2, actionTop, actionWidth, scale(50), TRUE);
        ::MoveWindow(m_startButton, mainLeft + (actionWidth + actionGap) * 3, actionTop, actionWidth, scale(50), TRUE);
        ::MoveWindow(m_confirmation, 0, 0, 0, 0, FALSE);
        ::MoveWindow(m_certificateSupport, 0, 0, 0, 0, FALSE);
        ::MoveWindow(m_progress, mainLeft + scale(20), statusY + scale(34), contentWidth - scale(40), scale(5), TRUE);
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

        const int toolbarHeight = scale(36);
        const int sidebarWidth = scale(240);
        const int mainLeft = sidebarWidth + scale(40);
        const int mainRight = scale(40);
        const int contentWidth = client.right - mainLeft - mainRight;
        Gdiplus::SolidBrush toolbarBrush{makeGdiPlusColor(toolbarColor)};
        Gdiplus::SolidBrush sidebarBrush{makeGdiPlusColor(sidebarColor)};
        graphics.FillRectangle(&toolbarBrush, 0, 0, client.right, toolbarHeight);
        graphics.FillRectangle(&sidebarBrush, 0, toolbarHeight, sidebarWidth, client.bottom - toolbarHeight);
        drawLine(memoryDc, 0, toolbarHeight - 1, client.right, toolbarHeight - 1, borderColor);

        const RECT backGlyph = captionButtonBounds(CaptionButton::Back);
        RECT appGlyph{scale(42), scale(4), scale(66), scale(32)};
        RECT appTitle{scale(76), scale(2), scale(280), scale(34)};
        drawText(memoryDc, L"\uE7C1", appGlyph, m_headerIconFont, accentColor, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
        drawText(memoryDc, L"PanDaPE Maker", appTitle, m_headerFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);

        const RECT minimizeGlyph = captionButtonBounds(CaptionButton::Minimize);
        const RECT closeGlyph = captionButtonBounds(CaptionButton::Close);
        const auto drawCaptionButton = [&](CaptionButton button, const RECT& bounds, const wchar_t* glyph)
        {
            const bool pressed = m_pressedCaptionButton == button;
            const bool hovered = m_hoveredCaptionButton == button;
            if (pressed || hovered)
            {
                const bool dark = GetRValue(backgroundColor) < 100;
                const COLORREF fill = button == CaptionButton::Close
                    ? (dark ? RGB(118, 52, 52) : RGB(253, 232, 232))
                    : (dark ? RGB(67, 67, 67) : RGB(231, 237, 246));
                fillRoundedRectangle(graphics, bounds, scale(6), fill);
            }
            const bool disabled = button == CaptionButton::Back && m_activePage == Page::Home;
            drawText(
                memoryDc,
                glyph,
                bounds,
                m_headerIconFont,
                disabled ? mutedTextColor : textColor,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER);
        };
        drawCaptionButton(CaptionButton::Back, backGlyph, L"\uE72B");
        drawCaptionButton(CaptionButton::Minimize, minimizeGlyph, L"\uE921");
        drawCaptionButton(CaptionButton::Close, closeGlyph, L"\uE8BB");

        const auto drawNavigation = [&](HDC dc, Gdiplus::Graphics& targetGraphics)
        {
            drawLine(dc, sidebarWidth - 1, toolbarHeight, sidebarWidth - 1, client.bottom, borderColor);
            RECT toolsTitle{scale(26), scale(60), sidebarWidth - scale(18), scale(88)};
            drawText(dc, L"\u5bfc\u822a", toolsTitle, m_labelFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            drawLine(dc, scale(18), scale(90), sidebarWidth - scale(18), scale(90), borderColor);

            constexpr std::array<const wchar_t*, 4> navLabels{
                L"\u4e3b\u9875",
                L"U \u76d8\u5236\u4f5c",
                L"ISO \u5236\u4f5c",
                L"\u672c\u5730\u6a21\u5f0f"};
            constexpr std::array<const wchar_t*, 4> navIcons{
                L"\uE80F", L"\uE88E", L"\uE8B7", L"\uE7C3"};
            const int navTop = scale(96);
            const int navHeight = scale(44);
            const int activeIndex = static_cast<int>(m_activePage);
            const bool dark = GetRValue(backgroundColor) < 100;
            const COLORREF activeTabColor = dark ? RGB(65, 65, 65) : RGB(229, 234, 239);
            for (int index = 0; index < static_cast<int>(navLabels.size()); ++index)
            {
                RECT item{scale(12), navTop + index * navHeight, sidebarWidth - scale(12), navTop + (index + 1) * navHeight};
                const bool active = index == activeIndex;
                if (active)
                {
                    fillRoundedRectangle(targetGraphics, item, scale(7), activeTabColor);
                    RECT indicator{item.left, item.top + scale(10), item.left + scale(4), item.bottom - scale(10)};
                    fillRoundedRectangle(targetGraphics, indicator, scale(2), accentColor);
                }
                RECT icon{scale(24), item.top + scale(7), scale(52), item.bottom - scale(7)};
                drawText(dc, navIcons[static_cast<std::size_t>(index)], icon, m_iconFont, active ? accentColor : mutedTextColor, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
                RECT itemText{scale(64), item.top, sidebarWidth - scale(16), item.bottom};
                drawText(dc, navLabels[static_cast<std::size_t>(index)], itemText, m_bodyFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
                if (index < static_cast<int>(navLabels.size()) - 1)
                {
                    drawLine(dc, scale(24), item.bottom, sidebarWidth - scale(24), item.bottom, borderColor);
                }
            }

            const int settingsTop = client.bottom - scale(64);
            drawLine(dc, scale(18), settingsTop - scale(10), sidebarWidth - scale(18), settingsTop - scale(10), borderColor);
            RECT settingsItem{scale(12), settingsTop, sidebarWidth - scale(12), client.bottom - scale(14)};
            const bool settingsActive = m_activePage == Page::Settings;
            if (settingsActive)
            {
                fillRoundedRectangle(targetGraphics, settingsItem, scale(7), activeTabColor);
                RECT indicator{settingsItem.left, settingsItem.top + scale(10), settingsItem.left + scale(4), settingsItem.bottom - scale(10)};
                fillRoundedRectangle(targetGraphics, indicator, scale(2), accentColor);
            }
            RECT settingsIcon{scale(24), settingsTop + scale(7), scale(52), settingsTop + scale(47)};
            drawText(dc, L"\uE713", settingsIcon, m_iconFont, settingsActive ? accentColor : mutedTextColor, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
            RECT settingsText{scale(64), settingsTop, sidebarWidth - scale(16), client.bottom - scale(14)};
            drawText(dc, L"\u8bbe\u7f6e", settingsText, m_bodyFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        };
        drawNavigation(memoryDc, graphics);

        if (m_activePage == Page::Settings)
        {
            RECT pageTitle{mainLeft, scale(70), client.right - mainRight, scale(114)};
            drawText(memoryDc, L"\u8bbe\u7f6e", pageTitle, m_titleFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);

            RECT themeTab{mainLeft, scale(150), mainLeft + scale(68), scale(186)};
            drawText(memoryDc, L"\u4e3b\u9898", themeTab, m_bodyFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            fillRoundedRectangle(graphics, RECT{mainLeft, scale(182), mainLeft + scale(34), scale(186)}, scale(2), accentColor);

            RECT themeCard{mainLeft, scale(204), mainLeft + contentWidth, scale(448)};
            fillRoundedRectangle(graphics, themeCard, scale(9), cardColor);
            strokeRoundedRectangle(graphics, themeCard, scale(9), borderColor);
            RECT themeHeading{mainLeft + scale(22), scale(212), mainLeft + contentWidth - scale(22), scale(238)};
            drawText(memoryDc, L"\u5e94\u7528\u5916\u89c2", themeHeading, m_labelFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);

            constexpr std::array<const wchar_t*, 3> themeLabels{L"\u8ddf\u968f\u7cfb\u7edf", L"\u6d45\u8272", L"\u6df1\u8272"};
            constexpr std::array<const wchar_t*, 3> themeDescriptions{
                L"\u6839\u636e Windows \u7684\u5e94\u7528\u989c\u8272\u6a21\u5f0f\u81ea\u52a8\u5207\u6362",
                L"\u4f7f\u7528\u6e05\u6670\u7684\u6d45\u8272\u754c\u9762",
                L"\u4f7f\u7528\u9002\u5408\u5f31\u5149\u73af\u5883\u7684\u6df1\u8272\u754c\u9762"};
            const int themeTop = scale(236);
            const int themeRowHeight = scale(66);
            for (int index = 0; index < static_cast<int>(themeLabels.size()); ++index)
            {
                const RECT row{mainLeft + scale(10), themeTop + index * themeRowHeight, mainLeft + contentWidth - scale(10), themeTop + (index + 1) * themeRowHeight};
                const bool selected = static_cast<int>(m_theme) == index;
                if (selected)
                {
                    fillRoundedRectangle(graphics, row, scale(7), selectionColor);
                }
                const RECT label{row.left + scale(18), row.top + scale(7), row.right - scale(60), row.top + scale(33)};
                const RECT description{row.left + scale(18), row.top + scale(31), row.right - scale(60), row.bottom - scale(6)};
                drawText(memoryDc, themeLabels[static_cast<std::size_t>(index)], label, m_bodyFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
                drawText(memoryDc, themeDescriptions[static_cast<std::size_t>(index)], description, m_smallFont, mutedTextColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
                const RECT marker{row.right - scale(42), row.top + scale(17), row.right - scale(18), row.top + scale(41)};
                strokeRoundedRectangle(graphics, marker, scale(12), selected ? accentColor : mutedTextColor);
                if (selected)
                {
                    fillRoundedRectangle(graphics, RECT{marker.left + scale(6), marker.top + scale(6), marker.right - scale(6), marker.bottom - scale(6)}, scale(6), accentColor);
                }
                if (index < static_cast<int>(themeLabels.size()) - 1)
                {
                    drawLine(memoryDc, row.left + scale(12), row.bottom, row.right - scale(12), row.bottom, borderColor);
                }
            }
        }
        else if (m_activePage != Page::UsbMaker)
        {
            const wchar_t* title = L"";
            const wchar_t* description = L"";
            switch (m_activePage)
            {
            case Page::Home:
                title = L"\u4e3b\u9875";
                description = L"\u6b22\u8fce\u4f7f\u7528 PanDaPE Maker\uff0c\u8bf7\u4ece\u5bfc\u822a\u4e2d\u9009\u62e9\u529f\u80fd\u3002";
                break;
            case Page::IsoMaker:
                title = L"ISO \u5236\u4f5c";
                description = L"\u5c06\u672c\u5730\u6587\u4ef6\u6574\u7406\u4e3a\u53ef\u542f\u52a8 ISO \u955c\u50cf\u3002";
                break;
            case Page::LocalMode:
                title = L"\u672c\u5730\u6a21\u5f0f";
                description = L"\u4f7f\u7528\u5f53\u524d\u8ba1\u7b97\u673a\u4e0a\u7684\u672c\u5730\u8d44\u6e90\u521b\u5efa\u4ecb\u8d28\u3002";
                break;
            case Page::Settings:
                title = L"\u8bbe\u7f6e";
                description = L"\u8c03\u6574\u9ed8\u8ba4\u5206\u533a\u548c\u5199\u5165\u884c\u4e3a\u3002";
                break;
            default:
                break;
            }
            RECT pageTitle{mainLeft, scale(70), client.right - mainRight, scale(114)};
            drawText(memoryDc, title, pageTitle, m_titleFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            RECT pageDescription{mainLeft, scale(117), client.right - mainRight, scale(143)};
            drawText(memoryDc, description, pageDescription, m_bodyFont, mutedTextColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            RECT emptyCard{mainLeft, scale(180), mainLeft + contentWidth, scale(326)};
            fillRoundedRectangle(graphics, emptyCard, scale(9), cardColor);
            strokeRoundedRectangle(graphics, emptyCard, scale(9), borderColor);
            RECT emptyTitle{mainLeft + scale(26), scale(208), mainLeft + contentWidth - scale(26), scale(236)};
            const bool isHome = m_activePage == Page::Home;
            drawText(
                memoryDc,
                isHome ? L"\u6b22\u8fce\u4f7f\u7528 PanDaPE Maker" : L"\u529f\u80fd\u5373\u5c06\u63d0\u4f9b",
                emptyTitle,
                m_labelFont,
                textColor,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            RECT emptyDescription{mainLeft + scale(26), scale(244), mainLeft + contentWidth - scale(26), scale(282)};
            drawText(
                memoryDc,
                isHome ? L"\u8bf7\u4ece\u5de6\u4fa7\u5bfc\u822a\u9009\u62e9\u529f\u80fd\uff0c\u5f00\u59cb\u521b\u5efa\u542f\u52a8\u4ecb\u8d28\u3002"
                       : L"\u8bf7\u4f7f\u7528\u5de6\u4fa7\u201cU \u76d8\u5236\u4f5c\u201d\u9875\u5b8c\u6210\u542f\u52a8\u4ecb\u8d28\u7684\u521b\u5efa\u3002",
                emptyDescription,
                m_bodyFont,
                mutedTextColor,
                DT_LEFT | DT_WORDBREAK);
        }
        else
        {
            RECT pageTitle{mainLeft, scale(70), client.right - mainRight, scale(114)};
            drawText(memoryDc, L"U \u76d8\u5236\u4f5c", pageTitle, m_titleFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            const int fieldHeight = scale(34);
            const int labelWidth = scale(90);
            const int rowGap = scale(14);
            const int formTop = scale(154);
            const int firstColumnWidth = (contentWidth - scale(24)) / 2;
            const int secondColumnLeft = mainLeft + firstColumnWidth + scale(24);
            const int toolLabelWidth = scale(76);
            const int volumeCaptionWidth = scale(78);
            const int toolButtonWidth = (contentWidth - toolLabelWidth - volumeCaptionWidth - scale(108) - scale(36)) / 2;
            const int volumeLabelLeft = mainLeft + toolLabelWidth + toolButtonWidth * 2 + scale(28);
            const int actionTop = formTop + (fieldHeight + rowGap) * 4 + scale(4);
            const int statusTop = actionTop + scale(66);

            const auto drawFormLabel = [&](const wchar_t* label, int left, int top, int right)
            {
                drawText(
                    memoryDc,
                    label,
                    RECT{left, top, right, top + fieldHeight},
                    m_bodyFont,
                    textColor,
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            };
            drawFormLabel(L"\u9009\u62e9\u78c1\u76d8\uff1a", mainLeft, formTop, mainLeft + labelWidth);
            drawFormLabel(L"\u5206\u533a\u683c\u5f0f\uff1a", mainLeft, formTop + fieldHeight + rowGap, mainLeft + labelWidth);
            drawFormLabel(L"\u5206\u533a\u65b9\u6848\uff1a", secondColumnLeft, formTop + fieldHeight + rowGap, secondColumnLeft + labelWidth);
            drawFormLabel(L"\u5236\u4f5c\u6a21\u5f0f\uff1a", mainLeft, formTop + (fieldHeight + rowGap) * 2, mainLeft + labelWidth);
            drawFormLabel(L"EFI \u7b7e\u540d\uff1a", secondColumnLeft, formTop + (fieldHeight + rowGap) * 2, secondColumnLeft + labelWidth);
            drawFormLabel(L"\u5916\u7f6e\u5de5\u5177\uff1a", mainLeft, formTop + (fieldHeight + rowGap) * 3, mainLeft + toolLabelWidth);
            drawFormLabel(L"U\u76d8\u5377\u6807\uff1a", volumeLabelLeft, formTop + (fieldHeight + rowGap) * 3, volumeLabelLeft + volumeCaptionWidth);
            drawLine(memoryDc, mainLeft, formTop - scale(14), mainLeft + contentWidth, formTop - scale(14), borderColor);

            Gdiplus::SolidBrush statusBrush{Gdiplus::Color{255, GetRValue(m_statusAccent), GetGValue(m_statusAccent), GetBValue(m_statusAccent)}};
            graphics.FillRectangle(&statusBrush, mainLeft, statusTop, scale(4), scale(30));
            RECT statusTitle{mainLeft + scale(18), statusTop, mainLeft + scale(165), statusTop + scale(30)};
            drawText(memoryDc, m_statusTitle.c_str(), statusTitle, m_smallFont, textColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
            RECT statusMessage{mainLeft + scale(168), statusTop, mainLeft + contentWidth - scale(18), statusTop + scale(30)};
            drawText(memoryDc, m_statusMessage.c_str(), statusMessage, m_smallFont, mutedTextColor, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
        }

        ::BitBlt(windowDc, 0, 0, client.right, client.bottom, memoryDc, 0, 0, SRCCOPY);
        ::SelectObject(memoryDc, oldBitmap);
        ::DeleteObject(bitmap);
        ::DeleteDC(memoryDc);
        ::EndPaint(m_window, &paint);
    }

    void FluentWindow::drawOwnerItem(const DRAWITEMSTRUCT& item) const
    {
        if (item.CtlType != ODT_BUTTON)
        {
            return;
        }

        const bool primary = item.CtlID == startButtonId ||
            item.CtlID == openToolsButtonId || item.CtlID == externalSettingsButtonId ||
            item.CtlID == moduleStartButtonId || item.CtlID == restoreButtonId ||
            item.CtlID == upgradeButtonId;
        const bool disabled = (item.itemState & ODS_DISABLED) != 0;
        const bool pressed = (item.itemState & ODS_SELECTED) != 0;
        COLORREF fill = primary ? accentColor : cardColor;
        COLORREF foreground = primary ? RGB(255, 255, 255) : textColor;

        if (disabled)
        {
            const bool dark = GetRValue(backgroundColor) < 100;
            fill = dark ? RGB(73, 73, 73) : RGB(226, 230, 235);
            foreground = dark ? RGB(154, 154, 154) : RGB(143, 151, 161);
        }
        else if (pressed)
        {
            fill = primary ? RGB(38, 101, 219) : (GetRValue(backgroundColor) < 100 ? RGB(62, 62, 62) : RGB(242, 245, 249));
        }

        Gdiplus::Graphics graphics{item.hDC};
        graphics.SetSmoothingMode(Gdiplus::SmoothingModeAntiAlias);
        fillRoundedRectangle(graphics, item.rcItem, scale(primary ? 8 : 6), fill);
        if (!primary)
        {
            strokeRoundedRectangle(graphics, item.rcItem, scale(6), borderColor);
        }

        wchar_t caption[96]{};
        ::GetWindowTextW(item.hwndItem, caption, static_cast<int>(std::size(caption)));
        drawText(item.hDC, caption, item.rcItem, primary ? m_labelFont : m_bodyFont, foreground, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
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
                ::SendMessageW(m_driveSelector, CB_ADDSTRING, 0, reinterpret_cast<LPARAM>(L"\u6ca1\u6709\u53d1\u73b0\u78c1\u76d8"));
                ::SendMessageW(m_driveSelector, CB_SETCURSEL, 0, 0);
                showStatus(
                    L"\u672a\u68c0\u6d4b\u5230 U \u76d8",
                    L"\u8bf7\u63d2\u5165\u53ef\u79fb\u52a8\u8bbe\u5907\u540e\u70b9\u51fb\u201c\u5237\u65b0\u201d\u3002",
                    RGB(158, 111, 0));
            }
            else
            {
                ::SendMessageW(m_driveSelector, CB_SETCURSEL, 0, 0);
                showStatus(
                    L"\u8bbe\u5907\u5217\u8868\u5df2\u66f4\u65b0",
                    std::wstring{L"\u5df2\u68c0\u6d4b\u5230 "} + std::to_wstring(m_drives.size()) + L" \u4e2a\u53ef\u79fb\u52a8\u8bbe\u5907\u3002",
                    RGB(25, 135, 84));
            }
        }
        catch (const std::exception& error)
        {
            showStatus(L"\u8bbe\u5907\u679a\u4e3e\u5931\u8d25", widenAnsi(error.what()), RGB(201, 61, 49));
        }
        updateStartButton();
    }

    void FluentWindow::chooseImage()
    {
        std::vector<wchar_t> path(32768, L'\0');
        constexpr wchar_t filter[] =
            L"Boot images (*.iso;*.img)\0*.iso;*.img\0"
            L"ISO images (*.iso)\0*.iso\0"
            L"Disk images (*.img)\0*.img\0"
            L"All files (*.*)\0*.*\0\0";

        OPENFILENAMEW dialog{};
        dialog.lStructSize = sizeof(dialog);
        dialog.hwndOwner = m_window;
        dialog.lpstrFilter = filter;
        dialog.lpstrFile = path.data();
        dialog.nMaxFile = static_cast<DWORD>(path.size());
        dialog.lpstrTitle = L"\u9009\u62e9 ISO \u6216 IMG \u955c\u50cf";
        dialog.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY;

        if (::GetOpenFileNameW(&dialog))
        {
            ::SetWindowTextW(m_imagePath, path.data());
            showStatus(L"\u5df2\u9009\u62e9 ISO \u6587\u4ef6", path.data(), accentColor);
            updateStartButton();
        }
    }

    void FluentWindow::restorePreferences()
    {
        const pandape::app::UserPreferences& preferences = m_viewModel.preferences();
        const int themeMode = std::clamp(preferences.themeMode, 0, 2);
        m_theme = static_cast<Theme>(themeMode);
        ::SendMessageW(m_partitionSelector, CB_SETCURSEL, std::clamp(preferences.partitionMode, 0, 2), 0);
        ::SendMessageW(m_bootModeSelector, CB_SETCURSEL, std::clamp(preferences.bootMode, 0, 1), 0);
        ::SendMessageW(m_efiSignatureSelector, CB_SETCURSEL, preferences.enableDualCert ? 0 : 1, 0);
        ::SendMessageW(m_certificateSupport, BM_SETCHECK, preferences.enableDualCert ? BST_CHECKED : BST_UNCHECKED, 0);
        ::SetWindowTextW(m_volumeLabel, preferences.volumeLabel.c_str());
        applyTheme();
    }

    void FluentWindow::savePreferences()
    {
        if (m_window == nullptr)
        {
            return;
        }

        try
        {
            pandape::app::UserPreferences preferences{};
            preferences.themeMode = static_cast<int>(m_theme);
            preferences.partitionMode = static_cast<int>(::SendMessageW(m_partitionSelector, CB_GETCURSEL, 0, 0));
            preferences.bootMode = static_cast<int>(::SendMessageW(m_bootModeSelector, CB_GETCURSEL, 0, 0));
            preferences.enableDualCert = ::SendMessageW(m_efiSignatureSelector, CB_GETCURSEL, 0, 0) == 0;
            preferences.volumeLabel = getWindowText(m_volumeLabel);
            m_viewModel.savePreferences(preferences);
        }
        catch (const std::exception& error)
        {
            ::OutputDebugStringW((L"PanDaPE Maker: " + widenAnsi(error.what()) + L"\n").c_str());
        }
    }

    void FluentWindow::startPartitionCreation()
    {
        if (m_partitionOperationActive)
        {
            return;
        }

        const LRESULT selectedDrive = ::SendMessageW(m_driveSelector, CB_GETCURSEL, 0, 0);
        if (selectedDrive == CB_ERR || selectedDrive < 0 || static_cast<std::size_t>(selectedDrive) >= m_drives.size())
        {
            showStatus(L"\u672a\u9009\u62e9 U \u76d8", L"\u8bf7\u5148\u9009\u62e9\u8981\u5236\u4f5c\u7684\u53ef\u79fb\u52a8\u78c1\u76d8\u3002", RGB(201, 61, 49));
            return;
        }
        const int diskIndex = m_drives[static_cast<std::size_t>(selectedDrive)].physicalDiskIndex;
        if (diskIndex < 0)
        {
            showStatus(L"\u65e0\u6cd5\u6620\u5c04\u78c1\u76d8", L"\u65e0\u6cd5\u786e\u5b9a\u9009\u4e2d U \u76d8\u7684\u7269\u7406\u78c1\u76d8\u7f16\u53f7\u3002", RGB(201, 61, 49));
            return;
        }
        const int partitionMode = static_cast<int>(::SendMessageW(m_partitionSelector, CB_GETCURSEL, 0, 0));
        const pandape::core::PartitionEngine partitionEngine = m_viewModel.partitionEngine();
        if (!m_viewModel.hasPartitionTools(partitionEngine, partitionMode))
        {
            showStatus(
                L"\u7f3a\u5c11\u5916\u90e8\u5de5\u5177",
                m_viewModel.partitionToolsError() + L" \u5f53\u524d Bin \u76ee\u5f55\uff1a" + m_viewModel.binDirectory(),
                RGB(201, 61, 49));
            return;
        }
        if (::MessageBoxW(
                m_window,
                L"\u5373\u5c06\u6e05\u7a7a\u6240\u9009 U \u76d8\u4e0a\u7684\u5168\u90e8\u6570\u636e\u3002\n\n\u662f\u5426\u7ee7\u7eed\uff1f",
                L"\u786e\u8ba4\u5236\u4f5c U \u76d8",
                MB_ICONWARNING | MB_YESNO | MB_DEFBUTTON2) != IDYES)
        {
            return;
        }

        savePreferences();
        pandape::core::PartitionSettings settings{};
        settings.engine = partitionEngine;
        settings.enableDualCert = ::SendMessageW(m_efiSignatureSelector, CB_GETCURSEL, 0, 0) == 0;
        settings.dataVolumeLabel = getWindowText(m_volumeLabel);
        const pandape::core::PartitionToolPaths tools = m_viewModel.partitionTools();

        m_partitionOperationActive = true;
        ::SendMessageW(m_progress, PBM_SETPOS, 15, 0);
        showStatus(L"\u6b63\u5728\u5236\u4f5c U \u76d8", L"\u6b63\u5728\u540e\u53f0\u6267\u884c\u5206\u533a\u548c\u5f15\u5bfc\u4fee\u590d\u3002", accentColor);
        updateStartButton();

        const HWND targetWindow = m_window;
        std::thread([targetWindow, diskIndex, partitionMode, tools, settings]()
        {
            auto result = std::make_unique<PartitionTaskResult>();
            try
            {
                pandape::core::CliToolRunner runner;
                std::unique_ptr<pandape::core::IPartitionStrategy> strategy;
                switch (partitionMode)
                {
                case 0:
                    strategy = std::make_unique<pandape::core::SinglePartitionStrategy>(runner, tools, settings);
                    break;
                case 2:
                    strategy = std::make_unique<pandape::core::TriplePartitionStrategy>(runner, tools, settings);
                    break;
                default:
                    strategy = std::make_unique<pandape::core::DoublePartitionStrategy>(runner, tools, settings);
                    break;
                }
                strategy->Execute(diskIndex);
                result->succeeded = true;
                result->message = L"\u5df2\u5b8c\u6210\u7269\u7406\u78c1\u76d8 " + std::to_wstring(diskIndex) + L" \u7684\u5236\u4f5c\u3002";
            }
            catch (const std::exception& error)
            {
                result->message = widenAnsi(error.what());
            }

            if (!::PostMessageW(targetWindow, partitionTaskCompletedMessage, 0, reinterpret_cast<LPARAM>(result.get())))
            {
                return;
            }
            (void)result.release();
        }).detach();
    }

    void FluentWindow::updateStartButton()
    {
        const LRESULT selectedDrive = ::SendMessageW(m_driveSelector, CB_GETCURSEL, 0, 0);
        const bool hasDrive = selectedDrive != CB_ERR && selectedDrive >= 0 &&
            static_cast<std::size_t>(selectedDrive) < m_drives.size() &&
            m_drives[static_cast<std::size_t>(selectedDrive)].physicalDiskIndex >= 0;
        ::EnableWindow(m_startButton, m_activePage == Page::UsbMaker && hasDrive && !m_partitionOperationActive);
        ::InvalidateRect(m_startButton, nullptr, TRUE);
    }

    void FluentWindow::setActivePage(Page page)
    {
        if (m_activePage == page)
        {
            return;
        }
        m_activePage = page;
        updatePageVisibility();
        layoutControls();
        updateStartButton();
        ::InvalidateRect(m_window, nullptr, TRUE);
    }

    void FluentWindow::updatePageVisibility() const
    {
        const int command = m_activePage == Page::UsbMaker ? SW_SHOW : SW_HIDE;
        const std::array<HWND, 16> controls{
            m_driveSelector, m_refreshButton, m_partitionSelector, m_fileSystemSelector,
            m_bootModeSelector, m_efiSignatureSelector, m_volumeLabel, m_openToolsButton,
            m_externalSettingsButton, m_moduleStartButton, m_restoreButton, m_upgradeButton,
            m_confirmation, m_certificateSupport, m_progress, m_startButton};
        for (HWND control : controls)
        {
            if (control != nullptr)
            {
                ::ShowWindow(control, command);
            }
        }
        ::ShowWindow(m_imagePath, SW_HIDE);
        ::ShowWindow(m_browseButton, SW_HIDE);
        ::ShowWindow(m_confirmation, SW_HIDE);
        ::ShowWindow(m_certificateSupport, SW_HIDE);
    }

    void FluentWindow::showStatus(std::wstring title, std::wstring message, COLORREF accent)
    {
        m_statusTitle = std::move(title);
        m_statusMessage = std::move(message);
        m_statusAccent = accent;
        ::InvalidateRect(m_window, nullptr, FALSE);
    }

    void FluentWindow::applyTheme()
    {
        const bool dark = m_theme == Theme::Dark ||
            (m_theme == Theme::System && systemPrefersDarkMode());
        setColors(dark);

        ::DeleteObject(m_backgroundBrush);
        ::DeleteObject(m_cardBrush);
        m_backgroundBrush = ::CreateSolidBrush(backgroundColor);
        m_cardBrush = ::CreateSolidBrush(cardColor);

        m_hasModernBackdrop = enableModernBackdrop(m_window, scale(36), scale(240), dark);
        for (HWND control : {m_imagePath, m_browseButton, m_driveSelector, m_refreshButton,
                             m_partitionSelector, m_fileSystemSelector, m_bootModeSelector,
                             m_efiSignatureSelector, m_volumeLabel, m_openToolsButton,
                             m_externalSettingsButton, m_moduleStartButton, m_restoreButton,
                             m_upgradeButton, m_confirmation, m_certificateSupport,
                             m_progress, m_startButton})
        {
            if (control != nullptr)
            {
                ::InvalidateRect(control, nullptr, TRUE);
            }
        }
        ::InvalidateRect(m_window, nullptr, TRUE);
    }

    RECT FluentWindow::captionButtonBounds(CaptionButton button) const
    {
        if (m_window == nullptr)
        {
            return {};
        }

        RECT client{};
        ::GetClientRect(m_window, &client);
        const int margin = scale(6);
        const int width = scale(26);
        const int gap = scale(10);
        const int top = scale(5);
        const int bottom = scale(31);
        const int closeLeft = client.right - margin - width;
        if (button == CaptionButton::Back)
        {
            return RECT{scale(6), scale(3), scale(34), scale(33)};
        }
        if (button == CaptionButton::Close)
        {
            return RECT{closeLeft, top, closeLeft + width, bottom};
        }
        if (button == CaptionButton::Minimize)
        {
            const int minimizeLeft = closeLeft - gap - width;
            return RECT{minimizeLeft, top, minimizeLeft + width, bottom};
        }
        return {};
    }

    FluentWindow::CaptionButton FluentWindow::hitCaptionButton(int x, int y) const
    {
        if (y < 0 || y >= scale(36))
        {
            return CaptionButton::None;
        }

        const POINT point{x, y};
        if (m_activePage != Page::Home)
        {
            const RECT back = captionButtonBounds(CaptionButton::Back);
            if (::PtInRect(&back, point) != FALSE)
            {
                return CaptionButton::Back;
            }
        }

        const RECT close = captionButtonBounds(CaptionButton::Close);
        if (::PtInRect(&close, point) != FALSE)
        {
            return CaptionButton::Close;
        }
        const RECT minimize = captionButtonBounds(CaptionButton::Minimize);
        if (::PtInRect(&minimize, point) != FALSE)
        {
            return CaptionButton::Minimize;
        }
        return CaptionButton::None;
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
