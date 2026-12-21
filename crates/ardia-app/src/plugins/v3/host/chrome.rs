use std::sync::Arc;

use ardia_shell::{HostModule, MountSpec, Signature};
use ardia_state::docks::{DockEdge, DockOp, Docks, valid_panel_id};
use ardia_state::{Action, BrowserState, WindowId};
use ardia_ui::chrome_slots::{Composition, SlotId, SlotPolicy, valid_panel_title};
use serde_json::{Map, Value, json};

use super::super::manifest::valid_entry;
use super::super::ui::{DockMount, SlotMount, UiOp, ViewMount};
use super::{PluginCtx, STOPPED, number_arg, options_arg, text_arg};

pub const MODULE: &str = "ardia/chrome";
pub const COMMAND: &str = "command";

pub fn policy(ctx: &PluginCtx) -> SlotPolicy {
    SlotPolicy {
        window_root: ctx.effective.window_root,
        ui_overrides: ctx.effective.ui_overrides,
    }
}

fn view_of(ctx: &Arc<PluginCtx>, options: &Map<String, Value>) -> Result<ViewMount, String> {
    let view = options
        .get("view")
        .and_then(Value::as_str)
        .filter(|view| valid_entry(view))
        .ok_or("view must be a relative .ts, .tsx, .js or .jsx path inside the plugin")?;
    let export = match options.get("export") {
        None => "default".to_owned(),
        Some(Value::String(name))
            if name == "default" || ardia_shell::host_module::is_identifier(name) =>
        {
            name.clone()
        }
        Some(_) => return Err("export must be a JavaScript export name".into()),
    };
    let runtime = ctx.runtime().ok_or(STOPPED)?;
    Ok(ViewMount {
        owner: ctx.owner(),
        runtime,
        spec: MountSpec::new(view)
            .export(export)
            .props(options.get("props").cloned().unwrap_or(json!({}))),
        live: Some(Arc::downgrade(ctx)),
    })
}

pub fn slot_mount(ctx: &Arc<PluginCtx>, options: &Map<String, Value>) -> Result<SlotMount, String> {
    let slot = options
        .get("slot")
        .and_then(Value::as_str)
        .and_then(SlotId::parse)
        .ok_or("slot must name a chrome slot like sidebar.footer")?;
    let mode = match options.get("mode") {
        None => Composition::Append,
        Some(value) => value
            .as_str()
            .and_then(Composition::parse)
            .ok_or("mode must be prepend, append, wrap or replace")?,
    };
    let priority = options
        .get("priority")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .clamp(-1000, 1000) as i32;
    let key = super::super::manifest::slot_key(Some(slot), options.get("key"))?;
    super::super::manifest::check_page(&ctx.id, slot, mode, key.as_deref())?;
    Ok(SlotMount {
        key,
        view: view_of(ctx, options)?,
        slot,
        mode,
        priority,
        policy: policy(ctx),
    })
}

pub fn dock_mount(ctx: &Arc<PluginCtx>, options: &Map<String, Value>) -> Result<DockMount, String> {
    let id = options
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| valid_panel_id(id))
        .ok_or("id must be 1 to 128 bytes with no spaces")?;
    let title = options
        .get("title")
        .and_then(Value::as_str)
        .filter(|title| !title.is_empty() && valid_panel_title(title))
        .ok_or("title must be 1 to 256 bytes")?;
    let edge = options
        .get("edge")
        .and_then(Value::as_str)
        .and_then(DockEdge::parse)
        .ok_or("edge must be left, right, top or bottom")?;
    let header = match options.get("header") {
        None => true,
        Some(value) => value.as_bool().ok_or("header must be true or false")?,
    };
    if !header && !has_chrome(ctx) {
        return Err("header: false requires capabilities.chrome".into());
    }
    let float = match options.get("float") {
        None => false,
        Some(value) => value.as_bool().ok_or("float must be true or false")?,
    };
    if float && !has_chrome(ctx) {
        return Err("float: true requires capabilities.chrome".into());
    }
    let slides_in = match options.get("slide") {
        None => false,
        Some(value) => value.as_bool().ok_or("slide must be true or false")?,
    };
    Ok(DockMount {
        view: view_of(ctx, options)?,
        id: id.to_owned(),
        title: title.to_owned(),
        header,
        float,
        slides_in,
        edge,
    })
}

fn has_chrome(ctx: &PluginCtx) -> bool {
    ctx.manifest
        .capabilities
        .has(super::super::capabilities::Capability::Chrome)
}

fn rail_owned(ctx: &PluginCtx, edge: DockEdge) -> Result<(), String> {
    if !has_chrome(ctx) {
        return Err("setDock and dockState require capabilities.chrome".into());
    }
    if !ardia_ui::chrome_slots::owns_dock(&ctx.owner(), edge) {
        return Err(format!(
            "register a dock on the {} edge first",
            edge.as_str()
        ));
    }
    Ok(())
}

fn edge_arg(value: Option<&Value>) -> Result<DockEdge, String> {
    value
        .and_then(Value::as_str)
        .and_then(DockEdge::parse)
        .ok_or_else(|| "edge must be left, right, top or bottom".to_owned())
}

pub fn dock_ops(options: &Map<String, Value>) -> Result<Vec<DockOp>, String> {
    let edge = edge_arg(options.get("edge"))?;
    let mut ops = Vec::new();
    if let Some(size) = options.get("size") {
        let size = size
            .as_f64()
            .filter(|size| size.is_finite())
            .ok_or("size must be a number of points")?;
        ops.push(DockOp::Resize {
            edge,
            size: size as f32,
        });
    }
    match options.get("open") {
        None => {}
        Some(Value::Bool(true)) => ops.push(DockOp::Open { edge }),
        Some(Value::Bool(false)) => ops.push(DockOp::Collapse { edge }),
        Some(_) => return Err("open must be true or false".into()),
    }
    if ops.is_empty() {
        return Err("setDock needs size or open".into());
    }
    Ok(ops)
}

pub fn rail_json(docks: &Docks, edge: DockEdge) -> Value {
    let rail = docks.rail(edge);
    json!({ "size": rail.size_or(edge), "open": !rail.collapsed })
}

fn dock_windows(
    state: &BrowserState,
    named: Option<&Value>,
    private_windows: bool,
) -> Result<Vec<WindowId>, String> {
    let visible = |window: &WindowId| super::state::window_visible(state, window, private_windows);
    match named {
        None | Some(Value::Null) => Ok(state
            .window_order
            .iter()
            .filter(|w| visible(w))
            .cloned()
            .collect()),
        Some(Value::String(raw)) => {
            let window = WindowId::new(raw);
            Ok(visible(&window).then_some(window).into_iter().collect())
        }
        Some(_) => Err("windowId must be a string".into()),
    }
}

pub fn module(ctx: &Arc<PluginCtx>) -> HostModule {
    let action_ctx = Arc::clone(ctx);
    let slot_ctx = Arc::clone(ctx);
    let dock_ctx = Arc::clone(ctx);
    let drop_ctx = Arc::clone(ctx);
    let commands_ctx = Arc::clone(ctx);
    let notify_ctx = Arc::clone(ctx);
    let set_dock_ctx = Arc::clone(ctx);
    let dock_state_ctx = Arc::clone(ctx);
    HostModule::new(MODULE)
        .doc("Adds views to Ardia's chrome slots and dock rails, and shows notifications.")
        .sync_fn("actions", Signature::new().returns("string[]"), |_| {
            use ardia_ui::plugins::hooks;
            let commands = ardia_state::commands::COMMANDS.iter()
                .map(|spec| spec.command.id())
                .filter(|id| hooks::supported(id));
            Ok(json!(commands.chain(hooks::GESTURES.iter().copied()).collect::<Vec<_>>()))
        })
        .async_fn(
            "bindAction",
            Signature::new()
                .param("event", "string")
                .param("command", "string | null")
                .opt_param("mode", "'observe' | 'replace'")
                .returns("boolean"),
            move |args, responder| {
                if !action_ctx.alive() {
                    return responder.reject(STOPPED);
                }
                if !action_ctx
                    .manifest
                    .capabilities
                    .has(super::super::capabilities::Capability::Chrome)
                {
                    return responder.reject("Action hooks require capabilities.chrome");
                }
                let Ok(event) = text_arg(&args, 0, "event") else {
                    return responder.reject("Expected an action id");
                };
                let binding = match args.get(1) {
                    Some(Value::Null) => None,
                    Some(Value::String(command)) if action_ctx.manifest.commands.iter().any(|entry| entry.id == *command) => {
                        let replace = match args.get(2) {
                            None => false,
                            Some(Value::String(mode)) if mode == "observe" => false,
                            Some(Value::String(mode))
                                if mode == "replace"
                                    && action_ctx
                                        .manifest
                                        .capabilities
                                        .has(super::super::capabilities::Capability::UiOverrides)
                                    && action_ctx.effective.ui_overrides =>
                            {
                                true
                            }
                            _ => return responder.reject("Expected observe or replace with UI Overrides"),
                        };
                        Some((command.clone(), replace))
                    }
                    _ => return responder.reject("Expected a declared plugin command or null"),
                };
                action_ctx.ui.send(UiOp::ActionHook {
                    owner: action_ctx.owner(),
                    event,
                    binding,
                    live: Some(Arc::downgrade(&action_ctx)),
                    reply: responder,
                });
            },
        )
        .sync_fn(
            "slots",
            Signature::new().returns("{ slot: string; keyed: boolean; layout: 'layers' | 'row' | 'column' }[]"),
            |_| Ok(Value::Array(SlotId::ALL.iter().map(|slot| json!({
                "slot": slot.as_str(), "keyed": slot.accepts_key(),
                "layout": if slot.layered() { "layers" } else if slot.horizontal() { "row" } else { "column" }
            })).collect())),
        )
        .async_fn(
            "registerSlot",
            Signature::new()
                .param(
                    "options",
                    "{ slot: string; key?: string; mode?: \"prepend\" | \"append\" | \"wrap\" | \"replace\"; view: string; export?: string; props?: unknown; priority?: number }",
                )
                .returns("number"),
            move |args, responder| {
                if !slot_ctx.alive() {
                    return responder.reject(STOPPED);
                }
                match slot_mount(&slot_ctx, &options_arg(&args, 0)) {
                    Ok(mount) => slot_ctx
                        .ui
                        .send(UiOp::Slot(Box::new(mount), Some(responder))),
                    Err(problem) => responder.reject(problem),
                }
            },
        )
        .async_fn(
            "registerDock",
            Signature::new()
                .param(
                    "options",
                    "{ id: string; title: string; edge: \"left\" | \"right\" | \"top\" | \"bottom\"; view: string; export?: string; props?: unknown; header?: boolean; float?: boolean; slide?: boolean }",
                )
                .returns("number"),
            move |args, responder| {
                if !dock_ctx.alive() {
                    return responder.reject(STOPPED);
                }
                match dock_mount(&dock_ctx, &options_arg(&args, 0)) {
                    Ok(mount) => dock_ctx
                        .ui
                        .send(UiOp::Dock(Box::new(mount), Some(responder))),
                    Err(problem) => responder.reject(problem),
                }
            },
        )
        .async_fn(
            "setDock",
            Signature::new()
                .param(
                    "options",
                    "{ edge: \"left\" | \"right\" | \"top\" | \"bottom\"; size?: number; open?: boolean; windowId?: string }",
                )
                .returns("void"),
            move |args, responder| {
                let options = options_arg(&args, 0);
                set_dock_ctx.io(responder, move |ctx| {
                    let ops = dock_ops(&options)?;
                    rail_owned(ctx, edge_arg(options.get("edge"))?)?;
                    let state = ctx.env.state().ok_or(STOPPED)?;
                    let windows =
                        dock_windows(&state, options.get("windowId"), ctx.effective.private_windows)?;
                    for window in windows {
                        for op in &ops {
                            ctx.env.dispatch(Action::Dock {
                                window: window.clone(),
                                op: op.clone(),
                            })?;
                        }
                    }
                    Ok(Value::Null)
                });
            },
        )
        .sync_fn(
            "dockState",
            Signature::new()
                .param("edge", "\"left\" | \"right\" | \"top\" | \"bottom\"")
                .opt_param("windowId", "string")
                .returns("{ size: number; open: boolean } | null"),
            move |args| {
                let edge = edge_arg(args.first())?;
                rail_owned(&dock_state_ctx, edge)?;
                let state = dock_state_ctx.env.state().ok_or(STOPPED)?;
                let private = dock_state_ctx.effective.private_windows;
                let window = match args.get(1) {
                    None | Some(Value::Null) => super::browser::focused_window(&state, private),
                    named => dock_windows(&state, named, private)?.into_iter().next(),
                };
                Ok(window
                    .and_then(|window| state.window(window.as_str()))
                    .map_or(Value::Null, |window| rail_json(&window.docks, edge)))
            },
        )
        .async_fn(
            "unregister",
            Signature::new().param("handle", "number").returns("boolean"),
            move |args, responder| match number_arg(&args, 0, "handle") {
                Ok(handle) => drop_ctx.ui.send(UiOp::Unmount {
                    owner: drop_ctx.owner(),
                    handle,
                    reply: Some(responder),
                }),
                Err(problem) => responder.reject(problem),
            },
        )
        .sync_fn(
            "commands",
            Signature::new().returns("{ id: string; title: string }[]"),
            move |_| {
                Ok(Value::Array(
                    commands_ctx
                        .manifest
                        .commands
                        .iter()
                        .map(|command| json!({ "id": command.id, "title": command.title }))
                        .collect(),
                ))
            },
        )
        .async_fn(
            "notify",
            Signature::new()
                .param("title", "string")
                .param("body", "string")
                .returns("void"),
            move |args, responder| {
                let raw_title = match text_arg(&args, 0, "title") {
                    Ok(title) if !title.is_empty() && title.len() <= 200 => title,
                    _ => return responder.reject("title must be 1 to 200 bytes"),
                };
                let (title, body) = sanitize_toast(
                    &raw_title,
                    args.get(1).and_then(Value::as_str).unwrap_or_default(),
                );
                if title.is_empty() {
                    return responder.reject("title must hold visible text");
                }
                let heading = format!(
                    "{}: {title}",
                    crate::control_doorbell::prompt_text(&notify_ctx.manifest.name, 100)
                );
                notify_ctx.env.toast(&heading, &body);
                responder.resolve(Value::Null);
            },
        )
        .event(COMMAND, "{ command: string }")
}

fn sanitize_toast(title: &str, body: &str) -> (String, String) {
    (
        crate::control_doorbell::prompt_text(title, 200),
        crate::control_doorbell::prompt_text(body, 1000),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_sanitizer_strips_control_and_bidi_characters() {
        let (title, body) =
            sanitize_toast("Alert\n\u{202e}spoof", "line1\r\nline2\u{200f}\u{0000}");
        assert_eq!(title, "Alertspoof");
        assert_eq!(body, "line1line2");
        let (_, long_body) = sanitize_toast("ok", &"a".repeat(5000));
        assert_eq!(long_body.chars().count(), 1000);
        assert!(long_body.ends_with('…'));
    }

    fn ops(value: Value) -> Result<Vec<DockOp>, String> {
        dock_ops(value.as_object().expect("an object"))
    }

    #[test]
    fn set_dock_resizes_before_it_opens_or_closes_and_refuses_nonsense() {
        let edge = DockEdge::Left;
        assert_eq!(
            ops(json!({ "edge": "left", "size": 40, "open": true })),
            Ok(vec![
                DockOp::Resize { edge, size: 40.0 },
                DockOp::Open { edge }
            ])
        );
        assert_eq!(
            ops(json!({ "edge": "left", "open": false })),
            Ok(vec![DockOp::Collapse { edge }])
        );
        assert!(ops(json!({ "edge": "left" })).is_err(), "nothing to change");
        assert!(ops(json!({ "edge": "middle", "size": 40 })).is_err());
        assert!(ops(json!({ "edge": "left", "size": "wide" })).is_err());
        assert!(ops(json!({ "edge": "left", "open": "yes" })).is_err());
    }

    #[test]
    fn a_dock_call_naming_a_closed_window_reaches_no_window_instead_of_failing() {
        let state = BrowserState::default();
        assert_eq!(
            dock_windows(&state, Some(&json!("w-gone")), true),
            Ok(Vec::new())
        );
        assert!(dock_windows(&state, Some(&json!(7)), true).is_err());
    }

    #[test]
    fn dock_state_reads_back_what_set_dock_wrote() {
        let mut docks = Docks::default();
        for op in ops(json!({ "edge": "left", "size": 40, "open": false })).unwrap() {
            docks.apply(op);
        }
        assert_eq!(
            rail_json(&docks, DockEdge::Left),
            json!({ "size": 40, "open": false })
        );
        for op in ops(json!({ "edge": "left", "size": 595.6, "open": true })).unwrap() {
            docks.apply(op);
        }
        assert_eq!(
            rail_json(&docks, DockEdge::Left),
            json!({ "size": 596, "open": true })
        );
        assert_eq!(
            rail_json(&docks, DockEdge::Right),
            json!({ "size": 320, "open": true })
        );
    }
}
