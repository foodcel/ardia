use super::SessionData;
use crate::groups::TabGroup;
use crate::ids::{GroupId, ProfileId, SplitId, TabId, WindowId};
use crate::model::Millis;
use crate::splits::SplitView;
use crate::state::BrowserState;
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

    fn without_pins_of(&self, profiles: &HashSet<ProfileId>, now: Millis) -> Self {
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
            if w.tab_ids.is_empty() {
                let shell = TabId::new(format!("{}-held", w.id));
                let tab = Tab::new(shell.clone(), w.id.clone(), w.profile_id.clone(), "", now);
                held.tabs.insert(shell.clone(), tab);
                w.active_tab_ids.insert(w.profile_id.clone(), shell.clone());
                w.tab_ids.push(shell);
            }
        }
        held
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
        let mut parked = HashSet::new();
        for (profile, pins) in &closed.persisted.parked_pins {
            if !persisted.parked_pins.contains_key(profile) {
                persisted.parked_pins.insert(profile.clone(), pins.clone());
                parked.insert(profile.clone());
            }
        }
        if !parked.is_empty() {
            persisted.held = Some(Arc::new(held.without_pins_of(&parked, now)));
        }
        self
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
}
