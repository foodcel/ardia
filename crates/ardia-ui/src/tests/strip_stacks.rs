use ardia_state::settings::SettingsPatch;
use gpui::TestAppContext;

use super::support::{Browser, top_strip};
use crate::sidebar::tab_strip::{stack_row_shown, stacks_shown};

fn stacked(cx: &mut TestAppContext, tabs: usize) -> Browser {
    let browser: Browser = top_strip(cx);
    let members: Vec<_> = (0..tabs)
        .map(|i| browser.new_tab(cx, &format!("https://t{i}.example")))
        .collect();
    browser.group_tabs(cx, members, "Video", false);
    browser.patch(cx, SettingsPatch::new().set("twoLevelTabStacks", true));
    browser.rest_strip(cx);
    browser
}

#[gpui::test]
fn stacks_unfold_while_the_strip_hides_itself(cx: &mut TestAppContext) {
    let browser = stacked(cx, 2);
    let window = browser.window.as_str();
    assert!(stacks_shown(&browser.state(), window));
    assert!(stack_row_shown(&browser.state(), window));
    browser.patch(cx, SettingsPatch::new().set("autoHideTabs", true));
    assert!(!stacks_shown(&browser.state(), window));
    assert!(!stack_row_shown(&browser.state(), window));
}

#[gpui::test]
fn a_crowded_second_row_keeps_its_new_tab_button_in_the_window(cx: &mut TestAppContext) {
    let browser = stacked(cx, 60);
    let row = browser
        .bounds(cx, "strip-stack-row")
        .expect("the second row is drawn");
    let plus = browser
        .bounds(cx, "strip-stack-new-tab")
        .expect("the second row's new tab button is drawn");
    assert!(plus.right() <= row.right() + gpui::px(0.5));
    assert!(plus.left() >= row.left());
}
