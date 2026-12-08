use crate::{
    project::{self, Project, ProjectMeta},
    Workspace,
};
use leptos::{html, prelude::*};
use web_sys::{DragEvent, File};

#[component]
fn Icon(kind: &'static str) -> impl IntoView {
    let path = match kind {
        "add" => "M12 5v14M5 12h14",
        "open" => "M3 7V5h6l2 2h9v3M3 9h18l-3 10H3z",
        "new" => "M5 3h10l4 4v14H5zM14 3v5h5M8 14h8m-4-4v8",
        "paste" => "M8 5H5v16h14V5h-3M9 3h6v4H9zM8 11h8m-8 4h6",
        "menu" => "M3 5h18M3 12h18M3 19h18",
        "history" => "M3 5v5h5M3.6 10a8.5 8.5 0 1 1 .7 6.5M12 7v5l3.2 2",
        "layers" => "M12 3 3 8l9 5 9-5-9-5ZM3 12.5l9 5 9-5M3 17l9 5 9-5",
        "sliders" => "M4 6h5m4 0h7M9 4v4M4 12h11m4 0h1M15 10v4M4 18h7m4 0h5M11 16v4",
        "shield" => "M12 3 5 6v6c0 4.5 3 7.8 7 9 4-1.2 7-4.5 7-9V6l-7-3Z",
        "offline" => "M12 4v10m0 0-4-4m4 4 4-4M4 17v2a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-2",
        "keyboard" => "M3 6h18v12H3zM7 10h.01M11 10h.01M15 10h.01M17 10h.01M7 14h10",
        _ => "M6 6l12 12M6 18 18 6",
    };
    view! { <svg class="ui-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d=path /></svg> }
}

#[component]
fn DropPictures() -> impl IntoView {
    view! {
        <svg viewBox="0 0 32 32" width="128" height="128" fill="currentColor" aria-hidden="true">
            <path d="m2.4181 18.932-.88153-2.6572c-.15261-.47904-.11194-.99876.11334-1.4482.22542-.44773.61956-.78751 1.0956-.9445l10.376-3.6535c1.0084-.31165 2.0787.2517 2.3927 1.2593l2.5187 7.6819-3.3372-1.2593c-.30284-.11333-.64271.01615-.79338.30224l-2.8713 5.6922-2.6194-1.2593c-.25747-.12309-.56528-.061529-.7556.15112l-3.0217 2.8349-1.3349-4.1054zm13.599-11.504 2.2046-4.1762c.48035-.90871 1.5959-1.2713 2.5187-.81856l8.9412 4.6343c.44898.23275.785.63688.9319 1.1208.15189.4749.11119.99045-.11334 1.4356l-3.778 7.1908-1.3979-3.2994c-.12273-.30199-.45918-.45643-.76819-.35261l-6.5233 2.0779-1.423-4.2565c-.26042-.79413-.82707-1.4514-1.5742-1.826-.74599-.37996-1.6147-.43909-2.4053-.16371l-10.275 3.6283c-.79626.25664-1.4549.82441-1.826 1.5742-.39061.74691-.45443 1.6222-.17631 2.4179l.86894 2.7201.89412 2.5942 2.6068 7.8204c.26042.79413.82707 1.4514 1.5742 1.826.43924.21468.92155.32664 1.4104.32743.33841.001.67464-.05428.99487-.16371l10.364-3.6409c.79626-.25664 1.4549-.82441 1.826-1.5742.39061-.74691.45443-1.6222.17631-2.4179l-.10074-.30224h.06297c1.544.79997 3.4442.19665 4.2439-1.3475l6.3722-12.291c.79997-1.544.19665-3.4442-1.3475-4.2439l-8.9412-4.6343c-1.544-.79997-3.4442-.19665-4.2439 1.3475l-2.2046 4.2139m9.5717 7.6741 1.5742 3.778-1.889 3.6395c-.48035.90871-1.5959 1.2713-2.5187.81856l-1.2593-.62966-1.889-5.6796zm-4.7099 11.435c-.22542.44773-.61956.78751-1.0956.9445l-10.376 3.6535c-.97969.33024-2.0446-.17712-2.4053-1.146l-.7556-2.4053 3.1477-3.0994 2.7453 1.3727c.1533.06298.32524.06298.47854 0 .16013-.04975.29241-.16378.3652-.31483l2.9342-5.8559 3.778 1.4734.71782 2.1409.60448 1.7882c.14485.4823.09513 1.0021-.13853 1.4482zM8.4285 2.461h.61539v.61539a.61539.61539 0 0 0 1.2308 0V2.461h.61539a.61539.61539 0 0 0 0-1.2308h-.61539V.61481a.61539.61539 0 0 0-1.2308 0v.61539H8.4285a.61539.61539 0 0 0 0 1.2308zM24.429 29.538h-.61539v-.61539a.61539.61539 0 0 0-1.2308 0v.61539h-.61539a.61539.61539 0 0 0 0 1.2308h.61539v.61539a.61539.61539 0 0 0 1.2308 0v-.61539h.61539a.61539.61539 0 0 0 0-1.2308zM3.6591 7.6918a2 2 0 1 0-2-2 2 2 0 0 0 2 2zm0-3a1 1 0 1 1-1 1 1 1 0 0 1 1-1zM29 23a2 2 0 1 0 2 2 2 2 0 0 0-2-2zm0 3a1 1 0 1 1 1-1 1 1 0 0 1-1 1z"/>
            <circle cx="6.0883" cy="17.303" r="1.875"/>
            <circle cx="20.641" cy="8.0821" r="1.875"/>
        </svg>
    }
}

fn file_from_drop(event: DragEvent) -> Option<File> {
    event.prevent_default();
    event.data_transfer()?.files()?.item(0)
}

#[component]
fn Wordmark() -> impl IntoView {
    view! { <img class="brand-wordmark" src="media/layr-wordmark.png" alt="Layr"/> }
}

#[component]
pub(super) fn Landing(state: Workspace) -> impl IntoView {
    let file = NodeRef::<html::Input>::new();
    let dialog = NodeRef::<html::Dialog>::new();
    let shortcuts_dialog = NodeRef::<html::Dialog>::new();
    let drag_depth = RwSignal::new(0u32);
    let collapsed = RwSignal::new(false);
    let mobile_menu = RwSignal::new(false);
    let menu_trigger = NodeRef::<html::Button>::new();
    let menu_brand = NodeRef::<html::A>::new();
    let menu_close = NodeRef::<html::Button>::new();
    let close_menu = move || {
        if mobile_menu.get_untracked() {
            mobile_menu.set(false);
            if let Some(button) = menu_trigger.get() {
                let _ = button.focus();
            }
        }
    };
    let choose = move || {
        if let Some(input) = file.get() {
            input.click();
        }
    };
    let show_create = move || {
        if let Some(dialog) = dialog.get() {
            let _ = dialog.show_modal();
        }
    };
    let show_shortcuts = move || {
        if let Some(dialog) = shortcuts_dialog.get() {
            let _ = dialog.show_modal();
        }
    };
    let listener = window_event_listener(leptos::ev::paste, move |event| {
        if dialog.get_untracked().is_some_and(|d| d.open())
            || shortcuts_dialog.get_untracked().is_some_and(|d| d.open())
        {
            return;
        }
        if let Some(data) = event.clipboard_data() {
            let items = data.items();
            for index in 0..items.length() {
                if let Some(item) = items.get(index) {
                    if item.type_().starts_with("image/") {
                        if let Ok(Some(file)) = item.get_as_file() {
                            event.prevent_default();
                            state.open_file(file);
                            return;
                        }
                    }
                }
            }
        }
    });
    on_cleanup(move || listener.remove());
    view! {
        <div class="landing" id="workspace" class:nav-compact=move || collapsed.get()
            class:nav-open=move || mobile_menu.get()
            on:dragenter=move |e| { e.prevent_default(); drag_depth.update(|d| *d = d.saturating_add(1)); }
            on:dragleave=move |e| { e.prevent_default(); drag_depth.update(|d| *d = d.saturating_sub(1)); }
            on:dragover=move |e| e.prevent_default()
            on:drop=move |e| { drag_depth.set(0); if let Some(file) = file_from_drop(e) { state.open_file(file); } }>
            <header class="mobile-head">
                <button node_ref=menu_trigger class="icon-button" aria-label="Open navigation" aria-controls="home-nav"
                    aria-expanded=move || mobile_menu.get().to_string() on:click=move |_| {
                        mobile_menu.set(true);
                        request_animation_frame(move || { if let Some(link) = menu_brand.get() { let _ = link.focus(); } });
                    }><Icon kind="menu"/></button>
                <a href="#workspace" class="home-wordmark"><Wordmark/></a>
            </header>
            <button class="nav-scrim" aria-label="Dismiss navigation" tabindex="-1" on:click=move |_| close_menu()></button>
            <nav class="home-nav" id="home-nav" aria-label="Workspace navigation"
                on:keydown=move |e| { if e.key() == "Escape" { close_menu(); } }>
                <div class="nav-head">
                    <a node_ref=menu_brand class="home-wordmark" href="#workspace" aria-label="Layr home" on:click=move |_| close_menu()
                        on:keydown=move |e| {
                            if e.key() == "Tab" && e.shift_key() && menu_close.get().is_some_and(|b| b.offset_width() > 0) {
                                e.prevent_default();
                                if let Some(button) = menu_close.get() { let _ = button.focus(); }
                            }
                        }>
                        <Wordmark/>
                    </a>
                </div>
                <div class="nav-group">
                    <p>"Workspace"</p>
                    <a class="selected" href="#workspace" title="Photo editor" aria-label="Photo editor" on:click=move |_| close_menu()>
                        <img src="layr.svg" alt=""/><span>"Photo editor"</span>
                    </a>
                    <a href="#temporary-projects" title="Temporary projects" aria-label="Temporary projects" on:click=move |_| close_menu()>
                        <Icon kind="history"/><span>"Temporary projects"</span>
                    </a>
                </div>
                <div class="nav-group">
                    <p>"Quick actions"</p>
                    <button title="Open image" aria-label="Open image" disabled=move || state.busy.get()
                        on:click=move |_| { close_menu(); choose(); }><Icon kind="open"/><span>"Open image"</span></button>
                    <button title="Create new" aria-label="Create new" disabled=move || state.busy.get()
                        on:click=move |_| { close_menu(); show_create(); }><Icon kind="new"/><span>"Create new"</span></button>
                    <button title="Paste image" aria-label="Paste image" disabled=move || state.busy.get()
                        on:click=move |_| { close_menu(); state.paste(); }><Icon kind="paste"/><span>"Paste image"</span></button>
                </div>
                <div class="nav-footer">
                    <div class="device-note">
                        <Icon kind="shield"/>
                        <div>
                            <strong>"Saved on this device"</strong>
                            <span>"Clearing site data removes projects."</span>
                        </div>
                    </div>
                    <button class="nav-shortcuts" type="button" title="Keyboard shortcuts (?)" aria-label="Keyboard shortcuts"
                        on:click=move |_| { close_menu(); show_shortcuts(); }>
                        <Icon kind="keyboard"/><span>"Keyboard shortcuts"</span><kbd>"?"</kbd>
                    </button>
                </div>
                <button class="nav-toggle" aria-label=move || if collapsed.get() {"Expand navigation"} else {"Collapse navigation"}
                    title=move || if collapsed.get() {"Expand navigation"} else {"Collapse navigation"}
                    on:click=move |_| collapsed.update(|v| *v = !*v)></button>
                <button node_ref=menu_close class="icon-button nav-close" aria-label="Close navigation" on:click=move |_| close_menu()
                    on:keydown=move |e| {
                        if e.key() == "Tab" && !e.shift_key() {
                            e.prevent_default();
                            if let Some(link) = menu_brand.get() { let _ = link.focus(); }
                        }
                    }><Icon kind="close"/></button>
            </nav>
            <main class="home-content">
                <div class="home-banner"><div class="brand-plate"><img src="layr.svg" alt=""/><span class="plate-title">"Photo Editor"</span></div></div>
                <section class="start-layout" aria-labelledby="start-heading">
                    <div class="start-actions" class:dragging=move || { drag_depth.get() > 0 }>
                        <button class="drop-pictures" title="Drop an image or click to open" aria-label="Choose an image file"
                            on:click=move |_| choose() disabled=move || state.busy.get()><DropPictures/></button>
                        <button class="action primary open-image" on:click=move |_| choose() disabled=move || state.busy.get()>
                            <Icon kind="add"/>"Open image"
                        </button>
                        <div class="action-row">
                            <button class="action" on:click=move |_| show_create() disabled=move || state.busy.get()>"Create new"</button>
                            <button class="action" title="Paste image (Ctrl+V or ⌘V)" on:click=move |_| state.paste() disabled=move || state.busy.get()>"Paste"</button>
                        </div>
                        {move || {
                            let recent = state.recent.get();
                            if recent.is_empty() {return None}
                            Some(view! { <div class="quick-projects" aria-label="Recent images">
                                {recent.into_iter().take(3).map(|meta| {
                                    let id = meta.id.clone();
                                    let label = format!("Reopen {}", meta.name);
                                    view!{<button title=label.clone() aria-label=label
                                        disabled=move || state.busy.get()
                                        on:click=move |_| {let id=id.clone(); state.open_task(async move { project::load_project(&id).await },false);}>
                                        <ProjectThumbnail meta=meta/>
                                    </button>}
                                }).collect_view()}
                                <a href="#temporary-projects" aria-label="All temporary projects">"All…"</a>
                            </div> })
                        }}
                        <input node_ref=file class="file-input" type="file" accept="image/png,image/jpeg,image/webp" aria-label="Open image file"
                            on:change=move |_| { if let Some(input) = file.get() {
                                if let Some(f) = input.files().and_then(|l| l.item(0)) { state.open_file(f); }
                                input.set_value("");
                            } } />
                    </div>
                    <div class="start-copy">
                        <h1 id="start-heading">"Photo Editor for Quick and Professional Edits"</h1>
                        <p>"Start editing in Layr by opening a photo, dragging and dropping a file, or pasting an image from the clipboard (Ctrl+V)."</p>
                        <ul class="capabilities">
                            <li><Icon kind="layers"/><div><strong>"Layers & masks"</strong><span>"Stack, reorder and mask every edit."</span></div></li>
                            <li><Icon kind="sliders"/><div><strong>"Adjust & retouch"</strong><span>"Filters, clone, heal and liquify."</span></div></li>
                            <li><Icon kind="shield"/><div><strong>"Private by design"</strong><span>"Projects stay in this browser."</span></div></li>
                            <li><Icon kind="offline"/><div><strong>"Works offline"</strong><span>"Export PNG, JPEG or WebP anytime."</span></div></li>
                        </ul>
                        <p class="kbd-hints">"Drop a file anywhere · "<kbd>"Ctrl"</kbd>"+"<kbd>"V"</kbd>" to paste"</p>
                    </div>
                </section>
                <div class="home-feedback" role="status" aria-live="polite">{move || if state.busy.get() { "Opening image…".to_string() } else { state.error.get() }}</div>
                <section class="recent" id="temporary-projects" aria-labelledby="recent-heading"><header><h2 id="recent-heading">"Temporary projects"</h2>
                    <p>"Your projects are saved in this browser. Clearing site data removes them from this device. Use Save in the editor to download a PNG, JPEG or WebP."</p></header>
                    <Show when=move || state.document.get().is_some() && state.save_status.get().starts_with("Save failed")>
                        <button class="action" on:click=move |_| state.editing.set(true)>"Return to unsaved document"</button>
                    </Show>
                    {move || {
                        let projects = state.recent.get();
                        if !state.list_error.get().is_empty() {
                            view! { <div class="empty-recent"><p role="status">{move || state.list_error.get()}</p><button class="text-button" on:click=move |_| state.refresh()>"Retry"</button></div> }.into_any()
                        } else if projects.is_empty() {
                            view! { <div class="empty-recent"><Icon kind="history"/><p>{move || if state.list_loading.get() { "Loading projects…" } else { "Images you open or create will appear here." }}</p></div> }.into_any()
                        } else {
                            view! { <div class="project-grid">{projects.into_iter().map(|meta| view! { <ProjectCard meta=meta state=state/> }).collect_view()}</div> }.into_any()
                        }
                    }}
                </section>
            </main>
            <CreateDialog dialog=dialog state=state />
            <ShortcutsDialog dialog=shortcuts_dialog />
        </div>
    }
}

#[component]
fn ProjectCard(meta: ProjectMeta, state: Workspace) -> impl IntoView {
    let id = meta.id.clone();
    let name = meta.name.clone();
    let (w, h) = meta.size();
    let size = format!("{w} × {h}");
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(meta.updated_ms));
    let iso = date.to_iso_string().as_string().unwrap_or_default();
    let day = iso.get(..10).unwrap_or("").to_owned();
    let detail = format!("{name} · {size} px · {day}");
    view! { <button class="recent-project" title=detail disabled=move || state.busy.get() on:click=move |_| {
        let id = id.clone(); state.open_task(async move { project::load_project(&id).await }, false);
    }>
        <ProjectThumbnail meta=meta/>
        <strong>{name}</strong><small>{size}" px · "<time datetime=iso>{day}</time></small>
    </button> }
}

#[component]
fn ProjectThumbnail(meta: ProjectMeta) -> impl IntoView {
    let [r, g, b, a] = if meta.thumbnail.is_some() {
        [0; 4]
    } else {
        meta.background
    };
    let (w, h) = meta.size();
    let width = 180.0 * (f64::from(w) / f64::from(h)).min(1.0);
    let image_style = format!(
        "aspect-ratio:{} / {}; --thumb-width:{width}px; --thumb-fill:rgba({r},{g},{b},{})",
        w,
        h,
        f64::from(a) / 255.0
    );
    view! {<span class="project-thumb"><span class="project-image" style=image_style>
        {meta.thumbnail.map(|src| view!{<img src=src alt=""/>})}
    </span></span>}
}

fn color_value(value: &str) -> Option<[u8; 4]> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some([
        u8::from_str_radix(&hex[0..2], 16).ok()?,
        u8::from_str_radix(&hex[2..4], 16).ok()?,
        u8::from_str_radix(&hex[4..6], 16).ok()?,
        255,
    ])
}

#[component]
fn CreateDialog(dialog: NodeRef<html::Dialog>, state: Workspace) -> impl IntoView {
    let name = RwSignal::new("Untitled".to_string());
    let width = RwSignal::new("1920".to_string());
    let height = RwSignal::new("1080".to_string());
    let transparent = RwSignal::new(true);
    let color = RwSignal::new("#ffffff".to_string());
    let error = RwSignal::new(String::new());
    let close = move || {
        if let Some(dialog) = dialog.get() {
            dialog.close();
        }
    };
    let submit = move |event: web_sys::SubmitEvent| {
        event.prevent_default();
        let result = (|| {
            let w: u32 = width
                .get_untracked()
                .parse()
                .map_err(|_| "Enter a valid width.")?;
            let h: u32 = height
                .get_untracked()
                .parse()
                .map_err(|_| "Enter a valid height.")?;
            let background = if transparent.get_untracked() {
                [0; 4]
            } else {
                color_value(&color.get_untracked()).ok_or("Choose a background color.")?
            };
            Project::blank(&name.get_untracked(), w, h, background)
        })();
        match result {
            Ok(project) => {
                close();
                state.activate(project, true);
            }
            Err(message) => error.set(message),
        }
    };
    view! { <dialog class="create-dialog" node_ref=dialog aria-labelledby="create-heading" on:close=move |_| error.set(String::new())>
    <form on:submit=submit><div class="dialog-title"><h2 id="create-heading">"Create canvas"</h2>
        <button type="button" class="icon-button" aria-label="Close dialog" on:click=move |_| close()><Icon kind="close"/></button></div>
        <div class="create-body">
            <div class="preset-section">
                <p class="preset-heading">"Presets"</p>
                <div class="preset-grid">{[
                    ("Square post", 1080u32, 1080u32),
                    ("Story", 1080, 1920),
                    ("HD", 1280, 720),
                    ("Full HD", 1920, 1080),
                    ("Web banner", 1600, 900),
                    ("Print A4", 1240, 1754),
                ].into_iter().map(|(label, w, h)| {
                    let glyph_style = if w >= h {
                        format!("width:44px;aspect-ratio:{w}/{h}")
                    } else {
                        format!("height:44px;aspect-ratio:{w}/{h}")
                    };
                    let dims = format!("{w} × {h}");
                    view! {
                        <button type="button" class="preset-card"
                            aria-pressed=move || (width.get() == w.to_string() && height.get() == h.to_string()).to_string()
                            on:click=move |_| { width.set(w.to_string()); height.set(h.to_string()); }>
                            <span class="preset-glyph-box"><span class="preset-glyph" style=glyph_style></span></span>
                            <strong>{label}</strong>
                            <span>{dims}</span>
                        </button>
                    }
                }).collect_view()}</div>
            </div>
            <div class="create-fields">
                <label>"Name"<input type="text" required maxlength="100" prop:value=move || name.get() on:input=move |e| name.set(event_target_value(&e)) /></label>
                <div class="dimension-inputs"><label>"Width (px)"<input type="number" required min="1" max="8192" prop:value=move || width.get() on:input=move |e| width.set(event_target_value(&e)) /></label>
                    <label>"Height (px)"<input type="number" required min="1" max="8192" prop:value=move || height.get() on:input=move |e| height.set(event_target_value(&e)) /></label></div>
                <p class="dim-hint">"Max 8192 × 8192 px"</p>
                <fieldset><legend>"Background"</legend><label class="choice"><input type="radio" name="bg" prop:checked=move || transparent.get() on:change=move |_| transparent.set(true)/>"Transparent"</label>
                    <label class="choice"><input type="radio" name="bg" prop:checked=move || !transparent.get() on:change=move |_| transparent.set(false)/>"Solid color"</label>
                    <Show when=move || !transparent.get()><input class="color-input" type="color" aria-label="Canvas background color" prop:value=move || color.get() on:input=move |e| color.set(event_target_value(&e))/></Show>
                </fieldset>
                <p class="form-error" role="alert">{move || error.get()}</p>
            </div>
        </div>
        <div class="dialog-buttons"><button class="action" type="button" on:click=move |_| close()>"Cancel"</button><button type="submit" class="action primary">"Create canvas"</button></div>
    </form></dialog> }
}

#[component]
fn ShortcutsDialog(dialog: NodeRef<html::Dialog>) -> impl IntoView {
    let close = move || {
        if let Some(dialog) = dialog.get() {
            dialog.close();
        }
    };
    let rows: [(&str, &[&str]); 11] = [
        ("Pan tool", &["H"]),
        ("Zoom tool", &["Z"]),
        ("Zoom in / out", &["+", "−"]),
        ("Fit to screen", &["0"]),
        ("100% zoom", &["1"]),
        ("Pan canvas", &["Space", "Drag"]),
        ("Nudge pan", &["Arrows"]),
        ("Close active tool", &["Esc"]),
        ("Undo", &["Ctrl", "Z"]),
        ("Redo", &["Ctrl", "Shift", "Z"]),
        ("Paste image on Home", &["Ctrl", "V"]),
    ];
    view! {
        <dialog class="shortcuts-dialog" node_ref=dialog aria-labelledby="shortcuts-heading">
            <div class="dialog-title">
                <h2 id="shortcuts-heading">"Keyboard shortcuts"</h2>
                <button type="button" class="icon-button" aria-label="Close dialog" on:click=move |_| close()><Icon kind="close"/></button>
            </div>
            <div class="shortcuts-body">
                <table class="shortcuts-table">
                    <tbody>
                        {rows.into_iter().map(|(label, keys)| view! {
                            <tr>
                                <td>{label}</td>
                                <td>{keys.iter().map(|k| view! { <kbd>{*k}</kbd> }).collect_view()}</td>
                            </tr>
                        }).collect_view()}
                    </tbody>
                </table>
            </div>
            <div class="dialog-buttons">
                <button class="action primary" type="button" on:click=move |_| close()>"Done"</button>
            </div>
        </dialog>
    }
}
