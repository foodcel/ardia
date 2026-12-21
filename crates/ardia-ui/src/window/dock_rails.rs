use std::cell::Cell;
use std::sync::Arc;

use ardia_state::docks::{DockEdge, DockOp, Docks, MIN_DOCK_SIZE};
use ardia_state::{Action, WindowId};
use gpui::{
    AnyElement, App, Context, DragMoveEvent, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Point, Render, SharedString, Styled, Window, div, prelude::*,
};

use crate::UiHost;
use crate::chrome_slots::{self, DockPanel, SlotId};
use crate::look::Palette;
use crate::primitives::tokens::space;
use crate::scale::px;
use crate::window::layout::{ChromeLayout, Rect};
use crate::window::place_at::PlaceAt;

pub const HEADER: f32 = 28.0;

/// How much of a floating rail still pushes the page: its smallest size, an icon column.
pub const PUSHED_STRIP: f32 = MIN_DOCK_SIZE as f32;

#[derive(Clone)]
pub struct RailPlan {
    pub edge: DockEdge,
    pub rect: Option<Rect>,
    pub panels: Vec<DockPanel>,
    pub handles: Vec<u64>,
    pub active: usize,
}

impl RailPlan {
    pub fn lit(&self, highlighted: Option<u64>) -> Option<u64> {
        highlighted.filter(|handle| self.handles.contains(handle))
    }

    pub fn shows_header(&self) -> bool {
        self.panels.len() > 1
            || self
                .panels
                .get(self.active)
                .is_none_or(|panel| panel.header)
    }

    /// Only the rail's first `PUSHED_STRIP` pushes the page, and the rest opens over it, when every
    /// panel on it asked to.
    pub fn floats(&self) -> bool {
        !self.panels.is_empty() && self.panels.iter().all(|panel| panel.float)
    }

    pub fn opens_over_page(&self) -> bool {
        self.floats() && self.extent() > PUSHED_STRIP
    }

    fn extent(&self) -> f32 {
        self.rect.map_or(0.0, |rect| match self.edge {
            DockEdge::Left | DockEdge::Right => rect.w,
            DockEdge::Top | DockEdge::Bottom => rect.h,
        })
    }
}

pub fn plan(docks: &Docks, private: bool) -> Vec<RailPlan> {
    let any_entries = DockEdge::ALL
        .into_iter()
        .any(|edge| chrome_slots::contributed_in(SlotId::dock(edge), private));
    if !chrome_slots::has_dock_panels() && !any_entries {
        return Vec::new();
    }
    let shown = chrome_slots::shown_dock_handles_in(docks, private);
    DockEdge::ALL
        .into_iter()
        .filter_map(|edge| {
            let rail = docks.rail(edge);
            let slot = SlotId::dock(edge);
            if rail.collapsed || chrome_slots::muted(slot) {
                return None;
            }
            let here: Vec<(u64, &DockPanel)> = shown
                .iter()
                .filter(|(at, _, _)| *at == edge)
                .map(|(_, handle, panel)| (*handle, panel))
                .collect();
            if here.is_empty() && !chrome_slots::contributed_in(slot, private) {
                return None;
            }
            let ids: Vec<&str> = here.iter().map(|(_, panel)| panel.id.as_ref()).collect();
            let order = rail.ordered(&ids);
            let active_id = rail.active_of(&ids);
            let (handles, panels): (Vec<u64>, Vec<DockPanel>) = order
                .iter()
                .filter_map(|id| here.iter().find(|(_, panel)| panel.id.as_ref() == *id))
                .map(|(handle, panel)| (*handle, (*panel).clone()))
                .unzip();
            let active = panels
                .iter()
                .position(|panel| Some(panel.id.as_ref()) == active_id)
                .unwrap_or(0);
            Some(RailPlan {
                edge,
                rect: None,
                panels,
                handles,
                active,
            })
        })
        .collect()
}

pub fn reserve(
    plans: &mut [RailPlan],
    docks: &Docks,
    layout: &mut ChromeLayout,
    side_room: f32,
) -> Option<Rect> {
    let mut sizes = [0.0; 4];
    for plan in plans.iter().filter(|plan| !plan.floats()) {
        sizes[edge_slot(plan.edge)] = docks.rail(plan.edge).size_or(plan.edge) as f32;
    }
    let (rects, side) = layout.reserve_docks_and_side_panels(sizes, side_room);
    for plan in plans.iter_mut() {
        plan.rect = rects[edge_slot(plan.edge)].filter(|_| !plan.floats());
    }
    float_over(plans, docks, layout.page_area());
    let mut inset = [0.0; 4];
    for plan in plans.iter().filter(|plan| plan.floats()) {
        inset[edge_slot(plan.edge)] = plan.extent().min(PUSHED_STRIP);
    }
    layout.inset_page(inset);
    side
}

/// Places the floating rails along their edges of `area`, the page and their own strips beside it.
pub fn float_over(plans: &mut [RailPlan], docks: &Docks, area: Rect) {
    let mut sizes = [0.0; 4];
    for plan in plans.iter().filter(|plan| plan.floats()) {
        sizes[edge_slot(plan.edge)] = docks.rail(plan.edge).size_or(plan.edge) as f32;
    }
    let rects = over_page(sizes, area);
    for plan in plans.iter_mut().filter(|plan| plan.floats()) {
        plan.rect = rects[edge_slot(plan.edge)];
    }
}

/// The floating rails' places, with the corners of the pushed ones: the side rails take the page's
/// full height, the top and bottom ones the room between them. Opposite rails share the page.
fn over_page([left, right, top, bottom]: [f32; 4], page: Rect) -> [Option<Rect>; 4] {
    let fit = |a: f32, b: f32, span: f32| {
        let scale = (span / (a + b)).min(1.0);
        [a * scale, b * scale]
    };
    let [left, right] = fit(left, right, page.w);
    let [top, bottom] = fit(top, bottom, page.h);
    let inner_x = page.x + left;
    let inner_w = page.w - left - right;
    [
        Rect::new(page.x, page.y, left, page.h),
        Rect::new(page.right() - right, page.y, right, page.h),
        Rect::new(inner_x, page.y, inner_w, top),
        Rect::new(inner_x, page.bottom() - bottom, inner_w, bottom),
    ]
    .map(|rect| (rect.w >= 1.0 && rect.h >= 1.0).then_some(rect))
}

fn edge_slot(edge: DockEdge) -> usize {
    DockEdge::ALL
        .iter()
        .position(|known| *known == edge)
        .unwrap_or(0)
}

/// `size` is the rail's size when the drag began.
#[derive(Clone, Copy)]
struct DockDrag {
    edge: DockEdge,
    size: f32,
}

thread_local! {
    /// Where the last press on a splitter landed.
    static PRESS: Cell<Point<Pixels>> = const { Cell::new(Point::new(Pixels::ZERO, Pixels::ZERO)) };
}

struct DragGhost;

impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn dispatch(host: &Arc<dyn UiHost>, window: &WindowId, op: DockOp) {
    host.dispatch(Action::Dock {
        window: window.clone(),
        op,
    });
}

fn dragged_size(drag: DockDrag, press: Point<Pixels>, at: Point<Pixels>) -> f32 {
    let grown = match drag.edge {
        DockEdge::Left => at.x - press.x,
        DockEdge::Right => press.x - at.x,
        DockEdge::Top => at.y - press.y,
        DockEdge::Bottom => press.y - at.y,
    };
    drag.size + crate::scale::points(grown)
}

/// The grab strip spans the gap between the rail and the page, centred on it, at the width of the
/// sidebar's edge: the pages on either side are native windows that would swallow the press.
fn splitter(edge: DockEdge, size: f32, gap: f32, p: &Palette) -> AnyElement {
    let thick = crate::window::layout::RESIZE_HANDLE;
    let width = px(thick);
    let out = px(-(gap.max(0.0) + thick) / 2.0);
    let base = crate::primitives::shapes::Divider::resize_handle(
        SharedString::from(format!("dock-splitter-{}", edge.as_str())),
        p,
    )
    .debug_selector(move || format!("dock-splitter-{}", edge.as_str()))
    .absolute();
    let placed = match edge {
        DockEdge::Left => base
            .top_0()
            .bottom_0()
            .right(out)
            .w(width)
            .cursor_col_resize(),
        DockEdge::Right => base
            .top_0()
            .bottom_0()
            .left(out)
            .w(width)
            .cursor_col_resize(),
        DockEdge::Top => base
            .left_0()
            .right_0()
            .bottom(out)
            .h(width)
            .cursor_row_resize(),
        DockEdge::Bottom => base
            .left_0()
            .right_0()
            .top(out)
            .h(width)
            .cursor_row_resize(),
    };
    placed
        .on_mouse_down(MouseButton::Left, |event: &MouseDownEvent, _, _| {
            PRESS.set(event.position)
        })
        .on_drag(DockDrag { edge, size }, |_, _, _, cx| cx.new(|_| DragGhost))
        .into_any_element()
}

fn header(plan: &RailPlan, host: &Arc<dyn UiHost>, window: &WindowId, p: &Palette) -> AnyElement {
    let edge = plan.edge;
    div()
        .flex_none()
        .h(px(HEADER))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(space::XXS))
        .px(px(space::S))
        .border_b(px(crate::primitives::tokens::THICK_HAIRLINE))
        .border_color(p.divider)
        .children(plan.panels.iter().enumerate().map(|(index, panel)| {
            let selected = index == plan.active;
            let host = Arc::clone(host);
            let window = window.clone();
            let id = panel.id.clone();
            let selector = format!("dock-tab-{}-{}", edge.as_str(), panel.id);
            crate::primitives::list::ListRow::compact_tab(
                SharedString::from(selector.clone()),
                panel.title.clone(),
                selected,
                p,
            )
            .debug_selector(move || selector)
            .on_click(move |_, _, _| {
                dispatch(
                    &host,
                    &window,
                    DockOp::Activate {
                        edge,
                        panel: id.to_string(),
                    },
                )
            })
        }))
        .into_any_element()
}

pub fn rail(
    plan: &RailPlan,
    host: &Arc<dyn UiHost>,
    window: &WindowId,
    p: &Palette,
    radius: f32,
    gap: f32,
) -> AnyElement {
    let edge = plan.edge;
    let size = plan.extent();
    let resize_host = Arc::clone(host);
    let resize_window = window.clone();
    let body = plan
        .panels
        .get(plan.active)
        .map(|panel| match &panel.for_window {
            Some(views) => views.element(window.as_str()),
            None => crate::chrome_slots::Portal::new(panel.view.clone()).into_any_element(),
        });
    let lit = plan.lit(crate::chrome_slots::highlighted());
    let element = div()
        .id(SharedString::from(format!("dock-rail-{}", edge.as_str())))
        .debug_selector(move || format!("dock-rail-{}", edge.as_str()))
        .size_full()
        .relative()
        .flex()
        .flex_col()
        .bg(p.card)
        .rounded(px(radius))
        .border_1()
        .border_color(p.card_edge)
        .text_color(p.text)
        .on_drag_move(move |event: &DragMoveEvent<DockDrag>, _, cx: &mut App| {
            let drag = *event.drag(cx);
            if drag.edge != edge {
                return;
            }
            dispatch(
                &resize_host,
                &resize_window,
                DockOp::Resize {
                    edge,
                    size: dragged_size(drag, PRESS.get(), event.event.position),
                },
            );
        })
        .children(plan.shows_header().then(|| header(plan, host, window, p)))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .rounded_b(px(radius))
                .children(body),
        )
        .child(splitter(edge, size, gap, p))
        .into_any_element();
    match lit {
        Some(handle) => crate::chrome_slots::outlined(handle, true, element),
        None => element,
    }
}

pub fn placed(plan: &RailPlan, element: AnyElement) -> Option<AnyElement> {
    let rect = plan.rect?;
    Some(div().place_at(rect).child(element).into_any_element())
}

/// A floating rail opened past its strip, on Ardia's floating card (the peeked sidebar's surface),
/// which cuts its hole in the page. The page starts after the strip, so the hole only reaches the
/// opened part. The inner edge keeps a strip of card for the splitter, since the panel's own page
/// would swallow a press there.
pub fn floating(
    plan: &RailPlan,
    element: AnyElement,
    look: &crate::look::Look,
    window: [f32; 2],
    radius: f32,
) -> Option<AnyElement> {
    let rect = plan.rect?;
    let strip = px(crate::window::layout::RESIZE_HANDLE);
    let body = match plan.edge {
        DockEdge::Left => div().size_full().pr(strip),
        DockEdge::Right => div().size_full().pl(strip),
        DockEdge::Top => div().size_full().pb(strip),
        DockEdge::Bottom => div().size_full().pt(strip),
    };
    let card = crate::sidebar::peek_backdrop::FloatingCard {
        backdrop_id: "dock-float-backdrop",
        window,
        rect,
        radius,
        keep_active: false,
        painted: None,
        elevation: 1.0,
    };
    let shell = div().id(SharedString::from(format!(
        "dock-float-{}",
        plan.edge.as_str()
    )));
    Some(
        crate::sidebar::peek_backdrop::floating_card(shell, look, card, body.child(element))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, TestAppContext};

    use super::*;

    #[test]
    fn floating_rails_never_overlap_and_give_the_sides_the_corners() {
        let page = Rect::new(10.0, 20.0, 1000.0, 600.0);
        assert_eq!(
            over_page([200.0, 300.0, 100.0, 150.0], page),
            [
                Some(Rect::new(10.0, 20.0, 200.0, 600.0)),
                Some(Rect::new(710.0, 20.0, 300.0, 600.0)),
                Some(Rect::new(210.0, 20.0, 500.0, 100.0)),
                Some(Rect::new(210.0, 470.0, 500.0, 150.0)),
            ]
        );
        assert_eq!(
            over_page([0.0, 0.0, 100.0, 0.0], page),
            [None, None, Some(Rect::new(10.0, 20.0, 1000.0, 100.0)), None],
            "a lone rail spans its whole edge"
        );
        assert_eq!(
            over_page([1500.0, 500.0, 100.0, 0.0], page),
            [
                Some(Rect::new(10.0, 20.0, 750.0, 600.0)),
                Some(Rect::new(760.0, 20.0, 250.0, 600.0)),
                None,
                None,
            ],
            "side rails wider than the page share it"
        );
    }

    #[gpui::test]
    fn a_floating_rails_strip_pushes_the_page_and_only_the_opened_panel_covers_it(
        cx: &mut TestAppContext,
    ) {
        use crate::tests::support::Browser;
        let browser = Browser::open_with(cx, |host| host.enable_page_slots());
        let visual = gpui::VisualTestContext::from_window(browser.handle.into(), cx);
        visual.simulate_resize(gpui::size(gpui::px(1150.0), gpui::px(820.0)));
        visual.simulate_scale_factor_change(1.0);
        browser.new_tab(cx, "https://example.com/");
        let page = |cx: &mut TestAppContext| {
            browser.redraw(cx);
            cx.run_until_parked();
            browser.redraw(cx);
            browser.host.measured_page_slots()[0].1
        };
        let resize = |cx: &mut TestAppContext, edge: DockEdge, size: f32| {
            let window = browser.window.clone();
            let op = DockOp::Resize { edge, size };
            browser.act(cx, Action::Dock { window, op });
        };
        let bare = page(cx);
        let strip = f64::from(PUSHED_STRIP);
        for edge in [DockEdge::Left, DockEdge::Right] {
            let handle = cx.update(|cx| {
                let panel = DockPanel {
                    id: "p.rail".into(),
                    title: "Rail".into(),
                    owner: "plugin:p".into(),
                    header: false,
                    float: true,
                    for_window: None,
                    view: cx.new(|_| Blank).into(),
                };
                chrome_slots::register_dock_panel(edge, panel, cx)
            });
            resize(cx, edge, PUSHED_STRIP);
            let beside = page(cx);
            let left = if edge == DockEdge::Left { strip } else { 0.0 };
            assert_eq!(
                (beside.x, beside.width),
                (bare.x + left, bare.width - strip),
                "{edge:?}: the strip pushes the page"
            );
            assert!(browser.host.measured_page_holes().is_empty(), "{edge:?}");

            resize(cx, edge, PUSHED_STRIP + 300.0);
            assert_eq!(page(cx), beside, "{edge:?}: the opened panel moves nothing");
            let holes = browser.host.measured_page_holes();
            let covered = holes
                .iter()
                .map(|hole| {
                    let from = hole.frame.x.max(beside.x);
                    let to = (hole.frame.x + hole.frame.width).min(beside.x + beside.width);
                    to - from
                })
                .fold(0.0, f64::max);
            assert!((covered - 300.0).abs() <= 1.0, "{edge:?}: {holes:?}");
            assert!(cx.update(|cx| handle.dispose(cx)));
            assert_eq!(
                page(cx),
                bare,
                "{edge:?}: a closed dock gives the room back"
            );
        }
    }

    struct Blank;

    impl Render for Blank {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui::test]
    fn hovering_a_dock_row_in_the_inspector_lights_up_its_live_rail(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let panel = DockPanel {
                id: "p.chat".into(),
                title: "Chat".into(),
                owner: "plugin:p".into(),
                header: true,
                float: false,
                for_window: None,
                view: cx.new(|_| Blank).into(),
            };
            let handle = chrome_slots::register_dock_panel(DockEdge::Right, panel, cx);
            let row = chrome_slots::dock_panels(cx)[0].id;
            assert_eq!(
                row,
                handle.id(),
                "the Inspector row carries the dock handle"
            );
            let plans = plan(&Docks::default(), false);
            let rail = plans
                .iter()
                .find(|rail| rail.edge == DockEdge::Right)
                .expect("the right rail is planned");
            assert_eq!(rail.handles, vec![row]);
            assert_eq!(rail.lit(chrome_slots::highlighted()), None);
            assert!(chrome_slots::set_highlight(Some(row), cx));
            assert_eq!(rail.lit(chrome_slots::highlighted()), Some(row));
            assert_eq!(rail.lit(Some(row + 1)), None, "other rows leave it alone");
            assert!(chrome_slots::set_highlight(None, cx));
            assert!(handle.dispose(cx));
        });
    }

    #[gpui::test]
    fn a_lone_headerless_panel_drops_the_title_strip_but_a_shared_rail_keeps_it(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            let panel = |id: &'static str, header: bool, cx: &mut App| DockPanel {
                id: id.into(),
                title: id.into(),
                owner: "plugin:p".into(),
                header,
                float: false,
                for_window: None,
                view: cx.new(|_| Blank).into(),
            };
            let rail = || {
                plan(&Docks::default(), false)
                    .into_iter()
                    .find(|rail| rail.edge == DockEdge::Left)
                    .expect("the left rail is planned")
            };
            let bare = panel("p.rail", false, cx);
            let lone = chrome_slots::register_dock_panel(DockEdge::Left, bare, cx);
            assert!(!rail().shows_header());
            let titled = panel("p.other", true, cx);
            let other = chrome_slots::register_dock_panel(DockEdge::Left, titled, cx);
            assert!(rail().shows_header(), "two panels need the strip to switch");
            assert!(other.dispose(cx));
            assert!(!rail().shows_header());
            assert!(lone.dispose(cx));
        });
    }
}
