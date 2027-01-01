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
    private readonly PageRange nodeRange = new("Opening local library…");
    private readonly ListView nodes = new();
    private readonly StackPanel details = new() { Spacing = 10 };
    private readonly ScrollViewer inspector = new();
    private readonly Border libraryBody = new();
    private Grid? librarySplit;
    private readonly StackPanel map = new() { Spacing = 12 };
    private readonly Stack<ulong> mapHistory = new();
    private readonly TextBox linkQuery = new() { PlaceholderText = "Search both endpoints and relationship", MaxLength = 512 };
    private readonly PageRange linkRange = new("Loading links…");
    private readonly CheckBox currentOnly = new() { Content = "Focused node only" };
    private readonly ComboBox linkType = new() { MaxWidth = 200 };
    private readonly ComboBox mapType = new() { MaxWidth = 170 };
    private readonly ListView links = new();
    private readonly Border linkEmpty = new();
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
    private static TextBlock Hint(string text)
    {
        var hint = Caption(text);
        hint.TextWrapping = TextWrapping.Wrap;
        return hint;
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

    private static Grid WithAction(FrameworkElement body, FrameworkElement actions, double? width = null)
    {
        var grid = new Grid { ColumnSpacing = 8 };
        grid.ColumnDefinitions.Add(new());
        grid.ColumnDefinitions.Add(new() { Width = width.HasValue ? new GridLength(width.Value) : GridLength.Auto });
        Grid.SetColumn(actions, 1);
        grid.Children.Add(body);
        grid.Children.Add(actions);
        return grid;
    }

    private Button SmallAction(string glyph, string description, Func<Task> run)
    {
        var button = IconButton(glyph, description);
        button.Click += async (_, _) => await GuardAsync(run);
        return button;
    }

    private sealed class PageRange(string text)
    {
        internal readonly TextBlock Label = RustyUi.Cell(text, muted: true);
        internal readonly Button Previous = IconButton("\uE76B", "Previous results");
        internal readonly Button Next = IconButton("\uE76C", "Next results");

        internal void Update(int start, int size, int total, string? prefix = null)
        {
            string range = total == 0 ? "No matches" : $"{start + 1:N0}–{start + size:N0} of {total:N0}";
            Label.Text = prefix == null ? range : $"{prefix}  ·  {range}";
            Previous.IsEnabled = start > 0;
            Next.IsEnabled = start + size < total;
            Previous.Visibility = Next.Visibility = ShowIf(Previous.IsEnabled || Next.IsEnabled);
        }
    }

    private Grid Pager(PageRange range, Func<int, Task> move)
    {
        range.Previous.Click += async (_, _) => await GuardAsync(() => move(-1));
        range.Next.Click += async (_, _) => await GuardAsync(() => move(1));
        var buttons = RustyUi.Toolbar(range.Previous, range.Next);
        return WithAction(range.Label, buttons);
    }

    private ScrollViewer LibraryPage()
    {
        var paths = RustyUi.Toolbar(ActionButton("Add files…", ChooseFilesAsync),
            ActionButton("Add folder…", async () =>
            {
                if (await OpenFolderAsync() is string folder) await ReviewFilesAsync([folder]);
            }), ActionButton("Check files", CheckAsync));
        var filters = new StackPanel
        {
            Spacing = 8, Children = {
                RustyUi.Pair(nodeQuery, RustyUi.Toolbar(filterKind, filterType, needsAttention), 720, .86),
                RustyUi.Pair(paths, Pager(nodeRange, delta => { nodePage = Math.Max(0, nodePage + delta); return LoadNodesAsync(); }), 660)
            }
        };
        var results = Card(nodes);
        results.Padding = new Thickness(5);
        inspector.Content = details;
        var properties = Card(inspector);
        const double breakpoint = 680;
        librarySplit = RustyUi.Pair(results, properties, breakpoint, .76);
        libraryBody.Child = librarySplit;
        var page = new ScrollViewer
        {
            Content = new StackPanel { Spacing = 10, Children = { filters, libraryBody } }
        };
        void Fit()
        {
            bool wide = page.ActualWidth >= breakpoint;
            double remaining = Math.Max(240, page.ActualHeight - filters.ActualHeight - 10);
            results.Height = wide ? remaining : Math.Clamp(remaining * .48, 180, 310);
            properties.Height = wide ? remaining : double.NaN;
        }
        page.SizeChanged += (_, _) => Fit();
        filters.SizeChanged += (_, _) => Fit();
        Fit();
        return page;
    }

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
        ToolTipService.SetToolTip(nodeQuery, "Search notes, paths, tags or #ID (Ctrl+F)");
        ToolTipService.SetToolTip(needsAttention, "Only paths with problems at the last file check");
        AddPage("Library", "\uE8F1", LibraryPage(), () => LoadNodesAsync(focus), RustyUi.Toolbar(
            ActionButton("New link", () => EditLinkAsync(null)), ActionButton("New node", () => EditNodeAsync(null), true)));
        AddPage("Map", "\uE968", new ScrollViewer { Content = map }, () => LoadMapAsync(), RustyUi.Toolbar(
            mapType, ActionButton("Back", BackAsync), ActionButton("Choose node", ChooseMapNodeAsync)));
        var linkFilters = new StackPanel
        {
            Spacing = 8,
            Children = {
                RustyUi.Pair(linkQuery, RustyUi.Toolbar(linkType, currentOnly), 670, 1.25),
                Pager(linkRange, delta => { linkPage = Math.Max(0, linkPage + delta); return LoadLinksAsync(); })
            }
        };
        links.Header = LinkLine(null);
        AddPage("Links", "\uE71B", Panel(linkFilters, new Grid { Children = { links, linkEmpty } }), LoadLinksAsync,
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

    private static ListViewItem NodeRow(JsonElement item)
    {
        ulong id = U(item, "id");
        bool problem = item.GetProperty("problem").GetBoolean();
        string kind = S(item, "kind");
        string glyph = problem ? "\uE7BA" : kind switch
        {
            "Note" => "\uE70B", "Folder" => "\uE8B7", "Web link" => "\uE774", "Email" => "\uE715",
            _ => "\uE8A5"
        };
        var title = RustyUi.Cell(S(item, "title"));
        title.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
        var type = RustyUi.Cell($"{kind}  ·  #{id}", muted: true);
        int count = I(item, "links");
        var number = RustyUi.Cell(count == 1 ? "1 link" : $"{count:N0} links", true, true);
        var labels = new StackPanel { Spacing = 3, Children = { title, RustyUi.Cells((type, 2), (number, 1)) } };
        var line = new Grid { ColumnSpacing = 10 };
        line.ColumnDefinitions.Add(new() { Width = GridLength.Auto });
        line.ColumnDefinitions.Add(new());
        line.Children.Add(new FontIcon { Glyph = glyph, FontSize = 16 });
        Grid.SetColumn(labels, 1);
        line.Children.Add(labels);
        var row = new ListViewItem { Tag = id, Style = StyleFor("ResultItem"), Content = line };
        string description = $"{title.Text}, {type.Text}, {number.Text}{(problem ? ", needs attention" : "")}";
        AutomationProperties.SetName(row, description);
        ToolTipService.SetToolTip(row, description);
        return row;
    }

    private FrameworkElement EmptyLibrary(bool hasNodes)
    {
        var state = new StackPanel { Spacing = 10 };
        if (hasNodes)
        {
            state.Children.Add(RustyUi.Empty("\uE721", "No matching nodes", needsAttention.IsChecked == true
                ? "Check files to test this collection. Only paths with problems at the last check appear here."
                : "Try a different title or #ID, or search all kinds and relationships."));
            state.Children.Add(ActionButton("Clear search and filters", async () =>
            {
                debounce.Stop();
                ResetFilters();
                nodeQuery.Focus(FocusState.Keyboard);
                await FindNodesAsync();
            }));
        }
        else
        {
            state.Children.Add(RustyUi.Empty("\uE8F1", "Add the first node",
                "Create a note or web reference with New node, or drop files and folders here to review their paths."));
            state.Children.Add(Hint("Notes and references are stored locally without encryption. Don’t include secrets."));
        }
        return state;
    }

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
                if (U(item, "id") == focus) index = nodes.Items.Count;
                nodes.Items.Add(NodeRow(item));
            }
            if (nodes.Items.Count != 0)
            {
                if (libraryBody.Child != librarySplit) libraryBody.Child = librarySplit;
                nodes.SelectedIndex = index;
                nodes.ScrollIntoView(nodes.SelectedItem);
                if (nodes.SelectedItem is ListViewItem { Tag: ulong id }) focus = id;
            }
            else
            {
                focus = 0;
                libraryBody.Child = EmptyLibrary(I(data, "count") > 0);
            }
            nodeRange.Update(start, nodes.Items.Count, total, S(data, "name"));
        }
        finally { populating = false; }
        await ShowDetailsAsync();
    }

    private async Task ShowDetailsAsync(int page = 0)
    {
        int ticket = ++detailTicket;
        details.Children.Clear();
        if (focus == 0) return;
        if (page == 0 && inspector.VerticalOffset > 0) inspector.ChangeView(null, 0, null, true);
        details.Children.Add(Caption("Loading connections…"));
        ulong id = focus;
        var node = await CallAsync(new { op = "detail", id, pageIndex = page });
        if (ticket != detailTicket || focus != id) return;
        string kind = S(node, "kind"), notes = S(node, "notes");
        details.Children.Clear();
        var title = Heading(S(node, "title"));
        title.TextWrapping = TextWrapping.Wrap;
        title.IsTextSelectionEnabled = true;
        details.Children.Add(title);
        details.Children.Add(WithAction(RustyUi.Badge($"{S(node, "label")}  ·  #{id}"), RustyUi.Toolbar(
            SmallAction("\uE70F", "Edit node", () => EditNodeAsync(node)),
            SmallAction("\uE74D", "Remove node", () => RemoveNodeAsync(node)))));
        var commands = new List<UIElement>();
        if (S(node, "open") is { Length: > 0 } open)
            commands.Add(ActionButton(open, () => OpenNodeAsync(id, "open"), true));
        if (notes.Length > 0) commands.Add(ActionButton("Copy notes", () => CopyNotesAsync(notes), kind == "Note"));
        commands.Add(ActionButton("Map", () =>
        {
            mapHistory.Clear();
            GoTo(1);
            return Task.CompletedTask;
        }));
        details.Children.Add(RustyUi.Toolbar(commands.ToArray()));
        if (S(node, "location") is { Length: > 0 } location) details.Children.Add(Body(location));
        if (S(node, "health") is { Length: > 0 } health) details.Children.Add(Hint(health));
        if (kind is "File" or "PDF page" or "Folder")
        {
            var actions = RustyUi.Toolbar(ActionButton("Relink…", () => RelinkAsync(node)));
            if (kind != "Folder") actions.Children.Add(ActionButton("Containing folder…", () => OpenNodeAsync(id, "parent")));
            if (kind == "PDF page") actions.Children.Add(ActionButton("Open whole PDF…", () => OpenNodeAsync(id, "whole")));
            details.Children.Add(actions);
        }
        if (notes.Length > 0) details.Children.Add(RustyUi.Inset(new ScrollViewer { MaxHeight = 210, Content = Body(notes) }));
        var tags = RustyUi.Toolbar();
        foreach (var tag in node.GetProperty("tags").EnumerateArray())
        {
            string text = tag.ToString();
            var chip = ActionButton($"#{text}", () =>
            {
                ResetFilters();
                nodeQuery.Text = text;
                return Task.CompletedTask;
            });
            chip.Content = RustyUi.Cell($"#{text}");
            chip.Padding = new Thickness(9, 3, 9, 3);
            AutomationProperties.SetName(chip, $"Search tag {text}");
            tags.Children.Add(chip);
        }
        if (tags.Children.Count > 0) details.Children.Add(tags);
        details.Children.Add(RustyUi.Toolbar(ActionButton("New linked node", () => EditNodeAsync(null, id)),
            ActionButton("New link", () => EditLinkAsync(null))));
        var inbound = new StackPanel { Spacing = 6 };
        var outbound = new StackPanel { Spacing = 6 };
        AddNeighbors(inbound, node, true, false);
        AddNeighbors(outbound, node, false, false);
        details.Children.Add(RustyUi.Pair(inbound, outbound, 600));
        if (I(node, "pages") > 1) details.Children.Add(NeighborPager(node, p => ShowDetailsAsync(p)));
    }

    private Grid NeighborPager(JsonElement node, Func<int, Task> change)
    {
        int page = I(node, "start") / 5, pages = I(node, "pages");
        var range = new PageRange($"Connections · page {page + 1} of {pages}");
        range.Previous.IsEnabled = page > 0;
        range.Next.IsEnabled = page + 1 < pages;
        return Pager(range, delta => change(Math.Clamp(page + delta, 0, pages - 1)));
    }

    private void AddNeighbors(StackPanel panel, JsonElement node, bool incoming, bool onMap)
    {
        string key = incoming ? "incoming" : "outgoing";
        int count = I(node, key + "Count");
        panel.Children.Add(WithAction(Heading(incoming ? "Backlinks" : "Outgoing"), RustyUi.Cell($"{count:N0}", true)));
        if (node.GetProperty(key).GetArrayLength() == 0)
        {
            panel.Children.Add(Hint(count > 0 ? "See previous pages for these connections." :
                incoming ? "No links to this node." : "No links from this node."));
        }
        foreach (var edge in node.GetProperty(key).EnumerateArray())
        {
            ulong id = U(edge, incoming ? "from" : "to");
            string name = S(edge, incoming ? "source" : "target");
            string relation = S(edge, "relation");
            string label = $"{S(edge, "source")}  →  {relation}  →  {S(edge, "target")}";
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
            var title = RustyUi.Cell($"{name}  #{id}");
            title.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
            title.MaxLines = 2;
            title.TextWrapping = TextWrapping.Wrap;
            var direction = Hint(incoming ? $"{relation}  →  this node" : $"This node  →  {relation}");
            visit.Content = new StackPanel { Spacing = 3, Children = { title, direction } };
            visit.HorizontalAlignment = HorizontalAlignment.Stretch;
            visit.HorizontalContentAlignment = HorizontalAlignment.Stretch;
            visit.Padding = new Thickness(10, 7, 10, 7);
            AutomationProperties.SetName(visit, $"Visit {name}, #{id}. {label}");
            ToolTipService.SetToolTip(visit, label);
            if (onMap) panel.Children.Add(visit);
            else panel.Children.Add(WithAction(visit, SmallAction("\uE70F", $"Edit link: {label}", () => EditLinkAsync(edge))));
        }
    }

    private static Grid Neighborhood(FrameworkElement inbound, FrameworkElement focusNode, FrameworkElement outbound)
    {
        var area = RustyUi.Cells((inbound, 1), (focusNode, .9), (outbound, 1));
        for (int row = 0; row < 3; row++) area.RowDefinitions.Add(new() { Height = GridLength.Auto });
        area.SizeChanged += (_, args) =>
        {
            bool centerAbove = args.NewSize.Width < 800;
            bool singleColumn = args.NewSize.Width < 520;
            area.ColumnDefinitions[1].Width = centerAbove ? new GridLength(0) : new GridLength(.9, GridUnitType.Star);
            Grid.SetColumn(focusNode, centerAbove ? 0 : 1);
            Grid.SetColumnSpan(focusNode, centerAbove ? 3 : 1);
            Grid.SetRow(inbound, centerAbove ? 1 : 0);
            Grid.SetColumnSpan(inbound, singleColumn ? 3 : 1);
            Grid.SetColumn(outbound, singleColumn ? 0 : 2);
            Grid.SetColumnSpan(outbound, singleColumn ? 3 : 1);
            Grid.SetRow(outbound, singleColumn ? 2 : centerAbove ? 1 : 0);
            inbound.Margin = outbound.Margin = new Thickness(0, centerAbove ? 12 : 0, 0, 0);
        };
        return area;
    }

    private async Task LoadMapAsync(int page = 0)
    {
        int ticket = ++mapTicket;
        map.Children.Clear();
        if (focus == 0)
        {
            map.Children.Add(RustyUi.Empty("\uE968", "Choose a starting node",
                "Use Choose node to search this collection, or select a node in Library to explore its connections."));
            map.Children.Add(ActionButton("Open library", () => { GoTo(0); return Task.CompletedTask; }));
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
        center.Children.Add(RustyUi.Badge($"Focus  ·  {S(node, "label")}  #{id}"));
        var heading = Heading(S(node, "title"));
        heading.TextWrapping = TextWrapping.Wrap;
        center.Children.Add(heading);
        center.Children.Add(RustyUi.Toolbar(
            ActionButton("View details", () => { ResetFilters(); GoTo(0); return Task.CompletedTask; }, true),
            ActionButton("Link a new node", () => EditNodeAsync(null, id))));
        AddNeighbors(inbound, node, true, true);
        AddNeighbors(outbound, node, false, true);
        map.Children.Add(Hint("Select a neighbor to follow its connections. Use Back or Alt+Left to return."));
        map.Children.Add(Neighborhood(Card(inbound), RustyUi.Inset(center), Card(outbound)));
        if (I(node, "pages") > 1) map.Children.Add(NeighborPager(node, p => LoadMapAsync(p)));
    }

    private FrameworkElement LinkLine(JsonElement? edge)
    {
        FrameworkElement Endpoint(string label, string name, string key)
        {
            if (edge is not JsonElement data) return RustyUi.Cell(label, muted: true);
            string title = S(data, name);
            ulong id = U(data, key);
            var open = ActionButton(title, () =>
            {
                ResetFilters();
                mapHistory.Clear();
                focus = id;
                GoTo(0);
                return Task.CompletedTask;
            });
            open.Style = StyleFor("SubtleButtonStyle");
            open.HorizontalAlignment = open.HorizontalContentAlignment = HorizontalAlignment.Stretch;
            open.Padding = new Thickness(0, 5, 0, 5);
            open.Content = new StackPanel
            {
                Spacing = 2, Children = { RustyUi.Cell(title), RustyUi.Cell($"#{id}", muted: true) }
            };
            AutomationProperties.SetName(open, $"Show {label.ToLowerInvariant()} node {title}, #{id}");
            return open;
        }

        var cells = RustyUi.Cells((Endpoint("Source", "source", "from"), 1.3),
            (RustyUi.Cell(edge is JsonElement item ? S(item, "relation") : "Relationship →", muted: edge == null), 1),
            (Endpoint("Target", "target", "to"), 1.3));
        if (edge is not JsonElement link)
        {
            var header = RustyUi.Inset(WithAction(cells, RustyUi.Cell("Actions", muted: true), 76));
            header.Padding = new Thickness(12, 8, 14, 8);
            return header;
        }
        string description = $"{S(link, "source")} → {S(link, "relation")} → {S(link, "target")}";
        var actions = RustyUi.Toolbar(
            SmallAction("\uE70F", $"Edit link: {description}", () => EditLinkAsync(link)),
            SmallAction("\uE74D", $"Remove link: {description}", () => RemoveLinkAsync(link)));
        actions.VerticalAlignment = VerticalAlignment.Center;
        var row = new ListViewItem { Style = StyleFor("ResultItem"), Content = WithAction(cells, actions, 76) };
        AutomationProperties.SetName(row, description);
        return row;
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
        foreach (var edge in data.GetProperty("items").EnumerateArray()) links.Items.Add(LinkLine(edge));
        linkRange.Update(start, links.Items.Count, count, only is > 0 ? $"Node #{only}" : "Directed links");
        links.Visibility = ShowIf(count > 0);
        linkEmpty.Child = null;
        if (count == 0)
        {
            bool filtered = only.HasValue || relation != null || !string.IsNullOrWhiteSpace(linkQuery.Text);
            var empty = new StackPanel { Spacing = 10 };
            empty.Children.Add(RustyUi.Empty("\uE71B", filtered ? "No matching links" : "Connect two nodes",
                only == 0 ? "Select a node in Library or turn off Focused node only." : filtered
                ? "Try a different endpoint, relationship type or #ID." : "Use New link to choose the source, relationship and target."));
            if (filtered) empty.Children.Add(ActionButton("Clear search and filters", async () =>
            {
                debounce.Stop();
                populating = true;
                linkQuery.Text = "";
                linkType.SelectedIndex = 0;
                currentOnly.IsChecked = false;
                populating = false;
                linkQuery.Focus(FocusState.Keyboard);
                await FindLinksAsync();
            }));
            linkEmpty.Child = new ScrollViewer { Content = empty };
        }
    }

    private async Task LoadCollectionsAsync()
    {
        collections.Children.Clear();
        collections.Children.Add(Hint("Links stay within one collection. Notes and references are stored unencrypted on this PC."));
        var data = await CallAsync(new { op = "collections" });
        collection = U(data, "active");
        revision = U(data, "revision");
        static Grid Line(FrameworkElement title, string nodes, string links, FrameworkElement controls, bool header = false) =>
            WithAction(RustyUi.Cells((title, 3), (RustyUi.Cell(nodes, true, header), 1), (RustyUi.Cell(links, true, header), 1)),
                controls, 106);
        var table = new StackPanel { Spacing = 8 };
        var heading = RustyUi.Inset(Line(RustyUi.Cell("Collection", muted: true), "Nodes", "Links", new Grid(), true));
        heading.Padding = new Thickness(8, 6, 8, 6);
        table.Children.Add(heading);
        foreach (var item in data.GetProperty("items").EnumerateArray())
        {
            ulong id = U(item, "id");
            string name = S(item, "name");
            bool active = id == collection;
            var title = RustyUi.Cell(name);
            title.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
            title.TextWrapping = TextWrapping.Wrap;
            var caption = new StackPanel { Spacing = 3, VerticalAlignment = VerticalAlignment.Center, Children = { title } };
            if (active) caption.Children.Add(Caption("Active collection"));
            var actions = active ? RustyUi.Toolbar(SmallAction("\uE70F", "Rename collection", () => NameCollectionAsync(name)),
                SmallAction("\uE74D", "Remove collection", async () =>
            {
                if (!await ConfirmAsync("Remove this collection?", $"Permanently discard every node and link in {name}. Referenced files remain untouched.", "Remove")) return;
                await GraphCommandAsync(new { op = "removeCollection" });
                await LoadCollectionsAsync();
            })) : RustyUi.Toolbar(ActionButton("Switch", async () =>
            {
                await GraphCommandAsync(new { op = "activate", id });
                GoTo(0);
            }));
            actions.HorizontalAlignment = HorizontalAlignment.Right;
            actions.VerticalAlignment = VerticalAlignment.Center;
            var row = Line(caption, $"{I(item, "nodes"):N0}", $"{I(item, "links"):N0}", actions);
            row.Padding = new Thickness(8, 3, 8, 3);
            table.Children.Add(row);
        }
        collections.Children.Add(Card(table));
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
