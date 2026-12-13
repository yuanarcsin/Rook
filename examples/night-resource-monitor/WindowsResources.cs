using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Principal;
using System.Text;

namespace Rook.NightMonitor
{
    public sealed class ResourceSnapshot
    {
        public long TimestampMs;
        public long AwakeTimestampMs;
        public long CpuIdle;
        public long CpuTotal;
        public ulong TotalMemory;
        public int MemoryPercent = -1;
        public readonly Dictionary<int, ProcessSample> Processes = new Dictionary<int, ProcessSample>();

        public bool IsContinuousFrom(ResourceSnapshot previous, long maximumIntervalMs)
        {
            long interval = TimestampMs - previous.TimestampMs;
            long awakeInterval = AwakeTimestampMs - previous.AwakeTimestampMs;
            // The difference between elapsed time and awake time reveals sleep even within one sample period.
            return interval > 0 && interval <= maximumIntervalMs && previous.AwakeTimestampMs >= 0 &&
                AwakeTimestampMs >= 0 && awakeInterval > 0 && Math.Abs(interval - awakeInterval) < 250;
        }
    }

    public sealed class ProcessSample
    {
        public int Id;
        public long Created;
        public string Name;
        public string ClosePath;
        public long CpuTime;
        public long WorkingSet;
    }

    public static class WindowsResources
    {
        private const uint QueryLimited = 0x1000;
        private const uint TokenQuery = 0x0008;
        private const int TokenElevation = 20;
        private const uint SystemCommand = 0x0112;
        private const int SystemClose = 0xF060;
        private const uint MenuUnavailable = 0x0003;
        private static readonly string WindowsDirectory =
            Environment.GetFolderPath(Environment.SpecialFolder.Windows).TrimEnd('\\') + "\\";

        private static readonly HashSet<string> ProtectedNames = new HashSet<string>(StringComparer.OrdinalIgnoreCase)
        {
            "Idle", "System", "Registry", "Memory Compression", "Secure System",
            "smss", "csrss", "wininit", "winlogon", "services", "lsass", "lsm", "svchost",
            "dwm", "explorer", "sihost", "taskhostw", "ctfmon", "conhost", "OpenConsole",
            "RuntimeBroker", "ApplicationFrameHost", "StartMenuExperienceHost", "ShellExperienceHost",
            "SearchHost", "TextInputHost", "LogonUI", "fontdrvhost", "audiodg", "dasHost",
            "SecurityHealthService", "SecurityHealthSystray", "SecurityHealthHost", "MsMpEng", "MsSense", "NisSrv",
            "TrustedInstaller", "TiWorker", "WerFault", "WmiPrvSE", "dllhost", "spoolsv",
            "Rook", "CampusSentry", "powershell", "pwsh", "cmd"
        };

        [StructLayout(LayoutKind.Sequential)]
        private struct MemoryStatus
        {
            public uint Length;
            public uint Load;
            public ulong TotalPhysical;
            public ulong AvailablePhysical;
            public ulong TotalPageFile;
            public ulong AvailablePageFile;
            public ulong TotalVirtual;
            public ulong AvailableVirtual;
            public ulong AvailableExtendedVirtual;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct LastInput
        {
            public uint Size;
            public uint Tick;
        }

        [DllImport("kernel32.dll")]
        private static extern bool GetSystemTimes(out long idle, out long kernel, out long user);
        [DllImport("kernel32.dll")]
        private static extern ushort GetActiveProcessorGroupCount();
        [DllImport("kernel32.dll")]
        private static extern bool GlobalMemoryStatusEx(ref MemoryStatus status);
        [DllImport("kernel32.dll")]
        private static extern ulong GetTickCount64();
        [DllImport("kernel32.dll")]
        private static extern bool QueryUnbiasedInterruptTime(out ulong awakeTime);
        [DllImport("user32.dll")]
        private static extern bool GetLastInputInfo(ref LastInput input);
        [DllImport("user32.dll")]
        private static extern bool IsWindowEnabled(IntPtr window);
        [DllImport("user32.dll")]
        private static extern IntPtr GetSystemMenu(IntPtr window, bool revert);
        [DllImport("user32.dll")]
        private static extern uint GetMenuState(IntPtr menu, uint item, uint flags);
        [DllImport("user32.dll")]
        private static extern uint GetWindowThreadProcessId(IntPtr window, out int processId);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern bool PostMessage(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);
        [DllImport("kernel32.dll")]
        private static extern IntPtr OpenProcess(uint access, bool inherit, int id);
        [DllImport("kernel32.dll")]
        private static extern bool GetProcessTimes(IntPtr process, out long created, out long exited,
            out long kernel, out long user);
        [DllImport("kernel32.dll")]
        private static extern bool IsProcessCritical(IntPtr process, out bool critical);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
        private static extern bool QueryFullProcessImageName(IntPtr process, uint flags, StringBuilder name,
            ref int length);
        [DllImport("advapi32.dll")]
        private static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
        [DllImport("advapi32.dll")]
        private static extern bool GetTokenInformation(IntPtr token, int informationClass, out int value,
            int valueLength, out int returnedLength);
        [DllImport("kernel32.dll")]
        private static extern bool CloseHandle(IntPtr handle);

        public static bool CanMeasureSystemCpu
        {
            // GetSystemTimes covers the primary processor group only on systems with multiple groups.
            get { return GetActiveProcessorGroupCount() == 1; }
        }

        public static long InputIdleMilliseconds()
        {
            if (!Environment.UserInteractive)
                return -1;
            LastInput input = new LastInput { Size = (uint)Marshal.SizeOf(typeof(LastInput)) };
            if (!GetLastInputInfo(ref input))
                return -1;

            uint elapsed = unchecked((uint)GetTickCount64() - input.Tick);
            // An input tick slightly ahead of the current tick would wrap to a large false idle time.
            return elapsed <= int.MaxValue ? elapsed : -1L;
        }

        public static ResourceSnapshot Read(HashSet<string> allowedNames)
        {
            ResourceSnapshot sample = new ResourceSnapshot { TimestampMs = (long)GetTickCount64() };
            ulong awakeTime;
            sample.AwakeTimestampMs = QueryUnbiasedInterruptTime(out awakeTime) ? (long)(awakeTime / 10000) : -1;
            long idle, kernel, user;
            if (CanMeasureSystemCpu && GetSystemTimes(out idle, out kernel, out user))
            {
                sample.CpuIdle = idle;
                sample.CpuTotal = kernel + user;
            }

            MemoryStatus status = new MemoryStatus { Length = (uint)Marshal.SizeOf(typeof(MemoryStatus)) };
            if (GlobalMemoryStatusEx(ref status) && status.TotalPhysical > 0)
            {
                sample.TotalMemory = status.TotalPhysical;
                sample.MemoryPercent = (int)status.Load;
            }

            foreach (Process process in Process.GetProcesses())
            {
                using (process)
                {
                    ProcessSample reading = ReadProcess(process, allowedNames);
                    if (reading != null)
                        sample.Processes[reading.Id] = reading;
                }
            }
            return sample;
        }

        private static ProcessSample ReadProcess(Process process, HashSet<string> allowedNames)
        {
            try
            {
                int id = process.Id;
                IntPtr handle = OpenProcess(QueryLimited, false, id);
                if (handle == IntPtr.Zero)
                    return null;
                try
                {
                    long created, exited, kernel, user;
                    if (!GetProcessTimes(handle, out created, out exited, out kernel, out user) || exited != 0)
                        return null;

                    string name = process.ProcessName;
                    return new ProcessSample
                    {
                        Id = id,
                        Name = name,
                        Created = created,
                        CpuTime = kernel + user,
                        WorkingSet = process.WorkingSet64,
                        ClosePath = allowedNames.Contains(name) ? QueryPath(handle) : null
                    };
                }
                finally
                {
                    CloseHandle(handle);
                }
            }
            catch (Win32Exception) { return null; }
            catch (InvalidOperationException) { return null; }
        }

        private static string QueryPath(IntPtr process)
        {
            StringBuilder name = new StringBuilder(32768);
            int length = name.Capacity;
            return QueryFullProcessImageName(process, 0, name, ref length) ? name.ToString() : null;
        }

        public static bool IsProtectedPath(string path)
        {
            return String.IsNullOrEmpty(path) ||
                path.StartsWith(WindowsDirectory, StringComparison.OrdinalIgnoreCase) ||
                ProtectedNames.Contains(Path.GetFileNameWithoutExtension(path));
        }

        public static bool RequestClose(ProcessSample reading, int minimumIdleMs)
        {
            if (IsProtectedPath(reading.ClosePath) || InputIdleMilliseconds() < minimumIdleMs)
                return false;

            using (Process current = Process.GetCurrentProcess())
            {
                if (current.SessionId == 0 || current.Id == reading.Id)
                    return false;
                IntPtr handle = OpenProcess(QueryLimited, false, reading.Id);
                if (handle == IntPtr.Zero)
                    return false;
                try
                {
                    long created, exited, kernel, user;
                    bool critical;
                    // Hold a handle across the checks and the request to keep the PID tied to this process.
                    if (!GetProcessTimes(handle, out created, out exited, out kernel, out user) ||
                        created != reading.Created || exited != 0 ||
                        !IsProcessCritical(handle, out critical) || critical ||
                        !String.Equals(reading.ClosePath, QueryPath(handle), StringComparison.OrdinalIgnoreCase) ||
                        !IsOwnedNonElevatedProcess(handle))
                        return false;

                    using (Process target = Process.GetProcessById(reading.Id))
                    {
                        if (target.SessionId != current.SessionId)
                            return false;

                        IntPtr window = target.MainWindowHandle;
                        if (window == IntPtr.Zero || !IsWindowEnabled(window))
                            return false;
                        IntPtr menu = GetSystemMenu(window, false);
                        int windowOwner;
                        // Use the window menu's Close command so apps receive the usual user-close behavior.
                        return menu != IntPtr.Zero && (GetMenuState(menu, SystemClose, 0) & MenuUnavailable) == 0 &&
                            InputIdleMilliseconds() >= minimumIdleMs &&
                            GetWindowThreadProcessId(window, out windowOwner) != 0 && windowOwner == reading.Id &&
                            PostMessage(window, SystemCommand, new IntPtr(SystemClose), IntPtr.Zero);
                    }
                }
                catch (Win32Exception) { return false; }
                catch (ArgumentException) { return false; }
                catch (InvalidOperationException) { return false; }
                finally
                {
                    CloseHandle(handle);
                }
            }
        }

        private static bool IsOwnedNonElevatedProcess(IntPtr process)
        {
            IntPtr token;
            if (!OpenProcessToken(process, TokenQuery, out token))
                return false;
            try
            {
                int elevated, length;
                if (!GetTokenInformation(token, TokenElevation, out elevated, sizeof(int), out length) ||
                    elevated != 0)
                    return false;

                using (WindowsIdentity owner = new WindowsIdentity(token))
                using (WindowsIdentity current = WindowsIdentity.GetCurrent())
                    return owner.User != null && owner.User.Equals(current.User);
            }
            finally
            {
                CloseHandle(token);
            }
        }
    }
}
