// Desktop-scoped native helper for bench runs: lists windows on the hidden desktop,
// clicks MessageBox buttons, shows/minimizes/resizes windows and posts input messages
// (never SendInput, so the user's active desktop is never touched).
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class NativeDesktop {
  delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);
  [StructLayout(LayoutKind.Sequential)] struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] struct POINT { public int X, Y; }
  [DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr OpenDesktopW(string name, uint flags, bool inherit, uint access);
  [DllImport("user32")] static extern bool CloseDesktop(IntPtr h);
  [DllImport("user32")] static extern bool EnumDesktopWindows(IntPtr h, EnumProc cb, IntPtr l);
  [DllImport("user32")] static extern bool EnumChildWindows(IntPtr h, EnumProc cb, IntPtr l);
  [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder sb, int n);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder sb, int n);
  [DllImport("user32")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32")] static extern bool IsIconic(IntPtr h);
  [DllImport("user32")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32")] static extern bool ShowWindow(IntPtr h, int cmd);
  [DllImport("user32")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [DllImport("user32")] static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32")] static extern int GetDlgCtrlID(IntPtr h);
  [DllImport("user32")] static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32")] static extern bool SetThreadDesktop(IntPtr h);
  [DllImport("user32")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32")] static extern int GetSystemMetrics(int i);
  [DllImport("user32")] static extern bool ScreenToClient(IntPtr h, ref POINT p);
  [DllImport("user32")] static extern uint MapVirtualKeyW(uint code, uint mapType);
  [DllImport("user32")] static extern IntPtr WindowFromPoint(POINT p);

  static IntPtr hdesk;
  static string Cls(IntPtr h) { var sb = new StringBuilder(256); GetClassNameW(h, sb, sb.Capacity); return sb.ToString(); }
  static string Text(IntPtr h) { var sb = new StringBuilder(512); GetWindowTextW(h, sb, sb.Capacity); return sb.ToString(); }
  static RECT Rect(IntPtr h) { RECT r; GetWindowRect(h, out r); return r; }
  static List<IntPtr> TopWindows(uint pid) {
    var list = new List<IntPtr>();
    EnumDesktopWindows(hdesk, (h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid) list.Add(h);
      return true;
    }, IntPtr.Zero);
    return list;
  }
  static List<IntPtr> Children(IntPtr parent) {
    var list = new List<IntPtr>();
    EnumChildWindows(parent, (h, l) => { list.Add(h); return true; }, IntPtr.Zero);
    return list;
  }
  static IntPtr MainWindow(uint pid) {
    IntPtr best = IntPtr.Zero; long bestArea = -1;
    foreach (var h in TopWindows(pid)) {
      string t = Text(h), c = Cls(h);
      if (!(t == "Godri" || c == "Window Class") && !(IsWindowVisible(h) && !IsIconic(h))) continue;
      if (t == "Godri") { var r0 = Rect(h); long a0 = (long)(r0.R - r0.L) * (r0.B - r0.T); if (a0 > bestArea) { bestArea = a0; best = h; } }
    }
    if (best != IntPtr.Zero) return best;
    foreach (var h in TopWindows(pid)) {
      if (!IsWindowVisible(h) && !IsIconic(h)) continue;
      var r = Rect(h);
      long area = (long)(r.R - r.L) * (r.B - r.T);
      if (area > bestArea) { bestArea = area; best = h; }
    }
    return best;
  }
  static void SetHiddenCursor(int x, int y) {
    var t = new Thread(() => { if (SetThreadDesktop(hdesk)) SetCursorPos(x, y); });
    t.Start(); t.Join();
  }
  static IntPtr WindowAt(int sx, int sy) {
    IntPtr found = IntPtr.Zero;
    var t = new Thread(() => {
      if (SetThreadDesktop(hdesk)) found = WindowFromPoint(new POINT { X = sx, Y = sy });
    });
    t.Start(); t.Join();
    return found;
  }
  static IntPtr ChildAt(IntPtr main, int sx, int sy) {
    // A visible non-Chrome child under the point (the Servo child window) wins: it sits
    // above the UI WebView. Otherwise the WebView's RenderWidgetHost receives UI input.
    IntPtr best = IntPtr.Zero; long bestArea = long.MaxValue;
    foreach (var ch in Children(main)) {
      if (!IsWindowVisible(ch) || IsIconic(ch)) continue;
      string cl = Cls(ch);
      if (cl == "Intermediate D3D Window" || cl == "WRY_WEBVIEW" || cl == "Chrome_RenderWidgetHostHWND" || cl.StartsWith("Chrome_WidgetWin")) continue;
      var r = Rect(ch);
      int w = r.R - r.L, h = r.B - r.T;
      if (w <= 0 || h <= 0) continue;
      if (sx < r.L || sx >= r.R || sy < r.T || sy >= r.B) continue;
      long area = (long)w * h;
      if (area < bestArea) { bestArea = area; best = ch; }
    }
    if (best != IntPtr.Zero) return best;
    var hit = WindowAt(sx, sy);
    if (hit != IntPtr.Zero) {
      string cl = Cls(hit);
      if (cl != "Intermediate D3D Window") return hit;
    }
    foreach (var ch in Children(main)) {
      var r = Rect(ch);
      int w = r.R - r.L, h = r.B - r.T;
      if (w <= 0 || h <= 0 || !IsWindowVisible(ch)) continue;
      if (sx >= r.L && sx < r.R && sy >= r.T && sy < r.B) return ch;
    }
    return main;
  }
  static string Esc(string s) { return (s ?? "").Replace("\\", "\\\\").Replace("\"", "\\\"").Replace("\r", " ").Replace("\n", " "); }
  static string WinJson(IntPtr h) {
    var r = Rect(h);
    return "{\"hwnd\":" + h.ToInt64() + ",\"class\":\"" + Esc(Cls(h)) + "\",\"title\":\"" + Esc(Text(h)) + "\",\"visible\":" + (IsWindowVisible(h) ? "true" : "false") + ",\"iconic\":" + (IsIconic(h) ? "true" : "false") + ",\"rect\":[" + r.L + "," + r.T + "," + (r.R - r.L) + "," + (r.B - r.T) + "]}";
  }
  static IntPtr MakeLParam(int x, int y) { return (IntPtr)(((y & 0xffff) << 16) | (x & 0xffff)); }
  static void PostClient(IntPtr h, uint msg, int wparam, int sx, int sy) {
    POINT p = new POINT { X = sx, Y = sy };
    ScreenToClient(h, ref p);
    PostMessageW(h, msg, (IntPtr)wparam, MakeLParam(p.X, p.Y));
  }
  static void PostMove(IntPtr main, int sx, int sy, uint buttons) {
    var t = ChildAt(main, sx, sy);
    PostClient(t, 0x0200, (int)buttons, sx, sy); // WM_MOUSEMOVE
  }
  static void PostButton(IntPtr main, int sx, int sy, bool right, bool down) {
    var t = ChildAt(main, sx, sy);
    uint msg = right ? (down ? 0x0204u : 0x0205u) : (down ? 0x0201u : 0x0202u); // WM_*BUTTONDOWN/UP
    int wp = down ? (right ? 2 : 1) : 0;
    PostClient(t, msg, wp, sx, sy);
  }
  static void PostKeyTo(IntPtr target, ushort vk, bool up) {
    uint scan = MapVirtualKeyW(vk, 0);
    long lp = 1 | ((long)(scan & 0xff) << 16);
    if (up) lp |= 0xC0000000L;
    PostMessageW(target, up ? 0x0101u : 0x0100u, (IntPtr)vk, (IntPtr)(int)lp); // WM_KEYUP / WM_KEYDOWN
  }
  static int Num(string s) { int v; int.TryParse(s, out v); return v; }

  // args: op, desktop, pid, a, b, c, d, e, f
  public static string Op(string[] args) {
    string op = args.Length > 0 ? args[0] : "", desk = args.Length > 1 ? args[1] : "";
    int pid = args.Length > 2 ? Num(args[2]) : 0;
    string a = args.Length > 3 ? args[3] : "", b = args.Length > 4 ? args[4] : "", c = args.Length > 5 ? args[5] : "", d = args.Length > 6 ? args[6] : "";
    hdesk = string.IsNullOrEmpty(desk) ? IntPtr.Zero : OpenDesktopW(desk, 0, false, 0x10000000);
    if (hdesk == IntPtr.Zero && op != "noop") return "{\"ok\":false,\"error\":\"OpenDesktop " + Marshal.GetLastWin32Error() + "\"}";
    try {
      if (op == "noop") return "{\"ok\":true}";
      if (op == "windows" || op == "info") {
        var sb = new StringBuilder("[");
        bool first = true;
        foreach (var h in TopWindows((uint)pid)) { if (!first) sb.Append(","); first = false; sb.Append(WinJson(h)); }
        sb.Append("]");
        return "{\"ok\":true,\"windows\":" + sb + "}";
      }
      if (op == "window_at") {
        int wx = Num(a), wy = Num(b);
        var h = WindowAt(wx, wy);
        return h == IntPtr.Zero ? "{\"ok\":false,\"error\":\"none\"}" : "{\"ok\":true,\"hwnd\":" + h.ToInt64() + ",\"class\":\"" + Esc(Cls(h)) + "\",\"title\":\"" + Esc(Text(h)) + "\"}";
      }
      if (op == "children") {
        var h = MainWindow((uint)pid);
        if (h == IntPtr.Zero) return "{\"ok\":false,\"error\":\"no window\"}";
        var sb = new StringBuilder("[");
        bool first = true;
        foreach (var ch in Children(h)) { if (!first) sb.Append(","); first = false; sb.Append(WinJson(ch)); }
        sb.Append("]");
        return "{\"ok\":true,\"children\":" + sb + "}";
      }
      if (op == "click_dialog") {
        int want = Num(a); int timeoutMs = b != "" ? Num(b) : 5000;
        var sw = System.Diagnostics.Stopwatch.StartNew();
        while (sw.ElapsedMilliseconds < timeoutMs) {
          IntPtr dlg = IntPtr.Zero;
          foreach (var h in TopWindows((uint)pid)) if (Cls(h) == "#32770") { dlg = h; break; }
          if (dlg != IntPtr.Zero) {
            string text = Text(dlg);
            IntPtr target = IntPtr.Zero;
            foreach (var ch in Children(dlg)) {
              string cl = Cls(ch);
              if (!cl.Equals("Button", StringComparison.OrdinalIgnoreCase)) continue;
              int id = GetDlgCtrlID(ch);
              if (id == want) { target = ch; break; }
            }
            if (target == IntPtr.Zero) {
              foreach (var ch in Children(dlg)) {
                string t = Text(ch);
                if (want == 6 && (t.StartsWith("Sim") || t.StartsWith("Yes") || t.Equals("OK"))) { target = ch; break; }
                if (want == 7 && (t.StartsWith("Nao") || t.StartsWith("N\u00e3o") || t.StartsWith("No") || t.Equals("Cancelar") || t.Equals("Cancel"))) { target = ch; break; }
              }
            }
            if (target != IntPtr.Zero) {
              int ctrl = GetDlgCtrlID(target);
              PostMessageW(target, 0x00F5, IntPtr.Zero, IntPtr.Zero); // BM_CLICK
              bool closed = false;
              for (int i = 0; i < 30; i++) {
                Thread.Sleep(40);
                bool still = false;
                foreach (var h in TopWindows((uint)pid)) if (h == dlg) { still = true; break; }
                if (!still) { closed = true; break; }
              }
              if (!closed) {
                PostMessageW(dlg, 0x0111, (IntPtr)(ctrl & 0xffff), target); // WM_COMMAND BN_CLICKED
                for (int i = 0; i < 25; i++) {
                  Thread.Sleep(40);
                  bool still = false;
                  foreach (var h in TopWindows((uint)pid)) if (h == dlg) { still = true; break; }
                  if (!still) { closed = true; break; }
                }
              }
              return "{\"ok\":true,\"found\":true,\"clicked\":" + ctrl + ",\"closed\":" + (closed ? "true" : "false") + ",\"title\":\"" + Esc(text) + "\"}";
            }
            Thread.Sleep(40);
          } else Thread.Sleep(40);
        }
        return "{\"ok\":true,\"found\":false}";
      }
      if (op == "minimize" || op == "restore" || op == "minimize_restore") {
        var h = MainWindow((uint)pid);
        if (h == IntPtr.Zero) return "{\"ok\":false,\"error\":\"no window\"}";
        int cmd = op == "restore" ? 9 : 6;
        bool r = ShowWindow(h, cmd);
        string mid = "";
        if (op == "minimize_restore") { Thread.Sleep(Num(a) > 0 ? Num(a) : 250); mid = IsIconic(h) ? "true" : "false"; ShowWindow(h, 9); }
        return "{\"ok\":true,\"hwnd\":" + h.ToInt64() + ",\"show\":" + (r ? "true" : "false") + ",\"iconicMid\":" + (mid == "" ? "null" : mid) + ",\"iconic\":" + (IsIconic(h) ? "true" : "false") + "}";
      }
      if (op == "post_close") {
        var h = MainWindow((uint)pid);
        if (h == IntPtr.Zero) return "{\"ok\":false,\"error\":\"no window\"}";
        bool ok = PostMessageW(h, 0x0010, IntPtr.Zero, IntPtr.Zero); // WM_CLOSE
        return "{\"ok\":" + (ok ? "true" : "false") + ",\"hwnd\":" + h.ToInt64() + "}";
      }
      if (op == "setpos") {
        var h = MainWindow((uint)pid);
        if (h == IntPtr.Zero) return "{\"ok\":false,\"error\":\"no window\"}";
        var r = Rect(h);
        int x = a != "" ? Num(a) : r.L, y = b != "" ? Num(b) : r.T, w = c != "" ? Num(c) : (r.R - r.L), hh = d != "" ? Num(d) : (r.B - r.T);
        bool ok = SetWindowPos(h, IntPtr.Zero, x, y, w, hh, 0x4 | 0x10);
        var r2 = Rect(h);
        return "{\"ok\":" + (ok ? "true" : "false") + ",\"rect\":[" + r2.L + "," + r2.T + "," + (r2.R - r2.L) + "," + (r2.B - r2.T) + "]}";
      }
      if (op == "focus") {
        var h = MainWindow((uint)pid);
        if (h == IntPtr.Zero) return "{\"ok\":false,\"error\":\"no window\"}";
        bool f = SetForegroundWindow(h);
        return "{\"ok\":true,\"focused\":" + (f ? "true" : "false") + ",\"hwnd\":" + h.ToInt64() + "}";
      }
      if (op == "mouse" || op == "drag" || op == "wheel" || op == "key" || op == "key_at" || op == "rightclick") {
        var main = MainWindow((uint)pid);
        if (main == IntPtr.Zero) return "{\"ok\":false,\"error\":\"no window\"}";
        if (op == "mouse" || op == "rightclick") {
          int sx = Num(a), sy = Num(b); bool right = op == "rightclick" || c.ToLowerInvariant() == "right";
          PostMove(main, sx, sy, 0); Thread.Sleep(30);
          PostButton(main, sx, sy, right, true); Thread.Sleep(40);
          PostButton(main, sx, sy, right, false);
          Thread.Sleep(80);
          return "{\"ok\":true,\"target\":" + ChildAt(main, sx, sy).ToInt64() + "}";
        }
        if (op == "drag") {
          int x1 = Num(a), y1 = Num(b), x2 = Num(c), y2 = Num(d);
          int hold = args.Length > 7 ? Num(args[7]) : 80; int steps = args.Length > 8 ? Num(args[8]) : 12;
          SetHiddenCursor(x1, y1);
          PostMove(main, x1, y1, 0); Thread.Sleep(40);
          PostButton(main, x1, y1, false, true); Thread.Sleep(hold);
          for (int i = 1; i <= steps; i++) {
            int mx = x1 + (x2 - x1) * i / steps, my = y1 + (y2 - y1) * i / steps;
            SetHiddenCursor(mx, my);
            PostClient(main, 0x0200, 1, mx, my); Thread.Sleep(18);
          }
          SetHiddenCursor(x2, y2);
          PostClient(main, 0x0202, 0, x2, y2);
          Thread.Sleep(120);
          return "{\"ok\":true}";
        }
        if (op == "wheel") {
          int sx = Num(a), sy = Num(b);
          int delta = Num(c); if (delta == 0) delta = -360;
          var t = ChildAt(main, sx, sy);
          PostMessageW(t, 0x020A, (IntPtr)((delta & 0xffff) << 16), MakeLParam(sx, sy)); // WM_MOUSEWHEEL
          Thread.Sleep(80);
          return "{\"ok\":true,\"target\":" + t.ToInt64() + "}";
        }
        if (op == "key" || op == "key_at") {
          IntPtr t = main;
          if (op == "key_at") { int kx = Num(b), ky = Num(c); t = ChildAt(main, kx, ky); }
          var parts = a.ToLowerInvariant().Split('+');
          var vks = new List<ushort>();
          foreach (var p in parts) {
            if (p == "ctrl") vks.Add(0x11); else if (p == "shift") vks.Add(0x10); else if (p == "alt") vks.Add(0x12);
            else if (p.Length == 1) vks.Add((ushort)char.ToUpperInvariant(p[0]));
            else if (p == "tab") vks.Add(0x09); else if (p == "enter") vks.Add(0x0D); else if (p == "esc") vks.Add(0x1B);
            else if (p == "f4") vks.Add(0x73); else if (p == "f5") vks.Add(0x74); else if (p == "pagedown") vks.Add(0x22);
          }
          foreach (var vk in vks) { PostKeyTo(t, vk, false); Thread.Sleep(15); }
          for (int i = vks.Count - 1; i >= 0; i--) { PostKeyTo(t, vks[i], true); Thread.Sleep(15); }
          return "{\"ok\":true,\"target\":" + t.ToInt64() + "}";
        }
      }
      return "{\"ok\":false,\"error\":\"unknown op " + Esc(op) + "\"}";
    } finally {
      if (hdesk != IntPtr.Zero) CloseDesktop(hdesk);
    }
  }
}
