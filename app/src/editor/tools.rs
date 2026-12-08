use super::{elements, Camera, LiveCanvas};
use leptos::prelude::*;
use pixlr_engine::{
    Brush, Crop, Effects, LayerEdit, LayerId, LayerState, LayerView, TextAlign, TextSpec, Transform,
};
use web_sys::Blob;

mod advanced;
mod gestures;
mod panel;
mod typography;
pub(super) use gestures::ToolOverlay;
pub(super) use panel::SettingsPanel;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Arrange,
    Crop,
    Adjust,
    Filter,
    Draw,
    Text,
    Elements,
    Cutout,
    Retouch,
    Liquify,
}

impl Tool {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Arrange => "Arrange",
            Self::Crop => "Crop",
            Self::Adjust => "Adjust",
            Self::Filter => "Filter",
            Self::Draw => "Draw",
            Self::Text => "Text",
            Self::Elements => "Elements",
            Self::Cutout => "Cutout",
            Self::Retouch => "Retouch",
            Self::Liquify => "Liquify",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Tools {
    pub active: RwSignal<Option<Tool>>,
    stack: RwSignal<Option<LayerView>>,
    camera: RwSignal<Camera>,
    stage: NodeRef<leptos::html::Div>,
    original: (u32, u32),
    pub crop: RwSignal<Crop>,
    pub transform: RwSignal<Option<Transform>>,
    effects: RwSignal<Effects>,
    compare: RwSignal<bool>,
    text: RwSignal<TextSpec>,
    new_text: RwSignal<bool>,
    brush: RwSignal<Brush>,
    advanced: advanced::Advanced,
    aspect: RwSignal<f32>,
    gesture: StoredValue<Option<gestures::Gesture>, LocalStorage>,
    trace: RwSignal<String>,
    pub(super) hover: RwSignal<Option<[f32; 2]>>,
    live: StoredValue<Option<LiveCanvas>, LocalStorage>,
    busy: Signal<bool>,
    editing: RwSignal<bool>,
    error: RwSignal<Option<String>>,
    pub edit: Callback<LayerEdit>,
}

impl Tools {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        stack: RwSignal<Option<LayerView>>,
        camera: RwSignal<Camera>,
        stage: NodeRef<leptos::html::Div>,
        original: (u32, u32),
        live: StoredValue<Option<LiveCanvas>, LocalStorage>,
        busy: Signal<bool>,
        editing: RwSignal<bool>,
        error: RwSignal<Option<String>>,
        edit: Callback<LayerEdit>,
    ) -> Self {
        let ui = Self {
            active: RwSignal::new(None),
            stack,
            camera,
            stage,
            original,
            live,
            busy,
            editing,
            error,
            edit,
            crop: RwSignal::new(Crop::full(original.0, original.1)),
            transform: RwSignal::new(None),
            effects: RwSignal::new(Effects::default()),
            compare: RwSignal::new(false),
            text: RwSignal::new(Self::default_text()),
            new_text: RwSignal::new(true),
            advanced: advanced::Advanced::new(),
            brush: RwSignal::new(Brush {
                size: 28.,
                color: [247, 188, 76, 255],
                opacity: 255,
                erase: false,
                softness: 0.2,
            }),
            aspect: RwSignal::new(0.),
            gesture: StoredValue::new_local(None),
            trace: RwSignal::new(String::new()),
            hover: RwSignal::new(None),
        };
        Effect::new(move |_| {
            stack.track();
            untrack(move || {
                let gesture = ui.gesture.try_update_value(Option::take).flatten();
                ui.reset_draft();
                ui.finish_pick(gesture);
            });
        });
        let crop_preview =
            Memo::new(move |_| (ui.active.get() == Some(Tool::Crop)).then(|| ui.display_crop()));
        let mut_started = StoredValue::new(false);
        Effect::new(move |_| {
            let crop = crop_preview.get();
            if crop.is_some() || mut_started.get_value() {
                ui.render(|r| r.preview_crop(crop));
            }
            mut_started.set_value(crop.is_some());
        });
        ui
    }
    fn default_text() -> TextSpec {
        TextSpec {
            content: String::new(),
            font: "DM Sans".into(),
            size: 48.,
            align: TextAlign::Left,
            color: [255; 4],
        }
    }
    fn selected(self) -> Option<LayerState> {
        self.stack.with(|s| {
            let s = s.as_ref()?;
            s.layers.iter().find(|l| l.id == s.selected).cloned()
        })
    }
    fn selected_id(self) -> Option<LayerId> {
        self.stack
            .with_untracked(|s| s.as_ref().map(|v| v.selected))
    }
    pub fn committed_crop(self) -> Crop {
        self.stack.with(|s| {
            s.as_ref()
                .map_or_else(|| Crop::full(self.original.0, self.original.1), |v| v.crop)
        })
    }
    pub fn has_draft(self) -> bool {
        match self.active.get() {
            Some(Tool::Arrange) => self
                .selected()
                .is_some_and(|l| self.transform.get() != Some(l.transform)),
            Some(Tool::Crop) => self.crop.get() != self.committed_crop(),
            Some(Tool::Adjust | Tool::Filter) => self
                .selected()
                .is_some_and(|l| self.effects.get() != l.effects),
            _ => false,
        }
    }
    fn reset_draft(self) {
        self.crop.set(self.committed_crop());
        self.compare.set(false);
        self.gesture.set_value(None);
        self.trace.set(String::new());
        if let Some(l) = self.selected() {
            self.transform.set(Some(l.transform));
            self.effects.set(l.effects);
            self.new_text.set(l.text.is_none());
            self.text.set(l.text.unwrap_or_else(Self::default_text));
        }
    }
    pub fn choose(self, tool: Option<Tool>) {
        if let Some(id) = self.selected_id() {
            match self.active.get_untracked() {
                Some(Tool::Adjust | Tool::Filter) => self.render(|r| r.preview_effects(id, None)),
                Some(Tool::Arrange) => self.render(|r| r.preview_transform(id, None)),
                Some(Tool::Liquify) => self.render(|r| r.preview_liquify(id, None)),
                _ => (),
            }
        }
        self.active.set(tool);
        self.reset_draft();
        if tool.is_none() {
            if let Some(stage) = self.stage.get_untracked() {
                let _ = stage.focus();
            }
        }
    }
    fn render(self, f: impl FnOnce(&pixlr_renderer::RendererHandle) -> Result<(), String>) {
        if let Some(Err(e)) = self
            .live
            .try_with_value(|v| v.as_ref().map(|l| f(&l.renderer)))
            .flatten()
        {
            self.error.try_set(Some(e));
        }
    }
    fn effects_preview(self) {
        if let Some(id) = self.selected_id() {
            let effects = if self.compare.get_untracked() {
                None
            } else {
                Some(self.effects.get_untracked())
            };
            self.render(|r| r.preview_effects(id, effects));
        }
    }
    fn transform_preview(self, t: Transform) {
        self.transform.set(Some(t));
        if let Some(id) = self.selected_id() {
            self.render(|r| r.preview_transform(id, Some(t)))
        }
    }
    fn center(self) -> [f32; 2] {
        let crop = untrack(|| self.committed_crop());
        let (w, h) = crop.output_size();
        let camera = self.camera.get_untracked();
        crop.to_document(
            (w as f32 * 0.5 - (camera.pan_x / camera.zoom) as f32).clamp(0., w as f32),
            (h as f32 * 0.5 - (camera.pan_y / camera.zoom) as f32).clamp(0., h as f32),
        )
    }
    fn send_asset(self, f: impl FnOnce(&pixlr_renderer::RendererHandle) -> Result<(), String>) {
        let result = self.live.with_value(|v| {
            v.as_ref()
                .ok_or_else(|| "The canvas is still opening.".to_owned())
                .and_then(|v| f(&v.renderer))
        });
        match result {
            Ok(()) => {
                self.editing.set(true);
                self.error.set(None)
            }
            Err(e) => {
                self.editing.set(false);
                self.error.set(Some(e))
            }
        }
    }
    pub fn place(self, asset: elements::Placement) {
        if self.busy.get_untracked() {
            self.error.set(Some(
                "Finish the current edit before placing an element.".into(),
            ));
            return;
        }
        let center = asset.point.map_or_else(|| self.center(), |(x, y)| [x, y]);
        self.send_asset(|r| {
            r.add_element(asset.name, asset.info, center, asset.png, asset.original)
        });
    }
    fn apply_text(self) {
        if self.busy.get_untracked() {
            return;
        }
        let spec = self.text.get_untracked();
        let id = if self.new_text.get_untracked() {
            None
        } else {
            self.selected_id()
        };
        let center = self.center();
        self.editing.set(true);
        leptos::task::spawn_local(async move {
            match typography::rasterize(&spec).await {
                Ok(png) => self.send_asset(|r| r.set_text(id, spec, center, png)),
                Err(e) => {
                    self.editing.set(false);
                    self.error.set(Some(e))
                }
            }
        });
    }
    fn set_crop_size(self, width: bool, raw: u32) {
        let ratio = self.aspect.get_untracked();
        self.crop.update(|c| {
            let max_w = self.original.0 - c.x;
            let max_h = self.original.1 - c.y;
            if width {
                c.width = raw.clamp(1, max_w);
            } else {
                c.height = raw.clamp(1, max_h);
            }
            if ratio > 0. {
                if width {
                    c.height = ((c.width as f32 / ratio).round() as u32).clamp(1, max_h);
                    c.width = ((c.height as f32 * ratio).round() as u32).clamp(1, max_w);
                } else {
                    c.width = ((c.height as f32 * ratio).round() as u32).clamp(1, max_w);
                    c.height = ((c.width as f32 / ratio).round() as u32).clamp(1, max_h);
                }
            }
        });
    }
}
fn hex(color: [u8; 4]) -> String {
    format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])
}
fn color(value: &str) -> Option<[u8; 4]> {
    let n = u32::from_str_radix(value.strip_prefix('#')?, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8, 255])
}
