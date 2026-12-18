// Fast, low-overhead process-tree metrics for bench/harness.ps1 (stdlib P/Invoke only).
using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;

// Hidden-desktop / minimized launch helper for URL actions and the throttle probe.
public class HiddenProcess : IDisposable {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  struct STARTUPINFO {
    public int cb; public string lpReserved; public string lpDesktop; public string lpTitle;
    public int dwX, dwY, dwXSize, dwYSize, dwXCountChars, dwYCountChars, dwFillAttribute, dwFlags;
    public short wShowWindow, cbReserved2;
    public IntPtr lpReserved2, hStdInput, hStdOutput, hStdError;
  }
  [StructLayout(LayoutKind.Sequential)]
  struct PROCESS_INFORMATION { public IntPtr hProcess, hThread; public int dwProcessId, dwThreadId; }
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
  static extern bool CreateProcess(string app, string cmd, IntPtr pa, IntPtr ta, bool inherit, uint flags, IntPtr env, string cwd, ref STARTUPINFO si, out PROCESS_INFORMATION pi);
  [DllImport("kernel32")] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32")] static extern bool SetHandleInformation(IntPtr h, uint mask, uint flags);
  [DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateDesktop(string name, IntPtr d, IntPtr dm, int f, uint access, IntPtr sa);
  [DllImport("user32")] static extern bool CloseDesktop(IntPtr h);
  IntPtr desktop = IntPtr.Zero, process = IntPtr.Zero;
  public int Pid;
  public string DesktopName;
  public static HiddenProcess Start(string exe, string args, bool hiddenDesktop, short show, string logPath = null) {
    var hp = new HiddenProcess();
    string desktopName = null;
    if (hiddenDesktop) {
      desktopName = "bench-" + Guid.NewGuid().ToString("N");
      hp.desktop = CreateDesktop(desktopName, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, IntPtr.Zero);
      if (hp.desktop == IntPtr.Zero) throw new Exception("CreateDesktop failed: " + Marshal.GetLastWin32Error());
      hp.DesktopName = desktopName;
    }
    var si = new STARTUPINFO();
    si.cb = Marshal.SizeOf(typeof(STARTUPINFO));
    si.lpDesktop = desktopName;
    si.dwFlags = 0x1;
    si.wShowWindow = show;
    FileStream fs = null;
    bool inherit = false;
    if (!string.IsNullOrEmpty(logPath)) {
      fs = new FileStream(logPath, FileMode.Append, FileAccess.Write, FileShare.ReadWrite);
      IntPtr h = fs.SafeFileHandle.DangerousGetHandle();
      SetHandleInformation(h, 1, 1);
      si.dwFlags |= 0x100;
      si.hStdOutput = h;
      si.hStdError = h;
      inherit = true;
    }
    var pi = new PROCESS_INFORMATION();
    string cmd = "\"" + exe + "\"" + (string.IsNullOrEmpty(args) ? "" : " " + args);
    bool ok;
    try {
      ok = CreateProcess(exe, cmd, IntPtr.Zero, IntPtr.Zero, inherit, 0x08000000, IntPtr.Zero, Path.GetDirectoryName(exe), ref si, out pi);
    } finally { if (fs != null) fs.Dispose(); }
    if (!ok) {
      if (hp.desktop != IntPtr.Zero) { CloseDesktop(hp.desktop); hp.desktop = IntPtr.Zero; }
      throw new Exception("CreateProcess failed: " + Marshal.GetLastWin32Error());
    }
    CloseHandle(pi.hThread);
    hp.process = pi.hProcess;
    hp.Pid = pi.dwProcessId;
    return hp;
  }
  public void Dispose() {
    if (process != IntPtr.Zero) { CloseHandle(process); process = IntPtr.Zero; }
    if (desktop != IntPtr.Zero) { CloseDesktop(desktop); desktop = IntPtr.Zero; }
  }
}

public class TreeSnapshot {
  public int[] Ids = new int[0];
  public double CpuSec;
  public double PrivateMB;
  public double WorkingSetMB;
  public double PageFaults;
  public double ReadMB;
  public double WriteMB;
  public ulong Cycles;
  public int Count;
}

public static class BenchNative {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  struct PROCESSENTRY32W {
    public uint dwSize, cntUsage, th32ProcessID;
    public IntPtr th32DefaultHeapID;
    public uint th32ModuleID, cntThreads, th32ParentProcessID;
    public int pcPriClassBase;
    public uint dwFlags;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string szExeFile;
  }
  [StructLayout(LayoutKind.Sequential)]
  struct FILETIME { public uint lo, hi; }
  [StructLayout(LayoutKind.Sequential)]
  struct IO_COUNTERS {
    public ulong ReadOperationCount, WriteOperationCount, OtherOperationCount;
    public ulong ReadTransferCount, WriteTransferCount, OtherTransferCount;
  }
  [StructLayout(LayoutKind.Sequential)]
  struct PROCESS_MEMORY_COUNTERS_EX {
    public uint cb, PageFaultCount;
    public UIntPtr PeakWorkingSetSize, WorkingSetSize, QuotaPeakPagedPoolUsage, QuotaPagedPoolUsage;
    public UIntPtr QuotaPeakNonPagedPoolUsage, QuotaNonPagedPoolUsage, PagefileUsage, PeakPagefileUsage, PrivateUsage;
  }
  [DllImport("kernel32", SetLastError = true)] static extern IntPtr CreateToolhelp32Snapshot(uint flags, uint pid);
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool Process32FirstW(IntPtr h, ref PROCESSENTRY32W e);
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool Process32NextW(IntPtr h, ref PROCESSENTRY32W e);
  [DllImport("kernel32", SetLastError = true)] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32", SetLastError = true)] static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
  [DllImport("kernel32", SetLastError = true)] static extern bool GetProcessTimes(IntPtr h, out FILETIME creation, out FILETIME exit, out FILETIME kernel, out FILETIME user);
  [DllImport("kernel32", SetLastError = true)] static extern bool GetProcessIoCounters(IntPtr h, out IO_COUNTERS io);
  [DllImport("kernel32", SetLastError = true)] static extern bool GetExitCodeProcess(IntPtr h, out uint code);
  [DllImport("kernel32", SetLastError = true)] static extern bool QueryProcessCycleTime(IntPtr h, out ulong cycles);
  [DllImport("psapi", SetLastError = true)] static extern bool GetProcessMemoryInfo(IntPtr h, ref PROCESS_MEMORY_COUNTERS_EX pmc, uint cb);

  static Dictionary<int, int> ParentMap() {
    var map = new Dictionary<int, int>();
    IntPtr snap = CreateToolhelp32Snapshot(2, 0);
    if (snap == new IntPtr(-1)) return map;
    try {
      var e = new PROCESSENTRY32W();
      e.dwSize = (uint)Marshal.SizeOf(typeof(PROCESSENTRY32W));
      if (Process32FirstW(snap, ref e)) {
        do { map[(int)e.th32ProcessID] = (int)e.th32ParentProcessID; } while (Process32NextW(snap, ref e));
      }
    } finally { CloseHandle(snap); }
    return map;
  }

  static long CreationTime(int pid) {
    IntPtr h = OpenProcess(0x1000, false, pid);
    if (h == IntPtr.Zero) return 0;
    try {
      FILETIME c, e, k, u;
      if (!GetProcessTimes(h, out c, out e, out k, out u)) return 0;
      return (long)(((ulong)c.hi << 32) | c.lo);
    } finally { CloseHandle(h); }
  }

  public static int[] Descendants(int root, int[] exclude) {
    return Descendants(root, new int[0], exclude);
  }

  public static int[] Descendants(int root, int[] extraRoots, int[] exclude) {
    var parent = ParentMap();
    var children = new Dictionary<int, List<int>>();
    foreach (var kv in parent) {
      if (!children.ContainsKey(kv.Value)) children[kv.Value] = new List<int>();
      children[kv.Value].Add(kv.Key);
    }
    var skip = new HashSet<int>(exclude ?? new int[0]);
    long rootCreated = CreationTime(root);
    var seen = new HashSet<int>();
    var queue = new Queue<int>();
    queue.Enqueue(root);
    if (extraRoots != null) foreach (int r in extraRoots) if (r > 0) queue.Enqueue(r);
    while (queue.Count > 0) {
      int cur = queue.Dequeue();
      if (!seen.Add(cur) || skip.Contains(cur)) continue;
      if (children.ContainsKey(cur)) foreach (int c in children[cur]) {
        // Toolhelp keeps stale ParentProcessId after the real parent exits; ignore
        // processes that predate the root (PID reuse would otherwise orphan-kill).
        if (rootCreated > 0) { long cc = CreationTime(c); if (cc > 0 && cc < rootCreated) continue; }
        queue.Enqueue(c);
      }
    }
    seen.Remove(root);
    if (extraRoots != null) foreach (int r in extraRoots) seen.Remove(r);
    return new List<int>(seen).ToArray();
  }

  public static int ChildPid(int parent, string exeName) {
    IntPtr snap = CreateToolhelp32Snapshot(2, 0);
    if (snap == new IntPtr(-1)) return 0;
    try {
      var e = new PROCESSENTRY32W();
      e.dwSize = (uint)Marshal.SizeOf(typeof(PROCESSENTRY32W));
      long parentCreated = CreationTime(parent);
      if (Process32FirstW(snap, ref e)) {
        do {
          if ((int)e.th32ParentProcessID == parent && string.Equals(e.szExeFile, exeName, StringComparison.OrdinalIgnoreCase)) {
            if (parentCreated > 0) { long cc = CreationTime((int)e.th32ProcessID); if (cc > 0 && cc < parentCreated) continue; }
            return (int)e.th32ProcessID;
          }
        } while (Process32NextW(snap, ref e));
      }
    } finally { CloseHandle(snap); }
    return 0;
  }

  public static bool IsAlive(int pid) {
    IntPtr h = OpenProcess(0x1000, false, pid);
    if (h == IntPtr.Zero) return false;
    try {
      uint code;
      if (!GetExitCodeProcess(h, out code)) return false;
      return code == 259; // STILL_ACTIVE
    } finally { CloseHandle(h); }
  }

  public static TreeSnapshot Snapshot(int root, int[] exclude) {
    return SnapshotTracked(root, null, exclude);
  }

  // Seeds traversal with the root plus previously tracked pids (so orphaned/re-parented
  // WebView2 children stay counted after the root or an intermediate process exits).
  public static TreeSnapshot SnapshotTracked(int root, int[] tracked, int[] exclude) {
    var result = new TreeSnapshot();
    var parent = ParentMap();
    var children = new Dictionary<int, List<int>>();
    foreach (var kv in parent) {
      if (!children.ContainsKey(kv.Value)) children[kv.Value] = new List<int>();
      children[kv.Value].Add(kv.Key);
    }
    var skip = new HashSet<int>(exclude ?? new int[0]);
    long rootCreated = CreationTime(root);
    if (rootCreated == 0 && tracked != null) {
      foreach (int t in tracked) { long tc = CreationTime(t); if (tc > 0 && (rootCreated == 0 || tc < rootCreated)) rootCreated = tc; }
    }
    var seen = new HashSet<int>();
    var queue = new Queue<int>();
    queue.Enqueue(root);
    if (tracked != null) foreach (int t in tracked) if (t > 0) queue.Enqueue(t);
    while (queue.Count > 0) {
      int cur = queue.Dequeue();
      if (!seen.Add(cur) || skip.Contains(cur)) continue;
      if (children.ContainsKey(cur)) foreach (int c in children[cur]) {
        if (rootCreated > 0) { long cc = CreationTime(c); if (cc > 0 && cc < rootCreated) continue; }
        queue.Enqueue(c);
      }
    }
    var ids = new List<int>();
    double cpu = 0, priv = 0, read = 0, write = 0, ws = 0, faults = 0;
    ulong cycles = 0;
    foreach (int pid in seen) {
      IntPtr h = OpenProcess(0x0410, false, pid);
      if (h == IntPtr.Zero) h = OpenProcess(0x1000, false, pid);
      if (h == IntPtr.Zero) continue;
      try {
        uint code;
        if (!GetExitCodeProcess(h, out code) || code != 259) continue; // skip exited/zombie handles
        FILETIME c, e, k, u;
        if (GetProcessTimes(h, out c, out e, out k, out u)) {
          cpu += (((ulong)k.hi << 32 | k.lo) + ((ulong)u.hi << 32 | u.lo)) / 1e7;
        }
        var pmc = new PROCESS_MEMORY_COUNTERS_EX();
        pmc.cb = (uint)Marshal.SizeOf(typeof(PROCESS_MEMORY_COUNTERS_EX));
        if (GetProcessMemoryInfo(h, ref pmc, pmc.cb)) {
          priv += (double)pmc.PrivateUsage.ToUInt64() / 1048576.0;
          ws += (double)pmc.WorkingSetSize.ToUInt64() / 1048576.0;
          faults += pmc.PageFaultCount;
        }
        IO_COUNTERS io;
        if (GetProcessIoCounters(h, out io)) {
          read += (double)io.ReadTransferCount / 1048576.0;
          write += (double)io.WriteTransferCount / 1048576.0;
        }
        ulong cyc;
        if (QueryProcessCycleTime(h, out cyc)) cycles += cyc;
        ids.Add(pid);
      } finally { CloseHandle(h); }
    }
    result.Ids = ids.ToArray();
    result.Count = ids.Count;
    result.CpuSec = cpu;
    result.PrivateMB = priv;
    result.WorkingSetMB = ws;
    result.PageFaults = faults;
    result.ReadMB = read;
    result.WriteMB = write;
    result.Cycles = cycles;
    return result;
  }
}

// GPU Engine utilization via PDH (English counter path, wildcard instances).
[StructLayout(LayoutKind.Sequential)]
public struct PDH_FMT_COUNTERVALUE {
  public uint CStatus;
  public double doubleValue;
}
[StructLayout(LayoutKind.Sequential)]
public struct PDH_FMT_COUNTERVALUE_ITEM {
  public IntPtr szName;
  public PDH_FMT_COUNTERVALUE FmtValue;
}
public class GpuSampler : IDisposable {
  [DllImport("pdh.dll", CharSet = CharSet.Unicode)] static extern uint PdhOpenQuery(string src, IntPtr ud, out IntPtr q);
  [DllImport("pdh.dll", CharSet = CharSet.Unicode)] static extern uint PdhAddEnglishCounterW(IntPtr q, string path, IntPtr ud, out IntPtr c);
  [DllImport("pdh.dll")] static extern uint PdhCollectQueryData(IntPtr q);
  [DllImport("pdh.dll")] static extern uint PdhCloseQuery(IntPtr q);
  [DllImport("pdh.dll", CharSet = CharSet.Unicode)] static extern uint PdhGetFormattedCounterArrayW(IntPtr c, uint fmt, ref uint size, ref uint count, IntPtr buf);
  IntPtr query = IntPtr.Zero, counter = IntPtr.Zero;
  public GpuSampler() {
    if (PdhOpenQuery(null, IntPtr.Zero, out query) == 0) {
      if (PdhAddEnglishCounterW(query, "\\GPU Engine(*)\\Utilization Percentage", IntPtr.Zero, out counter) == 0) {
        PdhCollectQueryData(query);
      }
    }
  }
  public bool Collect() {
    if (query == IntPtr.Zero || counter == IntPtr.Zero) return false;
    return PdhCollectQueryData(query) == 0;
  }
  // include: if non-empty, only these pids; otherwise all pids except exclude.
  public double[] Sample(int[] include, int[] exclude) {
    var outv = new double[] { double.NaN, double.NaN, 0, double.NaN };
    if (counter == IntPtr.Zero) return outv;
    uint size = 0, count = 0;
    uint r = PdhGetFormattedCounterArrayW(counter, 0x200, ref size, ref count, IntPtr.Zero);
    if (r != 0 && size == 0) return outv;
    IntPtr buf = Marshal.AllocHGlobal((int)size);
    try {
      r = PdhGetFormattedCounterArrayW(counter, 0x200, ref size, ref count, buf);
      if (r != 0) return outv;
      var inc = include != null && include.Length > 0 ? new HashSet<int>(include) : null;
      var exc = new HashSet<int>(exclude ?? new int[0]);
      int itemSize = Marshal.SizeOf(typeof(PDH_FMT_COUNTERVALUE_ITEM));
      double sum = 0, max = 0; int n = 0;
      var perPid = new Dictionary<int, double>();
      for (int i = 0; i < count; i++) {
        var item = (PDH_FMT_COUNTERVALUE_ITEM)Marshal.PtrToStructure(new IntPtr(buf.ToInt64() + (long)i * itemSize), typeof(PDH_FMT_COUNTERVALUE_ITEM));
        string name = Marshal.PtrToStringUni(item.szName) ?? "";
        if (!name.StartsWith("pid_")) continue;
        int us = name.IndexOf('_', 4);
        if (us < 0) continue;
        int pid;
        if (!int.TryParse(name.Substring(4, us - 4), out pid)) continue;
        if (inc != null && !inc.Contains(pid)) continue;
        if (inc == null && exc.Contains(pid)) continue;
        if (item.FmtValue.CStatus != 0 && item.FmtValue.CStatus != 1) continue;
        double v = item.FmtValue.doubleValue;
        if (double.IsNaN(v) || double.IsInfinity(v)) continue;
        sum += v; if (v > max) max = v; n++;
        double prev;
        perPid.TryGetValue(pid, out prev);
        perPid[pid] = prev + v;
      }
      double maxPid = 0;
      foreach (var kv in perPid) if (kv.Value > maxPid) maxPid = kv.Value;
      outv[0] = sum; outv[1] = max; outv[2] = n; outv[3] = maxPid;
      return outv;
    } finally { Marshal.FreeHGlobal(buf); }
  }
  public void Dispose() {
    if (query != IntPtr.Zero) { PdhCloseQuery(query); query = IntPtr.Zero; counter = IntPtr.Zero; }
  }
}
