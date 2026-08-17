#include "pandape/core/UsbDriveService.hpp"

#include <Windows.h>
#include <microsoft.ui.xaml.window.h>
#include <shobjidl.h>

#include <winrt/Microsoft.UI.Xaml.Controls.h>
#include <winrt/Microsoft.UI.Xaml.Media.h>
#include <winrt/Microsoft.UI.Xaml.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.UI.Text.h>
#include <winrt/base.h>

#include <exception>
#include <iterator>
#include <string>
#include <utility>
#include <vector>

namespace xaml = winrt::Microsoft::UI::Xaml;
namespace controls = winrt::Microsoft::UI::Xaml::Controls;
namespace media = winrt::Microsoft::UI::Xaml::Media;

namespace
{
    HWND getWindowHandle(xaml::Window const& window)
    {
        const auto windowNative = window.as<::IWindowNative>();
        HWND handle{};
        winrt::check_hresult(windowNative->get_WindowHandle(&handle));
        return handle;
    }

    std::wstring chooseImageFile(HWND owner)
    {
        winrt::com_ptr<IFileOpenDialog> dialog;
        winrt::check_hresult(::CoCreateInstance(
            CLSID_FileOpenDialog,
            nullptr,
            CLSCTX_INPROC_SERVER,
            IID_PPV_ARGS(dialog.put())));

        constexpr COMDLG_FILTERSPEC filters[] = {
            {L"启动镜像 (*.iso;*.img)", L"*.iso;*.img"},
            {L"ISO 镜像 (*.iso)", L"*.iso"},
            {L"磁盘镜像 (*.img)", L"*.img"},
            {L"所有文件 (*.*)", L"*.*"},
        };
        winrt::check_hresult(dialog->SetFileTypes(static_cast<UINT>(std::size(filters)), filters));
        winrt::check_hresult(dialog->SetTitle(L"选择启动镜像"));

        const HRESULT showResult = dialog->Show(owner);
        if (showResult == HRESULT_FROM_WIN32(ERROR_CANCELLED))
        {
            return {};
        }
        winrt::check_hresult(showResult);

        winrt::com_ptr<IShellItem> item;
        winrt::check_hresult(dialog->GetResult(item.put()));

        PWSTR rawPath{};
        winrt::check_hresult(item->GetDisplayName(SIGDN_FILESYSPATH, &rawPath));
        std::wstring path{rawPath};
        ::CoTaskMemFree(rawPath);
        return path;
    }
}

struct PanDaPEApplication final : xaml::ApplicationT<PanDaPEApplication>
{
    void OnLaunched(xaml::LaunchActivatedEventArgs const&)
    {
        m_window = xaml::Window{};
        m_window.Title(L"PanDaPE Maker");

        // MicaBackdrop automatically falls back on systems where Mica is not
        // available, while keeping the standard Fluent window composition.
        try
        {
            m_window.SystemBackdrop(media::MicaBackdrop{});
        }
        catch (winrt::hresult_error const&)
        {
            // The default themed background remains usable as a safe fallback.
        }

        m_window.Content(buildContent());
        m_window.Activate();
        refreshDrives();
    }

private:
    xaml::UIElement buildContent()
    {
        controls::ScrollViewer scrollViewer;
        scrollViewer.HorizontalScrollMode(controls::ScrollMode::Disabled);

        controls::StackPanel page;
        page.Spacing(18.0);
        page.Padding(xaml::Thickness{36.0, 28.0, 36.0, 36.0});
        page.MaxWidth(920.0);
        page.HorizontalAlignment(xaml::HorizontalAlignment::Stretch);

        controls::TextBlock title;
        title.Text(L"制作启动 U 盘");
        title.Style(xaml::Application::Current().Resources()
                        .Lookup(winrt::box_value(L"TitleTextBlockStyle"))
                        .as<xaml::Style>());
        page.Children().Append(title);

        controls::TextBlock subtitle;
        subtitle.Text(L"选择镜像和目标设备。写入前会再次要求确认，避免误清除磁盘。");
        subtitle.TextWrapping(xaml::TextWrapping::Wrap);
        subtitle.Opacity(0.72);
        page.Children().Append(subtitle);

        controls::InfoBar compatibility;
        compatibility.IsOpen(true);
        compatibility.IsClosable(false);
        compatibility.Severity(controls::InfoBarSeverity::Informational);
        compatibility.Title(L"系统要求");
        compatibility.Message(L"WinUI 3 界面需要 Windows 10 1809 或更高版本；核心磁盘层仍避免使用 Windows 7 之后才新增的 API。");
        page.Children().Append(compatibility);

        controls::TextBlock imageLabel;
        imageLabel.Text(L"启动镜像");
        imageLabel.FontWeight(winrt::Windows::UI::Text::FontWeights::SemiBold());
        page.Children().Append(imageLabel);

        controls::Grid imageRow;
        imageRow.ColumnSpacing(12.0);
        xaml::ColumnDefinition imagePathColumn;
        imagePathColumn.Width(xaml::GridLength{1.0, xaml::GridUnitType::Star});
        xaml::ColumnDefinition imageButtonColumn;
        imageButtonColumn.Width(xaml::GridLength{0.0, xaml::GridUnitType::Auto});
        imageRow.ColumnDefinitions().Append(imagePathColumn);
        imageRow.ColumnDefinitions().Append(imageButtonColumn);

        m_imagePath = controls::TextBox{};
        m_imagePath.PlaceholderText(L"选择 .iso 或 .img 文件");
        m_imagePath.IsReadOnly(true);
        imageRow.Children().Append(m_imagePath);

        controls::Button browseButton;
        browseButton.Content(winrt::box_value(L"浏览…"));
        browseButton.Click([this](winrt::Windows::Foundation::IInspectable const&, xaml::RoutedEventArgs const&) {
            try
            {
                const auto selectedPath = chooseImageFile(getWindowHandle(m_window));
                if (!selectedPath.empty())
                {
                    m_imagePath.Text(selectedPath);
                    updatePrimaryButtonState();
                }
            }
            catch (winrt::hresult_error const& error)
            {
                showStatus(controls::InfoBarSeverity::Error, L"无法选择镜像", error.message());
            }
        });
        controls::Grid::SetColumn(browseButton, 1);
        imageRow.Children().Append(browseButton);
        page.Children().Append(imageRow);

        controls::TextBlock driveLabel;
        driveLabel.Text(L"目标 U 盘");
        driveLabel.FontWeight(winrt::Windows::UI::Text::FontWeights::SemiBold());
        page.Children().Append(driveLabel);

        controls::Grid driveRow;
        driveRow.ColumnSpacing(12.0);
        xaml::ColumnDefinition driveListColumn;
        driveListColumn.Width(xaml::GridLength{1.0, xaml::GridUnitType::Star});
        xaml::ColumnDefinition refreshButtonColumn;
        refreshButtonColumn.Width(xaml::GridLength{0.0, xaml::GridUnitType::Auto});
        driveRow.ColumnDefinitions().Append(driveListColumn);
        driveRow.ColumnDefinitions().Append(refreshButtonColumn);

        m_driveSelector = controls::ComboBox{};
        m_driveSelector.PlaceholderText(L"未检测到可移动设备");
        m_driveSelector.HorizontalAlignment(xaml::HorizontalAlignment::Stretch);
        m_driveSelector.SelectionChanged(
            [this](winrt::Windows::Foundation::IInspectable const&, controls::SelectionChangedEventArgs const&) {
                updatePrimaryButtonState();
            });
        driveRow.Children().Append(m_driveSelector);

        controls::Button refreshButton;
        refreshButton.Content(winrt::box_value(L"刷新"));
        refreshButton.Click([this](winrt::Windows::Foundation::IInspectable const&, xaml::RoutedEventArgs const&) {
            refreshDrives();
        });
        controls::Grid::SetColumn(refreshButton, 1);
        driveRow.Children().Append(refreshButton);
        page.Children().Append(driveRow);

        controls::CheckBox confirmation;
        confirmation.Content(winrt::box_value(L"我了解目标 U 盘上的全部数据将被清除"));
        confirmation.Checked([this](winrt::Windows::Foundation::IInspectable const&, xaml::RoutedEventArgs const&) {
            m_hasConfirmed = true;
            updatePrimaryButtonState();
        });
        confirmation.Unchecked([this](winrt::Windows::Foundation::IInspectable const&, xaml::RoutedEventArgs const&) {
            m_hasConfirmed = false;
            updatePrimaryButtonState();
        });
        page.Children().Append(confirmation);

        m_progress = controls::ProgressBar{};
        m_progress.Minimum(0.0);
        m_progress.Maximum(100.0);
        m_progress.Value(0.0);
        m_progress.Visibility(xaml::Visibility::Collapsed);
        page.Children().Append(m_progress);

        m_status = controls::InfoBar{};
        m_status.IsOpen(false);
        page.Children().Append(m_status);

        m_startButton = controls::Button{};
        m_startButton.Content(winrt::box_value(L"开始制作"));
        m_startButton.IsEnabled(false);
        m_startButton.HorizontalAlignment(xaml::HorizontalAlignment::Right);
        m_startButton.Padding(xaml::Thickness{24.0, 8.0, 24.0, 8.0});
        m_startButton.Click([this](winrt::Windows::Foundation::IInspectable const&, xaml::RoutedEventArgs const&) {
            showStatus(
                controls::InfoBarSeverity::Warning,
                L"写盘引擎尚未启用",
                L"当前版本已完成安全的设备发现、镜像选择和权限骨架；原始磁盘写入将在实现分区与校验流程后启用。");
        });
        page.Children().Append(m_startButton);

        controls::TextBlock footer;
        footer.Text(winrt::hstring{std::wstring{L"PanDaPE Maker "} + PANDAPE_VERSION + L" · C++20 · WinUI 3"});
        footer.Opacity(0.55);
        footer.FontSize(12.0);
        footer.Margin(xaml::Thickness{0.0, 12.0, 0.0, 0.0});
        page.Children().Append(footer);

        scrollViewer.Content(page);
        return scrollViewer;
    }

    void refreshDrives()
    {
        try
        {
            m_drives = m_driveService.enumerateRemovableDrives();
            m_driveSelector.Items().Clear();
            for (const auto& drive : m_drives)
            {
                m_driveSelector.Items().Append(winrt::box_value(winrt::hstring{drive.displayName()}));
            }

            if (!m_drives.empty())
            {
                m_driveSelector.SelectedIndex(0);
                m_driveSelector.PlaceholderText(L"请选择目标设备");
                showStatus(
                    controls::InfoBarSeverity::Success,
                    L"设备列表已更新",
                    winrt::hstring{L"检测到 " + std::to_wstring(m_drives.size()) + L" 个可移动设备。"});
            }
            else
            {
                m_driveSelector.PlaceholderText(L"未检测到可移动设备");
                showStatus(
                    controls::InfoBarSeverity::Informational,
                    L"没有找到 U 盘",
                    L"请插入设备后点击“刷新”。某些 USB 移动硬盘会被系统标记为固定磁盘，当前安全策略不会列出它们。");
            }
        }
        catch (std::exception const& error)
        {
            showStatus(
                controls::InfoBarSeverity::Error,
                L"设备枚举失败",
                winrt::to_hstring(error.what()));
        }
        updatePrimaryButtonState();
    }

    void updatePrimaryButtonState()
    {
        const bool hasImage = m_imagePath && !m_imagePath.Text().empty();
        const bool hasDrive = m_driveSelector && m_driveSelector.SelectedIndex() >= 0;
        if (m_startButton)
        {
            m_startButton.IsEnabled(hasImage && hasDrive && m_hasConfirmed);
        }
    }

    void showStatus(
        controls::InfoBarSeverity severity,
        winrt::hstring const& title,
        winrt::hstring const& message)
    {
        m_status.Severity(severity);
        m_status.Title(title);
        m_status.Message(message);
        m_status.IsOpen(true);
    }

    xaml::Window m_window{nullptr};
    controls::TextBox m_imagePath{nullptr};
    controls::ComboBox m_driveSelector{nullptr};
    controls::ProgressBar m_progress{nullptr};
    controls::InfoBar m_status{nullptr};
    controls::Button m_startButton{nullptr};
    pandape::core::UsbDriveService m_driveService;
    std::vector<pandape::core::DriveInfo> m_drives;
    bool m_hasConfirmed{false};
};

int WINAPI wWinMain(HINSTANCE, HINSTANCE, PWSTR, int)
{
    winrt::init_apartment(winrt::apartment_type::single_threaded);
    xaml::Application::Start([](auto&&) {
        winrt::make<PanDaPEApplication>();
    });
    return 0;
}
