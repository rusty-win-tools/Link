using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly TextBox nodeQuery = new() { PlaceholderText = "Search notes, paths, tags or #ID", MaxLength = 512 };
    private readonly ComboBox filterKind = new() { MinWidth = 104 };
    private readonly ComboBox filterType = new() { MaxWidth = 155 };
    private readonly CheckBox needsAttention = new() { Content = "Needs attention" };
    private readonly TextBlock matchCount = Caption("Opening local library…");
    private readonly ListView nodes = new();
    private readonly StackPanel details = new() { Spacing = 12 };
    private readonly StackPanel map = new() { Spacing = 14 };
    private readonly Stack<ulong> mapHistory = new();
    private readonly TextBox linkQuery = new() { PlaceholderText = "Search both endpoints and relationship", MaxLength = 512 };
    private readonly TextBlock linkCount = Caption("Loading links…");
    private readonly CheckBox currentOnly = new() { Content = "Focused node only" };
    private readonly ComboBox linkType = new() { MaxWidth = 200 };
    private readonly ComboBox mapType = new() { MaxWidth = 170 };
    private readonly ListView links = new();
    private readonly StackPanel collections = new() { Spacing = 10 };
    private readonly DispatcherTimer debounce = new() { Interval = TimeSpan.FromMilliseconds(220) };
    private string[] kinds = [], relations = [];
    private int nodePage, linkPage, nodeTicket, detailTicket, linkTicket, mapTicket, graphActions;
    private ulong collection, revision, focus;
    private bool populating;

    private static string S(JsonElement obj, string key) => obj.GetProperty(key).ToString();
    private static ulong U(JsonElement obj, string key) => obj.GetProperty(key).GetUInt64();
    private static int I(JsonElement obj, string key) => obj.GetProperty(key).GetInt32();
    private static TextBlock Body(string text) => new() { Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
    private static StackPanel Bar(params FrameworkElement[] items)
    {
        var panel = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        foreach (var item in items) panel.Children.Add(item);
        return panel;
    }

    private static Grid Panel(FrameworkElement controls, FrameworkElement body)
    {
        var grid = new Grid { RowSpacing = 10 };
        grid.RowDefinitions.Add(new() { Height = GridLength.Auto });
        grid.RowDefinitions.Add(new());
        grid.Children.Add(controls);
        Grid.SetRow(body, 1);
        grid.Children.Add(body);
        return grid;
    }

    private static Grid Columns(params FrameworkElement[] children)
    {
        var grid = new Grid { ColumnSpacing = 14 };
        for (int i = 0; i < children.Length; i++)
        {
            grid.ColumnDefinitions.Add(new());
            Grid.SetColumn(children[i], i);
            grid.Children.Add(children[i]);
        }
        return grid;
    }

    private Button SmallAction(string glyph, string description, Func<Task> run)
    {
        var button = IconButton(glyph, description);
        button.Click += async (_, _) => await GuardAsync(run);
        return button;
    }

    private Grid Pager(TextBlock label, Func<int, Task> move) =>
        Row(SmallAction("\uE76B", "Previous results", () => move(-1)), label, SmallAction("\uE76C", "Next results", () => move(1)));

    private void BuildPages()
    {
        CanClosePreviewAsync = () => Task.FromResult(graphActions == 0);
        ReceivePathsAsync = ReviewFilesAsync;
        Root.AllowDrop = true;
        Root.DragOver += (_, e) =>
        {
            if (!hostDialog && graphActions == 0 && e.DataView.Contains(StandardDataFormats.StorageItems)) e.AcceptedOperation = DataPackageOperation.Copy;
        };
        Root.Drop += async (_, e) =>
        {
            if (hostDialog || graphActions != 0 || !e.DataView.Contains(StandardDataFormats.StorageItems)) return;
            var deferral = e.GetDeferral();
            try { await GuardAsync(async () => await ReviewFilesAsync((await e.DataView.GetStorageItemsAsync()).Select(i => i.Path).ToArray())); }
            finally { deferral.Complete(); }
        };
        AutomationProperties.SetName(mapType, "Map relationship type");
        AutomationProperties.SetName(linkType, "Link relationship type");
        AutomationProperties.SetName(nodeQuery, "Search library");
        AutomationProperties.SetName(filterKind, "Resource kind");
        AutomationProperties.SetName(filterType, "Relationship type");
        AutomationProperties.SetName(nodes, "Matching nodes");
        AutomationProperties.SetName(linkQuery, "Search links");
        AutomationProperties.SetName(links, "Directed relationships");
        matchCount.VerticalAlignment = linkCount.VerticalAlignment = VerticalAlignment.Center;
        var filters = new StackPanel
        {
            Spacing = 6,
            Children = {
                Row(new FontIcon { Glyph = "\uE721", FontSize = 16 }, nodeQuery, filterKind),
                Bar(filterType, needsAttention),
                Bar(ActionButton("Add files…", ChooseFilesAsync), ActionButton("Folder…", async () =>
                {
                    if (await OpenFolderAsync() is string folder) await ReviewFilesAsync([folder]);
                })),
                Pager(matchCount, delta => { nodePage = Math.Max(0, nodePage + delta); return LoadNodesAsync(); })
            }
        };
        AddPage("Library", "\uE8F1", Columns(Panel(filters, nodes), new ScrollViewer { Content = Card(details) }),
            () => LoadNodesAsync(focus), Bar(ActionButton("Check files", CheckAsync),
                ActionButton("New link", () => EditLinkAsync(null)), ActionButton("New node", () => EditNodeAsync(null), true)));
        AddPage("Map", "\uE968", new ScrollViewer { Content = map }, () => LoadMapAsync(), Bar(
            mapType, ActionButton("Back", BackAsync), ActionButton("Choose node", ChooseMapNodeAsync)));
        var linkFilters = new StackPanel
        {
            Spacing = 8,
            Children = {
                Row(new FontIcon { Glyph = "\uE721", FontSize = 16 }, linkQuery, Bar(linkType, currentOnly)),
                Pager(linkCount, delta => { linkPage = Math.Max(0, linkPage + delta); return LoadLinksAsync(); })
            }
        };
        AddPage("Links", "\uE71B", Panel(linkFilters, links), LoadLinksAsync,
            ActionButton("New link", () => EditLinkAsync(null), true));
        AddPage("Collections", "\uE8B7", new ScrollViewer { Content = collections }, LoadCollectionsAsync,
            ActionButton("Create collection", () => NameCollectionAsync(null), true));
        AddAccelerator(VirtualKey.N, VirtualKeyModifiers.Control, async () => await GuardAsync(() => EditNodeAsync(null)));
        AddAccelerator(VirtualKey.O, VirtualKeyModifiers.Control, async () => await GuardAsync(ChooseFilesAsync));
        AddAccelerator(VirtualKey.K, VirtualKeyModifiers.Control, async () => await GuardAsync(() => EditLinkAsync(null)));
        AddAccelerator(VirtualKey.M, VirtualKeyModifiers.Control, () => GoTo(1));
        AddAccelerator(VirtualKey.Left, VirtualKeyModifiers.Menu, async () => await GuardAsync(BackAsync));
        AddAccelerator(VirtualKey.F, VirtualKeyModifiers.Control, () =>
        {
            if (hostIndex != 2 && hostIndex != 0) GoTo(0);
            var query = hostIndex == 2 ? linkQuery : nodeQuery;
            query.Focus(FocusState.Keyboard);
            query.SelectAll();
        });

        debounce.Tick += async (_, _) =>
        {
            debounce.Stop();
            if (nodeQuery.IsLoaded && hostIndex == 0) await GuardAsync(FindNodesAsync);
            if (hostIndex == 2) await GuardAsync(FindLinksAsync);
        };
        void Search()
        {
            if (populating) return;
            debounce.Stop();
            debounce.Start();
        }
        nodeQuery.TextChanged += (_, _) => Search();
        linkQuery.TextChanged += (_, _) => Search();
        filterKind.SelectionChanged += (_, _) => Search();
        filterType.SelectionChanged += (_, _) => Search();
        linkType.SelectionChanged += (_, _) => Search();
        mapType.SelectionChanged += async (_, _) => { if (!populating && hostIndex == 1) await GuardAsync(() => LoadMapAsync()); };
        needsAttention.Click += (_, _) => Search();
        currentOnly.Click += (_, _) => Search();
        nodes.SelectionChanged += async (_, _) =>
        {
            if (populating || nodes.SelectedItem is not ListViewItem { Tag: ulong id }) return;
            focus = id;
            mapHistory.Clear();
            await GuardAsync(() => ShowDetailsAsync());
        };
    }

    private async Task BackAsync()
    {
        if (hostIndex == 1 && mapHistory.TryPop(out var previous)) { focus = previous; await LoadMapAsync(); }
        else GoTo(0);
    }

    private void FillTypes(ComboBox box)
    {
        var selected = box.SelectedIndex > 0 ? box.SelectedItem as string : null;
        box.ItemsSource = new[] { "All links" }.Concat(relations).ToArray();
        box.SelectedIndex = Array.IndexOf(relations, selected) + 1;
    }

    private async Task<JsonElement> GraphCommandAsync(object request)
    {
        var args = JsonSerializer.SerializeToNode(request)?.AsObject() ?? throw new InvalidOperationException("Missing request.");
        args["collection"] = collection;
        args["revision"] = revision;
        JsonElement response;
        graphActions++;
        try { response = await CallAsync(args); }
        finally { graphActions--; }
        if (response.ValueKind == JsonValueKind.Object && response.TryGetProperty("revision", out var stamp))
        {
            revision = stamp.GetUInt64();
            ulong next = U(response, "collection");
            if (next != collection)
            {
                focus = 0;
                mapHistory.Clear();
                ResetFilters();
                linkQuery.Text = "";
                currentOnly.IsChecked = false;
                linkPage = 0;
            }
            collection = next;
            if (response.TryGetProperty("focus", out var selected) && selected.ValueKind == JsonValueKind.Number) focus = selected.GetUInt64();
        }
        return response;
    }

    private void ResetFilters()
    {
        populating = true;
        nodeQuery.Text = "";
        needsAttention.IsChecked = false;
        filterKind.SelectedIndex = filterType.SelectedIndex = 0;
        nodePage = 0;
        populating = false;
    }

    private Task FindNodesAsync() { nodePage = 0; return LoadNodesAsync(); }
    private Task FindLinksAsync() { linkPage = 0; return LoadLinksAsync(); }

    private async Task LoadNodesAsync(ulong prefer = 0)
    {
        int ticket = ++nodeTicket;
        string? kind = filterKind.SelectedIndex > 0 ? filterKind.SelectedItem as string : null;
        string? relation = filterType.SelectedIndex > 0 ? filterType.SelectedItem as string : null;
        var data = await CallAsync(new { op = "nodes", query = nodeQuery.Text, kind, relation, pageIndex = nodePage,
            problems = needsAttention.IsChecked == true, focus = prefer });
        if (ticket != nodeTicket || U(data, "revision") < revision) return;
        populating = true;
        try
        {
            collection = U(data, "collection");
            revision = U(data, "revision");
            kinds = data.GetProperty("kinds").EnumerateArray().Select(t => t.ToString()).ToArray();
            relations = data.GetProperty("relations").EnumerateArray().Select(t => t.ToString()).ToArray();
            filterKind.ItemsSource = new[] { "All kinds" }.Concat(kinds).ToArray();
            filterKind.SelectedIndex = Array.IndexOf(kinds, kind) + 1;
            filterType.ItemsSource = new[] { "All links" }.Concat(relations).ToArray();
            filterType.SelectedIndex = Array.IndexOf(relations, relation) + 1;
            FillTypes(mapType);
            FillTypes(linkType);
            nodes.Items.Clear();
            int start = I(data, "start"), total = I(data, "total");
            nodePage = start / 100;
            int index = 0;
            foreach (var item in data.GetProperty("items").EnumerateArray())
            {
                ulong key = U(item, "id");
                if (key == focus) index = nodes.Items.Count;
                string caption = $"{S(item, "kind")}   ·   #{key}   ·   {I(item, "links")} links";
                var line = new StackPanel { Spacing = 3, Margin = new Thickness(0, 8, 0, 8) };
                line.Children.Add(Label(S(item, "title")));
                line.Children.Add(Caption(caption));
                bool problem = item.GetProperty("problem").GetBoolean();
                var row = new ListViewItem { Tag = key, HorizontalContentAlignment = HorizontalAlignment.Stretch, Content =
                    Row(new FontIcon { Glyph = problem ? "\uE7BA" : "\uE8A5", FontSize = 17 }, line,
                        new FontIcon { Glyph = "\uE76C", FontSize = 12 }) };
                AutomationProperties.SetName(row, $"{S(item, "title")}, {caption}");
                nodes.Items.Add(row);
            }
            if (nodes.Items.Count != 0)
            {
                nodes.SelectedIndex = index;
                nodes.ScrollIntoView(nodes.SelectedItem);
                if (nodes.SelectedItem is ListViewItem { Tag: ulong id }) focus = id;
            }
            else focus = 0;
            string range = total == 0 ? "No matches" : $"{start + 1}–{start + nodes.Items.Count} of {total}";
            matchCount.Text = $"{S(data, "name")}   ·   {range}";
        }
        finally { populating = false; }
        await ShowDetailsAsync();
    }

    private async Task ShowDetailsAsync(int page = 0)
    {
        int ticket = ++detailTicket;
        details.Children.Clear();
        if (focus == 0)
        {
            details.Children.Add(Heading("No nodes to show"));
            details.Children.Add(Body(needsAttention.IsChecked == true
                ? "Use Check files to test the current collection. Only paths with problems appear here."
                : "Create a note, document reference or web link with New node, or clear the filters."));
            details.Children.Add(Body("Notes and references are stored locally without encryption. Don't include secrets."));
            return;
        }
        details.Children.Add(Caption("Loading connections…"));
        ulong id = focus;
        var node = await CallAsync(new { op = "detail", id, pageIndex = page });
        if (ticket != detailTicket || focus != id) return;
        string kind = S(node, "kind"), notes = S(node, "notes");
        details.Children.Clear();
        details.Children.Add(Caption($"{S(node, "label")}   ·   #{id}"));
        var title = Heading(S(node, "title"));
        title.TextWrapping = TextWrapping.Wrap;
        details.Children.Add(title);
        details.Children.Add(Bar(ActionButton("Edit", () => EditNodeAsync(node)), ActionButton("Map", () =>
        {
            mapHistory.Clear();
            GoTo(1);
            return Task.CompletedTask;
        }), ActionButton("Remove", () => RemoveNodeAsync(node))));
        if (S(node, "location").Length > 0) details.Children.Add(Body(S(node, "location")));
        if (S(node, "health").Length > 0) details.Children.Add(Body(S(node, "health")));
        if (S(node, "open") is { Length: > 0 } open)
            details.Children.Add(ActionButton(open, () => OpenNodeAsync(id, "open"), true));
        if (kind is "File" or "PDF page" or "Folder")
        {
            var actions = Bar(ActionButton("Relink…", () => RelinkAsync(node)));
            if (kind != "Folder") actions.Children.Add(ActionButton("Containing folder…", () => OpenNodeAsync(id, "parent")));
            details.Children.Add(actions);
            if (kind == "PDF page") details.Children.Add(ActionButton("Open whole PDF…", () => OpenNodeAsync(id, "whole")));
        }
        foreach (var tag in node.GetProperty("tags").EnumerateArray())
        {
            string text = tag.ToString();
            details.Children.Add(ActionButton($"#{text}", () =>
            {
                ResetFilters();
                nodeQuery.Text = text;
                return Task.CompletedTask;
            }));
        }
        if (notes.Length > 0)
        {
            details.Children.Add(new ScrollViewer { MaxHeight = 230, Content = Body(notes) });
            details.Children.Add(ActionButton("Copy notes", () => CopyNotesAsync(notes)));
        }
        details.Children.Add(Bar(ActionButton("New linked node", () => EditNodeAsync(null, id)), ActionButton("New link", () => EditLinkAsync(null))));
        AddNeighbors(details, node, false, false);
        AddNeighbors(details, node, true, false);
        if (I(node, "pages") > 1) details.Children.Add(NeighborPager(node, p => ShowDetailsAsync(p)));
    }

    private Grid NeighborPager(JsonElement node, Func<int, Task> change)
    {
        int page = I(node, "start") / 5, pages = I(node, "pages");
        return Pager(Caption($"Connections · {page + 1} of {pages}"), delta => change(Math.Clamp(page + delta, 0, pages - 1)));
    }

    private void AddNeighbors(StackPanel panel, JsonElement node, bool incoming, bool onMap)
    {
        string key = incoming ? "incoming" : "outgoing";
        int count = I(node, key + "Count");
        panel.Children.Add(Heading($"{(incoming ? "Backlinks" : "Outgoing")} · {count}"));
        foreach (var edge in node.GetProperty(key).EnumerateArray())
        {
            ulong id = U(edge, incoming ? "from" : "to");
            string label = $"{S(edge, "relation")}  →  {S(edge, incoming ? "source" : "target")}  #{id}";
            if (incoming) label = $"{S(edge, "source")}  #{id}  →  {S(edge, "relation")}";
            var visit = ActionButton(label, async () =>
            {
                if (onMap)
                {
                    mapHistory.Push(focus);
                    focus = id;
                    await LoadMapAsync();
                }
                else
                {
                    ResetFilters();
                    focus = id;
                    await LoadNodesAsync(id);
                }
            });
            visit.Content = new TextBlock { Text = label, TextWrapping = TextWrapping.Wrap };
            visit.HorizontalAlignment = HorizontalAlignment.Stretch;
            visit.HorizontalContentAlignment = HorizontalAlignment.Left;
            if (onMap) panel.Children.Add(visit);
            else panel.Children.Add(Row(new Grid(), visit, SmallAction("\uE70F", "Edit link", () => EditLinkAsync(edge))));
        }
    }

    private async Task LoadMapAsync(int page = 0)
    {
        int ticket = ++mapTicket;
        map.Children.Clear();
        if (focus == 0)
        {
            map.Children.Add(Card(Body("Choose a node in Library to explore its incoming and outgoing connections.")));
            return;
        }
        map.Children.Add(Caption("Reading neighborhood…"));
        ulong id = focus;
        string? relation = mapType.SelectedIndex > 0 ? mapType.SelectedItem as string : null;
        var node = await CallAsync(new { op = "detail", id, pageIndex = page, relation });
        if (ticket != mapTicket || focus != id) return;
        map.Children.Clear();
        var inbound = new StackPanel { Spacing = 10 };
        var outbound = new StackPanel { Spacing = 10 };
        var center = new StackPanel { Spacing = 10 };
        center.Children.Add(Caption($"Focus · {S(node, "label")}  #{id}"));
        var heading = Heading(S(node, "title"));
        heading.TextWrapping = TextWrapping.Wrap;
        center.Children.Add(heading);
        center.Children.Add(ActionButton("View details", () => { ResetFilters(); GoTo(0); return Task.CompletedTask; }, true));
        center.Children.Add(ActionButton("Link a new node", () => EditNodeAsync(null, id)));
        AddNeighbors(inbound, node, true, true);
        AddNeighbors(outbound, node, false, true);
        map.Children.Add(Caption("Choose a neighboring node to follow its connections. Back returns to the previous focus."));
        map.Children.Add(Columns(Card(inbound), Card(center), Card(outbound)));
        if (I(node, "pages") > 1) map.Children.Add(NeighborPager(node, p => LoadMapAsync(p)));
    }

    private async Task LoadLinksAsync()
    {
        int ticket = ++linkTicket;
        ulong? only = currentOnly.IsChecked == true ? focus : null;
        string? relation = linkType.SelectedIndex > 0 ? linkType.SelectedItem as string : null;
        var data = await CallAsync(new { op = "links", query = linkQuery.Text, pageIndex = linkPage, focus = only, relation });
        if (ticket != linkTicket) return;
        populating = true;
        relations = data.GetProperty("relations").EnumerateArray().Select(t => t.ToString()).ToArray();
        FillTypes(linkType);
        FillTypes(mapType);
        populating = false;
        if (relation != null && linkType.SelectedIndex == 0) { await FindLinksAsync(); return; }
        links.Items.Clear();
        int start = I(data, "start"), count = I(data, "total");
        linkPage = start / 100;
        foreach (var edge in data.GetProperty("items").EnumerateArray())
        {
            string source = $"{S(edge, "source")}  #{U(edge, "from")}";
            string target = $"{S(edge, "target")}  #{U(edge, "to")}";
            var endpoints = new StackPanel { Spacing = 3, Margin = new Thickness(0, 7, 0, 7) };
            endpoints.Children.Add(Label($"{source}  →  {target}"));
            endpoints.Children.Add(Caption(S(edge, "relation")));
            links.Items.Add(new ListViewItem
            {
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
                Content = Row(new FontIcon { Glyph = "\uE71B", FontSize = 17 }, endpoints,
                    Bar(ActionButton("Edit", () => EditLinkAsync(edge)), ActionButton("Remove", () => RemoveLinkAsync(edge))))
            });
        }
        linkCount.Text = count == 0 ? "No matching links. Connect two nodes with New link." : $"{start + 1}–{start + links.Items.Count} of {count} directed links";
    }

    private async Task LoadCollectionsAsync()
    {
        collections.Children.Clear();
        collections.Children.Add(Body("Each collection has its own nodes and links. This preview saves notes and references unencrypted on this PC."));
        var data = await CallAsync(new { op = "collections" });
        collection = U(data, "active");
        revision = U(data, "revision");
        foreach (var item in data.GetProperty("items").EnumerateArray())
        {
            ulong id = U(item, "id");
            string name = S(item, "name");
            bool active = id == collection;
            var caption = new StackPanel { Spacing = 5 };
            caption.Children.Add(Label(name));
            caption.Children.Add(Caption($"{I(item, "nodes")} nodes  ·  {I(item, "links")} links{(active ? "  ·  Active" : "")}"));
            var actions = active ? Bar(ActionButton("Rename", () => NameCollectionAsync(name)), ActionButton("Remove", async () =>
            {
                if (!await ConfirmAsync("Remove this collection?", $"Permanently discard every node and link in {name}. Referenced files remain untouched.", "Remove")) return;
                await GraphCommandAsync(new { op = "removeCollection" });
                await LoadCollectionsAsync();
            })) : Bar(ActionButton("Switch", async () =>
            {
                await GraphCommandAsync(new { op = "activate", id });
                GoTo(0);
            }));
            collections.Children.Add(Card(Row(new FontIcon { Glyph = active ? "\uE73E" : "\uE8B7" }, caption, actions)));
        }
    }

    private async Task CheckAsync()
    {
        Notify("Checking local paths in the active collection…");
        var result = await GraphCommandAsync(new { op = "check" });
        await LoadNodesAsync(focus);
        Notify($"Checked {I(result, "count")} references. {I(result, "errors")} need attention.");
    }

    private async Task OpenNodeAsync(ulong id, string intent)
    {
        var preview = await GraphCommandAsync(new { op = "preview", id, intent });
        string message = $"{S(preview, "description")}.\n\n{S(preview, "address")}";
        if (S(preview, "program") is { Length: > 0 } program) message += $"\n\nUsing: {program}";
        if (!await ConfirmAsync("Open outside Link?", message + "\n\nContinue only if you trust this target.", "Open once"))
        {
            await CallAsync(new { op = "cancel" });
            return;
        }
        await GraphCommandAsync(new { op = "open", ticket = U(preview, "ticket"), confirmed = true });
        Notify("Open request sent.");
    }

    private Task CopyNotesAsync(string text)
    {
        var data = new DataPackage();
        data.SetText(text);
        if (!Clipboard.SetContentWithOptions(data, new ClipboardContentOptions { IsAllowedInHistory = false, IsRoamable = false }))
            throw new InvalidOperationException("Clipboard unavailable. Try again.");
        Clipboard.Flush();
        Notify("Notes copied.", InfoBarSeverity.Success);
        return Task.CompletedTask;
    }

    partial void OnPreviewClosed() => debounce.Stop();
}
