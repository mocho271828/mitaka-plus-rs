use super::{Action, Kind, Position};
use crate::{chart::Chart, projection::View, App};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Stroke};
use mitaka_core::astronomy::ObservationFrame;

fn marker(painter: &egui::Painter, p: Pos2, name: &str) {
    if painter.clip_rect().contains(p) {
        let c = Color32::LIGHT_GREEN;
        painter.circle_stroke(p, 7., Stroke::new(1.5_f32, c));
        painter.text(
            p + egui::vec2(10., 8.),
            Align2::LEFT_TOP,
            name,
            FontId::proportional(12.),
            c,
        );
    }
}
impl App {
    pub(crate) fn check_planet_browser_tracking(
        &mut self,
        ctx: &egui::Context,
    ) -> std::io::Result<()> {
        let sky = self
            .data
            .as_ref()
            .ok_or_else(|| std::io::Error::other("天体データが必要です"))?;
        let initial = self.jd;
        let next = if initial < sky.date_range[1] {
            (initial + 1.).min(sky.date_range[1])
        } else {
            (initial - 1.).max(sky.date_range[0])
        };
        self.objects.inspect(sky, super::Kind::Planets, "Mars")?;
        self.objects.open = false;
        self.view = View::Solar;
        self.object_panels(ctx);
        let approach = crate::solar::Solar::body_distance(4);
        if self.solar.selected != 4 || self.solar.camera.distance != approach {
            return Err(std::io::Error::other("火星の初回選択時に接近できません"));
        }
        // ホイール操作は太陽系ビュー側の追従を止める。ブラウザの日時追従は引き続き有効。
        self.solar.stop();
        let user_distance = 2. * approach;
        self.solar.camera.distance = user_distance;
        self.apply_date(next).map_err(std::io::Error::other)?;
        self.object_panels(ctx);
        if self.solar.camera.distance != user_distance
            || Some(self.solar.camera.target) != self.solar.body_point(4)
        {
            return Err(std::io::Error::other(format!(
                "日時追従後の火星の距離 {} AU (期待値 {user_distance} AU)",
                self.solar.camera.distance
            )));
        }
        self.apply_date(initial).map_err(std::io::Error::other)
    }
    pub(crate) fn object_panels(&mut self, ctx: &egui::Context) {
        let Some(data) = self.data.as_ref() else {
            return;
        };
        let Some((target, action)) =
            self.objects
                .panel(ctx, data, [self.jd, self.latitude, self.longitude])
        else {
            return;
        };
        match target {
            Position::Planet(id) => {
                self.selected = None;
                if matches!(self.view, View::Solar | View::Surface) || id == 3 {
                    self.solar.sky_selection = None;
                    if action == Action::Select {
                        self.solar.selected = id;
                        if self.view != View::Surface {
                            self.view = View::Solar;
                        }
                        return;
                    }
                    let approach = action == Action::Center || self.view != View::Solar;
                    let result = self
                        .solar
                        .prepare(&data.ephemeris, self.jd)
                        .and_then(|_| self.solar.focus_body(id, approach));
                    match result {
                        Ok(()) if approach => {
                            self.motion = Default::default();
                            self.view = View::Solar;
                        }
                        Ok(()) => {}
                        Err(e) => self.error = Some(e.to_string()),
                    }
                } else {
                    match crate::planet_layers::positions(&data.ephemeris, self.jd) {
                        Ok(bodies) => {
                            if let Some(body) = bodies.iter().find(|b| b.id == id) {
                                self.solar.layers.visible = true;
                                self.solar.layers.select(self.view, Some(id));
                                if action != Action::Select {
                                    self.center_object_chart(body.equatorial);
                                }
                            }
                        }
                        Err(e) => self.error = Some(e.to_string()),
                    }
                }
            }
            Position::Sky(coords, hip) => {
                let constellation = self.objects.kind == Kind::Constellations;
                if !constellation || self.view != View::Horizon {
                    self.view = View::Sky;
                }
                if constellation {
                    if let Some(c) = self.objects.active.and_then(|i| data.constellations.get(i)) {
                        self.options.lines = true;
                        self.options.labels = true;
                        self.options.layers.set_constellation(&c.abbreviation, true);
                    }
                }
                self.selected = hip;
                match self.objects.kind {
                    super::Kind::Ngc => {
                        self.options.layers.deep_sky.ngc = true;
                        if let Some(m) = self
                            .objects
                            .data
                            .as_ref()
                            .and_then(|c| c.nebula_magnitude(self.objects.active?))
                        {
                            self.options.magnitude = self.options.magnitude.max(m);
                        }
                    }
                    super::Kind::Galaxies => self.options.layers.deep_sky.galaxies = true,
                    super::Kind::Quasars => self.options.layers.deep_sky.quasars = true,
                    _ => {}
                }
                if let Some(s) = hip
                    .and_then(|h| data.by_hip.get(&h))
                    .and_then(|&i| data.stars.get(i))
                {
                    self.options.magnitude = self.options.magnitude.max(s.magnitude);
                }
                self.solar.layers.select(self.view, None);
                if action != Action::Select {
                    self.center_object_chart(coords);
                }
            }
            Position::Solar(point, _)
                if self.view == View::Horizon
                    && matches!(
                        self.objects.kind,
                        super::Kind::Small | super::Kind::Spacecraft
                    ) =>
            {
                let observed = mitaka_core::topocentric::Observer::from_ephemeris(
                    &data.ephemeris,
                    self.jd,
                    self.latitude,
                    self.longitude,
                )
                .and_then(|site| site.observe(point));
                match observed {
                    Ok(apparent) => {
                        self.objects
                            .horizon
                            .focus(self.objects.kind, self.objects.active);
                        self.horizon.center(View::Horizon, apparent.horizontal_deg);
                    }
                    Err(e) => self.error = Some(e.to_string()),
                }
            }
            Position::Solar(point, distance) => {
                let previous_view = self.view;
                self.view = View::Solar;
                self.solar.stop();
                self.solar.camera.target = point;
                if previous_view != View::Solar || self.solar.camera.distance > distance * 10. {
                    self.solar.camera.distance = distance;
                }
            }
        }
    }
    fn center_object_chart(&mut self, coords: [f64; 2]) {
        let (view, coords) = if self.view == View::Horizon {
            match ObservationFrame::new(self.latitude, self.longitude, self.jd)
                .and_then(|f| f.to_horizontal(coords[0], coords[1]))
            {
                Ok(horizontal) => (View::Horizon, horizontal),
                Err(e) => {
                    self.error = Some(e.to_string());
                    return;
                }
            }
        } else {
            (View::Sky, coords)
        };
        self.view = view;
        self.camera().center(view, coords);
    }
    pub(crate) fn object_on_sky(&self, chart: &Chart<'_>, painter: &egui::Painter) {
        if let Some((label, Position::Sky([ra, dec], _))) = &self.objects.marker {
            if let Some(p) = chart.observed(*ra, *dec) {
                marker(painter, chart.point(p), label);
            }
        }
    }
    pub(crate) fn object_in_solar(&mut self, ui: &egui::Ui) {
        let Some(sky) = &self.data else { return };
        let rect = self.canvas_rect;
        let click = self.picking.raw_pointer(ui, rect);
        let Some(slot) = self.solar.object_pass else {
            return;
        };
        let mut drawn = super::depth::DrawList::default();
        let mut canvas = super::depth::Canvas {
            painter: ui.painter(),
            camera: self.solar.camera,
            rect,
            surface: &self.solar.surfaces,
            out: &mut drawn,
        };
        let mut hit = None;
        let mut nearest = f32::INFINITY;
        for kind in [
            super::Kind::Small,
            super::Kind::Spacecraft,
            super::Kind::Satellites,
        ] {
            if !self.objects.display.group_visible(kind) {
                continue;
            }
            let Some(c) = self.objects.scene_catalog(kind, sky, ui.ctx()) else {
                continue;
            };
            let scene = super::layers::Overlay {
                catalog: &c,
                kind,
                active: self.objects.active.filter(|_| self.objects.kind == kind),
                display: &self.objects.display,
                selections: &self.objects.selections,
                sky,
                jd: self.jd,
            };
            let paths = scene.permits_paths();
            if !paths {
                ui.painter().text(rect.left_top(),egui::Align2::LEFT_TOP,"軌道の標本数が上限を超えました。対象の絞り込み、または標本数の変更が必要です。",egui::FontId::proportional(12.),Color32::YELLOW);
            }
            if let Some((i, d)) = scene.draw(&mut canvas, click, paths) {
                if d < nearest {
                    nearest = d;
                    hit = Some((kind, i, c));
                }
            }
        }
        ui.painter()
            .with_clip_rect(rect)
            .set(slot, egui::Shape::Vec(drawn.back));
        ui.painter().with_clip_rect(rect).extend(drawn.front);
        if let Some((kind, i, c)) = hit {
            self.objects
                .select_scene(kind, i, c, self.picking == crate::viewer::Picking::Click);
        }
    }
}
