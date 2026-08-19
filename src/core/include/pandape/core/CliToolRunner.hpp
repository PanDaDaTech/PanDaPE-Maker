#pragma once

#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

namespace pandape::core
{
    struct CliToolResult
    {
        bool started{false};
        std::uint32_t exitCode{};
        std::uint32_t win32Error{};
        std::wstring output;

        [[nodiscard]] bool succeeded() const noexcept
        {
            return started && exitCode == 0 && win32Error == 0;
        }
    };

    // Starts a process without a console window and merges stdout/stderr into
    // CliToolResult::output. Arguments are passed without cmd.exe so labels and
    // paths cannot accidentally be interpreted as shell syntax.
    class CliToolRunner final
    {
    public:
        [[nodiscard]] CliToolResult run(
            const std::wstring& executable,
            const std::vector<std::wstring>& arguments,
            std::wstring_view standardInput = {}) const;
    };
}
