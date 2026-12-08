mod editor;
mod landing;
mod project;

use editor::Editor;
use landing::Landing;
use leptos::{prelude::*, task::spawn_local};
use project::{Project, ProjectMeta};
use web_sys::File;

fn main() {
    leptos::mount::mount_to_body(App);
}

#[derive(Clone, Copy)]
struct Workspace {
    document: RwSignal<Option<Project>, LocalStorage>,
    editing: RwSignal<bool>,
    busy: RwSignal<bool>,
    error: RwSignal<String>,
    save_status: RwSignal<String>,
    saving: RwSignal<bool>,
    close_after_save: RwSignal<bool>,
    recent: RwSignal<Vec<ProjectMeta>>,
    list_error: RwSignal<String>,
    list_loading: RwSignal<bool>,
    list_request: RwSignal<u32>,
}

impl Workspace {
    fn refresh(self) {
        let request = self.list_request.get_untracked().wrapping_add(1);
        self.list_request.set(request);
        self.list_loading.set(true);
        spawn_local(async move {
            let result = project::list_projects().await;
            if request == self.list_request.get_untracked() {
                self.list_loading.set(false);
                match result {
                    Ok(recent) => {
                        self.recent.set(recent);
                        self.list_error.set(String::new());
                    }
                    Err(error) => self.list_error.set(error),
                }
            }
        });
    }

    fn save(self) {
        if self.saving.get_untracked() {
            return;
        }
        self.saving.set(true);
        self.save_status.set("Saving…".into());
        spawn_local(async move {
            // Keep at most one transaction in flight and skip superseded
            // snapshots. A fast slider gesture needn't queue a disk write per frame.
            while let Some(project) = self.document.get_untracked() {
                if project.saved_revision == Some(project.meta.revision) {
                    break;
                }
                if let Err(error) = project::save_project(&project).await {
                    self.saving.set(false);
                    self.close_after_save.set(false);
                    self.save_status.set(format!("Save failed · {error}"));
                    return;
                }
                self.document.update(|active| {
                    if let Some(current) = active.as_mut().filter(|p| p.meta.id == project.meta.id)
                    {
                        current.saved_revision = Some(project.meta.revision);
                    }
                });
            }
            self.saving.set(false);
            self.save_status.set("Saved locally".into());
            if self.close_after_save.get_untracked() {
                self.home();
            }
        });
    }

    fn checkpoint(self, (revision, blob, thumbnail, size): project::Checkpoint) {
        self.document.update(|active| {
            if let Some(project) = active {
                project.meta.revision = revision;
                project.meta.output_size = Some(size);
                project.meta.updated_ms = js_sys::Date::now();
                if let Some(thumbnail) = thumbnail {
                    project.meta.thumbnail = Some(thumbnail);
                }
                project.checkpoint = Some(blob);
            }
        });
        self.save();
    }

    fn home(self) {
        if self.saving.get_untracked() {
            self.close_after_save.set(true);
        } else {
            self.close_after_save.set(false);
            self.editing.set(false);
            self.refresh();
        }
    }

    fn activate(self, project: Project, needs_save: bool) {
        self.error.set(String::new());
        self.close_after_save.set(false);
        self.document.set(Some(project));
        self.editing.set(true);
        if needs_save {
            self.save();
        } else {
            self.save_status.set("Saved locally".into());
        }
    }

    fn open_task(
        self,
        task: impl std::future::Future<Output = Result<Project, String>> + 'static,
        needs_save: bool,
    ) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.error.set(String::new());
        spawn_local(async move {
            let result = task.await;
            self.busy.set(false);
            match result {
                Ok(project) => self.activate(project, needs_save),
                Err(error) => self.error.set(error),
            }
        });
    }

    fn open_file(self, file: File) {
        let name = file.name();
        self.open_task(
            async move { Project::from_blob(&name, file.into()).await },
            true,
        );
    }

    fn paste(self) {
        self.open_task(
            async {
                let blob = project::clipboard_image().await?;
                Project::from_blob("Pasted image", blob).await
            },
            true,
        );
    }
}

#[component]
fn App() -> impl IntoView {
    let state = Workspace {
        document: RwSignal::new_local(None),
        editing: RwSignal::new(false),
        busy: RwSignal::new(false),
        error: RwSignal::new(String::new()),
        save_status: RwSignal::new(String::new()),
        saving: RwSignal::new(false),
        close_after_save: RwSignal::new(false),
        recent: RwSignal::new(Vec::new()),
        list_error: RwSignal::new(String::new()),
        list_loading: RwSignal::new(true),
        list_request: RwSignal::new(0),
    };
    state.refresh();
    view! {
        {move || {
            // Checkpoint updates must not remount the editor and discard its worker history.
            let project = if state.editing.get() { state.document.get_untracked() } else { None };
            match project {
                Some(project) => view! {
                    <Editor project=project
                        on_home=Callback::new(move |_| state.home())
                        save_status=Signal::derive(move || state.save_status.get())
                        on_checkpoint=Callback::new(move |checkpoint| state.checkpoint(checkpoint))
                        on_retry=Callback::new(move |_| state.save()) />
                }.into_any(),
                None => view! { <Landing state=state /> }.into_any(),
            }
        }}
    }
}
