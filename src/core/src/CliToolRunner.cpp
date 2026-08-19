#include "pandape/core/CliToolRunner.hpp"

#include <Windows.h>

#include <array>
#include <string>
#include <vector>

namespace
{
    [[nodiscard]] std::wstring quoteWindowsArgument(const std::wstring& value)
    {
        std::wstring quoted{L"\""};
        std::size_t slashCount = 0;
        for (const wchar_t character : value)
        {
            if (character == L'\\')
            {
                ++slashCount;
                continue;
            }

            if (character == L'\"')
            {
                quoted.append(slashCount * 2U + 1U, L'\\');
                quoted.push_back(character);
                slashCount = 0;
                continue;
            }

            quoted.append(slashCount, L'\\');
            slashCount = 0;
            quoted.push_back(character);
        }
        quoted.append(slashCount * 2U, L'\\');
        quoted.push_back(L'\"');
        return quoted;
    }

    [[nodiscard]] std::wstring makeCommandLine(
        const std::wstring& executable,
        const std::vector<std::wstring>& arguments)
    {
        std::wstring commandLine = quoteWindowsArgument(executable);
        for (const std::wstring& argument : arguments)
        {
            commandLine.push_back(L' ');
            commandLine += quoteWindowsArgument(argument);
        }
        return commandLine;
    }

    [[nodiscard]] std::wstring executableDirectory(const std::wstring& executable)
    {
        const std::size_t separator = executable.find_last_of(L"\\/");
        return separator == std::wstring::npos ? std::wstring{} : executable.substr(0, separator);
    }

    void appendOutput(std::wstring& output, const char* bytes, DWORD byteCount)
    {
        if (byteCount == 0)
        {
            return;
        }

        const int required = ::MultiByteToWideChar(CP_OEMCP, 0, bytes, static_cast<int>(byteCount), nullptr, 0);
        if (required <= 0)
        {
            return;
        }

        const std::size_t previousSize = output.size();
        output.resize(previousSize + static_cast<std::size_t>(required));
        ::MultiByteToWideChar(
            CP_OEMCP,
            0,
            bytes,
            static_cast<int>(byteCount),
            output.data() + previousSize,
            required);
    }
}

namespace pandape::core
{
    CliToolResult CliToolRunner::run(
        const std::wstring& executable,
        const std::vector<std::wstring>& arguments,
        std::wstring_view standardInput) const
    {
        CliToolResult result{};
        SECURITY_ATTRIBUTES security{sizeof(security), nullptr, TRUE};
        HANDLE outputRead{};
        HANDLE outputWrite{};
        HANDLE inputRead{};
        HANDLE inputWrite{};
        if (!::CreatePipe(&outputRead, &outputWrite, &security, 0) ||
            !::SetHandleInformation(outputRead, HANDLE_FLAG_INHERIT, 0) ||
            !::CreatePipe(&inputRead, &inputWrite, &security, 0) ||
            !::SetHandleInformation(inputWrite, HANDLE_FLAG_INHERIT, 0))
        {
            result.win32Error = ::GetLastError();
            if (outputRead != nullptr) ::CloseHandle(outputRead);
            if (outputWrite != nullptr) ::CloseHandle(outputWrite);
            if (inputRead != nullptr) ::CloseHandle(inputRead);
            if (inputWrite != nullptr) ::CloseHandle(inputWrite);
            return result;
        }

        STARTUPINFOW startup{};
        startup.cb = sizeof(startup);
        startup.dwFlags = STARTF_USESTDHANDLES | STARTF_USESHOWWINDOW;
        startup.wShowWindow = SW_HIDE;
        startup.hStdInput = inputRead;
        startup.hStdOutput = outputWrite;
        startup.hStdError = outputWrite;

        PROCESS_INFORMATION process{};
        std::wstring commandLine = makeCommandLine(executable, arguments);
        const std::wstring workingDirectory = executableDirectory(executable);
        const wchar_t* applicationName = workingDirectory.empty() ? nullptr : executable.c_str();
        const wchar_t* workingDirectoryName = workingDirectory.empty() ? nullptr : workingDirectory.c_str();
        const BOOL created = ::CreateProcessW(
            applicationName,
            commandLine.data(),
            nullptr,
            nullptr,
            TRUE,
            CREATE_NO_WINDOW,
            nullptr,
            workingDirectoryName,
            &startup,
            &process);

        ::CloseHandle(outputWrite);
        ::CloseHandle(inputRead);
        if (!created)
        {
            result.win32Error = ::GetLastError();
            ::CloseHandle(outputRead);
            ::CloseHandle(inputWrite);
            return result;
        }

        result.started = true;
        if (!standardInput.empty())
        {
            const int required = ::WideCharToMultiByte(
                CP_OEMCP,
                0,
                standardInput.data(),
                static_cast<int>(standardInput.size()),
                nullptr,
                0,
                nullptr,
                nullptr);
            std::vector<char> encodedInput(static_cast<std::size_t>(required));
            if (required > 0)
            {
                ::WideCharToMultiByte(
                    CP_OEMCP,
                    0,
                    standardInput.data(),
                    static_cast<int>(standardInput.size()),
                    encodedInput.data(),
                    required,
                    nullptr,
                    nullptr);
            }
            const char* inputBytes = encodedInput.data();
            DWORD remaining = static_cast<DWORD>(encodedInput.size());
            while (remaining > 0)
            {
                DWORD written{};
                if (!::WriteFile(inputWrite, inputBytes, remaining, &written, nullptr) || written == 0)
                {
                    break;
                }
                inputBytes += written;
                remaining -= written;
            }
        }
        ::CloseHandle(inputWrite);

        std::array<char, 4096> buffer{};
        for (;;)
        {
            DWORD read{};
            if (!::ReadFile(outputRead, buffer.data(), static_cast<DWORD>(buffer.size()), &read, nullptr))
            {
                if (::GetLastError() == ERROR_BROKEN_PIPE)
                {
                    break;
                }
                result.win32Error = ::GetLastError();
                break;
            }
            appendOutput(result.output, buffer.data(), read);
        }
        ::CloseHandle(outputRead);

        ::WaitForSingleObject(process.hProcess, INFINITE);
        DWORD exitCode{};
        if (::GetExitCodeProcess(process.hProcess, &exitCode))
        {
            result.exitCode = exitCode;
        }
        else
        {
            result.win32Error = ::GetLastError();
        }
        ::CloseHandle(process.hThread);
        ::CloseHandle(process.hProcess);
        return result;
    }
}
