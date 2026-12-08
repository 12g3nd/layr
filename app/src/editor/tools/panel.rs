use super::super::Mark;
use super::*;

#[component]
fn NumberField(
    label: &'static str,
    value: Signal<f32>,
    min: f32,
    max: f32,
    update: Callback<f32>,
) -> impl IntoView {
    let change = move |event: web_sys::Event| {
        if let Ok(number) = event_target_value(&event).parse::<f32>() {
            if number.is_finite() {
                update.run(number.clamp(min, max));
            }
        }
    };
    let display = move || {
        let rounded = format!("{:.2}", value.get());
        rounded
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    };
    view! {
        <label class="tool-field">
            <span>{label}</span>
            <input type="number" step="any" min=min max=max aria-label=label prop:value=display on:change=change/>
        </label>
    }
}
#[component]
pub(super) fn Slider(
    label: &'static str,
    value: Signal<f32>,
    min: f32,
    max: f32,
    step: f32,
    unit: &'static str,
    update: Callback<f32>,
) -> impl IntoView {
    view! {<label class="tool-field tool-slider"><span>{label}<output>{move|| format!("{}{}",(value.get()*100.).round()/100.,unit)}</output></span>
    <input type="range" aria-label=label min=min max=max step=step prop:value=move||value.get() on:input=move|e|if let Ok(v)=event_target_value(&e).parse(){update.run(v)}/></label>}
}
#[component]
fn Commit(apply: Callback<()>, cancel: Callback<()>, blocked: Signal<bool>) -> impl IntoView {
    view! {<div class="tool-actions"><button on:click=move|_|cancel.run(())>"Cancel"</button>
    <button class="tool-primary" disabled=move||blocked.get() on:click=move|_|apply.run(())>"Apply"</button></div>}
}

#[component]
fn Arrange(ui: Tools) -> impl IntoView {
    let locked = Signal::derive(move || ui.busy.get() || ui.selected().is_none_or(|l| l.locked));
    let field = move |label,
                      read: fn(Transform) -> f32,
                      write: fn(&mut Transform, f32),
                      min,
                      max| {
        view! {<NumberField label=label value=Signal::derive(move||ui.transform.get().map_or(0.,read)) min=min max=max
        update=Callback::new(move|v|if let Some(mut t)=ui.transform.get_untracked(){write(&mut t,v);ui.transform_preview(t)})/>}
    };
    view! {<p class="tool-selected">{move||ui.selected().map(|l|l.name).unwrap_or_default()}</p>
    <fieldset disabled=move||locked.get()><legend>"Position and size"</legend><div class="tool-pair">
    {field("X",|t|t.x,|t,v|t.x=v,-32768.,32768.)}{field("Y",|t|t.y,|t,v|t.y=v,-32768.,32768.)}
    {field("Width",|t|t.width,|t,v|t.width=v,1.,32768.)}{field("Height",|t|t.height,|t,v|t.height=v,1.,32768.)}</div>
    {field("Rotation",|t|t.rotation,|t,v|t.rotation=v,-360.,360.)}</fieldset>
    <Commit blocked=locked apply=Callback::new(move|_|if let (Some(id),Some(transform))=(ui.selected_id(),ui.transform.get_untracked()){
        ui.edit.run(LayerEdit::SetTransform{id,transform});
    }) cancel=Callback::new(move|_|ui.choose(None))/>}
}
#[component]
fn CropPanel(ui: Tools) -> impl IntoView {
    let original = ui.original;
    let field = move |label, read: fn(Crop) -> u32, axis: u8, min, max| {
        view! {<NumberField label=label value=Signal::derive(move||read(ui.crop.get()) as f32) min=min max=max update=Callback::new(move|v:f32|{
            let v=v.round() as u32;
            match axis {0=>ui.crop.update(|c|{c.x=v.min(original.0-1);c.width=c.width.min(original.0-c.x)}),
              1=>ui.crop.update(|c|{c.y=v.min(original.1-1);c.height=c.height.min(original.1-c.y)}),
              2=>ui.set_crop_size(true,v),_=>ui.set_crop_size(false,v)}
        })/>}
    };
    view! {<label class="tool-field"><span>"Aspect ratio"</span><select aria-label="Aspect ratio" on:change=move|e|{
        let ratio=event_target_value(&e).parse().unwrap_or(0.);ui.aspect.set(ratio);
        if ratio>0.{ui.set_crop_size(true,ui.crop.get_untracked().width);}
    }>{[(0.,"Free"),(1.,"1 : 1"),(4./3.,"4 : 3"),(3./2.,"3 : 2"),(16./9.,"16 : 9"),(9./16.,"9 : 16")].into_iter().map(|(ratio,label):(f32,_)|view!{
        <option value=ratio selected=move||ui.aspect.get()==ratio>{label}</option>}).collect_view()}</select></label>
    <fieldset><legend>"Crop rectangle"</legend><div class="tool-pair">
        {field("Left",|c|c.x,0,0.,(original.0-1) as f32)}{field("Top",|c|c.y,1,0.,(original.1-1) as f32)}
        {field("Width",|c|c.width,2,1.,original.0 as f32)}{field("Height",|c|c.height,3,1.,original.1 as f32)}
    </div></fieldset>
    <fieldset><legend>"Orientation"</legend><div class="tool-pair">
    <button on:click=move|_|ui.crop.update(|c|c.turns=(c.turns+3)%4)>"Rotate left"</button>
    <button on:click=move|_|ui.crop.update(|c|c.turns=(c.turns+1)%4)>"Rotate right"</button>
    <button aria-pressed=move||ui.crop.get().flip_x.to_string() on:click=move|_|ui.crop.update(|c| c.flip_x = !c.flip_x)>"Flip X"</button>
    <button aria-pressed=move||ui.crop.get().flip_y.to_string() on:click=move|_|ui.crop.update(|c| c.flip_y = !c.flip_y)>"Flip Y"</button></div></fieldset>
    <p class="tool-readout">{move||{let c=ui.crop.get();let (w,h)=c.output_size();format!("{w} × {h} px · {}°",u16::from(c.turns)*90)}}</p>
    <Commit blocked=ui.busy apply=Callback::new(move|_|{let crop=ui.crop.get_untracked();ui.choose(None);ui.edit.run(LayerEdit::SetCrop{crop});}) cancel=Callback::new(move|_|ui.choose(None))/>}
}

#[component]
fn EffectsPanel(ui: Tools, filter: bool) -> impl IntoView {
    let locked = Signal::derive(move || ui.busy.get() || ui.selected().is_none_or(|l| l.locked));
    let slider = move |label,
                       read: fn(Effects) -> f32,
                       write: fn(&mut Effects, f32),
                       min,
                       max,
                       step,
                       unit| {
        view! {<Slider label=label min=min max=max step=step unit=unit value=Signal::derive(move||read(ui.effects.get()))
        update=Callback::new(move|v|{ui.effects.update(|e|write(e,v));ui.effects_preview();})/>}
    };
    view! {<p class="tool-selected">{move||ui.selected().map(|l|l.name)}</p><fieldset disabled=move||locked.get()>
    {if filter {view!{
       <label class="tool-check"><input type="checkbox" aria-label="Grayscale" prop:checked=move||ui.effects.get().grayscale
          on:change=move|e|{ui.effects.update(|v|v.grayscale=event_target_checked(&e));ui.effects_preview();}/>"Grayscale"</label>
       {slider("Blur",|e|e.blur as f32,|e,v|e.blur=v as u8,0.,16.,1.," px")}
    }.into_any()}else{view!{
        {slider("Exposure",|e|e.exposure,|e,v|e.exposure=v,-3.,3.,0.05," EV")}
        {slider("Contrast",|e|e.contrast*100.,|e,v|e.contrast=v/100.,-100.,100.,1.,"%")}
        {slider("Saturation",|e|e.saturation*100.,|e,v|e.saturation=v/100.,-100.,100.,1.,"%")}
        {slider("Temperature",|e|e.temperature*100.,|e,v|e.temperature=v/100.,-100.,100.,1.,"%")}
    }.into_any()}}
    <div class="tool-pair"><button aria-pressed=move||ui.compare.get().to_string() title="Compare with the committed layer"
        on:click=move|_|{ui.compare.update(|c| *c = !*c);ui.effects_preview();}>"Compare"</button>
    <button on:click=move|_|{ui.effects.update(|e|if filter {e.blur=0;e.grayscale=false}else{e.exposure=0.;e.contrast=0.;e.saturation=0.;e.temperature=0.});
        ui.compare.set(false);ui.effects_preview();}>"Reset"</button></div></fieldset>
    <Commit blocked=locked apply=Callback::new(move|_|if let Some(id)=ui.selected_id(){let effects=ui.effects.get_untracked();ui.choose(None);ui.edit.run(LayerEdit::SetEffects{id,effects});})
       cancel=Callback::new(move|_|ui.choose(None))/>}
}

#[component]
fn DrawPanel(ui: Tools) -> impl IntoView {
    let cannot_paint = move || {
        ui.selected()
            .is_none_or(|l| l.locked || !l.visible || l.text.is_some() || l.element.is_some())
    };
    view! {<div class="tool-segment">{[(false,"Brush"),(true,"Eraser")].into_iter().map(move|(erase,label)|view!{
        <button aria-pressed=move||(ui.brush.get().erase==erase).to_string() on:click=move|_|ui.brush.update(|b|b.erase=erase)>{label}</button>
    }).collect_view()}</div>
    <Slider label="Brush size" value=Signal::derive(move||ui.brush.get().size) min=1. max=512. step=1. unit=" px" update=Callback::new(move|v|ui.brush.update(|b|b.size=v))/>
    <label class="tool-color"><span>"Color"</span><input type="color" aria-label="Brush color" prop:value=move||hex(ui.brush.get().color)
        on:input=move|e|if let Some(c)=color(&event_target_value(&e)){ui.brush.update(|b|b.color=c)}/></label>
    <Slider label="Brush opacity" value=Signal::derive(move||(ui.brush.get().opacity as f32*100./255.).round()) min=0. max=100. step=1. unit="%" update=Callback::new(move|v:f32|ui.brush.update(|b|b.opacity=(v*2.55).round() as u8))/>
    <Show when=cannot_paint><p class="tool-readout">"Choose a visible, unlocked raster layer or add a paint layer."</p></Show>
    <button disabled=move||ui.busy.get() on:click=move|_|ui.edit.run(LayerEdit::Add{name:"Paint".into(),color:[0;4]})>"Add paint layer"</button>}
}

#[component]
fn TextPanel(ui: Tools) -> impl IntoView {
    let blocked = Signal::derive(move || {
        ui.busy.get()
            || ui.text.with(|t| t.content.trim().is_empty())
            || (!ui.new_text.get() && ui.selected().is_some_and(|s| s.locked))
    });
    view! {<div class="tool-segment"><button aria-pressed=move||ui.new_text.get().to_string() on:click=move|_|{
    ui.new_text.set(true);ui.text.set(Tools::default_text());}>"New text"</button>
    <button disabled=move||ui.selected().is_none_or(|l|l.text.is_none()) aria-pressed=move||(!ui.new_text.get()).to_string()
        on:click=move|_|ui.reset_draft()>"Edit selected"</button></div>
    <label class="tool-field"><span>"Content"</span><textarea aria-label="Text content" rows="3" maxlength="8192" prop:value=move||ui.text.get().content
        on:input=move|e|ui.text.update(|t|t.content=event_target_value(&e))></textarea></label>
    <label class="tool-field"><span>"Typeface"</span><select aria-label="Typeface" prop:value=move||ui.text.get().font on:change=move|e|ui.text.update(|t|t.font=event_target_value(&e))>
        <option value="DM Sans">"DM Sans"</option><option value="Fahkwang">"Fahkwang"</option></select></label>
    <NumberField label="Font size" value=Signal::derive(move||ui.text.get().size) min=1. max=512. update=Callback::new(move|v|ui.text.update(|t|t.size=v))/>
    <fieldset><legend>"Alignment"</legend><div class="tool-segment">
    {[(TextAlign::Left,"Left"),(TextAlign::Center,"Center"),(TextAlign::Right,"Right")].into_iter().map(move|(a,label)|view!{
        <button aria-pressed=move||(ui.text.get().align==a).to_string() on:click=move|_|ui.text.update(|t|t.align=a)>{label}</button>}).collect_view()}
    </div></fieldset>
    <label class="tool-color"><span>"Fill"</span><input type="color" aria-label="Text color" prop:value=move||hex(ui.text.get().color)
        on:input=move|e|if let Some(c)=color(&event_target_value(&e)){ui.text.update(|t|t.color=c)}/></label>
    <button class="tool-primary" disabled=move||blocked.get() on:click=move|_|ui.apply_text()>{move||if ui.new_text.get(){"Add text"}else{"Apply text"}}</button>}
}

#[component]
pub(in crate::editor) fn SettingsPanel(ui: Tools) -> impl IntoView {
    let place = Callback::new(move |asset| ui.place(asset));
    let credits = Signal::derive(move || {
        ui.stack.with(|s| {
            s.as_ref()
                .map(|v| v.layers.iter().filter_map(|l| l.element.clone()).collect())
                .unwrap_or_default()
        })
    });
    view! {<aside class="ed-settings" aria-label="Tool settings" hidden=move||ui.active.get().is_none()
        on:keydown=move|e|if e.key()=="Escape" && !e.default_prevented(){e.prevent_default();ui.choose(None);}>
    {move||ui.active.get().map(|tool|view!{
        <header><h2>{tool.name()}</h2><button title="Close settings" aria-label="Close tool settings" on:click=move|_|ui.choose(None)><Mark what="close"/></button></header>
        <div class="ed-settings-body">{match tool{
            Tool::Arrange=>view!{<Arrange ui=ui/>}.into_any(),
            Tool::Crop=>view!{<CropPanel ui=ui/>}.into_any(),
            Tool::Adjust|Tool::Filter=>{let filter=tool==Tool::Filter;view!{<EffectsPanel ui=ui filter=filter/>}.into_any()},
            Tool::Draw=>view!{<DrawPanel ui=ui/>}.into_any(),
            Tool::Cutout|Tool::Retouch|Tool::Liquify=>view!{<advanced::AdvancedPanel ui=ui tool=tool/>}.into_any(),
            Tool::Text=>view!{<TextPanel ui=ui/>}.into_any(),
            Tool::Elements=>view!{<elements::ElementsPanel place=place credits=credits/>}.into_any()
        }}</div>
    })}</aside>}
}
