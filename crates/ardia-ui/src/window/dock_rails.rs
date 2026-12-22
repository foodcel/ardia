use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ardia_state::docks::{DockEdge, DockOp, Docks, MIN_DOCK_SIZE};
use ardia_state::{Action, WindowId};
use ardia_theme::motion::Spring;
use gpui::{
    AnyElement, App, Context, Div, DragMoveEvent, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Point, Render, SharedString, Styled, Window, div, prelude::*,
};

use crate::UiHost;
use crate::chrome_slots::{self, DockPanel, SlotId};
use crate::look::Palette;
use crate::primitives::tokens::space;
use crate::scale::px;
use crate::window::layout::{ChromeLayout, DockRooms, Rect};
use crate::window::motion::Motion;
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
    /// The rail's size, on its way there while it slides.
    pub size: f32,
    /// How far the rail has slid in from its edge, from 0 to 1.
    pub shown: f32,
    /// `size` and `shown` where the running slide leaves the page widest.
    least: [f32; 2],
    /// The size it is laid out at once the rails share the window; `rect` is the part slid in.
    full: f32,
    /// The size its content keeps while the rail slides between sizes: the opened one.
    laid: f32,
    /// `laid`, as `full` is to `size`.
    wide: f32,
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
        self.floats() && self.full > PUSHED_STRIP
    }

    /// Whether the rail holds more than an icon column, or does once its slide ends or began.
    fn opened(&self) -> bool {
        self.wide > PUSHED_STRIP
    }

    /// The room an opened rail's content keeps while the rail slides. It has it anyway at rest.
    fn standing(&self) -> Option<Pixels> {
        let slides = self.shown < 1.0 || self.size != self.laid;
        (slides && self.opened()).then(|| {
            let handle = if self.floats() {
                crate::window::layout::RESIZE_HANDLE
            } else {
                0.0
            };
            // The rail's border is a pixel on either side.
            px(self.wide - handle) - gpui::px(2.0)
        })
    }
}

fn extent(edge: DockEdge, rect: Rect) -> f32 {
    if edge.sizes_width() { rect.w } else { rect.h }
}

/// `Motion` settles within a fraction of one unit: a sidebar's width or so, as for the sidebar.
const SLIDE_UNIT: f32 = 256.0;

/// How long a rail that has just come takes the size its plugin gives it without sliding there.
const SETTLES_IN: Duration = Duration::from_millis(250);

/// One edge's rail, sliding in and out of the window and between sizes on the sidebar's spring.
#[derive(Clone)]
struct RailSlide {
    shown: Motion,
    size: Motion,
    /// Whether the edge had a panel to show at the last draw, collapsed or not.
    known: bool,
    came: Option<Instant>,
    slides_in: bool,
    laid: f32,
    /// What is drawn while the rail slides out: a collapsed rail has no plan of its own.
    last: Option<RailPlan>,
}

/// The slides of one browser window's rails.
#[derive(Default)]
pub struct RailSlides(Option<[RailSlide; 4]>);

impl RailSlides {
    /// The next draw shows the rails where they rest.
    pub fn forget(&mut self) {
        self.0 = None;
    }

    pub fn running(&self, now: Instant) -> bool {
        self.0.iter().flatten().any(|slide| slide.running(now))
    }

    /// Moves `plans` along their slides and adds the rails still sliding out. Rails slide when they
    /// are opened, closed or sized; they are just there when their window or their plugin starts,
    /// and follow the pointer while something is `dragged`. Returns when a slide that began now ends.
    pub fn follow(
        &mut self,
        plans: &mut Vec<RailPlan>,
        docks: &Docks,
        private: bool,
        still: bool,
        dragged: bool,
        now: Instant,
    ) -> Option<Instant> {
        let opening = self.0.is_none();
        let here = chrome_slots::shown_dock_handles_in(docks, private);
        let slides = self.0.get_or_insert_with(|| {
            std::array::from_fn(|_| RailSlide {
                shown: Motion::rest(0.0),
                size: Motion::rest(0.0),
                known: false,
                came: None,
                slides_in: false,
                laid: 0.0,
                last: None,
            })
        });
        let mut ends: Option<Instant> = None;
        for (edge, slide) in DockEdge::ALL.into_iter().zip(slides) {
            let at = plans.iter().position(|plan| plan.edge == edge);
            let mut panels = here.iter().filter(|(on, ..)| *on == edge).peekable();
            let known = at.is_some() || panels.peek().is_some();
            if known && !std::mem::replace(&mut slide.known, known) {
                slide.came = Some(now);
                slide.slides_in = !opening && panels.any(|(_, _, panel)| panel.slides_in);
            }
            slide.known = known;
            let settling = slide
                .came
                .is_some_and(|came| now.saturating_duration_since(came) < SETTLES_IN);
            let gone = !known && !docks.rail(edge).collapsed;
            if let Some(size) = at.map(|at| plans[at].size / SLIDE_UNIT)
                && slide.size.target() != size
            {
                if still || settling || dragged || slide.shown.value(now) <= 0.0 {
                    slide.size.snap(size);
                } else {
                    slide.size.go_spring(size, Spring::SIDEBAR_DOCK, now);
                    ends = ends.max(slide.size.ends_at());
                }
            }
            let shown = if at.is_some() { 1.0 } else { 0.0 };
            if slide.shown.target() != shown {
                if still || gone || (settling && !slide.slides_in) {
                    slide.shown.snap(shown);
                } else {
                    slide.shown.go_spring(shown, Spring::SIDEBAR_DOCK, now);
                    ends = ends.max(slide.shown.ends_at());
                }
            }
            let mut plan = match at {
                Some(at) => plans.swap_remove(at),
                None => match slide.last.take() {
                    Some(last) if slide.shown.running(now) => last,
                    _ => continue,
                },
            };
            let target = slide.size.target() * SLIDE_UNIT;
            if target > PUSHED_STRIP || !slide.size.running(now) {
                slide.laid = target;
            }
            plan.laid = slide.laid;
            plan.size = slide.size.value(now) * SLIDE_UNIT;
            plan.shown = slide.shown.value(now);
            plan.least = [slide.size.least(now) * SLIDE_UNIT, slide.shown.least(now)];
            slide.last = Some(plan.clone());
            plans.push(plan);
        }
        ends
    }
}

impl RailSlide {
    fn running(&self, now: Instant) -> bool {
        self.shown.running(now) || self.size.running(now)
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
            let size = rail.size_or(edge) as f32;
            Some(RailPlan {
                edge,
                rect: None,
                panels,
                handles,
                active,
                size,
                shown: 1.0,
                least: [size, 1.0],
                full: 0.0,
                laid: size,
                wide: 0.0,
            })
        })
        .collect()
}

pub fn reserve(plans: &mut [RailPlan], layout: &mut ChromeLayout, side_room: f32) -> Option<Rect> {
    let mut rooms = DockRooms::from([0.0; 4]);
    let mut laid = [0.0; 4];
    for plan in plans.iter().filter(|plan| !plan.floats()) {
        let slot = edge_slot(plan.edge);
        rooms.sizes[slot] = plan.size;
        rooms.shown[slot] = plan.shown;
        [rooms.least[0][slot], rooms.least[1][slot]] = plan.least;
        laid[slot] = plan.laid;
    }
    let mut still = *layout;
    let (laid, _) = still.reserve_docks_and_side_panels(laid, side_room);
    let (rects, side) = layout.reserve_docks_and_side_panels(rooms, side_room);
    let gap = layout.frame.split_gap.max(0.0);
    for plan in plans.iter_mut().filter(|plan| !plan.floats()) {
        let rect = rects[edge_slot(plan.edge)].filter(|rect| rect.w > 0.0 && rect.h > 0.0);
        // The rail slides together with the gap after it.
        plan.full = rect.map_or(0.0, |rect| {
            (extent(plan.edge, rect) + gap) / plan.shown - gap
        });
        plan.wide = laid[edge_slot(plan.edge)].map_or(0.0, |rect| extent(plan.edge, rect));
        plan.rect = rect;
    }
    float_over(plans, layout.page_area());
    let [mut inset, mut least] = [[0.0; 4]; 2];
    for plan in plans.iter().filter(|plan| plan.floats()) {
        let slot = edge_slot(plan.edge);
        let [least_size, least_shown] = plan.least;
        inset[slot] = plan.full.min(PUSHED_STRIP) * plan.shown;
        least[slot] = plan.full.min(least_size).min(PUSHED_STRIP) * least_shown;
    }
    layout.inset_page(inset, least);
    side
}

/// Places the floating rails along their edges of `area`, the page and their own strips beside it.
pub fn float_over(plans: &mut [RailPlan], area: Rect) {
    let mut sizes = [0.0; 4];
    let mut laid = [0.0; 4];
    for plan in plans.iter().filter(|plan| plan.floats()) {
        sizes[edge_slot(plan.edge)] = plan.size;
        laid[edge_slot(plan.edge)] = plan.laid;
    }
    let rects = over_page(sizes, area);
    let laid = over_page(laid, area);
    for plan in plans.iter_mut().filter(|plan| plan.floats()) {
        let rect = rects[edge_slot(plan.edge)];
        plan.full = rect.map_or(0.0, |rect| extent(plan.edge, rect));
        plan.wide = laid[edge_slot(plan.edge)].map_or(0.0, |rect| extent(plan.edge, rect));
        let reached = plan.full * plan.shown;
        plan.rect = rect
            .map(|rect| match plan.edge {
                DockEdge::Left => Rect::new(rect.x, rect.y, reached, rect.h),
                DockEdge::Right => Rect::new(rect.right() - reached, rect.y, reached, rect.h),
                DockEdge::Top => Rect::new(rect.x, rect.y, rect.w, reached),
                DockEdge::Bottom => Rect::new(rect.x, rect.bottom() - reached, rect.w, reached),
            })
            .filter(|_| reached >= 1.0);
    }
}

/// The whole rail behind the part of the window it has reached: an icon column slides in from its
/// edge, and an opened rail stands still while its own edge uncovers it, as it does for a panel
/// opened beside the icons.
fn slid(plan: &RailPlan, element: AnyElement) -> AnyElement {
    if plan.shown >= 1.0 {
        return element;
    }
    let full = px(plan.full);
    let rail = div().absolute();
    let held_by = match (plan.edge, plan.opened()) {
        (edge, true) => edge,
        (DockEdge::Left, false) => DockEdge::Right,
        (DockEdge::Right, false) => DockEdge::Left,
        (DockEdge::Top, false) => DockEdge::Bottom,
        (DockEdge::Bottom, false) => DockEdge::Top,
    };
    let rail = held(rail, held_by, full);
    div()
        .size_full()
        .relative()
        .overflow_hidden()
        .child(rail.child(element))
        .into_any_element()
}

/// `extent` of `rail` along `edge` of its parent.
fn held(rail: Div, edge: DockEdge, extent: Pixels) -> Div {
    match edge {
        DockEdge::Left => rail.left_0().top_0().h_full().w(extent),
        DockEdge::Right => rail.right_0().top_0().h_full().w(extent),
        DockEdge::Top => rail.top_0().left_0().w_full().h(extent),
        DockEdge::Bottom => rail.bottom_0().left_0().w_full().h(extent),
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
    let size = plan.full;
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
    let title = plan.shows_header().then(|| header(plan, host, window, p));
    let body = div()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .overflow_hidden()
        .rounded_b(px(radius))
        .children(body);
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
        });
    let element = match plan.standing() {
        None => element.children(title).child(body),
        Some(room) => {
            let content = held(div().absolute().flex().flex_col(), edge, room);
            let content = content.children(title).child(body);
            element.child(
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .child(crate::content::web_slot::standing_pages(content)),
            )
        }
    };
    let element = element
        .child(splitter(edge, size, gap, p))
        .into_any_element();
    match lit {
        Some(handle) => crate::chrome_slots::outlined(handle, true, element),
        None => element,
    }
}

pub fn placed(plan: &RailPlan, element: AnyElement) -> Option<AnyElement> {
    let rect = plan.rect?;
    let rail = slid(plan, element);
    Some(div().place_at(rect).child(rail).into_any_element())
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
        crate::sidebar::peek_backdrop::floating_card(
            shell,
            look,
            card,
            slid(plan, body.child(element).into_any_element()),
        )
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
        use crate::tests::support::{Browser, SteppedClock};
        let _clock = SteppedClock::start();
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
                    slides_in: false,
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

    /// A browser with a page and a rail, sampled as it slides: where the page starts, and how far
    /// the rail reaches over it.
    struct Sliding {
        browser: crate::tests::support::Browser,
        edge_x: f64,
        _clock: crate::tests::support::SteppedClock,
    }

    impl Sliding {
        fn open(cx: &mut TestAppContext) -> Self {
            let clock = crate::tests::support::SteppedClock::start();
            let browser = crate::tests::support::Browser::open_with(cx, |host| {
                host.enable_page_slots();
            });
            let visual = gpui::VisualTestContext::from_window(browser.handle.into(), cx);
            visual.simulate_resize(gpui::size(gpui::px(1150.0), gpui::px(820.0)));
            visual.simulate_scale_factor_change(1.0);
            browser.new_tab(cx, "https://example.com/");
            let mut sliding = Self {
                browser,
                edge_x: 0.0,
                _clock: clock,
            };
            sliding.edge_x = sliding.after(cx, 1000).0;
            sliding
        }

        fn register(&self, cx: &mut TestAppContext, slides_in: bool) -> chrome_slots::SlotHandle {
            let blank = cx.update(|cx| cx.new(|_| Blank).into());
            self.register_view(cx, slides_in, true, blank)
        }

        fn register_view(
            &self,
            cx: &mut TestAppContext,
            slides_in: bool,
            float: bool,
            view: gpui::AnyView,
        ) -> chrome_slots::SlotHandle {
            cx.update(|cx| {
                let panel = DockPanel {
                    id: "p.rail".into(),
                    title: "Rail".into(),
                    owner: "plugin:p".into(),
                    header: false,
                    float,
                    slides_in,
                    for_window: None,
                    view,
                };
                chrome_slots::register_dock_panel(DockEdge::Left, panel, cx)
            })
        }

        fn act(&self, cx: &mut TestAppContext, op: DockOp) {
            let window = self.browser.window.clone();
            self.browser.act(cx, Action::Dock { window, op });
        }

        fn size(&self, cx: &mut TestAppContext, size: f32) {
            let edge = DockEdge::Left;
            self.act(cx, DockOp::Resize { edge, size });
        }

        /// How far the strip has pushed the page, and how wide the hole in the page is, `ms` later.
        fn after(&self, cx: &mut TestAppContext, ms: u64) -> (f64, f64) {
            crate::sidebar::motion_clock::advance(Duration::from_millis(ms));
            self.browser.redraw(cx);
            cx.run_until_parked();
            self.browser.redraw(cx);
            let page = self.browser.host.measured_page_slots()[0].1;
            let covered = self
                .browser
                .host
                .measured_page_holes()
                .iter()
                .map(|hole| hole.frame.x + hole.frame.width - hole.frame.x.max(page.x))
                .fold(0.0, f64::max);
            (page.x - self.edge_x, covered)
        }

        /// Where `tab`'s page is, and how much of its width is seen, `ms` later.
        fn page(
            &self,
            cx: &mut TestAppContext,
            tab: &ardia_state::TabId,
            ms: u64,
        ) -> Option<(ardia_engine::Rect, f64)> {
            self.after(cx, ms);
            let host = &self.browser.host;
            let slots = host.measured_page_slots();
            let (_, frame) = slots.into_iter().find(|(at, _)| at == tab)?;
            let cut = host
                .measured_page_holes_for(tab)
                .iter()
                .map(|cut| cut.frame.width)
                .sum::<f64>();
            Some((frame, frame.width - cut))
        }
    }

    /// An icon column with a page beside it.
    struct WebPanel(ardia_state::TabId);

    impl Render for WebPanel {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let page = crate::window::viewports::tab_viewport(self.0.clone());
            div()
                .size_full()
                .flex()
                .flex_row()
                .child(div().w(px(PUSHED_STRIP)).h_full().flex_none())
                .child(div().flex_1().min_w_0().h_full().child(page))
        }
    }

    #[gpui::test]
    fn a_sliding_panels_page_keeps_its_size_and_place_while_the_rails_edge_uncovers_it(
        cx: &mut TestAppContext,
    ) {
        let edge = DockEdge::Left;
        let opened = DockOp::Resize {
            edge,
            size: PUSHED_STRIP + 300.0,
        };
        let closed = DockOp::Resize {
            edge,
            size: PUSHED_STRIP,
        };
        for float in [true, false] {
            let sliding = Sliding::open(cx);
            let main = sliding.browser.active();
            let side = sliding.browser.new_tab(cx, "https://example.com/side");
            sliding.browser.activate_tab(cx, &main);
            let view = cx.update(|cx| cx.new(|_| WebPanel(side.clone())).into());
            let handle = sliding.register_view(cx, false, float, view);
            sliding.act(cx, opened.clone());
            let (rest, seen) = sliding.page(cx, &side, 1000).expect("the panel is open");
            assert!(rest.width > 200.0, "{rest:?}");
            assert_eq!(seen, rest.width);

            for (op, opens) in [
                (closed.clone(), false),
                (opened.clone(), true),
                (DockOp::Collapse { edge }, false),
                (DockOp::Open { edge }, true),
            ] {
                sliding.act(cx, op);
                let mut steps = Vec::new();
                sliding.after(cx, 0);
                for _ in 0..12 {
                    let Some((frame, seen)) = sliding.page(cx, &side, 10) else {
                        continue;
                    };
                    assert_eq!(
                        (frame.width, frame.height),
                        (rest.width, rest.height),
                        "float {float}: the page is never sized along"
                    );
                    if seen > 0.0 {
                        assert_eq!(frame, rest, "float {float}: nor moved along");
                        steps.push(seen);
                    }
                }
                assert!(steps.len() > 3, "float {float}: {steps:?}");
                assert!(
                    steps.windows(2).all(|step| (step[0] < step[1]) == opens),
                    "float {float}: {steps:?}"
                );
                let last = sliding.page(cx, &side, 1000);
                assert_eq!(last, opens.then_some((rest, rest.width)), "float {float}");
            }
            assert!(cx.update(|cx| handle.dispose(cx)));
        }
    }

    #[gpui::test]
    fn a_rail_slides_in_and_out_and_its_panel_slides_over_the_page(cx: &mut TestAppContext) {
        let edge = DockEdge::Left;
        let strip = f64::from(PUSHED_STRIP);
        let sliding = Sliding::open(cx);

        let handle = sliding.register(cx, true);
        sliding.size(cx, PUSHED_STRIP);
        assert_eq!(sliding.after(cx, 0).0, 0.0, "it starts out of the window");
        let (pushed, _) = sliding.after(cx, 60);
        assert!(pushed > 5.0 && pushed < strip - 5.0, "part way: {pushed}");
        assert_eq!(sliding.after(cx, 1000), (strip, 0.0), "all the way in");

        sliding.size(cx, PUSHED_STRIP + 300.0);
        assert!(sliding.after(cx, 0).1 < 1.0, "the panel starts closed");
        let (pushed, covered) = sliding.after(cx, 60);
        assert_eq!(pushed, strip, "the panel moves nothing");
        assert!(covered > 30.0 && covered < 270.0, "part way: {covered}");
        let (_, covered) = sliding.after(cx, 1000);
        assert!((covered - 300.0).abs() <= 1.0, "all the way: {covered}");

        // The plugin takes its rail back while it still slides out.
        sliding.act(cx, DockOp::Collapse { edge });
        sliding.after(cx, 0);
        assert!(cx.update(|cx| handle.dispose(cx)));
        let (pushed, covered) = sliding.after(cx, 60);
        assert!(pushed > 5.0 && pushed < strip - 5.0, "part way: {pushed}");
        assert!(covered > 30.0 && covered < 270.0, "part way: {covered}");
        assert_eq!(sliding.after(cx, 1000), (0.0, 0.0), "gone");
    }

    #[gpui::test]
    fn a_rail_reversed_part_way_goes_back_from_where_it_is(cx: &mut TestAppContext) {
        let edge = DockEdge::Left;
        let sliding = Sliding::open(cx);
        let handle = sliding.register(cx, false);
        sliding.size(cx, PUSHED_STRIP);
        sliding.after(cx, 1000);

        sliding.size(cx, PUSHED_STRIP + 300.0);
        sliding.after(cx, 0);
        let (_, opening) = sliding.after(cx, 60);
        sliding.size(cx, PUSHED_STRIP);
        let (_, turned) = sliding.after(cx, 0);
        assert!((turned - opening).abs() <= 1.0, "{opening} to {turned}");
        let (_, closing) = sliding.after(cx, 150);
        assert!(closing < turned, "{turned} to {closing}");
        assert_eq!(sliding.after(cx, 1000).1, 0.0);

        sliding.act(cx, DockOp::Collapse { edge });
        sliding.after(cx, 0);
        let (hiding, _) = sliding.after(cx, 60);
        sliding.act(cx, DockOp::Open { edge });
        let (turned, _) = sliding.after(cx, 0);
        assert!((turned - hiding).abs() <= 1.0, "{hiding} to {turned}");
        assert_eq!(sliding.after(cx, 1000).0, f64::from(PUSHED_STRIP));
        assert!(cx.update(|cx| handle.dispose(cx)));
    }

    #[gpui::test]
    fn a_rail_that_comes_with_its_plugin_is_just_there(cx: &mut TestAppContext) {
        let strip = f64::from(PUSHED_STRIP);
        let sliding = Sliding::open(cx);
        let handle = sliding.register(cx, false);
        assert_eq!(sliding.after(cx, 0).0, strip);
        sliding.size(cx, PUSHED_STRIP);
        assert_eq!(
            sliding.after(cx, 0),
            (strip, 0.0),
            "the size its plugin set"
        );
        assert!(cx.update(|cx| handle.dispose(cx)));
        assert_eq!(sliding.after(cx, 0), (0.0, 0.0), "gone with its plugin");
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
                slides_in: false,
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
                slides_in: false,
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
