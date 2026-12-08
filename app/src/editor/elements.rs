mod artwork;
mod catalog;
mod library;
use pixlr_engine::svg;

use artwork::Artwork;
use leptos::{html, prelude::*};
use pixlr_engine::ElementInfo;
use std::time::Duration;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{AbortController, Blob, DragEvent, FileList, HtmlAnchorElement, Url};

pub const DRAG_TYPE: &str = "application/x-layr-element";
pub struct Placement {
    pub info: ElementInfo,
    pub original: Blob,
    pub png: Blob,
    pub name: String,
    pub point: Option<(f32, f32)>,
}

async fn load(id: &str) -> Result<Artwork, String> {
    if let Some(key) = id.strip_prefix("local:") {
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Unknown library item.".into());
        }
        library::read(id).await
    } else {
        Artwork::remote(id).await
    }
}

fn drag(event: DragEvent, id: &str) {
    if let Some(data) = event.data_transfer() {
        data.set_effect_allowed("copy");
        let _ = data.set_data(DRAG_TYPE, id);
    }
}

pub fn drop_on_canvas(
    event: &DragEvent,
    point: (f32, f32),
    place: Callback<Placement>,
    error: Callback<String>,
) -> bool {
    let Some(id) = event
        .data_transfer()
        .and_then(|d| d.get_data(DRAG_TYPE).ok())
        .filter(|id| !id.is_empty())
    else {
        return false;
    };
    event.prevent_default();
    event.stop_propagation();
    spawn_local(async move {
        match load(&id).await {
            Ok(art) => {
                place.try_run(art.place(Some(point)));
            }
            Err(message) => {
                error.try_run(message);
            }
        }
    });
    true
}

fn download_credits(info: &[ElementInfo]) -> Result<(), String> {
    let data = artwork::blob(
        catalog::credit_text(info).as_bytes(),
        "text/plain;charset=utf-8",
    )?;
    let link: HtmlAnchorElement = document()
        .create_element("a")
        .map_err(artwork::message)?
        .unchecked_into();
    let url = Url::create_object_url_with_blob(&data).map_err(artwork::message)?;
    link.set_href(&url);
    link.set_download("Layr-artwork-credits.txt");
    document()
        .body()
        .ok_or("The download could not start.")?
        .append_child(&link)
        .map_err(artwork::message)?;
    link.click();
    link.remove();
    set_timeout(
        move || {
            let _ = Url::revoke_object_url(&url);
        },
        Duration::from_secs(30),
    );
    Ok(())
}

#[component]
pub fn ElementsPanel(
    place: Callback<Placement>,
    credits: Signal<Vec<ElementInfo>>,
) -> impl IntoView {
    let local = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let message = RwSignal::new(String::new());
    let insert = Callback::new(move |id: String| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        message.set("Preparing element…".into());
        spawn_local(async move {
            let result = load(&id).await;
            if busy.try_set(false).is_some() {
                return;
            }
            match result {
                Ok(art) => {
                    message.set(String::new());
                    place.try_run(art.place(None));
                }
                Err(error) => message.set(error),
            }
        });
    });
    view! {
        <section class="elements-panel" aria-label="Elements browser">
            <div class="el-tabs" role="group" aria-label="Element source">
                <button aria-pressed=move||(!local.get()).to_string() on:click=move |_|{local.set(false);message.set(String::new());}>"Browse"</button>
                <button aria-pressed=move||local.get().to_string() on:click=move |_|{local.set(true);message.set(String::new());}>"My Elements"</button>
            </div>
            {move||if local.get(){view!{<Library insert busy message/>}.into_any()}else{view!{<Browse insert busy/>}.into_any()}}
            <p class="el-feedback" role="status" hidden=move||message.with(String::is_empty)>{move||message.get()}</p>
            <details class="el-credits">
                <summary>"Project credits"</summary>
                {move||{
                    let mut items=credits.get();items.sort_by(|a,b|a.source.cmp(&b.source));items.dedup_by(|a,b|a.source==b.source);
                    if items.is_empty(){view!{<p>"Credits appear here when you place an element."</p>}.into_any()}else{
                        view!{<ul>{items.into_iter().map(|i|{
                            let entry=catalog::attribution(&i.source);
                            let name=if entry.is_some(){i.source}else{i.notice.clone()};
                            view!{<li><details>
                                <summary>{name}</summary>
                                {entry.map(|entry|view!{<span>{i.author}" · "<a target="_blank" rel="noopener noreferrer" href=entry.license_url>{i.license}</a>
                                    " · "<a target="_blank" rel="noopener noreferrer" href=entry.source_url>"Original"</a></span>})}
                                <p>{i.notice}</p>
                            </details></li>}
                        }).collect_view()}</ul>
                        <button class="el-action" on:click=move |_|{if let Err(e)=download_credits(&credits.get_untracked()){message.set(e)}}>"Download credits"</button>}.into_any()
                    }
                }}
            </details>
        </section>
    }
}

#[component]
fn Browse(insert: Callback<String>, busy: RwSignal<bool>) -> impl IntoView {
    let query = RwSignal::new(String::new());
    let collection = RwSignal::new(String::new());
    let page = RwSignal::new(0usize);
    let retry = RwSignal::new(0u32);
    let epoch = RwSignal::new(0u64);
    let ids = RwSignal::new(Vec::<String>::new());
    let more = RwSignal::new(false);
    let loading = RwSignal::new(false);
    let failure = RwSignal::new(String::new());
    let controller = StoredValue::new_local(None::<AbortController>);
    let timer = StoredValue::new_local(None::<TimeoutHandle>);
    let cancel = move || {
        controller.try_update_value(|c| {
            if let Some(c) = c.take() {
                c.abort()
            }
        });
        timer.try_update_value(|t| {
            if let Some(t) = t.take() {
                t.clear()
            }
        });
    };
    on_cleanup(cancel);
    Effect::new(move |_| {
        let query = query.get();
        let set = collection.get();
        let index = page.get();
        retry.track();
        cancel();
        let current = epoch.get_untracked().wrapping_add(1);
        epoch.set(current);
        failure.set(String::new());
        more.set(false);
        if index == 0 {
            ids.set(Vec::new())
        }
        if query.trim().is_empty() {
            loading.set(false);
            return;
        }
        loading.set(true);
        let Ok(control) = AbortController::new() else {
            loading.set(false);
            failure.set("The browser could not start this search.".into());
            return;
        };
        let signal = control.signal();
        controller.set_value(Some(control));
        let run = move || {
            spawn_local(async move {
                let result = artwork::response_text(
                    &catalog::search_url(&query, &set, index),
                    Some(&signal),
                    512 * 1024,
                )
                .await
                .and_then(|text| catalog::search_results(&text, &set));
                if signal.aborted() || epoch.try_get_untracked() != Some(current) {
                    return;
                }
                loading.set(false);
                match result {
                    Ok((results, next)) => {
                        ids.update(|ids| {
                            for id in results {
                                if !ids.contains(&id) {
                                    ids.push(id)
                                }
                            }
                        });
                        more.set(next);
                    }
                    Err(message) => failure.set(message),
                }
            })
        };
        match set_timeout_with_handle(run, Duration::from_millis(250)) {
            Ok(handle) => timer.set_value(Some(handle)),
            Err(_) => {
                failure.set("The browser could not schedule the search.".into());
                loading.set(false);
            }
        }
    });
    let change = move |val: String| {
        page.set(0);
        query.set(val)
    };
    view! {
        <div class="el-browser">
            <label class="ed-field">"Search stickers"
                <input type="search" maxlength="100" placeholder="Search Iconify" prop:value=move||query.get() on:input=move|e|change(event_target_value(&e))/>
            </label>
            <label class="ed-field">"Collection"
                <select on:change=move|e|{page.set(0);collection.set(event_target_value(&e))}>
                    <option value="">"All collections"</option>{catalog::COLLECTIONS.into_iter().map(|(value,label)|view!{<option value=value>{label}</option>}).collect_view()}
                </select>
            </label>
            <Show when=move||query.with(|s|s.trim().is_empty())>
                <div class="el-suggestions">{["Flower","Heart","Cat"].into_iter().map(|q|view!{<button on:click=move|_|change(q.into())>{q}</button>}).collect_view()}</div>
            </Show>
            <div class="el-grid">
                <For each=move||ids.get() key=Clone::clone children=move|id|{
                    let label=id.split_once(':').map(|(_,n)|n).unwrap_or(&id).replace('-', " ");
                    let title=format!("{label} · {}",id.split_once(':').map(|(s,_)|s).unwrap_or_default());
                    let url=catalog::image_url(&id).unwrap_or_default();
                    let drag_id=id.clone();
                    view!{<button class="el-tile" aria-label=format!("Place {label}") title=title disabled=move||busy.get() draggable="true"
                        on:dragstart=move|e|drag(e,&drag_id) on:click=move|_|insert.run(id.clone())>
                        <img loading="lazy" decoding="async" draggable="false" src=url alt=""/>
                    </button>}
                }/>
            </div>
            <Show when=move||loading.get()><p role="status">"Searching Iconify…"</p></Show>
            <Show when=move||failure.with(|e|!e.is_empty())><p role="status">{move||failure.get()}</p><button class="el-action" on:click=move|_|retry.update(|r|*r=r.wrapping_add(1))>"Retry search"</button></Show>
            <Show when=move||!query.with(|q|q.trim().is_empty()) && !loading.get() && failure.with(String::is_empty) && ids.with(Vec::is_empty)><p role="status">"No matching stickers. Try another word or collection."</p></Show>
            <Show when=move||more.get() && !loading.get()><button class="el-action" on:click=move|_|page.update(|p|*p+=catalog::LIMIT)>"Load more"</button></Show>
        </div>
    }
}

#[component]
fn Library(
    insert: Callback<String>,
    busy: RwSignal<bool>,
    message: RwSignal<String>,
) -> impl IntoView {
    let entries = RwSignal::new(Vec::<library::Entry>::new());
    let refresh = RwSignal::new(0u32);
    let loaded = RwSignal::new(false);
    let query = RwSignal::new(String::new());
    let tags = RwSignal::new(String::new());
    let dragging = RwSignal::new(false);
    let input = NodeRef::<html::Input>::new();
    Effect::new(move |_| {
        let revision = refresh.get();
        spawn_local(async move {
            let result = library::list().await;
            if refresh.try_get_untracked() != Some(revision) {
                return;
            }
            loaded.set(true);
            match result {
                Ok(items) => entries.set(items),
                Err(e) => message.set(e),
            }
        });
    });
    let import = move |files: FileList| {
        if busy.get_untracked() || files.length() == 0 {
            return;
        }
        busy.set(true);
        message.set("Importing artwork…".into());
        let tags = tags.get_untracked();
        // The native drop data store is readable only during the drop event.
        let files: Vec<_> = (0..files.length()).filter_map(|i| files.item(i)).collect();
        spawn_local(async move {
            let mut count = 0;
            let mut errors = Vec::new();
            for f in files {
                let result = match Artwork::local(f).await {
                    Ok(art) => library::store(&art, &tags).await,
                    Err(e) => Err(e),
                };
                match result {
                    Ok(()) => count += 1,
                    Err(e) => errors.push(e),
                }
            }
            if busy.try_set(false).is_some() {
                return;
            }
            let note = if errors.is_empty() {
                format!(
                    "{count} {} saved to My Elements.",
                    if count == 1 { "item" } else { "items" }
                )
            } else {
                format!("{count} saved. {}", errors.join(" "))
            };
            message.set(note);
            refresh.try_update(|n| *n = n.wrapping_add(1));
        })
    };
    let visible = Memo::new(move |_| {
        let q = query.get().trim().to_lowercase();
        entries.with(|items| {
            items
                .iter()
                .filter(|e| {
                    q.is_empty()
                        || e.name.to_lowercase().contains(&q)
                        || e.tags.iter().any(|tag| tag.contains(&q))
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    view! {<div class="el-library">
        <label class="ed-field">"Search library"<input type="search" maxlength="100" placeholder="Name or tag" on:input=move|e|query.set(event_target_value(&e))/></label>
        <button class="el-drop" class:el-over=move||dragging.get() disabled=move||busy.get()
            on:dragover=move|e|{e.prevent_default();e.stop_propagation();dragging.set(true)}
            on:dragleave=move|_|dragging.set(false)
            on:drop=move|e|{e.prevent_default();e.stop_propagation();dragging.set(false);if let Some(files)=e.data_transfer().and_then(|d|d.files()){import(files)}}
            on:click=move|_|{if let Some(input)=input.get(){input.click()}}>
            <strong>"Import artwork"</strong>
            <span>"Drop SVG, PNG, JPEG or WebP"</span>
            <span class="el-choose-pill">"Choose files"</span>
        </button>
        <input node_ref=input class="ed-file-input" type="file" accept=".svg,image/svg+xml,image/png,image/jpeg,image/webp" multiple aria-label="Import artwork files"
            on:change=move|_|{if let Some(input)=input.get(){if let Some(files)=input.files(){import(files)}input.set_value("")}}/>
        <details class="el-tags"><summary>"Tag imports"</summary><label class="ed-field">"Tags"<input type="text" maxlength="150" placeholder="e.g. Icons, travel" on:input=move|e|tags.set(event_target_value(&e))/></label></details>
        <Show when=move||loaded.get() && visible.with(Vec::is_empty)><p role="status">{move||if query.with(|q|q.trim().is_empty()){"Your imported artwork will appear here."}else{"No matching artwork."}}</p></Show>
        <div class="el-library-list">
            <For each=move||visible.get() key=|e|e.info.source.clone() children=move|entry|{
                let id=entry.info.source;let drag_id=id.clone();let remove_id=id.clone();
                let label=entry.name.clone();let remove_label=format!("Remove {label} from My Elements");
                view!{<div class="el-library-row">
                    <button class="el-library-item" aria-label=format!("Place {label}") title=format!("Place {label}") disabled=move||busy.get() draggable="true"
                        on:dragstart=move|e|drag(e,&drag_id) on:click=move|_|insert.run(id.clone())>
                         <img loading="lazy" draggable="false" alt="" src=entry.thumbnail/><span>{entry.name}</span>
                    </button>
                    <button class="el-remove" aria-label=remove_label title="Remove from My Elements" disabled=move||busy.get()
                        on:click=move|_|{let id=remove_id.clone();busy.set(true);spawn_local(async move{
                            let result=library::remove(&id).await;if busy.try_set(false).is_some(){return}
                            match result{Ok(())=>{message.set("Removed from My Elements.".into());refresh.try_update(|n|*n=n.wrapping_add(1));},Err(e)=>message.set(e)}
                        })}><super::Mark what="close"/></button>
                </div>}
            }/>
        </div>
    </div>}
}
