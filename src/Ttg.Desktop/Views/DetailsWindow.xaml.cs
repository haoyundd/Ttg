using System.Windows;
using Ttg.Core;
using Ttg.Desktop.Presentation;

namespace Ttg.Desktop.Views;

public partial class DetailsWindow : Window
{
    internal AppRule Rule => new(Alias.Text.Trim(), Category.Text.Trim(), Private.IsChecked == true);

    internal DetailsWindow(AppRow row, AppRule? rule)
    {
        InitializeComponent();
        DataContext = row;
        Alias.Text = rule?.Label ?? "";
        Category.Text = rule?.Category ?? "";
        Private.IsChecked = rule?.Hidden ?? false;
    }

    private void Confirm(object sender, RoutedEventArgs args) => DialogResult = true;
}
