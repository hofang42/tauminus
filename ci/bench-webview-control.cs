// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Windows.Forms;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

class WindowsTextControl
{
    [STAThread]
    static int Main(string[] args)
    {
        Application.EnableVisualStyles();
        int exitCode = 1;
        using (var window = new Form { Width = 1200, Height = 760, Text = "Windows text presentation control" })
        using (var view = new WebView2 { Dock = DockStyle.Fill })
        using (var timeout = new Timer { Interval = 90000 })
        {
            window.Controls.Add(view);
            timeout.Tick += (s, e) => { Console.Error.WriteLine("WebView2 timed out"); window.Close(); };
            window.Shown += async (s, e) => {
                try {
                    timeout.Start();
                    var environment = await CoreWebView2Environment.CreateAsync(null, args[2]);
                    await view.EnsureCoreWebView2Async(environment);
                    view.CoreWebView2.WebMessageReceived += (sender, message) => {
                        File.WriteAllText(args[1], message.TryGetWebMessageAsString());
                        exitCode = 0;
                        window.Close();
                    };
                    window.Activate();
                    view.Focus();
                    view.NavigateToString(File.ReadAllText(args[0]));
                } catch (Exception error) {
                    Console.Error.WriteLine(error);
                    window.Close();
                }
            };
            Application.Run(window);
        }
        return exitCode;
    }
}
