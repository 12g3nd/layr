use super::Mark;
use leptos::{html, prelude::*};
use pixlr_engine::{BlendMode, LayerEdit, LayerId, LayerState, LayerView};
use std::collections::BTreeMap;
use wasm_bindgen::JsCast;
use web_sys::{File, PointerEvent};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LayerPanel {
    Closed,
    Add,
    Properties,
}

fn neighbor(stack: &LayerView, id: LayerId, higher: bool) -> Option<usize> {
    let index = stack.layers.iter().position(|layer| layer.id == id)?;
    if higher {
        (index + 1 < stack.layers.len()).then_some(index + 1)
    } else {
        index.checked_sub(1)
    }
}

fn layer_under_pointer(event: &PointerEvent) -> Option<LayerId> {
    document()
        .element_from_point(event.client_x() as f32, event.client_y() as f32)?
        .closest("[data-layer-id]")
        .ok()??
        .get_attribute("data-layer-id")?
        .parse()
        .ok()
}

fn opacity_percent(opacity: u8) -> u8 {
    ((u16::from(opacity) * 100 + 127) / 255) as u8
}

#[component]
pub(super) fn LayerStrip(
    stack: RwSignal<Option<LayerView>>,
    previews: RwSignal<BTreeMap<LayerId, String>>,
    panel: RwSignal<LayerPanel>,
    strip_open: RwSignal<bool>,
    info: RwSignal<bool>,
    busy: Signal<bool>,
    edit: Callback<LayerEdit>,
    import_layer: Callback<(String, File)>,
    preview_opacity: Callback<(LayerId, Option<u8>)>,
    background: String,
    width: u32,
    height: u32,
) -> impl IntoView {
    let add_button = NodeRef::<html::Button>::new();
    let source = RwSignal::new(None::<LayerId>);
    let over = RwSignal::new(None::<LayerId>);
    let keyboard_move = RwSignal::new(None::<(LayerId, u32)>);
    Effect::new(move |_| {
        let revision = stack.with(|s| s.as_ref().map(|s| s.revision));
        if let Some((id, before)) = keyboard_move.get_untracked() {
            if revision.is_some_and(|v| v != before) {
                keyboard_move.set(None);
                // Moving a keyed DOM node can also move focus back to the body.
                wasm_bindgen_futures::spawn_local(async move {
                    let selector = format!("[data-layer-id='{id}'] .ed-layer-thumb");
                    if let Ok(Some(button)) = document().query_selector(&selector) {
                        if let Some(button) = button.dyn_ref::<web_sys::HtmlElement>() {
                            let _ = button.focus();
                        }
                    }
                });
            }
        }
    });
    let selected = Memo::new(move |_| {
        stack.with(|view| {
            let view = view.as_ref()?;
            view.layers
                .iter()
                .find(|layer| layer.id == view.selected)
                .cloned()
        })
    });
    let finish_drag = Callback::new(move |target: Option<LayerId>| {
        if let (Some(id), Some(target)) = (source.get_untracked(), target) {
            if id != target {
                if let Some(index) = stack.with_untracked(|view| {
                    view.as_ref()?
                        .layers
                        .iter()
                        .position(|layer| layer.id == target)
                }) {
                    edit.run(LayerEdit::Move { id, index });
                }
            }
        }
        source.set(None);
        over.set(None);
    });
    let close = Callback::new(move |_| {
        let previous = panel.get_untracked();
        panel.set(LayerPanel::Closed);
        match previous {
            LayerPanel::Add => {
                if let Some(button) = add_button.get() {
                    let _ = button.focus();
                }
            }
            LayerPanel::Properties => {
                if let Ok(Some(button)) =
                    document().query_selector(".ed-layer-thumb[aria-pressed=true]")
                {
                    if let Some(button) = button.dyn_ref::<web_sys::HtmlElement>() {
                        let _ = button.focus();
                    }
                }
            }
            LayerPanel::Closed => {}
        }
    });
    let long_edge = f64::from(width.max(height));
    let preview_size = format!(
        "width:{}%;height:{}%",
        f64::from(width) * 100.0 / long_edge,
        f64::from(height) * 100.0 / long_edge
    );
    let preview_size = StoredValue::new(preview_size);
    view! {
        <aside class="ed-layer-strip" aria-label="Layers" on:keydown=move |e| {
            if e.key() == "Escape" && panel.get_untracked() != LayerPanel::Closed {
                e.prevent_default();
                close.run(());
            }
        }>
            <button class="ed-strip-toggle" aria-controls="ed-layers" aria-expanded=move || strip_open.get().to_string()
                aria-label=move || if strip_open.get() {"Hide layers"} else {"Show layers"}
                title=move || if strip_open.get() {"Hide layers"} else {"Layers"}
                on:click=move |_| { strip_open.update(|open| *open = !*open); panel.set(LayerPanel::Closed); }>
                {move || if strip_open.get() {view!{<Mark what="close"/>}.into_any()} else {view!{<Mark what="layers"/>}.into_any()}}
            </button>
            <div id="ed-layers" class="ed-layer-content" hidden=move || !strip_open.get()>
                <div class="ed-layer-options">
                    <button class="ed-add-layer" node_ref=add_button title="Add layer" aria-label="Add layer"
                        aria-controls="ed-layer-add" aria-expanded=move || (panel.get() == LayerPanel::Add).to_string()
                        disabled=move || busy.get() || stack.with(Option::is_none)
                        on:click=move |_| {
                            info.set(false);
                            panel.update(|p| *p = if *p == LayerPanel::Add { LayerPanel::Closed } else { LayerPanel::Add });
                        }><Mark what="plus"/></button>
                </div>
                <div class="ed-layer-list" role="list" aria-label="Layer stack, top to bottom">
                    <For each=move || stack.with(|s| s.as_ref().map(|s| s.layers.iter().rev().map(|l| l.id).collect::<Vec<_>>()).unwrap_or_default())
                        key=|id| *id children=move |id| {
                            let layer = Memo::new(move |_| stack.with(|s| s.as_ref()?.layers.iter().find(|l| l.id == id).cloned()));
                            let active = move || selected.with(|s| s.as_ref().is_some_and(|v| v.id == id));
                            let locked = move || layer.with(|s| s.as_ref().is_some_and(|v| v.locked));
                            let invisible = move || layer.with(|s| s.as_ref().is_some_and(|v| !v.visible));
                            let name = move || layer.with(|s| s.as_ref().map(|s| s.name.clone()).unwrap_or_default());
                            let move_key = move |e: web_sys::KeyboardEvent| {
                                if !e.alt_key() || locked() || busy.get() { return; }
                                let higher = match e.key().as_str() { "ArrowUp" => true, "ArrowDown" => false, _ => return };
                                e.prevent_default();
                                if let Some(index) = stack.with_untracked(|s| neighbor(s.as_ref()?, id, higher)) {
                                    if let Some(revision) = stack.with_untracked(|s| s.as_ref().map(|s| s.revision)) {
                                        keyboard_move.set(Some((id, revision)));
                                    }
                                    edit.run(LayerEdit::Move { id, index });
                                }
                            };
                            view! {
                                <div class="ed-layer-item" role="listitem" data-layer-id=id
                                    class:ed-drop-target=move || over.get() == Some(id) && source.get() != Some(id)
                                    on:dragover=move |e| {
                                        if source.get_untracked().is_some() { e.prevent_default(); over.set(Some(id)); }
                                    }
                                    on:drop=move |e| {
                                        if source.get_untracked().is_some() { e.prevent_default(); finish_drag.run(Some(id)); }
                                    }>
                                    <button class="ed-layer-thumb" aria-pressed=move || active().to_string()
                                        aria-label=move || format!("{} layer", name()) title=move || format!("{} · Layer properties", name())
                                        aria-controls="ed-layer-properties" aria-disabled=move || busy.get().to_string()
                                        draggable=move || (!locked() && !busy.get()).to_string()
                                        on:keydown=move_key
                                        on:dragstart=move |e| {
                                            if locked() || busy.get() { e.prevent_default(); return; }
                                            source.set(Some(id));
                                            if let Some(data) = e.data_transfer() {
                                                let _ = data.set_data("text/plain", &id.to_string());
                                                data.set_effect_allowed("move");
                                            }
                                        }
                                        on:dragend=move |_| { source.set(None); over.set(None); }
                                        on:click=move |_| {
                                            if busy.get_untracked() { return; }
                                            info.set(false);
                                            if active() && panel.get_untracked() == LayerPanel::Properties {
                                                close.run(());
                                            } else {
                                                panel.set(LayerPanel::Properties);
                                                if !active() { edit.run(LayerEdit::Select { id }); }
                                            }
                                        }>
                                        <span class="ed-layer-checker" class:ed-invisible=invisible>
                                            <span class="ed-layer-preview" style=preview_size.get_value() style:background-color=move || {
                                                layer.with(|s| s.as_ref().and_then(|l| l.fill).map(|[r,g,b,a]| format!("rgba({r},{g},{b},{})",f32::from(a)/255.)).unwrap_or_default())
                                            }>
                                                {move || previews.with(|t| t.get(&id).cloned()).map(|src| view!{ <img src=src alt=""/> })}
                                            </span>
                                        </span>
                                        <span class="ed-layer-flags">
                                            <Show when=invisible><Mark what="layer-hidden"/></Show>
                                            <Show when=locked><Mark what="layer-lock"/></Show>
                                        </span>
                                    </button>
                                    <span class="ed-layer-name" title=name>{name}</span>
                                    <span class="ed-layer-grip" aria-hidden="true" hidden=move || locked() || busy.get()
                                        title="Drag to reorder"
                                        on:pointerdown=move |e| {
                                            if !e.is_primary() || e.button() != 0 { return; }
                                            e.prevent_default();
                                            if let Some(el) = e.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) {
                                                let _ = el.set_pointer_capture(e.pointer_id());
                                            }
                                            source.set(Some(id));
                                            over.set(Some(id));
                                        }
                                        on:pointermove=move |e| {
                                            if source.get_untracked() == Some(id) { over.set(layer_under_pointer(&e)); }
                                        }
                                        on:pointerup=move |e| {
                                            if source.get_untracked() == Some(id) { finish_drag.run(layer_under_pointer(&e)); }
                                        }
                                        on:lostpointercapture=move |_| { source.set(None); over.set(None); }
                                        on:pointercancel=move |_| finish_drag.run(None)><Mark what="layer-grip"/></span>
                                </div>
                            }
                        }/>
                </div>
                <button class="ed-background" title="Document information" aria-label="Document background"
                    aria-controls="ed-document-info" aria-expanded=move || info.get().to_string()
                    on:click=move |_| { info.update(|open| *open = !*open); panel.set(LayerPanel::Closed); }>
                    <span><i style:background-color=background></i></span>
                </button>
            </div>
            <Show when=move || panel.get() == LayerPanel::Add>
                <AddLayer stack=stack busy=busy edit=edit import_layer=import_layer close=close panel=panel/>
            </Show>
            <Show when=move || panel.get() == LayerPanel::Properties>
                <LayerProperties selected=selected stack=stack busy=busy edit=edit close=close preview_opacity=preview_opacity/>
            </Show>
        </aside>
    }
}

#[component]
fn AddLayer(
    stack: RwSignal<Option<LayerView>>,
    busy: Signal<bool>,
    edit: Callback<LayerEdit>,
    import_layer: Callback<(String, File)>,
    close: Callback<()>,
    panel: RwSignal<LayerPanel>,
) -> impl IntoView {
    let file = NodeRef::<html::Input>::new();
    let name_input = NodeRef::<html::Input>::new();
    name_input.on_load(|input| {
        let _ = input.focus();
    });
    let name = RwSignal::new(String::new());
    let color = RwSignal::new("#00a8e8".to_string());
    let default_name =
        move || stack.with(|s| format!("Layer {}", s.as_ref().map_or(1, |s| s.layers.len() + 1)));
    let name_or = move |default: String| {
        let name = name.get_untracked();
        if name.trim().is_empty() {
            default
        } else {
            name.trim().to_string()
        }
    };
    let add = move |fill: [u8; 4]| {
        edit.run(LayerEdit::Add {
            name: name_or(default_name()),
            color: fill,
        });
        panel.set(LayerPanel::Properties);
    };
    view! {
        <section class="ed-popover ed-layer-panel" id="ed-layer-add" role="dialog" aria-labelledby="ed-add-heading">
            <div class="ed-panel-title">
                <h2 id="ed-add-heading">"Add layer"</h2>
                <button aria-label="Close Add layer" on:click=move |_| close.run(())><Mark what="close"/></button>
            </div>
            <label class="ed-field">"Layer name"
                <input node_ref=name_input type="text" maxlength="100" placeholder=default_name
                    on:input=move |e| name.set(event_target_value(&e))/>
            </label>
            <button class="ed-option" disabled=move || busy.get() on:click=move |_| add([0;4])>
                <span class="ed-option-swatch ed-empty-swatch"></span>"Empty layer"
            </button>
            <div class="ed-fill-option">
                <button class="ed-option" disabled=move || busy.get() on:click=move |_| {
                    let value = color.get_untracked();
                    if let Ok(rgb) = u32::from_str_radix(value.trim_start_matches('#'), 16) {
                        add([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255]);
                    }
                }><span class="ed-option-swatch" style:background-color=move || color.get()></span>"Color layer"</button>
                <input type="color" aria-label="Layer fill color" title="Choose layer color" prop:value=move || color.get()
                    on:input=move |e| color.set(event_target_value(&e))/>
            </div>
            <button class="ed-option" disabled=move || busy.get() on:click=move |_| {
                if let Some(input) = file.get() { input.click(); }
            }><Mark what="layer-image"/>"Image from file…"</button>
            <input class="ed-file-input" type="file" accept="image/png,image/jpeg,image/webp"
                aria-label="Import image layer" node_ref=file on:change=move |_| {
                    if let Some(input) = file.get() {
                        if let Some(file) = input.files().and_then(|files| files.item(0)) {
                            import_layer.run((name_or(file.name()), file));
                            panel.set(LayerPanel::Properties);
                        }
                        input.set_value("");
                    }
                }/>
        </section>
    }
}

#[component]
fn LayerProperties(
    selected: Memo<Option<LayerState>>,
    stack: RwSignal<Option<LayerView>>,
    busy: Signal<bool>,
    edit: Callback<LayerEdit>,
    close: Callback<()>,
    preview_opacity: Callback<(LayerId, Option<u8>)>,
) -> impl IntoView {
    let heading = NodeRef::<html::H2>::new();
    heading.on_load(|el| {
        let _ = el.focus();
    });
    let draft_opacity = RwSignal::new(None::<(LayerId, u8)>);
    let cancel_preview = move || {
        if let Some((id, _)) = draft_opacity.try_get_untracked().flatten() {
            draft_opacity.try_set(None);
            preview_opacity.try_run((id, None));
        }
    };
    on_cleanup(cancel_preview);
    Effect::new(move |_| {
        stack.track();
        cancel_preview();
    });
    let opacity = move || {
        draft_opacity
            .get()
            .map(|(_, value)| value)
            .unwrap_or_else(|| {
                selected.with(|s| s.as_ref().map_or(100, |l| opacity_percent(l.opacity)))
            })
    };
    let locked = move || selected.with(|s| s.as_ref().is_none_or(|l| l.locked));
    let hidden = move || selected.with(|s| s.as_ref().is_some_and(|l| !l.visible));
    let blocked = move || busy.get() || locked();
    let target_index = move |higher| {
        stack.with(|s| {
            let s = s.as_ref()?;
            neighbor(s, s.selected, higher)
        })
    };
    let move_layer = move |higher| {
        if let (Some(index), Some(layer)) = (target_index(higher), selected.get_untracked()) {
            edit.run(LayerEdit::Move {
                id: layer.id,
                index,
            });
        }
    };
    view! {
        <section class="ed-popover ed-layer-panel" id="ed-layer-properties" role="dialog" aria-label="Layer properties">
            <div class="ed-panel-title"><h2 tabindex="-1" node_ref=heading>{move || selected.with(|s| s.as_ref().map(|l| l.name.clone()))}</h2>
                <button aria-label="Close layer properties" on:click=move |_| close.run(())><Mark what="close"/></button>
            </div>
            <div class="ed-layer-switches">
                <button disabled=move || busy.get() aria-pressed=move || (!hidden()).to_string()
                    aria-label=move || if hidden() {"Show layer"} else {"Hide layer"}
                    on:click=move |_| {
                        if let Some(layer) = selected.get_untracked() {
                            edit.run(LayerEdit::SetVisible { id: layer.id, visible: !layer.visible });
                        }
                    }>
                    {move || if hidden() {view!{<Mark what="layer-hidden"/>}.into_any()} else {view!{<Mark what="layer-visible"/>}.into_any()}}
                    {move || if hidden() {"Hidden"} else {"Visible"}}
                </button>
                <button disabled=move || busy.get() aria-pressed=move || locked().to_string()
                    aria-label=move || if locked() {"Unlock layer"} else {"Lock layer"}
                    on:click=move |_| {
                        if let Some(layer) = selected.get_untracked() {
                            edit.run(LayerEdit::SetLocked { id: layer.id, locked: !layer.locked });
                        }
                    }>
                    {move || if locked() {view!{<Mark what="layer-lock"/>}.into_any()} else {view!{<Mark what="layer-unlock"/>}.into_any()}}
                    {move || if locked() {"Locked"} else {"Unlocked"}}
                </button>
            </div>
            <label class="ed-field">"Blend mode"
                <select disabled=blocked prop:value=move || selected.with(|s| s.as_ref().map(|l| format!("{:?}",l.blend)).unwrap_or_default())
                    on:change=move |e| {
                        let blend = match event_target_value(&e).as_str() {
                            "Normal" => BlendMode::Normal,
                            "Multiply" => BlendMode::Multiply,
                            "Screen" => BlendMode::Screen,
                            "Overlay" => BlendMode::Overlay,
                            _ => return,
                        };
                        if let Some(layer) = selected.get_untracked() { edit.run(LayerEdit::SetBlend {id:layer.id,blend}); }
                    }>
                    <option value="Normal">"Normal"</option><option value="Multiply">"Multiply"</option>
                    <option value="Screen">"Screen"</option><option value="Overlay">"Overlay"</option>
                </select>
            </label>
            <label class="ed-field">
                <span class="ed-field-caption">"Opacity"<output>{move || format!("{}%",opacity())}</output></span>
                <input type="range" aria-label="Layer opacity" min="0" max="100" step="1" disabled=blocked prop:value=opacity
                    on:input=move |e| {
                        if let (Ok(value), Some(layer)) = (event_target_value(&e).parse::<u8>(), selected.get_untracked()) {
                            draft_opacity.set(Some((layer.id, value)));
                            let opacity = ((u16::from(value.min(100)) * 255 + 50) / 100) as u8;
                            preview_opacity.run((layer.id, Some(opacity)));
                        }
                    }
                    on:change=move |e| {
                        if let (Ok(value), Some(layer)) = (event_target_value(&e).parse::<u8>(), selected.get_untracked()) {
                            let opacity = ((u16::from(value.min(100)) * 255 + 50) / 100) as u8;
                            edit.run(LayerEdit::SetOpacity {id:layer.id,opacity});
                        }
                        draft_opacity.set(None);
                    }
                    on:pointercancel=move |_| cancel_preview()/>
            </label>
            <div class="ed-layer-order">
                <button title="Move layer up (Alt + ↑)" aria-label="Move layer up"
                    disabled=move || blocked() || target_index(true).is_none()
                    on:click=move |_| move_layer(true)><Mark what="layer-up"/>"Move up"</button>
                <button title="Move layer down (Alt + ↓)" aria-label="Move layer down"
                    disabled=move || blocked() || target_index(false).is_none()
                    on:click=move |_| move_layer(false)><Mark what="layer-down"/>"Move down"</button>
            </div>
        </section>
    }
}
