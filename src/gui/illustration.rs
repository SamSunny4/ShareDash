use super::theme;
use gpui::*;
use std::sync::OnceLock;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Illustration {
    Send,
    Receive,
}

type XY = (f32, f32);
struct Drawing<'a> {
    window: &'a mut Window,
    center: Point<Pixels>,
    scale: f32,
}
impl Drawing<'_> {
    fn point(&self, (x, y): XY) -> Point<Pixels> {
        point(
            self.center.x + px(x * self.scale),
            self.center.y + px(y * self.scale),
        )
    }
    fn shape(
        &mut self,
        vertices: &[XY],
        fill_color: Option<Hsla>,
        edge: Hsla,
        width: f32,
        closed: bool,
    ) {
        for (mut path, color) in fill_color
            .into_iter()
            .map(|c| (PathBuilder::fill(), c))
            .chain(std::iter::once((
                PathBuilder::stroke(px(width * self.scale)),
                edge,
            )))
        {
            path.move_to(self.point(vertices[0]));
            for &p in &vertices[1..] {
                path.line_to(self.point(p));
            }
            if closed {
                path.close();
            }
            if let Ok(path) = path.build() {
                self.window.paint_path(path, color);
            }
        }
    }
    fn rect(&mut self, origin: XY, w: f32, h: f32, r: f32, color: Hsla, edge: Option<Hsla>) {
        let bounds = Bounds::new(
            self.point(origin),
            size(px(w * self.scale), px(h * self.scale)),
        );
        self.window
            .paint_quad(fill(bounds, color).corner_radii(px(r * self.scale)));
        if let Some(edge) = edge {
            self.window.paint_quad(
                outline(bounds, edge, BorderStyle::Solid).corner_radii(px(r * self.scale)),
            );
        }
    }
    fn circle(&mut self, x: f32, y: f32, r: f32, fill: Hsla) {
        self.rect((x - r, y - r), r * 2., r * 2., r, fill, None);
    }
    fn ring(&mut self, r: f32, color: Hsla) {
        let d = px(2. * r * self.scale);
        self.window.paint_quad(
            outline(
                Bounds::new(self.point((-r, -r)), size(d, d)),
                color,
                BorderStyle::Solid,
            )
            .corner_radii(d / 2.),
        );
    }
    fn arrow(&mut self, (x, y): XY, send: bool, ink: Hsla) {
        let sign = if send { -1. } else { 1. };
        self.shape(
            &[(x, y - 5. * sign), (x, y + 5. * sign)],
            None,
            ink,
            1.8,
            false,
        );
        self.shape(
            &[(x - 4., y + sign), (x, y + 5. * sign), (x + 4., y + sign)],
            None,
            ink,
            1.8,
            false,
        );
        self.shape(
            &[
                (x - 6., y + 6.),
                (x - 6., y + 9.),
                (x + 6., y + 9.),
                (x + 6., y + 6.),
            ],
            None,
            ink,
            1.5,
            false,
        );
    }
    fn send(&mut self, wave: f32) {
        let bg = theme::illustration();
        let accent = theme::accent_blue();
        for (front, x, y, degrees) in [(false, -13., -2., -13.), (true, 6., 2., 6.)] {
            let a = (degrees + wave * if front { 1.4 } else { -1.0 }).to_radians();
            let (sin, cos) = a.sin_cos();
            let pos = |(u, v): XY| (x + u * cos - v * sin, y + v * cos + u * sin + wave * 2.);
            let shell = [
                (-34., -48.),
                (10., -48.),
                (39., -20.),
                (39., 44.),
                (36., 48.),
                (-35., 48.),
                (-39., 44.),
                (-39., -43.),
            ]
            .map(pos);
            let edge = bg.blend(accent.opacity(if front { 0.78 } else { 0.48 }));
            self.shape(
                &shell,
                Some(bg.blend(accent.opacity(if front { 0.22 } else { 0.10 }))),
                edge,
                1.5,
                true,
            );
            if front {
                self.shape(
                    &[(10., -47.), (10., -24.), (14., -20.), (38., -20.)].map(pos),
                    None,
                    edge,
                    1.4,
                    false,
                );
                for (y, end) in [(26., 17.), (34., 6.)] {
                    self.shape(&[(-24., y), (end, y)].map(pos), None, edge, 1.3, false);
                }
                let (ix, iy) = pos((-4., -3.));
                self.shape(
                    &[
                        (ix - 7., iy - 10.),
                        (ix + 1., iy - 10.),
                        (ix + 7., iy - 4.),
                        (ix + 7., iy + 10.),
                        (ix - 7., iy + 10.),
                    ],
                    None,
                    accent,
                    1.9,
                    true,
                );
                self.shape(
                    &[(ix + 1., iy - 10.), (ix + 1., iy - 4.), (ix + 7., iy - 4.)],
                    None,
                    accent,
                    1.4,
                    false,
                );
                self.shape(
                    &[(ix - 4., iy + 3.), (ix + 3., iy + 3.)],
                    None,
                    accent,
                    1.4,
                    false,
                );
            }
        }
        self.circle(46., 43., 20., bg);
        self.circle(46., 43., 16., theme::button_primary());
        self.arrow((46., 42. - wave * 1.7), true, theme::button_text());
    }
    fn receive(&mut self, wave: f32) {
        let bg = theme::illustration();
        let accent = theme::accent_blue();
        let edge = bg.blend(accent.opacity(0.63));
        let screen = bg.blend(accent.opacity(0.12));
        self.rect((-64., -37.), 103., 69., 6., theme::bg_inset(), Some(edge));
        self.rect((-56., -29.), 87., 52., 3., screen, None);
        self.shape(
            &[(-71., 36.), (46., 36.), (34., 42.), (-58., 42.)],
            Some(bg.blend(accent.opacity(0.23))),
            edge,
            1.3,
            true,
        );
        self.circle(
            -13.,
            -3.,
            14. + wave * 1.1,
            screen.blend(accent.opacity(0.17)),
        );
        self.arrow((-13., -5. + wave * 2.2), false, accent);
        self.rect((18., -7.), 38., 70., 6., theme::bg_inset(), Some(edge));
        self.rect((22., -2.), 30., 58., 3., screen, None);
        self.rect((26., 16.), 22., 22., 5., rgb(0x161a22).into(), None);
        self.shape(
            &[(32., 27.), (42., 22.)],
            None,
            rgb(0x06b6d4).into(),
            1.5,
            false,
        );
        self.shape(
            &[(32., 27.), (42., 32.)],
            None,
            rgb(0x3b82f6).into(),
            1.5,
            false,
        );
        for (x, y, c) in [
            (32., 27., 0x3b82f6),
            (42., 22., 0x06b6d4),
            (42., 32., 0x10b981),
        ] {
            self.circle(x, y, 2.7, rgb(c).into());
        }
        self.shape(&[(32., 58.), (41., 58.)], None, edge, 1.5, false);
    }
}
pub(super) fn illustration(mode: Illustration, animate: bool) -> Div {
    let art = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            static EPOCH: OnceLock<Instant> = OnceLock::new();
            let seconds = if animate {
                EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64()
            } else {
                0.
            };
            let turn = ((seconds / 36.).fract() * std::f64::consts::TAU) as f32;
            let wave = ((seconds / 3.2).fract() * std::f64::consts::TAU).sin() as f32;
            let mut d = Drawing {
                window,
                center: bounds.center(),
                scale: (f32::from(bounds.size.width.min(bounds.size.height)) / 278.).min(1.22),
            };
            let accent = theme::accent_blue();
            let bg = theme::illustration();
            d.ring(114., bg.blend(accent.opacity(0.12)));
            d.ring(88., bg.blend(accent.opacity(0.19)));
            for i in 0..4 {
                let a = turn + i as f32 * std::f32::consts::FRAC_PI_2;
                d.circle(
                    114. * a.cos(),
                    114. * a.sin(),
                    2.,
                    bg.blend(accent.opacity(0.48)),
                );
            }
            match mode {
                Illustration::Send => d.send(wave),
                Illustration::Receive => d.receive(wave),
            }
            if animate {
                d.window.request_animation_frame();
            }
        },
    )
    .w_full()
    .h(px(294.));
    div()
        .w(relative(0.39))
        .flex_shrink_0()
        .bg(theme::illustration())
        .flex()
        .items_center()
        .justify_center()
        .child(art)
}
