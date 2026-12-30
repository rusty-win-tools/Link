use crate::{
    Link,
    editor::{self, Editor, shorten},
    graph::{Change, Node},
    index::{Filter, Snapshot},
    map,
    opening::{self, Intent},
    resource::{Kind, Reference},
};
use pulse_ui::{
    self as ui,
    egui::{self, Align, Layout, RichText, ScrollArea, Ui, vec2},
};

fn relation_filter(ui: &mut Ui, types: &[String], selected: &mut String) {
    let label = if selected.is_empty() {
        "All link types".into()
    } else {
        shorten(selected, 20)
    };
    egui::ComboBox::from_id_salt("relation-filter")
        .width(173.)
        .selected_text(label)
        .show_ui(ui, |ui| {
            ui.selectable_value(selected, String::new(), "All link types");
            for kind in types {
                ui.selectable_value(selected, kind.clone(), kind);
            }
        });
}

impl Link {
    fn collection_line(&self, ui: &mut Ui) {
        let t = self.shell.t;
        let graph = self.view.graph();
        ui.horizontal_wrapped(|ui| {
            ui::badge(ui, t, &shorten(&graph.name, 38));
            ui.label(ui::small(
                t,
                format!(
                    "{} nodes  ·  {} links",
                    graph.nodes.len(),
                    graph.edges.len()
                ),
            ));
            if !self.nav.health.is_empty() {
                let needs = self.nav.health.values().filter(|s| s.is_err()).count();
                ui.label(ui::small(
                    t,
                    format!(
                        "{} checked  ·  {needs} need attention",
                        self.nav.health.len()
                    ),
                ));
            }
        });
    }

    pub(crate) fn library_page(&mut self, ui: &mut Ui) {
        let view = self.view.clone();
        let t = self.shell.t;
        let local = view
            .graph()
            .nodes
            .iter()
            .any(|n| n.reference.kind().local());
        ui::header(ui, "Library", |ui| {
            if ui::primary(ui, t, "New node").clicked() {
                self.new_node();
            }
            if ui.button("Add files…").clicked() {
                self.pick_files();
            }
            if ui.button("Folder…").clicked() {
                self.add_folder();
            }
            if ui
                .add_enabled(local, egui::Button::new("Check files"))
                .on_hover_text("Verify local paths, without opening files")
                .clicked()
            {
                self.inspect();
            }
        });
        self.collection_line(ui);
        if view.order.is_empty() {
            ScrollArea::vertical().show(ui, |ui| {
                ui::empty(ui, t, "\u{e71b}", "Start a local collection",
                    "Drop files or folders here, or choose New node to add a note, PDF page, web link or email reference.");
                ui::panel(ui, t, |ui| {
                    ui.label(ui::section("Connect your sources"));
                    ui.label("Use New linked node to connect a second source. Explore incoming and outgoing links in Map. Link saves references, not file copies.");
                });
            });
            return;
        }
        ui::filter_bar(
            ui,
            t,
            &mut self.nav.filter.text,
            "Find titles, notes, tags, paths and link types",
            &format!("{} total", view.order.len()),
        );
        ui.horizontal_wrapped(|ui| {
            let selected = self.nav.filter.kind.map(Kind::title).unwrap_or("All nodes");
            egui::ComboBox::from_id_salt("kind")
                .width(130.)
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.nav.filter.kind, None, "All nodes");
                    for kind in Kind::ALL {
                        ui.selectable_value(&mut self.nav.filter.kind, Some(kind), kind.title());
                    }
                });
            relation_filter(ui, &view.types, &mut self.nav.filter.relation);
            ui.add_enabled_ui(!self.nav.health.is_empty(), |ui| {
                ui.checkbox(&mut self.nav.filter.problems, "Needs attention")
                    .on_hover_text("Run Check files first");
            });
            if ui.button("Reset").clicked() {
                self.nav.filter = Filter::default();
            }
        });
        if self.nav.last_filter.as_ref() != Some(&self.nav.filter) {
            self.nav.filtered = view.nodes(&self.nav.filter, &self.nav.health);
            self.nav.last_filter = Some(self.nav.filter.clone());
            if !self.nav.filtered.contains(&self.nav.focus)
                && let Some(first) = self.nav.filtered.first()
            {
                self.nav.focus = *first;
            }
        }
        if self.nav.filtered.is_empty() {
            ui::empty(
                ui,
                t,
                "\u{e721}",
                "No matching nodes",
                "Change the search or reset the filters.",
            );
            return;
        }
        let width = (ui.available_width() * 0.36).clamp(217., 455.);
        let height = ui.available_height().max(120.);
        let layout = Layout::top_down(Align::Min);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(width, height), layout, |ui| {
                ui.set_max_width(width);
                let mut scroll = ScrollArea::vertical()
                    .id_salt(("node-list", view.graph().id))
                    .auto_shrink([false; 2]);
                if self.nav.reveal_selection {
                    let row = self
                        .nav
                        .filtered
                        .iter()
                        .position(|id| *id == self.nav.focus)
                        .unwrap_or(0);
                    scroll = scroll.vertical_scroll_offset(
                        ((62. + ui.spacing().item_spacing.y) * row as f32 - height / 3.).max(0.),
                    );
                    self.nav.reveal_selection = false;
                }
                scroll.show_rows(ui, 62., self.nav.filtered.len(), |ui, rows| {
                    for row in rows {
                        let id = self.nav.filtered[row];
                        let node = view.endpoint(id);
                        let mut detail = format!(
                            "{}  ·  {} links",
                            node.reference.label(),
                            view.links(id).len()
                        );
                        if self.nav.health.get(&id).is_some_and(Result::is_err) {
                            detail.insert_str(0, "Check  ·  ");
                        }
                        if ui::item(ui, t, &node.title, &detail, id == self.nav.focus)
                            .on_hover_text(format!(
                                "#{}  ·  {}\n{}",
                                node.id,
                                node.title,
                                node.reference.location()
                            ))
                            .clicked()
                        {
                            self.nav.focus = id;
                            self.nav.map_page = 0;
                        }
                    }
                });
            });
            let remaining = ui.available_width();
            ui.allocate_ui_with_layout(vec2(remaining, height), layout, |ui| {
                ui.set_max_width(remaining);
                ScrollArea::vertical()
                    .id_salt(("details", self.nav.focus))
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        self.details(ui, &view, view.endpoint(self.nav.focus));
                    });
            });
        });
    }

    fn details(&mut self, ui: &mut Ui, view: &Snapshot, node: &Node) {
        let t = self.shell.t;
        let reference = &node.reference;
        let id = node.id;
        ui::panel(ui, t, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui::badge(ui, t, &reference.label());
                ui.label(ui::small(t, format!("#{id}")));
                if !self.nav.history.is_empty() && ui.button("Back").clicked() {
                    self.back();
                }
                if ui.button("Map").clicked() {
                    self.navigate(id, 1);
                }
                if ui.button("Edit").clicked() {
                    self.show(Editor::edit(node));
                }
            });
            ui.add(egui::Label::new(ui::section(&node.title)).wrap());
            if reference.kind() != Kind::Note {
                ui.add(egui::Label::new(RichText::new(reference.location()).monospace()).wrap());
            }
            if let Some(health) = self.nav.health.get(&id) {
                match health {
                    Ok(()) => {
                        ui.colored_label(t.accent, "Available at last check");
                    }
                    Err(e) => {
                        ui.colored_label(t.warning, e);
                    }
                }
            }
            if matches!(reference, Reference::File(_)) && opening::open_label(reference).is_none() {
                ui.label(ui::small(
                    t,
                    "This type isn't opened directly. Open its containing folder instead.",
                ));
            }
            ui.horizontal_wrapped(|ui| {
                if let Some(label) = opening::open_label(reference)
                    && ui::primary(ui, t, label).clicked()
                {
                    self.request(reference, Intent::Open);
                }
                if matches!(reference, Reference::Pdf { .. })
                    && ui.button("Open whole PDF…").clicked()
                {
                    self.request(reference, Intent::WholePdf);
                }
                if matches!(reference, Reference::File(_) | Reference::Pdf { .. })
                    && ui.button("Show folder…").clicked()
                {
                    self.request(reference, Intent::Parent);
                }
                if reference.kind().local() && ui.button("Relink…").clicked() {
                    match Editor::relink(node, view) {
                        Ok(Some(editor)) => self.show(editor),
                        Ok(None) => {}
                        Err(e) => self.problem = format!("{e:#}"),
                    }
                }
                let note = reference.kind() == Kind::Note;
                if ui
                    .button(if note { "Copy note" } else { "Copy reference" })
                    .clicked()
                {
                    let text = if note {
                        Ok(if node.notes.is_empty() {
                            node.title.clone()
                        } else {
                            node.notes.clone()
                        })
                    } else {
                        reference.address()
                    };
                    match text {
                        Ok(value) => {
                            ui.ctx().copy_text(value);
                            self.shell.notice("Copied to clipboard.");
                        }
                        Err(e) => self.problem = format!("{e:#}"),
                    }
                }
            });
            if !node.tags.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for tag in &node.tags {
                        if ui
                            .small_button(format!("#{tag}"))
                            .on_hover_text("Search this tag")
                            .clicked()
                        {
                            self.nav.filter = Filter {
                                text: tag.clone(),
                                ..Default::default()
                            };
                        }
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(view.order.len() > 1, egui::Button::new("New link"))
                    .clicked()
                {
                    self.new_link();
                }
                if ui.button("New linked node").clicked() {
                    self.show(Editor::new_node(&Reference::Note, Some(id)));
                }
                if ui.button("Remove…").clicked() {
                    self.show(Editor::RemoveNode(id));
                }
            });
            if !node.notes.is_empty() {
                ui.separator();
                ui.add(egui::Label::new(&node.notes).wrap());
            }
        });
        let (incoming, outgoing): (Vec<_>, Vec<_>) = view
            .links(id)
            .iter()
            .copied()
            .partition(|&i| view.edge(i).to == id);
        for (label, group) in [("Backlinks", incoming), ("Outgoing", outgoing)] {
            ui.label(ui::section(format!("{label}  ·  {}", group.len())));
            if group.is_empty() {
                ui.label(ui::small(
                    t,
                    if label == "Backlinks" {
                        "No other nodes point here."
                    } else {
                        "No outgoing links."
                    },
                ));
                continue;
            }
            ScrollArea::vertical()
                .id_salt(("relations", id, label))
                .max_height(335.)
                .show_rows(ui, 62., group.len(), |ui, rows| {
                    for row in rows {
                        let edge = view.edge(group[row]);
                        let next = view.endpoint(if edge.from == id { edge.to } else { edge.from });
                        let sub = format!("{}  ·  {}", edge.relation, next.reference.label());
                        ui.horizontal(|ui| {
                            let width = ui.available_width() - 66.;
                            ui.allocate_ui_with_layout(
                                vec2(width, 62.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    if ui::item(ui, t, &next.title, &sub, false)
                                        .on_hover_text(format!("{}  ·  {sub}", next.title))
                                        .clicked()
                                    {
                                        self.navigate(next.id, 0);
                                    }
                                },
                            );
                            if ui.button("Edit").on_hover_text("Edit link").clicked() {
                                self.show(Editor::link(edge.clone()));
                            }
                        });
                    }
                });
        }
    }

    pub(crate) fn map_page(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        let view = self.view.clone();
        let focus = self.nav.focus;
        ui::header(ui, "Map", |ui| {
            if ui::primary(ui, t, "New link").clicked() {
                self.new_link();
            }
            if ui.button("Library").clicked() {
                self.navigate(focus, 0);
                self.page = 0;
            }
            if ui
                .add_enabled(!self.nav.history.is_empty(), egui::Button::new("Back"))
                .clicked()
            {
                self.back();
            }
        });
        self.collection_line(ui);
        if view.order.is_empty() {
            ui::empty(
                ui,
                t,
                "\u{e8fd}",
                "Nothing on the map yet",
                "Add a node to Library and connect another one.",
            );
            if ui.button("New node").clicked() {
                self.new_node();
            }
            return;
        }
        ScrollArea::vertical().id_salt("map-page").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let mut selected = self.nav.focus;
                editor::endpoint(ui, &view, "map", &mut selected, &mut self.nav.map_search);
                if selected != self.nav.focus { self.navigate(selected, 1); }
                let before = self.nav.map_relation.clone();
                relation_filter(ui, &view.types, &mut self.nav.map_relation);
                if before != self.nav.map_relation { self.nav.map_page = 0; }
            });
            ui.label(ui::small(t, "One step from the center. Select a neighbor to refocus, or the center for details. Arrows show direction."));
            ui::panel(ui, t, |ui| {
                let focus = self.nav.focus;
                if let Some(id) = map::show(ui, t, &view, focus, &self.nav.map_relation, &mut self.nav.map_page) {
                    self.navigate(id, if id == focus { 0 } else { 1 });
                }
            });
            if view.links(self.nav.focus).is_empty() && ui.button("New linked node").clicked() {
                self.show(Editor::new_node(&Reference::Note, Some(self.nav.focus)));
            }
        });
    }

    pub(crate) fn links_page(&mut self, ui: &mut Ui) {
        let view = self.view.clone();
        let t = self.shell.t;
        ui::header(ui, "Links", |ui| {
            if ui::primary(ui, t, "New link").clicked() {
                self.new_link();
            }
            if ui.button("New node").clicked() {
                self.new_node();
            }
        });
        self.collection_line(ui);
        if view.graph().edges.is_empty() {
            ui::empty(
                ui,
                t,
                "\u{e71b}",
                "No links yet",
                "Connect two nodes with New link or use New linked node in Library.",
            );
            return;
        }
        ui::filter_bar(
            ui,
            t,
            &mut self.nav.link_query,
            "Find a link by type, endpoint title or #ID",
            &format!("{} total", view.graph().edges.len()),
        );
        ui.horizontal_wrapped(|ui| {
            relation_filter(ui, &view.types, &mut self.nav.link_type);
            if let Some(node) = view.node(self.nav.focus) {
                ui.checkbox(
                    &mut self.nav.link_focus,
                    format!("Only links for {}", shorten(&node.title, 21)),
                )
                .on_hover_text(&node.title);
            }
            if ui.button("Reset").clicked() {
                self.nav.link_type.clear();
                self.nav.link_query.clear();
                self.nav.link_focus = false;
            }
        });
        let focus = self.nav.link_focus.then_some(self.nav.focus);
        let links = view.edges(&self.nav.link_query, &self.nav.link_type, focus);
        if links.is_empty() {
            ui.label("No links match the filter.");
            return;
        }
        ui.label(ui::small(
            t,
            format!(
                "{} matches  ·  Select a row to edit the link or reverse it.",
                links.len()
            ),
        ));
        ui::row(
            ui,
            t,
            &[
                ("From", 0.36, Align::Min),
                ("Link type", 0.28, Align::Center),
                ("To", 0.36, Align::Min),
            ],
            true,
            false,
        );
        ScrollArea::vertical().id_salt("link-list").show_rows(
            ui,
            ui::ROW,
            links.len(),
            |ui, rows| {
                for row in rows {
                    let edge = view.edge(links[row]);
                    let from = view.endpoint(edge.from);
                    let to = view.endpoint(edge.to);
                    let relation = format!("{}  →", edge.relation);
                    if ui::row(
                        ui,
                        t,
                        &[
                            (&from.title, 0.36, Align::Min),
                            (&relation, 0.28, Align::Center),
                            (&to.title, 0.36, Align::Min),
                        ],
                        false,
                        false,
                    )
                    .on_hover_text(format!(
                        "#{} {}  ·  {relation}  #{} {}",
                        from.id, from.title, to.id, to.title
                    ))
                    .clicked()
                    {
                        self.show(Editor::link(edge.clone()));
                    }
                }
            },
        );
    }

    pub(crate) fn collections_page(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        let view = self.view.clone();
        ui::header(ui, "Collections", |ui| {
            if ui::primary(ui, t, "New collection").clicked() {
                self.show(Editor::Collection {
                    rename: false,
                    name: String::new(),
                });
            }
        });
        ui.label(ui::small(t, "Each collection has its own nodes and links. Switching doesn't move or duplicate files."));
        ScrollArea::vertical().id_salt("collections").show(ui, |ui| {
            for graph in &view.library.collections {
                let active = graph.id == view.graph().id;
                ui::panel(ui, t, |ui| {
                    ui.add(egui::Label::new(ui::section(&graph.name)).wrap());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(ui::small(t, format!("{} nodes  ·  {} links", graph.nodes.len(), graph.edges.len())));
                        if active {
                            ui::badge(ui, t, "Active");
                            if ui.button("Library").clicked() { self.page = 0; }
                            if ui.button("Rename…").clicked() {
                                self.show(Editor::Collection { rename: true, name: graph.name.clone() });
                            }
                            if ui.add_enabled(view.library.collections.len() > 1, egui::Button::new("Remove…")).clicked() {
                                self.show(Editor::RemoveCollection);
                            }
                        } else if ui.button("Switch to collection").clicked() {
                            self.save(Change::Activate(graph.id));
                        }
                    });
                });
            }
            ui::panel(ui, t, |ui| {
                ui.label(ui::section("Local library"));
                ui.label("This JSON file stores references and plain-text notes. Back it up with Link closed.");
                let path = self.shell.dir.join("library.json").display().to_string();
                ui.add(egui::Label::new(RichText::new(&path).monospace()).wrap());
                if ui.button("Copy storage path").clicked() {
                    ui.ctx().copy_text(path);
                    self.shell.notice("Library path copied.");
                }
            });
        });
    }
}
