//! Shared presentation and interaction policies for the desktop controls.
use super::*;
use gpui_kit::base::{Button, Switch};
use gpui_kit::component::spinner::Spinner;

pub(super) fn shadow(y: f32, blur: f32, color: Rgba) -> BoxShadow {
    BoxShadow { inset: false, offset: point(px(0.), px(y)), blur_radius: px(blur), spread_radius: px(0.), color: color.into() }
}

pub(super) fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let lerp = |x: f32, y: f32| x + (y - x) * t;
    Rgba { r: lerp(a.r,b.r), g: lerp(a.g,b.g), b: lerp(a.b,b.b), a: lerp(a.a,b.a) }
}

fn circle_point(center: Point<Pixels>, radius: f32, step: usize, steps: usize) -> Point<Pixels> {
    let angle = std::f32::consts::TAU * step as f32 / steps as f32;
    point(
        center.x + px(radius * angle.cos()),
        center.y + px(radius * angle.sin()),
    )
}

/// 圆形揭示动画的圆盘（`stroke=None`）或圆环路径。
pub(super) fn circle_path(center: Point<Pixels>, radius: f32, stroke: Option<Pixels>) -> Option<gpui_kit::Path> {
    if radius <= 0.0 {
        return None;
    }
    const STEPS: usize = 96;
    let mut builder = match stroke {
        Some(width) => PathBuilder::stroke(width),
        None => PathBuilder::fill(),
    };
    for step in 0..=STEPS {
        let at = circle_point(center, radius, step, STEPS);
        if step == 0 {
            builder.move_to(at);
        } else {
            builder.line_to(at);
        }
    }
    builder.close();
    builder.build().ok()
}

pub(super) fn focus_ring(style: StyleRefinement, theme: Palette) -> StyleRefinement {
    style.shadow(vec![BoxShadow { spread_radius: px(2.), ..shadow(0.,0.,theme.accent) }])
}

pub(super) fn edge(theme: Palette) -> Div {
    div().absolute().bottom_0().left(px(1.)).right(px(1.)).h(px(1.)).bg(theme.control_edge)
}

#[derive(PartialEq, Clone, Copy)]
pub(super) enum ActionStyle { Primary, Normal, Ghost, Stop }

pub(super) fn button(theme: Palette, id: &'static str, label: &'static str, icon: Option<IconName>, kind: ActionStyle, disabled: bool) -> Button {
    use ActionStyle::*;
    let (bg, fg, border, hover, pressed) = match kind {
        Normal => (theme.control_face,theme.ink,theme.stroke,theme.control_hover,theme.press),
        Ghost => (theme.transparent,theme.ink,theme.transparent,theme.hover,theme.press),
        Primary => (theme.accent,theme.on_accent,theme.transparent,theme.accent_hover(true),theme.accent.opacity(0.9)),
        Stop => (theme.control_face,theme.danger,theme.danger.opacity(0.45),theme.danger.opacity(0.12),theme.danger.opacity(0.2)),
    };
    let pressed_fg = if matches!(kind,Normal|Ghost) { theme.muted } else { fg };
    Button::new(id).accessibility_label(label).disabled(disabled)
        .relative().flex_shrink_0().h(px(32.)).px(px(12.)).gap(px(6.)).rounded(px(4.))
        .text_size(px(13.)).whitespace_nowrap().bg(bg).border_1().border_color(border).text_color(fg)
        .opacity(if disabled {0.5} else {1.})
        .when(!disabled, |b| b.cursor_pointer().hover(move |s| s.bg(hover))
            .active(move |s| s.bg(pressed).text_color(pressed_fg))
            .focus_visible(move |s| focus_ring(s,theme)))
        .when(kind==Normal, |b| b.child(edge(theme)))
        .when_some(icon, |b, icon| if icon == IconName::LoaderCircle {
            b.child(Spinner::new().with_size(px(16.)).color(fg.into()))
        } else { b.child(Icon::new(icon).with_size(px(16.))) })
        .child(label)
}

pub(super) fn small_button(theme:Palette,id:&'static str,label:&'static str,kind:ActionStyle,disabled:bool) -> Button {
    button(theme,id,label,None,kind,disabled).h(px(24.)).px(px(8.))
}

pub(super) fn setting_row(title: &'static str, description: Option<&'static str>, control: impl IntoElement, theme: Palette) -> Div {
    h_flex().w_full().flex_shrink_0().items_center().gap(px(20.)).justify_between()
        .child(v_flex().id(title).flex_1().min_w(px(0.)).gap(px(3.))
            .child(txt(title,13.,theme.ink,FontWeight::MEDIUM))
            .when_some(description, |c, hint| c.child(txt(hint,11.,theme.faint,FontWeight::NORMAL))))
        .child(control)
}

pub(super) fn group_card(theme:Palette) -> Div {
    v_flex().flex_shrink_0().rounded(px(14.)).bg(theme.card).border_1().border_color(theme.stroke).p(px(16.)).gap(px(13.))
}

pub(super) fn switch_row(id:&'static str,label:&'static str, checked:bool,disabled:bool,theme:Palette,window:&mut Window,cx:&mut Context<AppView>,set:fn(&mut AppView,bool)) -> AnyElement {
    let x = motion_transition(("switch-x", SharedString::from(id)), if checked {20.} else {0.},
        Transition::new(Duration::from_millis(if disabled {0} else {167})).ease(cubic_bezier(0.33,0.,0.1,1.)),window,cx);
    let view = cx.weak_entity();
    let thumb = div().id("switch-thumb").size(px(12.)).rounded_full().bg(if checked {theme.on_accent} else {theme.muted})
        .when(!disabled, |d| d.group_hover(id, |s| s.size(px(14.))).group_active(id,|s| s.w(px(17.)).h(px(14.))));
    let switch = Switch::new(id).accessibility_label(label).checked(checked).disabled(disabled)
        .group(id).relative().flex_shrink_0().w(px(40.)).h(px(20.)).rounded_full().border_1()
        .bg(if checked {theme.accent} else {theme.transparent})
        .border_color(if checked {theme.accent} else {theme.muted})
        .opacity(if disabled {0.5} else {1.})
        .when(!disabled,|s| s.cursor_pointer().focus_visible(move |s| focus_ring(s,theme))
            .hover(move |s| if checked {s.bg(theme.accent_hover(false))} else {s.bg(theme.hover)}))
        .child(h_flex().relative().left(px(x)).size(px(18.)).items_center().justify_center().child(thumb))
        .on_change(move |value,_,_,cx| { let _=view.update(cx, |this,cx| {set(this,value);cx.notify();}); });
    setting_row(label,None,switch,theme).into_any_element()
}

// Sample the face and mark together. A new navigation starts at the last painted pose.
#[derive(Clone, Copy)]
pub(super) struct RailPose {
    pub y: f32,
    pub weights: [f32; 7],
}
impl RailPose {
    pub fn at(index: usize) -> Self {
        let mut weights = [0.; 7];
        weights[index] = 1.;
        Self { y: rail_indicator_top(index), weights }
    }
    pub fn toward(self,index:usize,t:f32)->Self {
        if t>=1. { return Self::at(index); }
        if t<=0. { return self; }
        let slide=cubic_bezier(0.33,0.,0.1,1.)(t);
        let fade=cubic_bezier(0.1,0.9,0.2,1.)(t);
        let mut weights=self.weights.map(|v|v*(1.-fade));
        weights[index]+=fade;
        Self { y:self.y+(rail_indicator_top(index)-self.y)*slide,weights }
    }
}

// Keep the clocks outside the element tree: selecting another row must never
// restart a hover pulse or invalidate the buttons' interaction state.
pub(super) struct RailMotion {
    pose: RailPose,
    slide: Option<(Instant, RailPose)>,
    pulses: [Option<Instant>; 7],
}

impl RailMotion {
    pub fn at(index: usize) -> Self {
        Self { pose: RailPose::at(index), slide: None, pulses: [None; 7] }
    }

    pub fn select(&mut self, index: usize, now: Instant) {
        self.slide = Some((now, self.pose));
        self.pulse(index, now);
    }

    pub fn pulse(&mut self, index: usize, now: Instant) {
        // A click often follows pointer entry while the same pulse is playing.
        self.pulses[index].get_or_insert(now);
    }

    pub fn sample(&mut self, target: usize, now: Instant) -> (RailPose, [f32; 7]) {
        if let Some((start, from)) = self.slide {
            let t = now.duration_since(start).as_secs_f32() / 0.250;
            self.pose = from.toward(target, t);
            if t >= 1. { self.slide = None; }
        }
        let pulses = std::array::from_fn(|i| {
            let Some(start) = self.pulses[i] else { return 0. };
            let duration = if i == RAIL_QUEUE_ITEMS + SettingsPage::Appearance.index() { 0.460 } else { 0.320 };
            let t = now.duration_since(start).as_secs_f32() / duration;
            if t >= 1. {
                self.pulses[i] = None;
                return 0.;
            }
            let eased = cubic_bezier(0.33, 1., 0.68, 1.)(t);
            (std::f32::consts::PI * eased).sin().max(0.)
        });
        (self.pose, pulses)
    }

    pub fn running(&self) -> bool {
        self.slide.is_some() || self.pulses.iter().any(Option::is_some)
    }
}

pub(super) fn nav_icon(icon: IconName, pulse: f32, color: Rgba) -> AnyElement {
    let scale = 1. + 0.14 * pulse;
    let glyph = match icon {
        IconName::LayoutGrid => grid_icon(color, 16. * scale),
        IconName::SlidersHorizontal => sliders_icon(color, 16. * scale),
        IconName::Palette => Icon::new(icon).with_size(px(16.)).text_color(color)
            .rotate(radians((-10. * pulse).to_radians())).into_any_element(),
        _ => Icon::new(icon).with_size(px(16.)).text_color(color)
            .transform(Transformation::scale(size(scale, scale))).into_any_element(),
    };
    h_flex().flex_shrink_0().size(px(16.)).items_center().justify_center()
        .child(div().flex_shrink_0().child(glyph)).into_any_element()
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Entrance { Rest, Pending, Waiting, Playing }
impl Entrance {
    pub fn decorate(self,view:Div,epoch:usize)->AnyElement {
        let position=|el:Div,t:f32|el.relative().opacity(0.35+0.65*t).top(px(8.*(1.-t)));
        match self {
            Self::Rest=>view.into_any_element(),
            Self::Pending|Self::Waiting=>position(view,0.).into_any_element(),
            Self::Playing=>view.with_animation(("view-enter",epoch),Animation::new(Duration::from_millis(220))
                .with_easing(cubic_bezier(0.33,1.,0.68,1.)).with_max_fps(TARGET_FPS as f32),position).into_any_element()
        }
    }
}
