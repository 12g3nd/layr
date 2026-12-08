use super::*;
use wasm_bindgen::JsCast;
use web_sys::PointerEvent;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Handle {
    Body,
    Move,
    Corner(i8, i8),
    Rotate,
}

pub(super) enum Gesture {
    Advanced {
        pointer: i32,
        id: LayerId,
        action: advanced::AdvancedStroke,
        points: Vec<[f32; 2]>,
    },
    Pick {
        pointer: i32,
        start: [f32; 2],
        last: [f32; 2],
        released: bool,
    },
    Arrange {
        pointer: i32,
        start: [f32; 2],
        base: Transform,
        handle: Handle,
        changed: bool,
    },
    Crop {
        pointer: i32,
        start: [f32; 2],
        base: Crop,
        handle: Handle,
    },
    Stroke {
        pointer: i32,
        id: LayerId,
        brush: Brush,
        points: Vec<[f32; 2]>,
    },
}
impl Gesture {
    fn pointer(&self) -> i32 {
        match self {
            Self::Advanced { pointer, .. }
            | Self::Arrange { pointer, .. }
            | Self::Pick { pointer, .. }
            | Self::Crop { pointer, .. }
            | Self::Stroke { pointer, .. } => *pointer,
        }
    }
}
fn rotate([x, y]: [f32; 2], angle: f32) -> [f32; 2] {
    let (s, c) = angle.to_radians().sin_cos();
    [c * x - s * y, s * x + c * y]
}
fn midpoint(t: Transform) -> [f32; 2] {
    [t.x + t.width / 2., t.y + t.height / 2.]
}
fn corner(t: Transform, sx: i8, sy: i8) -> [f32; 2] {
    let [x, y] = midpoint(t);
    let [a, b] = rotate(
        [f32::from(sx) * t.width / 2., f32::from(sy) * t.height / 2.],
        t.rotation,
    );
    [x + a, y + b]
}
impl Tools {
    pub(super) fn finish_pick(self, gesture: Option<Gesture>) {
        let Some(Gesture::Pick {
            pointer,
            start,
            last,
            released,
        }) = gesture
        else {
            return;
        };
        let Some(layer) = self.selected() else { return };
        if layer.locked || self.active.get_untracked() != Some(Tool::Arrange) {
            return;
        }
        let base = layer.transform;
        let [cx, cy] = midpoint(base);
        let [lx, ly] = rotate([start[0] - cx, start[1] - cy], -base.rotation);
        if lx.abs() > base.width / 2. || ly.abs() > base.height / 2. {
            return;
        }
        let dx = last[0] - start[0];
        let dy = last[1] - start[1];
        let moved = dx.hypot(dy) * (self.camera.get_untracked().zoom as f32) >= 2.;
        if moved {
            let transform = Transform {
                x: base.x + dx,
                y: base.y + dy,
                ..base
            };
            if released {
                self.edit.run(LayerEdit::SetTransform {
                    id: layer.id,
                    transform,
                });
            } else {
                self.transform_preview(transform);
            }
        }
        if !released {
            self.gesture.set_value(Some(Gesture::Arrange {
                pointer,
                start,
                base,
                handle: Handle::Move,
                changed: moved,
            }));
        }
    }
    pub fn display_crop(self) -> Crop {
        if self.active.get() == Some(Tool::Crop) {
            let draft = self.crop.get();
            Crop {
                turns: draft.turns,
                flip_x: draft.flip_x,
                flip_y: draft.flip_y,
                ..Crop::full(self.original.0, self.original.1)
            }
        } else {
            self.committed_crop()
        }
    }
    pub fn point(self, x: i32, y: i32) -> Option<[f32; 2]> {
        let el = self.stage.get_untracked()?;
        let rect = el.get_bounding_client_rect();
        let c = self.camera.get_untracked();
        let crop = untrack(|| self.display_crop());
        let (w, h) = crop.output_size();
        Some(crop.to_document(
            ((f64::from(x) - rect.left() - f64::from(c.width) * 0.5 - c.pan_x) / c.zoom) as f32
                + w as f32 / 2.,
            ((f64::from(y) - rect.top() - f64::from(c.height) * 0.5 - c.pan_y) / c.zoom) as f32
                + h as f32 / 2.,
        ))
    }
    pub(super) fn screen(self, p: [f32; 2]) -> [f32; 2] {
        let c = self.camera.get();
        let crop = self.display_crop();
        let (w, h) = crop.output_size();
        let [x, y] = crop.from_document(p[0], p[1]);
        [
            (x - w as f32 * 0.5) * c.zoom as f32 + c.width as f32 * 0.5 + c.pan_x as f32,
            (y - h as f32 * 0.5) * c.zoom as f32 + c.height as f32 * 0.5 + c.pan_y as f32,
        ]
    }
    pub fn start(self, e: &PointerEvent) -> bool {
        let Some(tool) = self.active.get_untracked() else {
            return false;
        };
        if self.busy.get_untracked() {
            return true;
        }
        let Some(p) = self.point(e.client_x(), e.client_y()) else {
            return false;
        };
        let pointer = e.pointer_id();
        let handle = e
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|el| el.get_attribute("data-handle"));
        let handle = match handle.as_deref() {
            Some("nw") => Handle::Corner(-1, -1),
            Some("ne") => Handle::Corner(1, -1),
            Some("sw") => Handle::Corner(-1, 1),
            Some("se") => Handle::Corner(1, 1),
            Some("rotate") => Handle::Rotate,
            Some("move") => Handle::Move,
            _ => Handle::Body,
        };
        let gesture = match tool {
            Tool::Cutout | Tool::Liquify | Tool::Retouch => {
                let Some((id, action)) = self.advanced_start(tool, p, e.alt_key()) else {
                    return true;
                };
                self.advanced_trace(id, &action, &[p]);
                Gesture::Advanced {
                    pointer,
                    id,
                    action,
                    points: vec![p],
                }
            }
            Tool::Arrange if handle == Handle::Body => {
                self.edit.run(LayerEdit::Pick { x: p[0], y: p[1] });
                Gesture::Pick {
                    pointer,
                    start: p,
                    last: p,
                    released: false,
                }
            }
            Tool::Arrange => {
                let Some(base) = self.transform.get_untracked() else {
                    return true;
                };
                Gesture::Arrange {
                    pointer,
                    start: p,
                    base,
                    handle,
                    changed: false,
                }
            }
            Tool::Crop => Gesture::Crop {
                pointer,
                start: p,
                base: self.crop.get_untracked(),
                handle,
            },
            Tool::Draw => {
                let Some(layer) = untrack(|| self.selected()) else {
                    return true;
                };
                if layer.locked || !layer.visible || layer.text.is_some() || layer.element.is_some()
                {
                    self.error.set(Some(
                        "Choose a visible, unlocked raster layer or add a paint layer.".into(),
                    ));
                    return true;
                }
                let brush = self.brush.get_untracked();
                self.set_trace(&[p]);
                Gesture::Stroke {
                    pointer,
                    id: layer.id,
                    brush,
                    points: vec![p],
                }
            }
            _ => return false,
        };
        if let Some(el) = self.stage.get_untracked() {
            let _ = el.set_pointer_capture(pointer);
        }
        self.gesture.set_value(Some(gesture));
        true
    }
    pub(super) fn set_trace(self, points: &[[f32; 2]]) {
        use std::fmt::Write;
        let mut path = String::with_capacity(points.len() * 18);
        for (i, &point) in points.iter().enumerate() {
            let [x, y] = untrack(|| self.screen(point));
            let _ = write!(path, "{}{x:.1},{y:.1}", if i == 0 { 'M' } else { 'L' });
        }
        if points.len() == 1 {
            path.push_str("l0.01,0")
        }
        self.trace.set(path);
    }
    pub fn motion(self, e: &PointerEvent) -> bool {
        let Some(p) = self.point(e.client_x(), e.client_y()) else {
            return false;
        };
        if matches!(
            self.active.get_untracked(),
            Some(Tool::Cutout | Tool::Retouch | Tool::Liquify)
        ) {
            self.hover.set(Some(p));
        }
        let mut used = false;
        self.gesture.update_value(|g| {
            let Some(g) = g.as_mut().filter(|g| g.pointer() == e.pointer_id()) else {
                return;
            };
            used = true;
            match g {
                Gesture::Advanced {
                    id, action, points, ..
                } => {
                    if points.last() != Some(&p) && points.len() < 32768 {
                        if points.len() == 2
                            && matches!(action, advanced::AdvancedStroke::Selection { .. })
                        {
                            points.pop();
                        }
                        points.push(p);
                        self.advanced_trace(*id, action, points);
                    }
                }
                Gesture::Pick { last, .. } => *last = p,
                Gesture::Arrange {
                    start,
                    base,
                    handle,
                    changed,
                    ..
                } => {
                    let dx = p[0] - start[0];
                    let dy = p[1] - start[1];
                    if !*changed && dx.hypot(dy) * (self.camera.get_untracked().zoom as f32) < 2. {
                        return;
                    }
                    if untrack(|| self.selected()).is_none_or(|l| l.locked) {
                        return;
                    }
                    let mut t = *base;
                    let [cx, cy] = midpoint(t);
                    match *handle {
                        Handle::Rotate => {
                            t.rotation += ((p[1] - cy).atan2(p[0] - cx)
                                - (start[1] - cy).atan2(start[0] - cx))
                            .to_degrees();
                            if e.shift_key() {
                                t.rotation = (t.rotation / 15.).round() * 15.;
                            }
                        }
                        Handle::Corner(sx, sy) => {
                            let [ax, ay] = corner(t, -sx, -sy);
                            let [lx, ly] = rotate([p[0] - ax, p[1] - ay], -t.rotation);
                            t.width = (lx * f32::from(sx)).clamp(1., 32768.);
                            t.height = (ly * f32::from(sy)).clamp(1., 32768.);
                            if e.shift_key() {
                                t.height = (t.width * base.height / base.width).clamp(1., 32768.)
                            }
                            let [mx, my] = rotate(
                                [
                                    t.width * f32::from(sx) * 0.5,
                                    t.height * f32::from(sy) * 0.5,
                                ],
                                t.rotation,
                            );
                            t.x = ax + mx - t.width / 2.;
                            t.y = ay + my - t.height / 2.;
                        }
                        _ => {
                            let [lx, ly] = rotate([start[0] - cx, start[1] - cy], -base.rotation);
                            if *handle == Handle::Body
                                && (lx.abs() > base.width / 2. || ly.abs() > base.height / 2.)
                            {
                                return;
                            }
                            t.x += dx;
                            t.y += dy;
                        }
                    }
                    *changed = true;
                    self.transform_preview(t);
                }
                Gesture::Crop {
                    start,
                    base,
                    handle,
                    ..
                } => {
                    if p == *start {
                        return;
                    }
                    let mut c = *base;
                    let (ow, oh) = self.original;
                    if *handle == Handle::Move {
                        c.x = (c.x as f32 + p[0] - start[0])
                            .round()
                            .clamp(0., (ow - c.width) as f32) as u32;
                        c.y = (c.y as f32 + p[1] - start[1])
                            .round()
                            .clamp(0., (oh - c.height) as f32) as u32;
                    } else {
                        let origin = if let Handle::Corner(sx, sy) = *handle {
                            [
                                (if sx < 0 { c.x + c.width } else { c.x }) as f32,
                                (if sy < 0 { c.y + c.height } else { c.y }) as f32,
                            ]
                        } else {
                            *start
                        };
                        let ax = origin[0].round().clamp(0., ow as f32);
                        let ay = origin[1].round().clamp(0., oh as f32);
                        let dx = p[0].round().clamp(0., ow as f32) - ax;
                        let dy = p[1].round().clamp(0., oh as f32) - ay;
                        let mut w = dx.abs().max(1.);
                        let mut h = dy.abs().max(1.);
                        let ratio = self.aspect.get_untracked();
                        if ratio > 0. {
                            let max_x = if dx < 0. { ax } else { ow as f32 - ax };
                            let max_y = if dy < 0. { ay } else { oh as f32 - ay };
                            w = w.min(max_x).min(max_y * ratio).max(1.);
                            h = (w / ratio).max(1.);
                        }
                        c.width = (w.round() as u32).clamp(1, ow);
                        c.height = (h.round() as u32).clamp(1, oh);
                        c.x =
                            ((if dx < 0. { ax - w } else { ax }).round() as u32).min(ow - c.width);
                        c.y =
                            ((if dy < 0. { ay - h } else { ay }).round() as u32).min(oh - c.height);
                    }
                    self.crop.set(c);
                }
                Gesture::Stroke { points, .. } => {
                    if points.last() != Some(&p) && points.len() < 32768 {
                        let [x, y] = untrack(|| self.screen(p));
                        self.trace.update(|path| {
                            use std::fmt::Write;
                            let _ = write!(path, "L{x:.1},{y:.1}");
                        });
                        points.push(p);
                    }
                }
            }
        });
        used
    }
    pub fn finish(self, e: &PointerEvent, cancel: bool) -> bool {
        // Releasing pointer capture also fires lostpointercapture. A pick can
        // still be crossing the worker boundary after a quick click or drag.
        if cancel
            && self
                .gesture
                .with_value(|g| matches!(g, Some(Gesture::Pick { released: true, .. })))
        {
            return true;
        }
        if !self
            .gesture
            .with_value(|g| g.as_ref().is_some_and(|g| g.pointer() == e.pointer_id()))
        {
            return false;
        }
        if !cancel {
            self.motion(e);
        }
        let gesture = self.gesture.try_update_value(Option::take).flatten();
        self.trace.set(String::new());
        if let Some(el) = self.stage.get_untracked() {
            let _ = el.release_pointer_capture(e.pointer_id());
        }
        match gesture {
            Some(Gesture::Advanced {
                id, action, points, ..
            }) => {
                if !cancel {
                    self.commit_advanced(id, action, points)
                } else if matches!(action, advanced::AdvancedStroke::Liquify { .. }) {
                    self.render(|r| r.preview_liquify(id, None))
                }
            }
            Some(Gesture::Pick {
                pointer,
                start,
                last,
                ..
            }) if !cancel => {
                self.gesture.set_value(Some(Gesture::Pick {
                    pointer,
                    start,
                    last,
                    released: true,
                }));
            }
            Some(Gesture::Arrange { changed, .. }) => {
                if let Some(id) = self.selected_id() {
                    if cancel {
                        self.render(|r| r.preview_transform(id, None));
                        self.transform
                            .set(untrack(|| self.selected()).map(|l| l.transform));
                    } else if changed {
                        if let Some(transform) = self.transform.get_untracked() {
                            self.edit.run(LayerEdit::SetTransform { id, transform })
                        }
                    }
                }
            }
            Some(Gesture::Crop { base, .. }) if cancel => self.crop.set(base),
            Some(Gesture::Stroke {
                id, brush, points, ..
            }) if !cancel => self.edit.run(LayerEdit::Stroke { id, brush, points }),
            _ => (),
        }
        true
    }
    fn bounds(self) -> Option<Transform> {
        match self.active.get() {
            Some(Tool::Arrange) => self.transform.get(),
            Some(Tool::Crop) => {
                let c = self.crop.get();
                Some(Transform {
                    x: c.x as f32,
                    y: c.y as f32,
                    width: c.width as f32,
                    height: c.height as f32,
                    rotation: 0.,
                })
            }
            _ => None,
        }
    }
    fn anchor(self, sx: i8, sy: i8, offset: f32) -> [f32; 2] {
        let Some(t) = self.bounds() else {
            return [0.; 2];
        };
        let mut pt = corner(t, sx, sy);
        if offset != 0. {
            let [x, y] = rotate([0., offset / self.camera.get().zoom as f32], t.rotation);
            pt[0] += x;
            pt[1] += y;
        }
        self.screen(pt)
    }
}
#[component]
pub(in crate::editor) fn ToolOverlay(ui: Tools) -> impl IntoView {
    let css = move |sx, sy, offset| {
        let [x, y] = ui.anchor(sx, sy, offset);
        format!("left:{x}px;top:{y}px")
    };
    view! {<div class="tool-overlay" aria-hidden="true"><svg width="100%" height="100%">
    <Show when=move||ui.active.get()==Some(Tool::Crop)>
        <path fill="#000" fill-opacity=".55" fill-rule="evenodd" d=move||{
            let c=ui.camera.get();
            let mut outline=format!("M0 0H{}V{}H0Z",c.width,c.height);
            for (i,(a,b)) in [(-1,-1),(1,-1),(1,1),(-1,1)].into_iter().enumerate(){
                use std::fmt::Write;
                let [x,y]=ui.anchor(a,b,0.);
                let _=write!(outline,"{}{x} {y}", if i==0{'M'}else{'L'});
            }
            outline.push('Z');outline
        }/>
    </Show>
    <Show when=move||ui.bounds().is_some()>
    <polygon class="tool-frame" class:crop-frame=move||ui.active.get()==Some(Tool::Crop)
        points=move||{[(-1,-1),(1,-1),(1,1),(-1,1)].into_iter().map(|(sx,sy)|{let [x,y]=ui.anchor(sx,sy,0.);format!("{x},{y}")}).collect::<Vec<_>>().join(" ")}/>
    </Show>
    <Show when=move||matches!(ui.active.get(),Some(Tool::Liquify|Tool::Cutout|Tool::Retouch)) && !ui.selection_trace()>
    {move||ui.hover.get().map(|p|{let [x,y]=ui.screen(p);let radius=ui.trace_width()/2.;
        view!{<g fill="none"><circle cx=x cy=y r=radius stroke="#141414" stroke-width="2.5"/><circle cx=x cy=y r=radius stroke="#f0f0f0" stroke-width="1"/></g>}
    })}
    </Show>
    <Show when=move||ui.active.get()==Some(Tool::Retouch)>
    {move||ui.source_marker().map(|[x,y]|view!{<g transform=format!("translate({x} {y})") fill="none" stroke="#65d1ff" stroke-width="1.5"><circle r="7"/><path d="M-11 0h7 M4 0h7 M0 -11v7 M0 4v7"/></g>})}
    </Show>
    <path d=move||ui.trace.get() fill="none" stroke-linecap="round" stroke-linejoin="round"
        stroke=move|| if ui.active.get()!=Some(Tool::Draw) {"#65d1ff".into()}else if ui.brush.get().erase {"#919191".into()}else{hex(ui.brush.get().color)}
        stroke-width=move||ui.trace_width() opacity=move|| if ui.selection_trace(){1.}else if ui.active.get()!=Some(Tool::Draw){0.32}else if ui.brush.get().erase{0.5}else{f32::from(ui.brush.get().opacity)/255.} />
    </svg>
    <Show when=move||ui.bounds().is_some()>
    {[( -1,-1,"nw"),(1,-1,"ne"),(-1,1,"sw"),(1,1,"se"),(0,0,"move")].into_iter().map(move|(sx,sy,id)|view!{
        <i class="tool-handle" data-handle=id style=move||css(sx,sy,0.)></i>}).collect_view()}
    <Show when=move||ui.active.get()==Some(Tool::Arrange)><i class="tool-handle" data-handle="rotate" style=move||css(0,-1,-20.)></i></Show>
    </Show></div>}
}
