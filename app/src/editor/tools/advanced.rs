use super::panel::Slider;
use super::*;
use pixlr_engine::{LiquifyMode, LiquifyStroke, MaskEdit, MaskShape, RetouchMode};

#[derive(Clone, Copy, PartialEq)]
enum MaskMode {
    Keep,
    Remove,
    Rectangle,
    Ellipse,
}

#[derive(Clone, Copy)]
pub(super) struct Advanced {
    size: RwSignal<f32>,
    feather: RwSignal<f32>,
    strength: RwSignal<f32>,
    opacity: RwSignal<f32>,
    mask: RwSignal<MaskMode>,
    retouch: RwSignal<RetouchMode>,
    liquify: RwSignal<LiquifyMode>,
    source: RwSignal<Option<(LayerId, [f32; 2])>>,
    pick_source: RwSignal<bool>,
}
impl Advanced {
    pub fn new() -> Self {
        Self {
            size: RwSignal::new(48.),
            feather: RwSignal::new(4.),
            strength: RwSignal::new(60.),
            opacity: RwSignal::new(100.),
            mask: RwSignal::new(MaskMode::Remove),
            retouch: RwSignal::new(RetouchMode::Clone),
            liquify: RwSignal::new(LiquifyMode::Push),
            source: RwSignal::new(None),
            pick_source: RwSignal::new(false),
        }
    }
}

pub(super) enum AdvancedStroke {
    Mask {
        keep: bool,
        size: f32,
        feather: f32,
    },
    Selection {
        shape: MaskShape,
        feather: f32,
    },
    Retouch {
        mode: RetouchMode,
        source: [f32; 2],
        size: f32,
        opacity: u8,
    },
    Liquify {
        mode: LiquifyMode,
        size: f32,
        strength: f32,
    },
}

impl Tools {
    pub(super) fn advanced_start(
        self,
        tool: Tool,
        p: [f32; 2],
        alt: bool,
    ) -> Option<(LayerId, AdvancedStroke)> {
        let layer = untrack(|| self.selected())?;
        let id = layer.id;
        if layer.locked || !layer.visible {
            self.error
                .set(Some("Choose a visible, unlocked layer.".into()));
            return None;
        }
        let a = self.advanced;
        let size = a.size.get_untracked();
        let action = match tool {
            Tool::Cutout => {
                let feather = a.feather.get_untracked();
                match a.mask.get_untracked() {
                    MaskMode::Keep | MaskMode::Remove => AdvancedStroke::Mask {
                        keep: a.mask.get_untracked() == MaskMode::Keep,
                        size,
                        feather,
                    },
                    MaskMode::Rectangle => AdvancedStroke::Selection {
                        shape: MaskShape::Rectangle,
                        feather,
                    },
                    MaskMode::Ellipse => AdvancedStroke::Selection {
                        shape: MaskShape::Ellipse,
                        feather,
                    },
                }
            }
            Tool::Retouch => {
                if layer.text.is_some() || layer.element.is_some() {
                    self.error
                        .set(Some("Choose a raster layer to retouch.".into()));
                    return None;
                }
                if alt || a.pick_source.get_untracked() {
                    a.source.set(Some((id, p)));
                    a.pick_source.set(false);
                    self.error.set(None);
                    return None;
                }
                let Some((_, source)) = a.source.get_untracked().filter(|(owner, _)| *owner == id)
                else {
                    a.pick_source.set(true);
                    self.error.set(Some(
                        "Click a source point on the layer, then paint the destination.".into(),
                    ));
                    return None;
                };
                AdvancedStroke::Retouch {
                    mode: a.retouch.get_untracked(),
                    source,
                    size,
                    opacity: (a.opacity.get_untracked() * 2.55).round() as u8,
                }
            }
            Tool::Liquify => AdvancedStroke::Liquify {
                mode: a.liquify.get_untracked(),
                size,
                strength: a.strength.get_untracked() / 100.,
            },
            _ => return None,
        };
        self.error.set(None);
        Some((id, action))
    }
    pub(super) fn source_marker(self) -> Option<[f32; 2]> {
        let id = self.selected()?.id;
        self.advanced
            .source
            .get()
            .filter(|(owner, _)| *owner == id)
            .map(|(_, p)| self.screen(p))
    }
    pub(super) fn advanced_trace(self, id: LayerId, action: &AdvancedStroke, points: &[[f32; 2]]) {
        match action {
            AdvancedStroke::Liquify {
                mode,
                size,
                strength,
            } => {
                let stroke = LiquifyStroke {
                    mode: *mode,
                    size: *size,
                    strength: *strength,
                    points: points.to_vec(),
                };
                self.render(|r| r.preview_liquify(id, Some(stroke)));
            }
            AdvancedStroke::Selection { shape, .. } => {
                let (a, b) =
                    untrack(|| (self.screen(points[0]), self.screen(*points.last().unwrap())));
                let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
                let (w, h) = ((b[0] - a[0]).abs(), (b[1] - a[1]).abs());
                self.trace.set(match shape {
                    MaskShape::Rectangle => format!("M{x} {y} h{w} v{h} h{} Z", -w),
                    MaskShape::Ellipse => format!(
                        "M{x} {} a{} {} 0 1 0 {w} 0 a{} {} 0 1 0 {} 0",
                        y + h / 2.,
                        w / 2.,
                        h / 2.,
                        w / 2.,
                        h / 2.,
                        -w
                    ),
                });
            }
            _ if points.len() == 1 => self.set_trace(points),
            _ => {
                use std::fmt::Write;
                let [x, y] = untrack(|| self.screen(*points.last().unwrap()));
                self.trace.update(|path| {
                    let _ = write!(path, "L{x:.1},{y:.1}");
                });
            }
        }
    }
    pub(super) fn commit_advanced(
        self,
        id: LayerId,
        action: AdvancedStroke,
        points: Vec<[f32; 2]>,
    ) {
        self.edit.run(match action {
            AdvancedStroke::Liquify {
                mode,
                size,
                strength,
            } => LayerEdit::Liquify {
                id,
                stroke: LiquifyStroke {
                    mode,
                    size,
                    strength,
                    points,
                },
            },
            AdvancedStroke::Mask {
                keep,
                size,
                feather,
            } => LayerEdit::Mask {
                id,
                edit: MaskEdit::Stroke {
                    keep,
                    size,
                    feather,
                    points,
                },
            },
            AdvancedStroke::Selection { shape, feather } => {
                let from = points[0];
                let to = *points.last().unwrap();
                if from[0] == to[0] || from[1] == to[1] {
                    return;
                }
                LayerEdit::Mask {
                    id,
                    edit: MaskEdit::Shape {
                        shape,
                        from,
                        to,
                        feather,
                    },
                }
            }
            AdvancedStroke::Retouch {
                mode,
                source,
                size,
                opacity,
            } => LayerEdit::Retouch {
                id,
                mode,
                source,
                size,
                opacity,
                points,
            },
        });
    }
    pub(super) fn selection_trace(self) -> bool {
        self.active.get() == Some(Tool::Cutout)
            && matches!(
                self.advanced.mask.get(),
                MaskMode::Rectangle | MaskMode::Ellipse
            )
    }
    pub(super) fn trace_width(self) -> f32 {
        if self.selection_trace() {
            return 1.5;
        }
        let size = if self.active.get() == Some(Tool::Draw) {
            self.brush.get().size
        } else {
            self.advanced.size.get()
        };
        size * self.camera.get().zoom as f32
    }
}

fn mode_buttons<T: Copy + PartialEq + Send + Sync + 'static, const N: usize>(
    value: RwSignal<T>,
    options: [(T, &'static str); N],
) -> impl IntoView {
    view! {<div class="tool-pair">{options.into_iter().map(move |(mode,label)| view!{
        <button aria-pressed=move|| (value.get()==mode).to_string() on:click=move|_|value.set(mode)>{label}</button>
    }).collect_view()}</div>}
}

#[component]
pub(super) fn AdvancedPanel(ui: Tools, tool: Tool) -> impl IntoView {
    let a = ui.advanced;
    let unavailable = move || {
        ui.selected().is_none_or(|l| {
            l.locked
                || !l.visible
                || (tool == Tool::Retouch && (l.text.is_some() || l.element.is_some()))
        })
    };
    let slider = move |label: &'static str,
                       signal: RwSignal<f32>,
                       min: f32,
                       max: f32,
                       unit: &'static str| {
        view! {
            <Slider label=label value=signal.into() min=min max=max step=1. unit=unit update=Callback::new(move|v|signal.set(v))/>
        }
    };
    let mask_cmd = move |edit| {
        if let Some(id) = ui.selected_id() {
            ui.edit.run(LayerEdit::Mask { id, edit })
        }
    };
    view! {
        <p class="tool-selected">{move||ui.selected().map(|l|l.name)}</p>
        <fieldset disabled=move||ui.busy.get() || unavailable()>
        {match tool {
            Tool::Cutout=>view!{
                {mode_buttons(a.mask,[(MaskMode::Remove,"Remove"),(MaskMode::Keep,"Keep"),(MaskMode::Rectangle,"Rectangle"),(MaskMode::Ellipse,"Ellipse")])}
                <Show when=move|| !ui.selection_trace()>{slider("Brush size",a.size,1.,512.," px")}</Show>
                {slider("Feather",a.feather,0.,128.," px")}
                <Show when=move||ui.selection_trace()><p class="tool-readout">"Drag a shape to keep the area inside it."</p></Show>
                <div class="tool-pair"><button on:click=move|_|mask_cmd(MaskEdit::Invert)>"Invert mask"</button><button on:click=move|_|mask_cmd(MaskEdit::Reset)>"Reset mask"</button></div>
            }.into_any(),
            Tool::Retouch=>view!{
                {mode_buttons(a.retouch,[(RetouchMode::Clone,"Clone"),(RetouchMode::Heal,"Heal")])}
                {slider("Brush size",a.size,1.,512.," px")}{slider("Opacity",a.opacity,1.,100.,"%")}
                <button aria-pressed=move||a.pick_source.get().to_string() on:click=move|_|a.pick_source.update(|p|*p = !*p)>"Set source"</button>
                <p class="tool-readout">{move||if a.pick_source.get(){"Click the layer to set a source point."}else if ui.source_marker().is_some(){"Paint the destination. Alt-click to replace the source."}else{"Set a source point or Alt-click the layer, then paint."}}</p>
            }.into_any(),
            _=>view!{
                {mode_buttons(a.liquify,[(LiquifyMode::Push,"Push"),(LiquifyMode::Expand,"Expand"),(LiquifyMode::Pinch,"Pinch"),(LiquifyMode::Restore,"Restore")])}
                {slider("Brush size",a.size,1.,512.," px")}{slider("Strength",a.strength,1.,100.,"%")}
            }.into_any(),
        }}
        </fieldset>
        <Show when=unavailable><p class="tool-readout">{move||if ui.selected().is_some_and(|l|l.locked){"Unlock the layer to edit it."}else if tool==Tool::Retouch{"Choose a visible raster layer."}else{"Choose a visible layer."}}</p></Show>
    }
}
