use ardia_state::settings::SettingsPatch;
use gpui::{InputEvent as _, Modifiers, MouseButton, TestAppContext, WindowAppearance};

use super::support::{Browser, InWindow, id_selector, top_strip};
use crate::window::chrome::TabDrag;

const VISIBLE_LIGHTNESS_STEP: f32 = 0.03;
const GHOST_WIDTH: f32 = 200.;

fn lifted_fill(cx: &mut TestAppContext, appearance: &str) -> (gpui::Hsla, gpui::Hsla) {
    let browser: Browser = top_strip(cx);
    browser.patch(cx, SettingsPatch::new().set("appearance", appearance));
    browser.new_tab(cx, "https://a.example");
    let tab = browser.new_tab(cx, "https://b.example");
    browser.rest_strip(cx);
    let start = browser
        .bounds(cx, id_selector("strip-tab", tab.as_str()))
        .expect("the strip tab is drawn")
        .center();
    let mut visual = browser.visual(cx);
    visual.simulate_mouse_move(start, None, Modifiers::none());
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    let fill = cx.in_window(browser.handle.into(), |_, window, cx| {
        for step in 1..=8 {
            window.dispatch_event(
                gpui::MouseMoveEvent {
                    position: start
                        + gpui::point(gpui::px(6. * step as f32), gpui::px(12. * step as f32)),
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::none(),
                }
                .to_platform_input(),
                cx,
            );
        }
        cx.active_drag_value::<TabDrag>().map(|drag| drag.fill)
    });
    let fill = fill.expect("dragging a strip tab lifts a TabDrag");
    let painted = cx.in_window(browser.handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let scale = window.scale_factor();
        window.painted_quads().iter().any(|quad| {
            quad.background.as_solid() == Some(fill)
                && (quad.bounds.size.width.0 / scale - GHOST_WIDTH).abs() < 0.5
        })
    });
    assert!(painted, "the lifted ghost paints its face in the drag fill");
    let mode = if appearance == "dark" {
        WindowAppearance::Dark
    } else {
        WindowAppearance::Light
    };
    let look = crate::look::Look::new(&browser.state(), browser.window.as_str(), mode);
    let [top, bottom] = look.theme.window_tint;
    let ground = crate::primitives::theme_bridge::hsla(ardia_theme::RgbaColor {
        r: (top.r + bottom.r) / 2.0,
        g: (top.g + bottom.g) / 2.0,
        b: (top.b + bottom.b) / 2.0,
        a: 1.0,
    });
    (fill, ground)
}

#[gpui::test]
fn a_lifted_strip_tab_stands_off_a_light_strip(cx: &mut TestAppContext) {
    stands_off(cx, "light");
}

#[gpui::test]
fn a_lifted_strip_tab_stands_off_a_dark_strip(cx: &mut TestAppContext) {
    stands_off(cx, "dark");
}

fn stands_off(cx: &mut TestAppContext, appearance: &str) {
    let (fill, ground) = lifted_fill(cx, appearance);
    assert_eq!(
        fill.a, 1.0,
        "the ghost face is opaque, not a see-through wash"
    );
    assert!(
        (fill.l - ground.l).abs() >= VISIBLE_LIGHTNESS_STEP,
        "the {appearance} ghost reads against the strip: fill {fill:?} ground {ground:?}"
    );
}

#[gpui::test]
fn a_torn_off_window_comes_forward_once_and_only_while_the_app_is_in_front(
    cx: &mut TestAppContext,
) {
    for in_front in [true, false] {
        let first: Browser = top_strip(cx);
        let tab = first.new_tab(cx, "https://torn.example");
        first.host.set_owns_foreground(in_front);
        first.update(cx, |view, window, cx| {
            view.tear_off(vec![tab], (400., 300.), window, cx)
        });
        let torn = first.state().window_order[1].clone();
        let second = Browser::show(cx, first.host.clone(), torn);
        let refocus_first_then_wait = |cx: &mut TestAppContext, wait: u64| {
            first.update(cx, |_, window, _| window.activate_window());
            cx.run_until_parked();
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(wait));
            cx.run_until_parked();
            cx.update(|cx| cx.active_window()) == Some(second.handle.into())
        };
        assert_eq!(refocus_first_then_wait(cx, 60), in_front);
        assert!(!refocus_first_then_wait(cx, 2000));
        second.remove_window(cx);
        first.remove_window(cx);
    }
}
