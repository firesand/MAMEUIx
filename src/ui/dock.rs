use crate::app::MameApp;
use eframe::egui;
use egui_dock::{DockState, LeafNode, Node, NodeIndex, Style, TabViewer, Tree};
use serde::{Deserialize, Serialize};

/// Dockable panel identifiers for the main MAMEUIx layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DockTab {
    Sidebar,
    GameList,
    SoftwareLists,
    Artwork,
    History,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind")]
enum DockNodeSnapshot {
    Empty,
    Leaf {
        tabs: Vec<DockTab>,
        #[serde(default)]
        active: usize,
        #[serde(default)]
        collapsed: bool,
    },
    Horizontal {
        fraction: f32,
        left: Box<DockNodeSnapshot>,
        right: Box<DockNodeSnapshot>,
    },
    Vertical {
        fraction: f32,
        top: Box<DockNodeSnapshot>,
        bottom: Box<DockNodeSnapshot>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct DockLayoutSnapshot {
    version: u32,
    root: DockNodeSnapshot,
}

fn snapshot_node(tree: &Tree<DockTab>, idx: NodeIndex) -> DockNodeSnapshot {
    if idx.0 >= tree.len() {
        return DockNodeSnapshot::Empty;
    }
    match &tree[idx] {
        Node::Empty => DockNodeSnapshot::Empty,
        Node::Leaf(leaf) => DockNodeSnapshot::Leaf {
            tabs: leaf.tabs.clone(),
            active: leaf.active.0,
            collapsed: leaf.collapsed,
        },
        Node::Horizontal(split) => DockNodeSnapshot::Horizontal {
            fraction: split.fraction,
            left: Box::new(snapshot_node(tree, idx.left())),
            right: Box::new(snapshot_node(tree, idx.right())),
        },
        Node::Vertical(split) => DockNodeSnapshot::Vertical {
            fraction: split.fraction,
            top: Box::new(snapshot_node(tree, idx.left())),
            bottom: Box::new(snapshot_node(tree, idx.right())),
        },
    }
}

const MAX_SNAPSHOT_DEPTH: usize = 16;

fn apply_snapshot(
    tree: &mut Tree<DockTab>,
    idx: NodeIndex,
    snap: &DockNodeSnapshot,
    depth: usize,
) -> bool {
    if depth > MAX_SNAPSHOT_DEPTH {
        return false;
    }
    match snap {
        DockNodeSnapshot::Empty => {
            tree[idx] = Node::Empty;
            true
        }
        DockNodeSnapshot::Leaf {
            tabs,
            active,
            collapsed,
        } => {
            let mut leaf = LeafNode::new(tabs.clone());
            let clamped_active = (*active).min(tabs.len().saturating_sub(1));
            leaf.set_active_tab(clamped_active);
            leaf.collapsed = *collapsed;
            tree[idx] = Node::Leaf(leaf);
            true
        }
        DockNodeSnapshot::Horizontal {
            fraction,
            left,
            right,
        } => {
            if depth >= MAX_SNAPSHOT_DEPTH {
                return false;
            }
            let f = if fraction.is_finite() {
                fraction.clamp(0.05, 0.95)
            } else {
                0.5
            };
            tree.split_right(idx, f, vec![DockTab::GameList]);
            apply_snapshot(tree, idx.left(), left, depth + 1)
                && apply_snapshot(tree, idx.right(), right, depth + 1)
        }
        DockNodeSnapshot::Vertical {
            fraction,
            top,
            bottom,
        } => {
            if depth >= MAX_SNAPSHOT_DEPTH {
                return false;
            }
            let f = if fraction.is_finite() {
                fraction.clamp(0.05, 0.95)
            } else {
                0.5
            };
            tree.split_below(idx, f, vec![DockTab::GameList]);
            apply_snapshot(tree, idx.left(), top, depth + 1)
                && apply_snapshot(tree, idx.right(), bottom, depth + 1)
        }
    }
}

pub fn serialize_dock_state(dock_state: &DockState<DockTab>) -> Option<String> {
    let snapshot = DockLayoutSnapshot {
        version: 1,
        root: snapshot_node(dock_state.main_surface(), NodeIndex::root()),
    };
    serde_json::to_string(&snapshot).ok()
}

pub fn restore_dock_state(json: Option<&str>) -> DockState<DockTab> {
    let Some(raw) = json.map(str::trim).filter(|s| !s.is_empty()) else {
        return create_default_layout();
    };
    let Ok(snapshot) = serde_json::from_str::<DockLayoutSnapshot>(raw) else {
        log::warn!("Corrupt dock_state_json; falling back to default dock layout");
        return create_default_layout();
    };
    if snapshot.version != 1 {
        return create_default_layout();
    }

    let mut state = DockState::new(vec![DockTab::GameList]);
    if !apply_snapshot(
        state.main_surface_mut(),
        NodeIndex::root(),
        &snapshot.root,
        0,
    ) {
        log::warn!("dock_state_json exceeded max depth; falling back to default dock layout");
        return create_default_layout();
    }
    if state.main_surface().tabs().next().is_none() {
        log::warn!("Empty dock_state_json layout; falling back to default dock layout");
        return create_default_layout();
    }
    state
}

impl DockTab {
    pub fn title(self) -> &'static str {
        match self {
            DockTab::Sidebar => "Filters",
            DockTab::GameList => "Games",
            DockTab::SoftwareLists => "Software Lists",
            DockTab::Artwork => "Artwork",
            DockTab::History => "History",
        }
    }
}

pub fn create_default_layout() -> DockState<DockTab> {
    let mut dock_state = DockState::new(vec![DockTab::GameList, DockTab::SoftwareLists]);
    let surface = dock_state.main_surface_mut();
    surface.split_left(NodeIndex::root(), 0.22, vec![DockTab::Sidebar]);
    surface.split_right(
        NodeIndex::root(),
        0.72,
        vec![DockTab::Artwork, DockTab::History],
    );
    dock_state
}

pub struct MameTabViewer<'a> {
    pub ctx: &'a egui::Context,
    pub app: &'a mut MameApp,
}

impl TabViewer for MameTabViewer<'_> {
    type Tab = DockTab;

    fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
        tab.title().into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Self::Tab) {
        match tab {
            DockTab::Sidebar => self.app.render_sidebar_panel(ui),
            DockTab::GameList => self.app.render_game_list_panel(ui, self.ctx),
            DockTab::SoftwareLists => self.app.render_software_list_panel(ui),
            DockTab::Artwork => self.app.render_artwork_panel(ui),
            DockTab::History => self.app.render_history_panel(ui),
        }
    }
}

pub fn dock_style(ui: &egui::Ui) -> Style {
    let mut style = Style::from_egui(ui.style().as_ref());
    let visuals = ui.visuals();
    style.tab_bar.bg_fill = visuals.panel_fill;
    style.tab_bar.height = 36.0;
    style.tab_bar.hline_color = visuals.widgets.noninteractive.bg_stroke.color;
    style.tab.active.bg_fill = visuals.faint_bg_color;
    style.tab.active.text_color = visuals.hyperlink_color;
    style.tab.focused.bg_fill = visuals.faint_bg_color;
    style.tab.focused.text_color = visuals.hyperlink_color;
    style.tab.inactive.bg_fill = visuals.panel_fill;
    style.tab.inactive.text_color = visuals.weak_text_color();
    style.tab.hovered.bg_fill = visuals.widgets.hovered.bg_fill;
    style.tab.tab_body.bg_fill = visuals.faint_bg_color;
    style.tab.tab_body.inner_margin = egui::Margin::same(12);
    style.tab_bar.corner_radius = egui::CornerRadius::same(6);
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_state_round_trips_and_recovers_from_corrupt_json() {
        let mut layout = create_default_layout();
        if let Some(leaf) = layout.main_surface_mut()[NodeIndex::root()].get_leaf_mut() {
            leaf.set_active_tab(1);
        }
        let json = serialize_dock_state(&layout).expect("serialize dock state");
        let restored = restore_dock_state(Some(&json));

        let original_tabs: Vec<DockTab> = layout.main_surface().tabs().copied().collect();
        let restored_tabs: Vec<DockTab> = restored.main_surface().tabs().copied().collect();
        assert_eq!(original_tabs, restored_tabs);
        assert_eq!(
            serialize_dock_state(&restored).as_deref(),
            Some(json.as_str())
        );

        // Corrupt JSON falls back cleanly to default layout
        let recovered = restore_dock_state(Some("{corrupt"));
        let default_tabs: Vec<DockTab> = create_default_layout()
            .main_surface()
            .tabs()
            .copied()
            .collect();
        let recovered_tabs: Vec<DockTab> = recovered.main_surface().tabs().copied().collect();
        assert_eq!(recovered_tabs, default_tabs);
    }

    #[test]
    fn restore_dock_state_clamps_active_tab_and_falls_back_on_deep_tree() {
        let out_of_range = serde_json::to_string(&DockLayoutSnapshot {
            version: 1,
            root: DockNodeSnapshot::Leaf {
                tabs: vec![DockTab::GameList, DockTab::History],
                active: 99,
                collapsed: false,
            },
        })
        .unwrap();
        let restored = restore_dock_state(Some(&out_of_range));
        let root_leaf = restored.main_surface()[NodeIndex::root()]
            .get_leaf()
            .expect("root leaf");
        assert_eq!(root_leaf.active.0, 1);

        // Construct a tree exceeding MAX_SNAPSHOT_DEPTH (depth = 20).
        let mut node = DockNodeSnapshot::Leaf {
            tabs: vec![DockTab::GameList],
            active: 0,
            collapsed: false,
        };
        for _ in 0..20 {
            node = DockNodeSnapshot::Horizontal {
                fraction: 0.5,
                left: Box::new(node),
                right: Box::new(DockNodeSnapshot::Leaf {
                    tabs: vec![DockTab::Artwork],
                    active: 0,
                    collapsed: false,
                }),
            };
        }
        let deep_json = serde_json::to_string(&DockLayoutSnapshot {
            version: 1,
            root: node,
        })
        .unwrap();

        let fallback = restore_dock_state(Some(&deep_json));
        let default_tabs: Vec<DockTab> = create_default_layout()
            .main_surface()
            .tabs()
            .copied()
            .collect();
        let fallback_tabs: Vec<DockTab> = fallback.main_surface().tabs().copied().collect();
        assert_eq!(fallback_tabs, default_tabs);
    }
}
