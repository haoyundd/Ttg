using System.Drawing;
using System.Windows;
using System.Windows.Threading;
using Forms = System.Windows.Forms;

namespace Ttg.Desktop.Services;

/// <summary>托盘始终提供可发现的暂停和退出入口，永远不会以隐藏方式无入口地运行。</summary>
internal sealed class Tray : IDisposable
{
    private readonly Forms.NotifyIcon _icon;
    private readonly Forms.ContextMenuStrip _menu = new();
    private readonly Forms.ToolStripItem _toggle;
    private readonly Icon _image;

    public Tray(Dispatcher dispatcher, Action show, Action toggle, Action exit)
    {
        using var stream = Application.GetResourceStream(new Uri("Assets/Ttg.ico", UriKind.Relative)).Stream;
        _image = new Icon(stream, 32, 32);
        _menu.Items.Add("打开 Ttg", null, (_, _) => dispatcher.InvokeAsync(show));
        _toggle = _menu.Items.Add("开始记录", null, (_, _) => dispatcher.InvokeAsync(toggle));
        _menu.Items.Add(new Forms.ToolStripSeparator());
        _menu.Items.Add("退出", null, (_, _) => dispatcher.InvokeAsync(exit));
        _icon = new Forms.NotifyIcon { Text = "Ttg", Icon = _image, ContextMenuStrip = _menu, Visible = true };
        _icon.MouseClick += (_, e) =>
        {
            if (e.Button == Forms.MouseButtons.Left)
            {
                dispatcher.InvokeAsync(show);
            }
        };
        _icon.BalloonTipClicked += (_, _) => dispatcher.InvokeAsync(show);
    }

    public void Update(string state, string action)
    {
        var text = "Ttg · " + state;
        if (_icon.Text != text)
        {
            _icon.Text = text;
            _toggle.Text = action;
        }
    }

    public void Notify(string text) => _icon.ShowBalloonTip(4000, "Ttg", text, Forms.ToolTipIcon.Info);

    public void Dispose()
    {
        _icon.Visible = false;
        _icon.Dispose();
        _menu.Dispose();
        _image.Dispose();
    }
}
