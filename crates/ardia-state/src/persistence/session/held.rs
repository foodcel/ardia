use super::SessionData;
use crate::groups::TabGroup;
use crate::ids::{GroupId, SplitId, TabId, WindowId};
use crate::splits::SplitView;
use crate::tabs::Tab;
use crate::windows::BrowserWindow;
use indexmap::IndexMap;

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
        HeldSession {
            windows: std::mem::take(&mut data.windows),
            window_order: std::mem::take(&mut data.window_order),
            focused_window_id: data.focused_window_id.take(),
            tabs: std::mem::take(&mut data.tabs),
            groups: std::mem::take(&mut data.groups),
            splits: std::mem::take(&mut data.splits),
        }
    }

    pub fn saved_windows(&self) -> impl Iterator<Item = &BrowserWindow> + Clone {
        self.window_order
            .iter()
            .filter_map(|id| self.windows.get(id))
            .filter(|w| w.kind.is_saved())
    }
}
