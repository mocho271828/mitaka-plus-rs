use super::{
    grid::{self, System},
    LayerOptions,
};
use crate::{catalog::SkyData, chart::Chart, projection::View};
use eframe::egui::{self, Color32, Pos2, Stroke};

impl Chart<'_> {
    fn project_eq(&self, [ra, dec]: [f64; 2]) -> Option<Pos2> {
        let angles = if self.view == View::Sky {
            [ra, dec]
        } else {
            self.frame.to_horizontal(ra, dec).ok()?
        };
        Some(self.point(angles))
    }
    pub(crate) fn stroke_segment(&self, painter: &egui::Painter, a: Pos2, b: Pos2, stroke: Stroke) {
        let emit = |a, b| {
            if self.rect.intersects(egui::Rect::from_two_pos(a, b)) {
                painter.line_segment([a, b], stroke);
            }
        };
        let period = self.rect.width() * self.camera.zoom as f32;
        if (a.x - b.x).abs() > period / 2. {
            let shift = egui::vec2(if a.x < b.x { -period } else { period }, 0.);
            emit(a, b + shift);
            emit(a - shift, b);
        } else {
            emit(a, b);
        }
    }
    pub(crate) fn paint_grids(&self, painter: &egui::Painter, opts: &LayerOptions) {
        let grids = [
            (System::Equatorial, opts.equatorial, [70, 91, 127], "赤道"),
            (System::Ecliptic, opts.ecliptic, [150, 116, 61], "黄道"),
            (System::Galactic, opts.galactic, [102, 83, 123], "銀河"),
            (
                System::Horizontal,
                opts.horizontal,
                [69, 115, 99],
                "地平（観測地点・地球）",
            ),
        ]
        .into_iter()
        .filter(|(_, on, _, _)| *on)
        .map(|(system, _, [r, g, b], name)| (system, Color32::from_rgb(r, g, b), name));
        for (sys, color, _) in grids.clone() {
            let stroke = Stroke::new(0.75_f32, color);
            for line in grid::lines(sys) {
                let mut prev = None;
                for &point in line {
                    let next = if sys == System::Horizontal {
                        if self.view == View::Sky {
                            self.frame
                                .to_equatorial(point[0], point[1])
                                .ok()
                                .map(|p| self.point(p))
                        } else {
                            Some(self.point(point))
                        }
                    } else {
                        self.project_eq(point)
                    };
                    if let (Some(a), Some(b)) = (prev, next) {
                        self.stroke_segment(painter, a, b, stroke);
                    }
                    prev = next;
                }
            }
        }
        let horizontal = self.view == View::Horizon;
        if (horizontal && opts.horizontal) || (!horizontal && opts.equatorial) {
            self.paint_axis_readouts(painter, horizontal);
        }
        for (i, (_, color, name)) in grids.enumerate() {
            let pos = self.rect.left_top() + egui::vec2(5. + 36. * i as f32, 4.);
            painter.text(
                pos,
                egui::Align2::LEFT_TOP,
                name,
                egui::FontId::proportional(10.),
                color,
            );
        }
    }

    // f9fe624 GridRenderer.mm の投影軸の目盛位置。
    fn paint_axis_readouts(&self, painter: &egui::Painter, horizontal: bool) {
        let label = |pos, text: String| {
            painter.text(
                pos,
                egui::Align2::LEFT_TOP,
                text,
                egui::FontId::monospace(10.),
                Color32::GRAY,
            );
        };
        for lat in (-75..=75).step_by(15) {
            let p = self.point([self.camera.longitude, f64::from(lat)]);
            if self.rect.contains(p) {
                let x = if horizontal { p.x } else { self.rect.left() };
                label(Pos2::new(x + 3., p.y + 1.), format!("{lat:+}°"));
            }
        }
        let step = if horizontal { 45 } else { 30 };
        for lon in (0..360).step_by(step) {
            let lat = if horizontal { 0. } else { self.camera.latitude };
            let p = self.point([f64::from(lon), lat]);
            if self.rect.contains(p) {
                if horizontal {
                    let name =
                        ["北", "北東", "東", "南東", "南", "南西", "西", "北西"][lon as usize / 45];
                    label(p + egui::vec2(2., 2.), format!("{name} {lon}°"));
                } else {
                    label(
                        Pos2::new(p.x + 2., self.rect.bottom() - 15.),
                        format!("{}h", lon / 15),
                    );
                }
            }
        }
    }
    pub(crate) fn paint_constellation_layers(
        &self,
        painter: &egui::Painter,
        data: &SkyData,
        opts: &LayerOptions,
    ) {
        if opts.boundaries {
            for r in &data.constellations {
                if !opts.shows(&r.abbreviation) || r.boundary.len() < 2 {
                    continue;
                }
                for i in 0..r.boundary.len() {
                    let a = r.boundary[i];
                    let b = r.boundary[(i + 1) % r.boundary.len()];
                    let delta = (f64::from(b[0] - a[0]) * 15. + 180.).rem_euclid(360.) - 180.;
                    let steps = (delta.abs().max(f64::from((b[1] - a[1]).abs())) / 2.)
                        .ceil()
                        .clamp(1., 180.) as usize;
                    let mut prev = None;
                    for j in 0..=steps {
                        let k = j as f64 / steps as f64;
                        let next = self.project_eq([
                            f64::from(a[0]) * 15. + delta * k,
                            f64::from(a[1]) + f64::from(b[1] - a[1]) * k,
                        ]);
                        if let (Some(a), Some(b)) = (prev, next) {
                            self.stroke_segment(
                                painter,
                                a,
                                b,
                                Stroke::new(0.7_f32, Color32::from_rgb(100, 85, 54)),
                            );
                        }
                        prev = next;
                    }
                }
            }
        }
        if opts.illustrations {
            let stroke = Stroke::new(0.8_f32, Color32::from_rgb(101, 92, 115));
            for r in &data.layers.art {
                if !opts.shows(&r.abbreviation) {
                    continue;
                }
                let mut prev = None;
                for &idx in &r.art.indices {
                    let next = usize::try_from(idx)
                        .ok()
                        .and_then(|idx| self.project_eq(r.art.coordinates[idx]));
                    if let (Some(a), Some(b)) = (prev, next) {
                        self.stroke_segment(painter, a, b, stroke);
                    }
                    prev = next;
                }
            }
        }
    }
}
