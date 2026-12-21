use super::SessionData;
use crate::groups::TabGroup;
use crate::ids::{GroupId, ProfileId, SplitId, TabId, WindowId};
use crate::model::Millis;
use crate::splits::SplitView;
use crate::state::{BrowserState, Persisted};
use crate::tabs::Tab;
use crate::windows::BrowserWindow;
use indexmap::IndexMap;
use std::collections::HashSet;
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeldSession {
    pub windows: IndexMap<WindowId, BrowserWindow>,
    pub window_order: Vec<WindowId>,
    pub focused_window_id: Option<WindowId>,
    pub tabs: IndexMap<TabId, Tab>,
    pub groups: IndexMap<GroupId, TabGroup>,
    pub splits: IndexMap<SplitId, SplitView>,
}

impl HeldSession {
    pub(super) fn hold(wanted: bool, data: &mut SessionData) {
        if wanted && !data.windows.is_empty() {
            data.held = Some(Self::take(data));
        }
    }

    fn take(data: &mut SessionData) -> HeldSession {
        let mut window_order: Vec<WindowId> = Vec::new();
        for id in data.window_order.iter().chain(data.windows.keys()) {
            if data.windows.contains_key(id) && !window_order.contains(id) {
                window_order.push(id.clone());
            }
        }
        HeldSession {
            windows: std::mem::take(&mut data.windows),
            window_order,
            focused_window_id: data.focused_window_id.take(),
            tabs: std::mem::take(&mut data.tabs),
            groups: std::mem::take(&mut data.groups),
            splits: std::mem::take(&mut data.splits),
        }
    }

    pub(crate) fn without_profile(
        &self,
        profile: &ProfileId,
        fallback: &ProfileId,
    ) -> Option<Self> {
        let touched = self.tabs.values().any(|t| &t.profile_id == profile)
            || self.groups.values().any(|g| &g.profile_id == profile)
            || self.windows.values().any(|w| &w.profile_id == profile);
        if !touched {
            return None;
        }
        let mut held = self.clone();
        held.tabs.retain(|_, t| &t.profile_id != profile);
        held.groups.retain(|_, g| &g.profile_id != profile);
        for w in held.windows.values_mut() {
            w.tab_ids.retain(|t| held.tabs.contains_key(t));
            w.active_tab_ids.shift_remove(profile);
            if &w.profile_id == profile {
                w.profile_id = fallback.clone();
            }
        }
        Some(held)
    }

    pub(crate) fn without_pins_of(&self, profiles: &HashSet<ProfileId>, now: Millis) -> Self {
        let mut held = self.clone();
        let pinned_groups: HashSet<GroupId> = held
            .groups
            .values()
            .filter(|g| g.pinned && profiles.contains(&g.profile_id))
            .map(|g| g.id.clone())
            .collect();
        let in_pinned_group: HashSet<TabId> = held
            .groups
            .values()
            .filter(|g| pinned_groups.contains(&g.id))
            .flat_map(|g| g.tab_ids.iter().cloned())
            .collect();
        held.tabs.retain(|id, t| {
            !profiles.contains(&t.profile_id) || !(t.is_pinned() || in_pinned_group.contains(id))
        });
        held.groups.retain(|id, _| !pinned_groups.contains(id));
        for w in held.windows.values_mut() {
            w.tab_ids.retain(|t| held.tabs.contains_key(t));
            w.active_tab_ids.retain(|_, t| held.tabs.contains_key(t));
            let shows_profile = w.tab_ids.iter().any(|t| {
                held.tabs
                    .get(t)
                    .is_some_and(|t| t.profile_id == w.profile_id)
            });
            if !shows_profile {
                let shell = TabId::new(format!("{}-held", w.id));
                let tab = Tab::new(shell.clone(), w.id.clone(), w.profile_id.clone(), "", now);
                held.tabs.insert(shell.clone(), tab);
                w.active_tab_ids.insert(w.profile_id.clone(), shell.clone());
                w.tab_ids.push(shell);
            }
        }
        held
    }

    fn without_layout_overrides(&self, auto_hide: bool, tab_layout: bool) -> Option<Self> {
        let overridden = |w: &BrowserWindow| {
            (auto_hide && w.auto_hide_tabs.is_some()) || (tab_layout && w.tab_layout.is_some())
        };
        if !self.windows.values().any(overridden) {
            return None;
        }
        let mut held = self.clone();
        for w in held.windows.values_mut() {
            if auto_hide {
                w.auto_hide_tabs = None;
            }
            if tab_layout {
                w.tab_layout = None;
            }
        }
        Some(held)
    }

    pub fn saved_windows(&self) -> impl Iterator<Item = &BrowserWindow> + Clone {
        self.window_order
            .iter()
            .filter_map(|id| self.windows.get(id))
            .filter(|w| w.kind.is_saved())
    }
}

impl BrowserState {
    pub(crate) fn with_held_pins_parked(mut self, now: Millis) -> BrowserState {
        let Some(held) = self.persisted.held.clone() else {
            return self;
        };
        let mut settings = (*self.settings).clone();
        settings.restore_session = false;
        let data = SessionData {
            profiles: self
                .profiles
                .iter()
                .map(|(id, p)| (id.clone(), (**p).clone()))
                .collect(),
            profile_order: (*self.profile_order).clone(),
            settings,
            windows: held.windows.clone(),
            window_order: held.window_order.clone(),
            tabs: held.tabs.clone(),
            groups: held.groups.clone(),
            splits: held.splits.clone(),
            ..SessionData::default()
        };
        let (closed, _) = BrowserState::hydrate(data, now);
        let persisted = Arc::make_mut(&mut self.persisted);
        for (profile, pins) in &closed.persisted.parked_pins {
            persisted
                .parked_pins
                .entry(profile.clone())
                .or_insert_with(|| pins.clone());
        }
        self
    }
}

pub(crate) fn without_profile(
    held: &Option<Arc<HeldSession>>,
    profile: &ProfileId,
    fallback: &ProfileId,
) -> Option<Arc<HeldSession>> {
    let pruned = held
        .as_ref()
        .and_then(|h| h.without_profile(profile, fallback));
    pruned.map(Arc::new).or_else(|| held.clone())
}

pub(crate) fn drop_layout_overrides(
    persisted: &mut Arc<Persisted>,
    auto_hide: bool,
    tab_layout: bool,
) {
    let cleared = persisted
        .held
        .as_ref()
        .and_then(|h| h.without_layout_overrides(auto_hide, tab_layout));
    if let Some(held) = cleared {
        Arc::make_mut(persisted).held = Some(Arc::new(held));
    }
}

pub(crate) fn drop_adopted_pins(persisted: &mut Arc<Persisted>, profile: &ProfileId, now: Millis) {
    let stripped = persisted
        .held
        .as_ref()
        .map(|h| h.without_pins_of(&HashSet::from([profile.clone()]), now));
    if let Some(held) = stripped {
        Arc::make_mut(persisted).held = Some(Arc::new(held));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::WindowKind;

    #[test]
    fn deleting_a_profile_prunes_its_held_tabs_and_rehomes_its_windows() {
        let (kept, gone) = (ProfileId::new("kept"), ProfileId::new("gone"));
        let window = WindowId::new("window");
        let mut held = HeldSession::default();
        let mut row = BrowserWindow::new(window.clone(), WindowKind::Main, gone.clone(), 0);
        for (id, profile) in [("a", &kept), ("b", &gone)] {
            let tab = TabId::new(id);
            row.tab_ids.push(tab.clone());
            row.active_tab_ids.insert(profile.clone(), tab.clone());
            let url = format!("https://{id}.test/");
            held.tabs.insert(
                tab.clone(),
                Tab::new(tab, window.clone(), profile.clone(), url, 0),
            );
        }
        held.windows.insert(window.clone(), row);
        held.window_order.push(window.clone());
        assert_eq!(held.without_profile(&ProfileId::new("other"), &kept), None);
        let pruned = held
            .without_profile(&gone, &kept)
            .expect("the profile had held rows");
        assert_eq!(
            pruned.tabs.keys().cloned().collect::<Vec<_>>(),
            [TabId::new("a")]
        );
        let row = &pruned.windows[&window];
        assert_eq!(row.tab_ids, [TabId::new("a")]);
        assert_eq!(row.profile_id, kept);
        assert!(!row.active_tab_ids.contains_key(&gone));
    }

    #[test]
    fn stripping_a_profile_s_pins_keeps_the_window_showing_that_profile() {
        let (shown, other) = (ProfileId::new("shown"), ProfileId::new("other"));
        let window = WindowId::new("window");
        let mut held = HeldSession::default();
        let mut row = BrowserWindow::new(window.clone(), WindowKind::Main, shown.clone(), 0);
        for (id, profile, pinned) in [("pin", &shown, true), ("plain", &other, false)] {
            let tab_id = TabId::new(id);
            let mut tab = Tab::new(
                tab_id.clone(),
                window.clone(),
                profile.clone(),
                "https://a.test/",
                0,
            );
            if pinned {
                tab.pin = Some(crate::model::TabPin::Row);
            }
            row.tab_ids.push(tab_id.clone());
            row.active_tab_ids.insert(profile.clone(), tab_id.clone());
            held.tabs.insert(tab_id, tab);
        }
        held.windows.insert(window.clone(), row);
        held.window_order.push(window.clone());
        let stripped = held.without_pins_of(&HashSet::from([shown.clone()]), 0);
        let row = &stripped.windows[&window];
        assert_eq!(row.profile_id, shown);
        assert!(
            row.tab_ids
                .iter()
                .any(|t| stripped.tabs[t].profile_id == shown)
        );
        assert!(row.active_tab_ids.contains_key(&shown));
        assert!(!stripped.tabs.contains_key(&TabId::new("pin")));
    }
}
