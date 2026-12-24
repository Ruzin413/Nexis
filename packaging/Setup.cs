// The Nexis installer and uninstaller: one small program with nexis.exe
// inside. Installs for the current user only and never asks for
// administrator rights. Built by build-installer.ps1 with the C# compiler
// that comes with Windows, so it is written in C# 5.
//
//   Nexis-Setup.exe [/quiet [/openwith]]
//   Uninstall.exe /uninstall [/quiet]

using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using Microsoft.Win32;

static class Setup
{
    const string AppKey = @"Software\Classes\Applications\nexis.exe";
    const string UninstallKey = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\Nexis";
    static readonly string[] Extensions = { ".docx", ".xlsx", ".pptx" };

    static readonly string Folder = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), @"Programs\Nexis");
    static readonly string Program = Path.Combine(Folder, "nexis.exe");
    static readonly string Uninstaller = Path.Combine(Folder, "Uninstall.exe");
    static readonly string Licences = Path.Combine(Folder, "THIRD-PARTY-LICENSES.txt");
    static readonly string Shortcut = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.Programs), "Nexis.lnk");

    static bool quiet;

    [DllImport("shell32.dll")]
    static extern void SHChangeNotify(int what, int flags, IntPtr a, IntPtr b);

    [STAThread]
    static int Main(string[] args)
    {
        quiet = Has(args, "/quiet");
        Application.EnableVisualStyles();
        try
        {
            if (Has(args, "/uninstall")) return Uninstall(args);
            bool openWith = Has(args, "/openwith");
            if (!quiet)
            {
                using (var form = new Ask())
                {
                    if (form.ShowDialog() != DialogResult.OK) return 1;
                    openWith = form.OpenWith.Checked;
                }
            }
            return Install(openWith);
        }
        catch (Exception e)
        {
            Say(e.Message, MessageBoxIcon.Error);
            return 2;
        }
    }

    static bool Has(string[] args, string name)
    {
        return Array.Exists(args, a => a.Equals(name, StringComparison.OrdinalIgnoreCase));
    }

    static DialogResult Say(string text, MessageBoxIcon icon, MessageBoxButtons buttons = MessageBoxButtons.OK)
    {
        return quiet ? DialogResult.OK : MessageBox.Show(text, "Nexis Setup", buttons, icon);
    }

    static int Install(bool openWith)
    {
        Directory.CreateDirectory(Folder);
        if (!CanReplace(Program)) return 3;
        Unpack("nexis.exe", Program);
        Unpack("THIRD-PARTY-LICENSES.txt", Licences);
        string self = Assembly.GetExecutingAssembly().Location;
        // The uninstaller is this program too. Run from there, it stays.
        if (!self.Equals(Uninstaller, StringComparison.OrdinalIgnoreCase))
            File.Copy(self, Uninstaller, true);

        MakeShortcut();
        RemoveOpenWith();
        if (openWith) AddOpenWith();
        SHChangeNotify(0x08000000, 0, IntPtr.Zero, IntPtr.Zero); // SHCNE_ASSOCCHANGED

        using (var key = Registry.CurrentUser.CreateSubKey(UninstallKey))
        {
            key.SetValue("DisplayName", "Nexis");
            key.SetValue("DisplayVersion", Application.ProductVersion);
            key.SetValue("DisplayIcon", Program);
            key.SetValue("Publisher", "Nexis");
            key.SetValue("InstallLocation", Folder);
            key.SetValue("UninstallString", Quote(Uninstaller) + " /uninstall");
            key.SetValue("QuietUninstallString", Quote(Uninstaller) + " /uninstall /quiet");
            key.SetValue("EstimatedSize", (int)(new FileInfo(Program).Length / 1024), RegistryValueKind.DWord);
            key.SetValue("NoModify", 1, RegistryValueKind.DWord);
            key.SetValue("NoRepair", 1, RegistryValueKind.DWord);
        }
        if (Say("Nexis is installed. Start it now?", MessageBoxIcon.Question, MessageBoxButtons.YesNo)
            == DialogResult.Yes)
            Process.Start(Program);
        return 0;
    }

    // Waits for the user to close Nexis; it is never closed for them.
    static bool CanReplace(string file)
    {
        while (File.Exists(file))
        {
            try
            {
                using (new FileStream(file, FileMode.Open, FileAccess.ReadWrite, FileShare.None)) { }
                return true;
            }
            catch (IOException)
            {
                if (quiet) return false;
                if (Say("Nexis is running. Save your work, close every Nexis window, then choose Retry.",
                        MessageBoxIcon.Warning, MessageBoxButtons.RetryCancel) != DialogResult.Retry)
                    return false;
            }
        }
        return true;
    }

    // Writes beside the target first, so a full disk leaves the old file.
    static void Unpack(string name, string target)
    {
        string part = target + ".new";
        using (var from = Assembly.GetExecutingAssembly().GetManifestResourceStream(name))
        {
            if (from == null) throw new InvalidDataException("The installer is incomplete: " + name);
            using (var to = File.Create(part)) from.CopyTo(to);
        }
        if (File.Exists(target)) File.Delete(target);
        File.Move(part, target);
    }

    static void MakeShortcut()
    {
        Type type = Type.GetTypeFromProgID("WScript.Shell");
        dynamic shell = Activator.CreateInstance(type);
        dynamic link = shell.CreateShortcut(Shortcut);
        link.TargetPath = Program;
        link.WorkingDirectory = Environment.GetFolderPath(Environment.SpecialFolder.MyDocuments);
        link.Description = "Documents, spreadsheets and presentations";
        link.Save();
    }

    // Lists Nexis under "Open with". No file type is given to Nexis and no
    // ProgID is made, so Windows keeps whatever default the user has.
    static void AddOpenWith()
    {
        using (var key = Registry.CurrentUser.CreateSubKey(AppKey))
            key.SetValue("FriendlyAppName", "Nexis");
        using (var key = Registry.CurrentUser.CreateSubKey(AppKey + @"\DefaultIcon"))
            key.SetValue("", Quote(Program) + ",0");
        using (var key = Registry.CurrentUser.CreateSubKey(AppKey + @"\shell\open\command"))
            key.SetValue("", Quote(Program) + " \"%1\"");
        using (var key = Registry.CurrentUser.CreateSubKey(AppKey + @"\SupportedTypes"))
            foreach (string ext in Extensions) key.SetValue(ext, "");
        foreach (string ext in Extensions)
            Registry.CurrentUser.CreateSubKey(@"Software\Classes\" + ext + @"\OpenWithList\nexis.exe").Close();
    }

    // Takes away only what AddOpenWith made.
    static void RemoveOpenWith()
    {
        Registry.CurrentUser.DeleteSubKeyTree(AppKey, false);
        foreach (string ext in Extensions)
            Registry.CurrentUser.DeleteSubKeyTree(
                @"Software\Classes\" + ext + @"\OpenWithList\nexis.exe", false);
    }

    static int Uninstall(string[] args)
    {
        // A running program cannot delete itself: go on from a copy in the
        // temporary folder.
        string self = Assembly.GetExecutingAssembly().Location;
        if (self.StartsWith(Folder + "\\", StringComparison.OrdinalIgnoreCase))
        {
            if (Say("Remove Nexis from this PC?\n\nYour documents stay, and so do Nexis's settings, chats and " +
                    "recovery copies in %LOCALAPPDATA%\\Nexis.",
                    MessageBoxIcon.Question, MessageBoxButtons.OKCancel) != DialogResult.OK)
                return 1;
            string copy = Path.Combine(Path.GetTempPath(), "Nexis-Uninstall-" + Guid.NewGuid().ToString("N") + ".exe");
            File.Copy(self, copy);
            Process.Start(new ProcessStartInfo(copy, "/uninstall" + (quiet ? " /quiet" : ""))
                { UseShellExecute = false });
            return 0;
        }
        if (!CanReplace(Program)) return 3;
        foreach (string file in new[] { Program, Licences, Uninstaller }) DeletePatiently(file);
        // What an update may have left: see crates/update.
        foreach (string kind in new[] { "nexis-new*.exe", "nexis-old*.exe", "nexis-bad*.exe", "nexis-update.lock" })
            foreach (string file in Directory.GetFiles(Folder, kind)) DeletePatiently(file);
        if (File.Exists(Shortcut)) File.Delete(Shortcut);
        RemoveOpenWith();
        Registry.CurrentUser.DeleteSubKeyTree(UninstallKey, false);
        SHChangeNotify(0x08000000, 0, IntPtr.Zero, IntPtr.Zero);
        // Only when empty: nothing of the user's is deleted.
        if (Directory.Exists(Folder) && Directory.GetFileSystemEntries(Folder).Length == 0)
            Directory.Delete(Folder);
        Say("Nexis was removed.", MessageBoxIcon.Information);
        return 0;
    }

    // The first uninstaller may need a moment to end.
    static void DeletePatiently(string file)
    {
        for (int i = 0; ; i++)
        {
            try
            {
                if (File.Exists(file)) File.Delete(file);
                return;
            }
            catch (UnauthorizedAccessException) { if (i == 20) throw; }
            catch (IOException) { if (i == 20) throw; }
            System.Threading.Thread.Sleep(250);
        }
    }

    static string Quote(string path) { return "\"" + path + "\""; }

    sealed class Ask : Form
    {
        public readonly CheckBox OpenWith = new CheckBox
        {
            Text = "Show Nexis under \"Open with\" for Word, Excel and PowerPoint files.\n" +
                   "The programs that open them now stay the default.",
            Checked = true, AutoSize = true, Location = new Point(20, 80)
        };

        public Ask()
        {
            Text = "Nexis Setup";
            Font = SystemFonts.MessageBoxFont;
            AutoScaleMode = AutoScaleMode.Font;
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = MinimizeBox = false;
            StartPosition = FormStartPosition.CenterScreen;
            ClientSize = new Size(470, 180);
            Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
            Controls.Add(new Label
            {
                Text = "Install Nexis " + Application.ProductVersion + " for you on this PC.\n" + Folder,
                AutoSize = true, Location = new Point(20, 20)
            });
            Controls.Add(OpenWith);
            var install = new Button { Text = "Install", DialogResult = DialogResult.OK, Size = new Size(90, 28), Location = new Point(262, 138) };
            var cancel = new Button { Text = "Cancel", DialogResult = DialogResult.Cancel, Size = new Size(90, 28), Location = new Point(360, 138) };
            Controls.Add(install);
            Controls.Add(cancel);
            AcceptButton = install;
            CancelButton = cancel;
        }
    }
}
