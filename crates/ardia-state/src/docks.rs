use serde::{Deserialize, Serialize};

use crate::json;

pub const MIN_DOCK_SIZE: u32 = 40;
pub const MAX_DOCK_SIZE: u32 = 1600;
pub const MAX_DOCK_PANELS: usize = 64;
pub const MAX_PANEL_ID_LEN: usize = 128;
pub const MAX_REMOVED_PANELS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DockEdge {
    Left,
    Right,
    Top,
    Bottom,
}

impl DockEdge {
    pub const ALL: [DockEdge; 4] = [
        DockEdge::Left,
        DockEdge::Right,
        DockEdge::Top,
        DockEdge::Bottom,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            DockEdge::Left => "left",
            DockEdge::Right => "right",
            DockEdge::Top => "top",
            DockEdge::Bottom => "bottom",
        }
    }

    pub fn parse(value: &str) -> Option<DockEdge> {
        DockEdge::ALL
            .into_iter()
            .find(|edge| edge.as_str() == value)
    }

    pub const fn sizes_width(self) -> bool {
        matches!(self, DockEdge::Left | DockEdge::Right)
    }

    pub const fn default_size(self) -> u32 {
        if self.sizes_width() { 320 } else { 220 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DockRail {
    #[serde(default, skip_serializing_if = "json::is_false")]
    pub collapsed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "active_panel"
    )]
    pub active: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "rail_panels"
    )]
    pub panels: Vec<String>,
}

struct BoundedPanelId(Option<String>);

impl<'de> Deserialize<'de> for BoundedPanelId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct PanelVisitor;

        impl<'de> serde::de::Visitor<'de> for PanelVisitor {
            type Value = BoundedPanelId;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a dock panel id")
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
                Ok(BoundedPanelId(
                    valid_panel_id(value).then(|| value.to_owned()),
                ))
            }

            fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
                Ok(BoundedPanelId(valid_panel_id(&value).then_some(value)))
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(BoundedPanelId(None))
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(BoundedPanelId(None))
            }

            fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                deserializer.deserialize_any(self)
            }

            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                Ok(BoundedPanelId(None))
            }

            fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
                Ok(BoundedPanelId(None))
            }

            fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
                Ok(BoundedPanelId(None))
            }

            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
                Ok(BoundedPanelId(None))
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::SeqAccess<'de>,
            {
                while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(BoundedPanelId(None))
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                while map
                    .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                    .is_some()
                {}
                Ok(BoundedPanelId(None))
            }
        }

        deserializer.deserialize_any(PanelVisitor)
    }
}

fn active_panel<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(BoundedPanelId::deserialize(deserializer)?.0)
}

fn rail_panels<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct RailPanelsVisitor;

    impl<'de> serde::de::Visitor<'de> for RailPanelsVisitor {
        type Value = Vec<String>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a list of dock panel ids")
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            let mut kept: Vec<String> = Vec::new();
            while kept.len() < MAX_DOCK_PANELS {
                let Some(BoundedPanelId(panel)) = seq.next_element::<BoundedPanelId>()? else {
                    return Ok(kept);
                };
                if let Some(panel) = panel
                    && !kept.iter().any(|known| known == &panel)
                {
                    kept.push(panel);
                }
            }
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(kept)
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::MapAccess<'de>,
        {
            while map
                .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                .is_some()
            {}
            Ok(Vec::new())
        }
    }

    deserializer.deserialize_any(RailPanelsVisitor)
}

impl DockRail {
    pub fn is_default(&self) -> bool {
        *self == DockRail::default()
    }

    pub fn size_or(&self, edge: DockEdge) -> u32 {
        self.size
            .unwrap_or(edge.default_size())
            .clamp(MIN_DOCK_SIZE, MAX_DOCK_SIZE)
    }

    pub fn ordered<'a>(&'a self, registered: &[&'a str]) -> Vec<&'a str> {
        let mut out: Vec<&str> = self
            .panels
            .iter()
            .map(String::as_str)
            .filter(|panel| registered.contains(panel))
            .collect();
        for panel in registered {
            if !out.contains(panel) {
                out.push(panel);
            }
        }
        out
    }

    pub fn active_of<'a>(&'a self, registered: &[&'a str]) -> Option<&'a str> {
        self.active
            .as_deref()
            .filter(|active| registered.contains(active))
            .or_else(|| self.ordered(registered).first().copied())
    }

    fn list(&mut self, panel: &str) -> bool {
        if self.panels.iter().any(|known| known == panel) {
            return true;
        }
        if self.panels.len() >= MAX_DOCK_PANELS {
            return false;
        }
        self.panels.push(panel.to_owned());
        true
    }

    fn unlist(&mut self, panel: &str) {
        self.panels.retain(|known| known != panel);
        if self.active.as_deref() == Some(panel) {
            self.active = self.panels.first().cloned();
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DockOp {
    Open {
        edge: DockEdge,
    },
    Collapse {
        edge: DockEdge,
    },
    Toggle {
        edge: DockEdge,
    },
    Resize {
        edge: DockEdge,
        size: f32,
    },
    Activate {
        edge: DockEdge,
        panel: String,
    },
    AddPanel {
        edge: DockEdge,
        panel: String,
    },
    RemovePanel {
        edge: DockEdge,
        panel: String,
    },
    MovePanel {
        panel: String,
        edge: DockEdge,
        index: usize,
    },
}

pub fn valid_panel_id(panel: &str) -> bool {
    !panel.is_empty()
        && panel.len() <= MAX_PANEL_ID_LEN
        && !panel.chars().any(|c| c.is_control() || c.is_whitespace())
}

pub fn clamp_size(size: f32) -> Option<u32> {
    size.is_finite().then(|| {
        size.round()
            .clamp(MIN_DOCK_SIZE as f32, MAX_DOCK_SIZE as f32) as u32
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Docks {
    #[serde(
        default,
        skip_serializing_if = "DockRail::is_default",
        deserialize_with = "json::lenient"
    )]
    pub left: DockRail,
    #[serde(
        default,
        skip_serializing_if = "DockRail::is_default",
        deserialize_with = "json::lenient"
    )]
    pub right: DockRail,
    #[serde(
        default,
        skip_serializing_if = "DockRail::is_default",
        deserialize_with = "json::lenient"
    )]
    pub top: DockRail,
    #[serde(
        default,
        skip_serializing_if = "DockRail::is_default",
        deserialize_with = "json::lenient"
    )]
    pub bottom: DockRail,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "removed_panels"
    )]
    pub removed: Vec<String>,
}

fn removed_panels<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct RemovedPanelsVisitor;

    impl<'de> serde::de::Visitor<'de> for RemovedPanelsVisitor {
        type Value = Vec<String>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a list of removed dock panel ids")
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            let mut kept: Vec<String> = Vec::new();
            while let Some(BoundedPanelId(panel)) = seq.next_element::<BoundedPanelId>()? {
                let Some(panel) = panel else {
                    continue;
                };
                if let Some(pos) = kept.iter().position(|known| known == &panel) {
                    kept.remove(pos);
                } else if kept.len() >= MAX_REMOVED_PANELS {
                    kept.remove(0);
                }
                kept.push(panel);
            }
            Ok(kept)
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::MapAccess<'de>,
        {
            while map
                .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                .is_some()
            {}
            Ok(Vec::new())
        }
    }

    deserializer.deserialize_any(RemovedPanelsVisitor)
}

impl Docks {
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty()
            && DockEdge::ALL
                .iter()
                .all(|edge| self.rail(*edge).is_default())
    }

    pub fn is_removed(&self, panel: &str) -> bool {
        self.removed.iter().any(|known| known == panel)
    }

    fn restore(&mut self, panel: &str) {
        self.removed.retain(|known| known != panel);
    }

    fn mark_removed(&mut self, panel: &str) {
        if !valid_panel_id(panel) || self.is_removed(panel) {
            return;
        }
        if self.removed.len() >= MAX_REMOVED_PANELS {
            self.removed.remove(0);
        }
        self.removed.push(panel.to_owned());
    }

    pub fn rail(&self, edge: DockEdge) -> &DockRail {
        match edge {
            DockEdge::Left => &self.left,
            DockEdge::Right => &self.right,
            DockEdge::Top => &self.top,
            DockEdge::Bottom => &self.bottom,
        }
    }

    pub fn rail_mut(&mut self, edge: DockEdge) -> &mut DockRail {
        match edge {
            DockEdge::Left => &mut self.left,
            DockEdge::Right => &mut self.right,
            DockEdge::Top => &mut self.top,
            DockEdge::Bottom => &mut self.bottom,
        }
    }

    pub fn edge_of(&self, panel: &str) -> Option<DockEdge> {
        DockEdge::ALL
            .into_iter()
            .find(|edge| self.rail(*edge).panels.iter().any(|known| known == panel))
    }

    pub fn apply(&mut self, op: DockOp) -> bool {
        let before = self.clone();
        match op {
            DockOp::Open { edge } => self.rail_mut(edge).collapsed = false,
            DockOp::Collapse { edge } => self.rail_mut(edge).collapsed = true,
            DockOp::Toggle { edge } => {
                let rail = self.rail_mut(edge);
                rail.collapsed = !rail.collapsed;
            }
            DockOp::Resize { edge, size } => {
                if let Some(size) = clamp_size(size) {
                    self.rail_mut(edge).size = Some(size);
                }
            }
            DockOp::Activate { edge, panel } => {
                if valid_panel_id(&panel) && self.has_room(edge, &panel) {
                    self.restore(&panel);
                    self.take_from_other_edges(edge, &panel);
                    let rail = self.rail_mut(edge);
                    if rail.list(&panel) {
                        rail.active = Some(panel);
                        rail.collapsed = false;
                    }
                }
            }
            DockOp::AddPanel { edge, panel } => {
                if valid_panel_id(&panel) {
                    self.restore(&panel);
                    if self.edge_of(&panel).is_none() {
                        self.rail_mut(edge).list(&panel);
                    }
                }
            }
            DockOp::RemovePanel { panel, .. } => {
                for edge in DockEdge::ALL {
                    self.rail_mut(edge).unlist(&panel);
                }
                self.mark_removed(&panel);
            }
            DockOp::MovePanel { panel, edge, index } => {
                if valid_panel_id(&panel) && self.has_room(edge, &panel) {
                    self.restore(&panel);
                    let was_active = self
                        .edge_of(&panel)
                        .is_some_and(|from| self.rail(from).active.as_deref() == Some(&panel));
                    self.take_from_other_edges(edge, &panel);
                    let rail = self.rail_mut(edge);
                    rail.panels.retain(|known| known != &panel);
                    let at = index.min(rail.panels.len());
                    rail.panels.insert(at, panel.clone());
                    if was_active || rail.active.is_none() {
                        rail.active = Some(panel);
                    }
                }
            }
        }
        *self != before
    }

    fn has_room(&self, edge: DockEdge, panel: &str) -> bool {
        let rail = self.rail(edge);
        rail.panels.len() < MAX_DOCK_PANELS || rail.panels.iter().any(|known| known == panel)
    }

    fn take_from_other_edges(&mut self, keep: DockEdge, panel: &str) {
        for edge in DockEdge::ALL {
            if edge != keep {
                self.rail_mut(edge).unlist(panel);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(docks: &mut Docks, edge: DockEdge, panel: &str) {
        docks.apply(DockOp::AddPanel {
            edge,
            panel: panel.into(),
        });
    }

    #[test]
    fn a_fresh_window_has_no_dock_state_and_serialises_nothing() {
        let docks = Docks::default();
        assert!(docks.is_empty());
        assert_eq!(serde_json::to_value(&docks).unwrap(), serde_json::json!({}));
    }

    #[test]
    fn resizes_clamp_and_refuse_non_finite_sizes() {
        let mut docks = Docks::default();
        assert!(docks.apply(DockOp::Resize {
            edge: DockEdge::Left,
            size: 10.0,
        }));
        assert_eq!(docks.left.size, Some(MIN_DOCK_SIZE));
        assert!(docks.apply(DockOp::Resize {
            edge: DockEdge::Bottom,
            size: 1.0e9,
        }));
        assert_eq!(docks.bottom.size, Some(MAX_DOCK_SIZE));
        assert!(!docks.apply(DockOp::Resize {
            edge: DockEdge::Top,
            size: f32::NAN,
        }));
        assert_eq!(docks.top.size_or(DockEdge::Top), 220);
    }

    #[test]
    fn a_panel_lives_on_one_edge_and_moving_it_keeps_it_active() {
        let mut docks = Docks::default();
        add(&mut docks, DockEdge::Right, "chat");
        add(&mut docks, DockEdge::Right, "notes");
        add(&mut docks, DockEdge::Left, "chat");
        assert_eq!(docks.right.panels, vec!["chat", "notes"]);
        assert!(docks.left.panels.is_empty());
        docks.apply(DockOp::Activate {
            edge: DockEdge::Right,
            panel: "chat".into(),
        });
        docks.apply(DockOp::MovePanel {
            panel: "chat".into(),
            edge: DockEdge::Bottom,
            index: 9,
        });
        assert_eq!(docks.right.panels, vec!["notes"]);
        assert_eq!(docks.right.active.as_deref(), Some("notes"));
        assert_eq!(docks.bottom.panels, vec!["chat"]);
        assert_eq!(docks.bottom.active.as_deref(), Some("chat"));
    }

    #[test]
    fn order_follows_saved_panels_then_new_registrations() {
        let mut docks = Docks::default();
        add(&mut docks, DockEdge::Left, "b");
        add(&mut docks, DockEdge::Left, "a");
        let rail = &docks.left;
        assert_eq!(rail.ordered(&["a", "c", "b"]), vec!["b", "a", "c"]);
        assert_eq!(rail.active_of(&["c"]), Some("c"));
    }

    #[test]
    fn hostile_panel_ids_and_malformed_rails_are_refused() {
        let mut docks = Docks::default();
        assert!(!docks.apply(DockOp::AddPanel {
            edge: DockEdge::Left,
            panel: String::new(),
        }));
        assert!(!docks.apply(DockOp::AddPanel {
            edge: DockEdge::Left,
            panel: "a b".into(),
        }));
        assert!(!docks.apply(DockOp::AddPanel {
            edge: DockEdge::Left,
            panel: "x".repeat(MAX_PANEL_ID_LEN + 1),
        }));
        for index in 0..MAX_DOCK_PANELS + 4 {
            add(&mut docks, DockEdge::Top, &format!("p{index}"));
        }
        assert_eq!(docks.top.panels.len(), MAX_DOCK_PANELS);
        let parsed: Docks = serde_json::from_value(serde_json::json!({
            "left": {"size": "wide", "panels": 4},
            "right": {"collapsed": true, "size": 400, "active": "chat", "panels": ["chat"]}
        }))
        .unwrap();
        assert!(parsed.left.is_default());
        assert!(parsed.right.collapsed);
        assert_eq!(parsed.right.size_or(DockEdge::Right), 400);
    }

    #[test]
    fn a_removed_panel_stays_removed_until_added_moved_or_activated_again() {
        let mut docks = Docks::default();
        assert!(docks.apply(DockOp::RemovePanel {
            edge: DockEdge::Right,
            panel: "chat".into(),
        }));
        assert!(docks.is_removed("chat"));
        assert!(!docks.is_empty());
        let saved = serde_json::to_value(&docks).unwrap();
        assert_eq!(saved, serde_json::json!({"removed": ["chat"]}));
        let parsed: Docks = serde_json::from_value(saved).unwrap();
        assert!(parsed.is_removed("chat"));
        assert!(!docks.apply(DockOp::RemovePanel {
            edge: DockEdge::Right,
            panel: "a b".into(),
        }));
        for op in [
            DockOp::AddPanel {
                edge: DockEdge::Left,
                panel: "chat".into(),
            },
            DockOp::MovePanel {
                panel: "chat".into(),
                edge: DockEdge::Bottom,
                index: 0,
            },
            DockOp::Activate {
                edge: DockEdge::Top,
                panel: "chat".into(),
            },
        ] {
            docks.apply(DockOp::RemovePanel {
                edge: DockEdge::Right,
                panel: "chat".into(),
            });
            assert!(docks.is_removed("chat"));
            assert!(docks.apply(op.clone()));
            assert!(!docks.is_removed("chat"), "{op:?} brings it back");
        }
        for index in 0..MAX_REMOVED_PANELS + 3 {
            docks.apply(DockOp::RemovePanel {
                edge: DockEdge::Left,
                panel: format!("p{index}"),
            });
        }
        assert_eq!(docks.removed.len(), MAX_REMOVED_PANELS);
        assert!(!docks.is_removed("p0"));
        let lenient: Docks = serde_json::from_value(serde_json::json!({"removed": 4})).unwrap();
        assert!(lenient.removed.is_empty());
    }

    #[test]
    fn a_saved_removed_list_loads_valid_unique_and_capped_to_the_newest() {
        let mut saved: Vec<serde_json::Value> = (0..300)
            .map(|index| serde_json::json!(format!("p{index}")))
            .collect();
        saved.push(serde_json::json!("p299"));
        saved.push(serde_json::json!("a b"));
        saved.push(serde_json::json!(""));
        saved.push(serde_json::json!(7));
        saved.push(serde_json::json!("x".repeat(MAX_PANEL_ID_LEN + 1)));
        saved.push(serde_json::json!("p10"));
        let parsed: Docks =
            serde_json::from_value(serde_json::json!({ "removed": saved })).unwrap();
        let mut expected: Vec<String> = (0..300)
            .filter(|index| *index != 10 && *index != 299)
            .map(|index| format!("p{index}"))
            .collect();
        expected.push("p299".into());
        expected.push("p10".into());
        let expected = expected.split_off(expected.len() - MAX_REMOVED_PANELS);
        assert_eq!(parsed.removed, expected);
        assert_eq!(parsed.removed.len(), MAX_REMOVED_PANELS);
        let mut docks = parsed;
        docks.apply(DockOp::RemovePanel {
            edge: DockEdge::Left,
            panel: "fresh".into(),
        });
        assert_eq!(docks.removed.len(), MAX_REMOVED_PANELS);
        assert_eq!(docks.removed.last().map(String::as_str), Some("fresh"));
    }

    #[test]
    fn moving_or_activating_into_a_full_rail_keeps_source_placement() {
        let mut docks = Docks::default();
        for index in 0..MAX_DOCK_PANELS {
            add(&mut docks, DockEdge::Bottom, &format!("b{index}"));
        }
        add(&mut docks, DockEdge::Right, "chat");
        assert!(docks.apply(DockOp::Activate {
            edge: DockEdge::Right,
            panel: "chat".into(),
        }));
        let before = docks.clone();
        assert!(!docks.apply(DockOp::MovePanel {
            panel: "chat".into(),
            edge: DockEdge::Bottom,
            index: 0,
        }));
        assert_eq!(docks, before);
        assert!(!docks.apply(DockOp::Activate {
            edge: DockEdge::Bottom,
            panel: "chat".into(),
        }));
        assert_eq!(docks, before);
    }

    #[test]
    fn saved_dock_rails_validate_and_cap_panels_and_active_ids() {
        let mut panels: Vec<serde_json::Value> = vec![
            serde_json::json!(""),
            serde_json::json!("bad id"),
            serde_json::json!(99),
            serde_json::json!("x".repeat(MAX_PANEL_ID_LEN + 1)),
            serde_json::json!("p0"),
        ];
        for index in 0..MAX_DOCK_PANELS + 20 {
            panels.push(serde_json::json!(format!("p{index}")));
        }
        let parsed: Docks = serde_json::from_value(serde_json::json!({
            "left": {
                "active": "x".repeat(MAX_PANEL_ID_LEN + 1),
                "panels": panels,
            },
            "right": {
                "active": "chat",
                "panels": ["chat", "chat", "notes"],
            }
        }))
        .unwrap();
        assert_eq!(parsed.left.active, None);
        assert_eq!(parsed.left.panels.len(), MAX_DOCK_PANELS);
        assert_eq!(parsed.left.panels.first().map(String::as_str), Some("p0"));
        assert_eq!(parsed.left.panels.last().map(String::as_str), Some("p63"));
        assert_eq!(parsed.right.active.as_deref(), Some("chat"));
        assert_eq!(parsed.right.panels, vec!["chat", "notes"]);
    }
}
