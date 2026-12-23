# Takes pictures of windows and of the screen. Reads one command a line and
# answers with one or more: window, listed, picture, nothing. Ends when its
# input does.
$ErrorActionPreference = 'Stop'
Add-Type -ReferencedAssemblies System.Drawing, System.Windows.Forms -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;

public static class Camera {
    delegate bool Each(IntPtr window, IntPtr nothing);
    [StructLayout(LayoutKind.Sequential)] struct Box { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr nothing);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr w);
    [DllImport("user32.dll")] static extern bool IsHungAppWindow(IntPtr w);
    [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr w, int which);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr w, out Box box);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr w, IntPtr dc, uint how);
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr w, int how);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr w);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out uint process);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr w, StringBuilder text, int most);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr w, StringBuilder text, int most);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr w, int which, out Box box, int size);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr w, int which, out int value, int size);

    static IntPtr own = IntPtr.Zero;

    static void Say(string line) { Console.Out.WriteLine(line); Console.Out.Flush(); }

    static string Png(Image image) {
        using (var bytes = new MemoryStream()) {
            image.Save(bytes, ImageFormat.Png);
            return Convert.ToBase64String(bytes.ToArray());
        }
    }

    /// The whole window, also where others lie over it.
    static Bitmap Take(IntPtr w) {
        Box all, seen;
        if (!GetWindowRect(w, out all)) return null;
        // Windows adds a border to a window that nobody sees.
        if (DwmGetWindowAttribute(w, 9, out seen, 16) != 0) seen = all;
        int wide = all.Right - all.Left, high = all.Bottom - all.Top;
        if (wide < 1 || high < 1 || wide > 16384 || high > 16384) return null;
        using (var whole = new Bitmap(wide, high, PixelFormat.Format32bppRgb)) {
            using (var g = Graphics.FromImage(whole)) {
                IntPtr dc = g.GetHdc();
                bool done = PrintWindow(w, dc, 2);
                g.ReleaseHdc(dc);
                if (!done) return null;
            }
            var part = Rectangle.FromLTRB(seen.Left - all.Left, seen.Top - all.Top, seen.Right - all.Left, seen.Bottom - all.Top);
            part.Intersect(new Rectangle(0, 0, wide, high));
            if (part.Width < 1 || part.Height < 1) return null;
            return whole.Clone(part, PixelFormat.Format24bppRgb);
        }
    }

    static Bitmap Small(Bitmap from) {
        double s = Math.Min(1.0, Math.Min(400.0 / from.Width, 240.0 / from.Height));
        var to = new Bitmap(Math.Max(1, (int)(from.Width * s)), Math.Max(1, (int)(from.Height * s)), PixelFormat.Format24bppRgb);
        using (var g = Graphics.FromImage(to)) {
            g.InterpolationMode = InterpolationMode.HighQualityBicubic;
            g.PixelOffsetMode = PixelOffsetMode.HighQuality;
            g.DrawImage(from, 0, 0, to.Width, to.Height);
        }
        return to;
    }

    static bool Counts(IntPtr w, out string title) {
        title = "";
        if (!IsWindowVisible(w) || IsIconic(w) || IsHungAppWindow(w)) return false;
        if ((GetWindowLong(w, -20) & 0x80) != 0) return false;
        int hidden;
        if (DwmGetWindowAttribute(w, 14, out hidden, 4) == 0 && hidden != 0) return false;
        var text = new StringBuilder(300);
        GetClassName(w, text, 300);
        if (text.ToString() == "Progman") return false;
        text.Length = 0;
        GetWindowText(w, text, 300);
        title = text.ToString().Trim();
        return title.Length > 0;
    }

    /// The windows from the front to the back, without the one that asks.
    static void List(uint asks) {
        var found = new List<KeyValuePair<IntPtr, string>>();
        own = IntPtr.Zero;
        EnumWindows((w, nothing) => {
            string title;
            if (!Counts(w, out title)) return true;
            uint process;
            GetWindowThreadProcessId(w, out process);
            if (process == asks && own == IntPtr.Zero) own = w;
            else found.Add(new KeyValuePair<IntPtr, string>(w, title));
            return found.Count < 24;
        }, IntPtr.Zero);
        foreach (var f in found) {
            using (var whole = Take(f.Key)) {
                if (whole == null) continue;
                using (var small = Small(whole))
                    Say("window " + f.Key.ToInt64() + " " + Convert.ToBase64String(Encoding.UTF8.GetBytes(f.Value)) + " " + Png(small));
            }
        }
        Say("listed");
    }

    static Bitmap Screen() {
        var all = SystemInformation.VirtualScreen;
        var to = new Bitmap(all.Width, all.Height, PixelFormat.Format24bppRgb);
        using (var g = Graphics.FromImage(to)) g.CopyFromScreen(all.Location, Point.Empty, all.Size);
        return to;
    }

    static void Answer(Bitmap image) { Say(image == null ? "nothing" : "picture " + Png(image)); }

    static void WithoutOwn(Action take) {
        if (own != IntPtr.Zero) { ShowWindow(own, 6); Thread.Sleep(400); }
        try { take(); }
        finally { if (own != IntPtr.Zero) { ShowWindow(own, 9); SetForegroundWindow(own); } }
    }

    static void Do(string line) {
        string[] words = line.Split(' ');
        if (words[0] == "list") List(uint.Parse(words[1]));
        else if (words[0] == "window") using (var image = Take(new IntPtr(long.Parse(words[1])))) Answer(image);
        else if (words[0] == "screen") WithoutOwn(() => { using (var image = Screen()) Answer(image); });
        else if (words[0] == "part") WithoutOwn(() => {
            using (var image = Screen()) using (var picker = new Picker(image)) {
                picker.ShowDialog();
                var r = picker.Chosen;
                if (r.Width < 3 || r.Height < 3) { Answer(null); return; }
                using (var part = image.Clone(r, image.PixelFormat)) Answer(part);
            }
        });
        else Say("nothing");
    }

    public static void Run() {
        SetProcessDPIAware();
        var from = new StreamReader(Console.OpenStandardInput());
        string line;
        while ((line = from.ReadLine()) != null) {
            try { Do(line.Trim()); }
            catch (Exception) { Say("nothing"); }
        }
    }

    /// The screen, darkened, for drawing a frame around the part wanted.
    class Picker : Form {
        readonly Bitmap clear, dark;
        Point from;
        bool held;
        public Rectangle Chosen;

        public Picker(Bitmap image) {
            clear = image;
            dark = new Bitmap(image.Width, image.Height, PixelFormat.Format32bppPArgb);
            using (var g = Graphics.FromImage(dark)) using (var shade = new SolidBrush(Color.FromArgb(110, 0, 0, 0))) {
                g.DrawImage(image, 0, 0, image.Width, image.Height);
                g.FillRectangle(shade, 0, 0, image.Width, image.Height);
            }
            Text = "Drag around the part you want. Esc: none";
            FormBorderStyle = FormBorderStyle.None;
            StartPosition = FormStartPosition.Manual;
            AutoScaleMode = AutoScaleMode.None;
            Bounds = SystemInformation.VirtualScreen;
            ShowInTaskbar = false;
            TopMost = true;
            DoubleBuffered = true;
            KeyPreview = true;
            Cursor = Cursors.Cross;
        }

        protected override void OnShown(EventArgs e) { base.OnShown(e); Activate(); }

        protected override void OnKeyDown(KeyEventArgs e) {
            if (e.KeyCode == Keys.Escape) { Chosen = Rectangle.Empty; Close(); }
        }

        protected override void OnMouseDown(MouseEventArgs e) {
            if (e.Button != MouseButtons.Left) { Chosen = Rectangle.Empty; Close(); return; }
            held = true;
            from = e.Location;
        }

        protected override void OnMouseMove(MouseEventArgs e) {
            if (!held) return;
            var old = Chosen;
            Chosen = Frame(e.Location);
            old.Inflate(3, 3);
            Invalidate(old);
            var now = Chosen;
            now.Inflate(3, 3);
            Invalidate(now);
        }

        protected override void OnMouseUp(MouseEventArgs e) {
            if (!held) return;
            held = false;
            Chosen = Frame(e.Location);
            // A click alone chooses nothing: another try.
            if (Chosen.Width >= 3 && Chosen.Height >= 3) Close();
        }

        Rectangle Frame(Point to) {
            var r = Rectangle.FromLTRB(Math.Min(from.X, to.X), Math.Min(from.Y, to.Y), Math.Max(from.X, to.X), Math.Max(from.Y, to.Y));
            r.Intersect(new Rectangle(0, 0, clear.Width, clear.Height));
            return r;
        }

        protected override void OnPaintBackground(PaintEventArgs e) { }

        protected override void OnPaint(PaintEventArgs e) {
            e.Graphics.DrawImage(dark, e.ClipRectangle, e.ClipRectangle, GraphicsUnit.Pixel);
            if (Chosen.Width < 1 || Chosen.Height < 1) return;
            e.Graphics.DrawImage(clear, Chosen, Chosen, GraphicsUnit.Pixel);
            using (var pen = new Pen(Color.White, 2)) e.Graphics.DrawRectangle(pen, Chosen);
        }

        protected override void Dispose(bool all) { if (all) dark.Dispose(); base.Dispose(all); }
    }
}
'@
[Camera]::Run()
