using System.Windows;
using Microsoft.Win32;
using Ttg.Core;
using Ttg.Desktop.Presentation;
using Ttg.Desktop.Services;
using Ttg.Desktop.Views;
using Ttg.Windows;

namespace Ttg.Desktop;

public partial class MainWindow
{
    private void SkipIntro(object sender, RoutedEventArgs args) => _model.CloseIntro();
    private void ToggleRecording(object sender, RoutedEventArgs args) => Toggle();

    private void Toggle()
    {
        var value = _model.Preferences with { HasStarted = true, Paused = _model.Running };
        _model.CloseIntro();
        if (Configure(value))
        {
            Notify(value.Paused ? "已暂停。暂停期间不会记录时间和流量。" : "已开始记录，单日视图约每 5 秒更新一次。");
        }
    }

    /// <summary>仅允许已开始记录的交互式用户在网络页主动申请本次采集权限。</summary>
    private void ToggleNetwork()
    {
        if (_service == null || !_model.Running)
        {
            return;
        }

        if (_model.FlowEnabled)
        {
            _network.Stop();
        }
        else
        {
            _network.Start();
        }

        RefreshStatus();
    }

    private bool Configure(Preferences settings)
    {
        if (_service == null)
        {
            return false;
        }

        try
        {
            _service.Configure(settings);
            var followToday = _lastDay == _today;
            _model.Update(settings, _service.State, _network.Status);
            _today = Today();
            if (followToday || _lastDay > _today)
            {
                _lastDay = _today;
            }

            _alertCountdown = 0;
            UpdateCalendar();
            RefreshStatus();
            Refresh();
            return true;
        }
        catch (Exception ex) when (RecordingService.IsStorageError(ex))
        {
            RefreshStatus();
            return false;
        }
    }

    private void SaveSettings()
    {
        var settings = _model.ReadFields();
        if (settings == null)
        {
            Notify("请输入整数。空闲 1–120 分钟，起算 0–23 点，提醒 0–1440 分钟及 0–10000000 MiB。");
            return;
        }

        if (Configure(settings))
        {
            Notify("设置已保存。空闲阈值从新记录开始生效。");
        }
    }

    private void ShowDetails(AppRow row)
    {
        var rule = _model.Preferences.Rules.GetValueOrDefault(row.Key);
        var detail = new DetailsWindow(row, rule) { Owner = this };
        if (detail.ShowDialog() == true && row.CanEdit && Configure(_model.Preferences.WithRule(row.Key, detail.Rule)))
        {
            Notify("已保存应用设置。");
        }
    }

    private void HideProcess()
    {
        var key = AppKey.Normalize(_model.HideName);
        if (key == AppKey.Unknown)
        {
            Notify("请填写有效的进程短名，不要输入路径。");
            return;
        }

        SetHidden(key, true);
    }

    private void SetHidden(string key, bool hidden)
    {
        var prefs = _model.Preferences;
        var rule = prefs.Rules.GetValueOrDefault(key) ?? new AppRule();
        if (Configure(prefs.WithRule(key, rule with { Hidden = hidden })))
        {
            _model.ResetHideName();
            Notify(hidden ? "已隐藏，后续用量将合并。" : "已取消隐藏，从现在起单独记录。");
        }
    }

    private void Export()
    {
        var data = _model.Data;
        if (_model.Loading || !data.HasApps)
        {
            Notify("请等待所选时段的应用数据加载完成。");
            return;
        }

        var picker = new SaveFileDialog
        {
            Filter = "应用统计 (*.csv)|*.csv",
            FileName = $"Ttg-应用统计-{data.Period.FirstDay:yyyyMMdd}-{data.Period.LastDay:yyyyMMdd}.csv",
            Title = "导出当前区间的应用统计到新文件",
            OverwritePrompt = false
        };
        if (picker.ShowDialog(this) == true)
        {
            try
            {
                ReportExport.Save(picker.FileName, data);
                Notify("已导出当前统计快照，包含应用名称和用量。");
            }
            catch (Exception ex) when (RecordingService.IsStorageError(ex))
            {
                Notify("无法创建 CSV。请选择未使用的文件名和可写入的位置。");
            }
        }
    }

    private async void Backup()
    {
        if (_store == null || _service == null)
        {
            return;
        }

        var dialog = new SaveFileDialog
        {
            Filter = "SQLite 数据库 (*.db)|*.db",
            Title = "保存未加密的完整备份，需使用新文件名",
            FileName = $"Ttg-备份-{DateTime.Now:yyyyMMdd-HHmmss}.db",
            OverwritePrompt = false
        };
        if (dialog.ShowDialog(this) != true)
        {
            return;
        }

        try
        {
            var target = dialog.FileName;
            var store = _store;
            var service = _service;
            await Task.Run(() =>
            {
                service.SaveNow();
                store.Backup(target);
            });
            Notify("完整数据库已备份，请妥善保管文件。");
        }
        catch (Exception ex) when (RecordingService.IsStorageError(ex) || ex is ObjectDisposedException or InvalidOperationException)
        {
            Notify("备份未完成。请检查文件名、目录权限和可用空间。");
        }
    }

    private void Clear()
    {
        if (_service == null || _model.Preferences.Recording)
        {
            Notify("请先暂停记录，再清除历史。");
            return;
        }

        if (MessageBox.Show(this, "清除所有日期的时间、网络记录与提醒状态？设置和已有备份将保留。此操作无法撤销。",
            "清除 Ttg 历史", MessageBoxButton.YesNo, MessageBoxImage.Warning, MessageBoxResult.No) != MessageBoxResult.Yes)
        {
            return;
        }

        try
        {
            _service.ClearPausedHistory();
            _model.Apply(new(new(_model.Data.Period, Measurements.Empty, _model.Preferences), null, _model.Preferences));
            Refresh();
            Notify("本机历史记录已清除。");
        }
        catch (Exception ex) when (RecordingService.IsStorageError(ex) || ex is InvalidOperationException)
        {
            Notify("清除失败，请检查本地数据库状态。");
        }
    }

    private async void CheckAlerts()
    {
        var prefs = _model.Preferences;
        if (_checkingAlerts || _store == null || prefs.DailyMinutes <= 0 && prefs.DailyMegabytes <= 0)
        {
            return;
        }

        _checkingAlerts = true;
        try
        {
            var period = new ReportPeriod(_today, 1, prefs.DayStart, TimeZoneInfo.Local);
            var (time, traffic) = await Task.Run(() => _store.CheckReminders(period, prefs));
            if (!_closing && _model.Running && (time || traffic))
            {
                var message = (time ? $"今日屏幕时间已达到 {prefs.DailyMinutes} 分钟。" : "") +
                    (traffic ? $"今日整机流量已达到 {prefs.DailyMegabytes} MiB。" : "");
                _tray?.Notify(message);
                Notify(message);
            }
        }
        catch (Exception ex) when (RecordingService.IsStorageError(ex) || ex is ObjectDisposedException or InvalidOperationException)
        {
            if (!_closing)
            {
                Notify("暂时无法核对今日提醒。");
            }
        }
        finally
        {
            _checkingAlerts = false;
        }
    }
}
