using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.Storage.Pickers;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private async Task<bool> EditAsync(string title, StackPanel fields, Func<object> request, string accept = "Save", Action? skip = null)
    {
        if (hostClosing || hostDialog) return false;
        var error = new InfoBar { Severity = InfoBarSeverity.Error, IsClosable = false, IsOpen = false };
        fields.Children.Add(error);
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, Title = title,
            PrimaryButtonText = accept, CloseButtonText = "Cancel",
            SecondaryButtonText = skip == null ? "" : "Skip",
            Content = new ScrollViewer { MaxHeight = Math.Max(220, Root.ActualHeight - 230), Content = fields }
        };
        bool saved = false, saving = false;
        async Task SaveAsync()
        {
            if (saving || saved) return;
            saving = true;
            dialog.IsPrimaryButtonEnabled = dialog.IsSecondaryButtonEnabled = false;
            try { await GraphCommandAsync(request()); saved = true; }
            catch (Exception ex)
            {
                error.Message = ex.Message;
                error.IsOpen = true;
                error.StartBringIntoView();
            }
            finally
            {
                saving = false;
                dialog.IsPrimaryButtonEnabled = dialog.IsSecondaryButtonEnabled = true;
            }
        }
        var saveKey = new KeyboardAccelerator { Key = VirtualKey.S, Modifiers = VirtualKeyModifiers.Control };
        saveKey.Invoked += async (_, args) =>
        {
            args.Handled = true;
            await SaveAsync();
            if (saved) dialog.Hide();
        };
        dialog.KeyboardAccelerators.Add(saveKey);
        dialog.Closing += (_, args) => args.Cancel = saving;
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral();
            try { await SaveAsync(); args.Cancel = !saved; }
            finally { deferral.Complete(); }
        };
        hostDialog = true;
        try { if (await dialog.ShowAsync() == ContentDialogResult.Secondary) skip?.Invoke(); }
        finally { hostDialog = false; }
        return saved;
    }

    private async Task ChooseFilesAsync()
    {
        var picker = new FileOpenPicker();
        WinRT.Interop.InitializeWithWindow.Initialize(picker, Hwnd);
        picker.FileTypeFilter.Add("*");
        var files = await picker.PickMultipleFilesAsync();
        if (files.Count > 0) await ReviewFilesAsync(files.Select(f => f.Path).ToArray());
    }

    private async Task ReviewFilesAsync(string[] inputs)
    {
        if (hostDialog || graphActions > 0) return;
        graphActions++;
        try
        {
            var drafts = await CallAsync(new { op = "drafts", paths = inputs });
            if (kinds.Length == 0) await LoadNodesAsync();
            int index = 0, added = 0;
            foreach (var draft in drafts.EnumerateArray())
            {
                if (hostClosing) break;
                bool skipped = false;
                bool saved = await EditNodeAsync(null, draft: draft, step: $"{++index} of {inputs.Length}", skip: () => skipped = true);
                if (saved) added++;
                else if (!skipped) break;
            }
            if (added > 0) { ResetFilters(); GoTo(0); }
            Notify($"Saved {added} of {inputs.Length} references. Originals were not changed.");
        }
        finally { graphActions--; }
    }

    private async Task<bool> EditNodeAsync(JsonElement? item, ulong? source = null, JsonElement? draft = null, string? step = null, Action? skip = null)
    {
        string Value(string key) => (item ?? draft) is JsonElement data && data.TryGetProperty(key, out var field) ? field.ToString() : "";
        ulong id = item is JsonElement existing ? U(existing, "id") : 0;
        string[] options = draft == null ? kinds : ["File", "Folder", "PDF page"];
        var kind = new ComboBox { Header = "Kind", ItemsSource = options, HorizontalAlignment = HorizontalAlignment.Stretch };
        kind.SelectedIndex = Math.Max(0, Array.IndexOf(options, Value("kind")));
        var name = new TextBox { Header = "Title", Text = Value("title"), PlaceholderText = "Leave blank to use the reference or first line", MaxLength = 320 };
        var location = new TextBox { Header = "Location", Text = Value("location"), MaxLength = 8192, IsSpellCheckEnabled = false };
        var page = new TextBox { Header = "PDF page", Text = item is null ? "1" : Value("number"), MaxLength = 6, Width = 110 };
        var notes = new TextBox
        {
            Header = "Notes", AcceptsReturn = true, Text = Value("notes"), MinHeight = 100, MaxHeight = 200,
            TextWrapping = TextWrapping.Wrap, IsTextPredictionEnabled = false
        };
        var tags = new TextBox
        {
            Header = "Tags", PlaceholderText = "Separate tags with commas",
            Text = item is JsonElement n ? string.Join(", ", n.GetProperty("tags").EnumerateArray().Select(t => t.ToString())) : ""
        };
        var relation = new TextBox { Header = $"Relationship from #{source}", Text = "Related to", MaxLength = 96 };
        var pickError = new TextBlock { TextWrapping = TextWrapping.Wrap, Visibility = Visibility.Collapsed };
        var browse = ActionButton("Browse…", async () =>
        {
            var selected = kind.SelectedItem as string;
            string? path = selected switch
            {
                "Folder" => await OpenFolderAsync(),
                "PDF page" => await OpenFileAsync(".pdf"),
                _ => await OpenFileAsync()
            };
            if (path == null) return;
            try
            {
                var picked = await CallAsync(new { op = "picked", location = path });
                location.Text = S(picked, "location");
                if (selected != "File") kind.SelectedItem = S(picked, "kind");
                pickError.Visibility = Visibility.Collapsed;
            }
            catch (PreviewException ex) { pickError.Text = ex.Message; pickError.Visibility = Visibility.Visible; }
        });
        browse.VerticalAlignment = VerticalAlignment.Bottom;
        var path = WithAction(location, browse);
        void UpdateKind()
        {
            var selected = kind.SelectedItem as string;
            page.Visibility = ShowIf(selected == "PDF page");
            path.Visibility = ShowIf(selected != "Note");
            browse.Visibility = ShowIf(selected is "File" or "Folder" or "PDF page");
            pickError.Visibility = Visibility.Collapsed;
            location.Header = selected switch
            {
                "Web link" => "Full HTTP or HTTPS address",
                "Email" => "Single address or HTTPS message link",
                _ => "Full local drive path"
            };
        }
        kind.SelectionChanged += (_, _) => UpdateKind();
        UpdateKind();
        var fields = new StackPanel { Spacing = 10 };
        if (source.HasValue) fields.Children.Add(relation);
        foreach (var control in new FrameworkElement[] { WithAction(kind, page), name, path, pickError, notes, tags })
            fields.Children.Add(control);
        fields.Children.Add(Hint("Stored locally without encryption. Don’t include secrets."));
        bool saved = await EditAsync(draft != null ? $"Review reference · {step}" : item.HasValue ? "Edit node" : source.HasValue ? "New linked node" : "New node", fields,
            () => new
            {
                op = "node", id, source, fromBatch = draft != null, kind = kind.SelectedItem, location = location.Text, title = name.Text,
                number = uint.TryParse(page.Text, out var number) ? number : 0,
                notes = notes.Text, tags = tags.Text, relation = relation.Text
            }, skip: skip);
        if (saved && draft == null) { ResetFilters(); GoTo(0); }
        return saved;
    }

    private async Task<ComboBox> EndpointsAsync(StackPanel panel, string title, ulong initial)
    {
        var query = new TextBox { Header = title, PlaceholderText = "Narrow by title, tag or #ID", MaxLength = 512 };
        var picker = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch, PlaceholderText = "Select a node" };
        AutomationProperties.SetName(picker, title);
        int generation = 0, pageIndex = 0;
        var range = new PageRange("");
        async Task SearchAsync(ulong selected)
        {
            int ticket = ++generation;
            picker.Items.Clear();
            var data = await CallAsync(new { op = "nodes", query = query.Text, focus = selected, pageIndex });
            if (ticket != generation) return;
            foreach (var node in data.GetProperty("items").EnumerateArray())
            {
                ulong id = U(node, "id");
                string label = $"#{id}  {S(node, "title")}";
                var option = new ComboBoxItem { Content = label, Tag = id };
                ToolTipService.SetToolTip(option, label);
                picker.Items.Add(option);
                if (id == selected) picker.SelectedItem = option;
            }
            picker.PlaceholderText = I(data, "total") == 0 ? "No matching nodes" : "Select a node";
            int start = I(data, "start");
            pageIndex = start / 100;
            range.Update(start, picker.Items.Count, I(data, "total"));
        }
        await SearchAsync(initial);
        query.TextChanged += async (_, _) => { pageIndex = 0; await GuardAsync(() => SearchAsync(0)); };
        var paging = Pager(range, delta => { pageIndex = Math.Max(0, pageIndex + delta); return SearchAsync(0); });
        panel.Children.Add(new StackPanel { Spacing = 6, Children = { query, picker, paging } });
        return picker;
    }

    private async Task ChooseMapNodeAsync()
    {
        if (hostDialog) return;
        var panel = new StackPanel { Spacing = 10 };
        var picker = await EndpointsAsync(panel, "Find a node", focus);
        if (hostDialog || hostClosing) return;
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, Title = "Map focus", Content = panel,
            PrimaryButtonText = "Show connections", IsPrimaryButtonEnabled = picker.SelectedItem != null, CloseButtonText = "Cancel"
        };
        picker.SelectionChanged += (_, _) => dialog.IsPrimaryButtonEnabled = picker.SelectedItem != null;
        hostDialog = true;
        try
        {
            if (await dialog.ShowAsync() != ContentDialogResult.Primary || picker.SelectedItem is not ComboBoxItem { Tag: ulong id }) return;
            if (id != focus && focus != 0) mapHistory.Push(focus);
            focus = id;
            await LoadMapAsync();
        }
        finally { hostDialog = false; }
    }

    private async Task EditLinkAsync(JsonElement? edge)
    {
        var panel = new StackPanel { Spacing = 8 };
        ulong Endpoint(string key) => edge.HasValue ? U(edge.Value, key) : 0;
        var from = await EndpointsAsync(panel, "Source", edge.HasValue ? Endpoint("from") : focus);
        if (from.Items.Count < 2)
        {
            var counts = await CallAsync(new { op = "nodes" });
            if (I(counts, "total") < 2)
            {
                Notify("Create a second node or choose New linked node first.");
                return;
            }
        }
        var relation = new TextBox
        {
            Header = "Relationship →", MaxLength = 96,
            Text = edge.HasValue ? S(edge.Value, "relation") : "Related to"
        };
        panel.Children.Add(relation);
        if (relations.Length > 0)
        {
            var suggestions = new ComboBox
            {
                ItemsSource = relations, PlaceholderText = "Reuse a relationship type", HorizontalAlignment = HorizontalAlignment.Stretch
            };
            AutomationProperties.SetName(suggestions, "Reuse relationship");
            suggestions.SelectionChanged += (_, _) => relation.Text = suggestions.SelectedItem?.ToString() ?? relation.Text;
            panel.Children.Add(suggestions);
        }
        var to = await EndpointsAsync(panel, "Target", Endpoint("to"));
        if (!await EditAsync(edge.HasValue ? "Edit link" : "New link", panel, () => new
        {
            op = "link", id = Endpoint("id"), from = (from.SelectedItem as ComboBoxItem)?.Tag,
            to = (to.SelectedItem as ComboBoxItem)?.Tag, relation = relation.Text
        })) return;
        if (hostIndex == 2) await FindLinksAsync();
        else if (hostIndex == 1) { await LoadNodesAsync(focus); await LoadMapAsync(); }
        else await LoadNodesAsync(focus);
    }

    private async Task RelinkAsync(JsonElement node)
    {
        string? path = S(node, "kind") switch
        {
            "Folder" => await OpenFolderAsync(),
            "PDF page" => await OpenFileAsync(".pdf"),
            _ => await OpenFileAsync()
        };
        if (path is null) return;
        int related = I(node, "related");
        var group = new CheckBox { Content = $"Also remap {related} related references", Visibility = ShowIf(related > 0) };
        var panel = new StackPanel
        {
            Spacing = 8, Children = {
                Caption("Current location"), RustyUi.Inset(Body(S(node, "location"))),
                Caption("Replacement"), RustyUi.Inset(Body(path)), group,
                Hint("Only the selected replacement is checked. Run Check files afterward to verify any remapped descendants.")
            }
        };
        if (await EditAsync("Update reference?", panel, () => new
        {
            op = "relink", id = U(node, "id"), location = path, group = group.IsChecked == true
        }, "Update path")) await LoadNodesAsync(focus);
    }

    private async Task RemoveNodeAsync(JsonElement node)
    {
        int count = I(node, "incomingCount") + I(node, "outgoingCount");
        if (!await ConfirmAsync("Remove this node?", $"Remove {S(node, "title")} and its {count} attached links? Referenced files remain untouched.", "Remove")) return;
        await GraphCommandAsync(new { op = "removeNode", id = U(node, "id") });
        focus = 0;
        mapHistory.Clear();
        await LoadNodesAsync();
    }

    private async Task RemoveLinkAsync(JsonElement link)
    {
        if (!await ConfirmAsync("Remove this link?", $"{S(link, "source")}  →  {S(link, "relation")}  →  {S(link, "target")}\nBoth nodes will be kept.", "Remove")) return;
        await GraphCommandAsync(new { op = "removeLink", id = U(link, "id") });
        await LoadLinksAsync();
    }

    private async Task NameCollectionAsync(string? existing)
    {
        var name = new TextBox { Header = "Collection name", Text = existing ?? "", MaxLength = 144 };
        bool saved = await EditAsync(existing == null ? "Create and switch" : "Rename collection",
            new StackPanel { Spacing = 10, Children = { name } },
            () => new { op = existing == null ? "create" : "rename", name = name.Text });
        if (saved) await LoadCollectionsAsync();
    }
}
