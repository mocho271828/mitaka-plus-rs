//! CF96 の太陽中心J2000赤道座標を黄道座標へ変換し、AUのまま透視投影する。
mod eclipse;
mod flight_projection;
pub(crate) mod precise;
mod scales;
pub(crate) mod sky;
pub(crate) mod sphere;
pub(crate) mod surface_flight;
mod terrain;
use crate::{camera_control::session::Site, projection::Camera};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke};
use mitaka_core::{
    astronomy::j2000_equatorial_to_ecliptic,
    ephemeris::Cf96Ephemeris,
    lunar::{earth_center, lunar_position},
};
use std::{io, time::Instant};
use surface_flight::SurfaceFlight;

pub const NAMES: [&str; 11] = [
    "太陽",
    "水星",
    "金星",
    "地球",
    "火星",
    "木星",
    "土星",
    "天王星",
    "海王星",
    "冥王星系",
    "月",
];
pub(crate) const COLORS: [Color32; 11] = [
    Color32::GOLD,
    Color32::GRAY,
    Color32::LIGHT_YELLOW,
    Color32::LIGHT_BLUE,
    Color32::from_rgb(230, 118, 81),
    Color32::from_rgb(215, 179, 145),
    Color32::from_rgb(222, 199, 147),
    Color32::from_rgb(139, 200, 209),
    Color32::from_rgb(100, 134, 214),
    Color32::GRAY,
    Color32::LIGHT_GRAY,
];
const PERIODS: [f64; 9] = [
    87.97, 224.70, 365.26, 686.98, 4332.59, 10759.22, 30688.5, 60182., 90560.,
];
pub(super) const RADII_KM: [f64; 11] = [
    696000., 2439.7, 6051.8, 6378.1366, 3396.19, 71492., 60268., 25559., 24764., 1185., 1738.092,
];
const KM_PER_AU: f64 = 149_597_870.7;
type Point = [f64; 3];
fn plus(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}
fn minus(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn scale(a: Point, b: f64) -> Point {
    a.map(|v| v * b)
}
fn dot(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

pub(crate) fn planet(system: &Cf96Ephemeris, index: usize, jd: f64) -> io::Result<Point> {
    let position = system.state(index, jd)?.position_au;
    let position = if index == 2 {
        earth_center(position, lunar_position(jd)?)
    } else {
        position
    };
    j2000_equatorial_to_ecliptic(position)
}
/// 太陽系ビューと同じ天体インデックスで地表の太陽中心黄道位置を返す。
pub(crate) fn surface_center(system: &Cf96Ephemeris, body: usize, jd: f64) -> io::Result<Point> {
    match body {
        1..=9 => planet(system, body - 1, jd),
        10 => Ok(plus(
            planet(system, 2, jd)?,
            j2000_equatorial_to_ecliptic(lunar_position(jd)?)?,
        )),
        _ => Err(io::Error::other("地表を持たない天体です")),
    }
}
/// sky_model.cpp の地心月軌道を、描画時点の地球中心に移す。
fn lunar_orbit(jd: f64, range: [f64; 2], earth: Point) -> io::Result<Vec<Point>> {
    const PERIOD_DAYS: f64 = 27.321661;
    let start = (jd - PERIOD_DAYS * 0.5).max(range[0]);
    let end = (jd + PERIOD_DAYS * 0.5).min(range[1]);
    (0..=180)
        .map(|i| {
            let date = if i == 180 {
                end
            } else {
                start + (end - start) * f64::from(i) / 180.
            };
            lunar_position(date)
                .and_then(j2000_equatorial_to_ecliptic)
                .map(|moon| plus(earth, moon))
        })
        .collect()
}
struct Scene {
    jd: f64,
    bodies: [Point; 11],
    orbits: Vec<Vec<Point>>,
    jupiter_casters: Vec<mitaka_core::eclipse::Sphere>,
    eclipse_warnings: Vec<String>,
    satellite_positions_checked: bool,
}
impl Scene {
    fn load(system: &Cf96Ephemeris, jd: f64) -> io::Result<Self> {
        let mut bodies = [[0.; 3]; 11];
        let mut orbits = Vec::new();
        for (index, period) in PERIODS.into_iter().enumerate() {
            bodies[index + 1] = planet(system, index, jd)?;
            let [lo, hi] = system.time_range(index)?;
            let (mut lo, mut hi) = ((jd - period / 2.).max(lo), (jd + period / 2.).min(hi));
            if index == 2 {
                lo = lo.max(mitaka_core::lunar::LUNAR_MINIMUM_JD);
                hi = hi.min(mitaka_core::lunar::LUNAR_MAXIMUM_JD);
            }
            let path = (0..=180)
                .map(|n| planet(system, index, lo + (hi - lo) * f64::from(n) / 180.))
                .collect::<io::Result<Vec<_>>>()?;
            orbits.push(path);
        }
        let moon = lunar_position(jd)?;
        bodies[10] = plus(bodies[3], j2000_equatorial_to_ecliptic(moon)?);
        orbits.push(lunar_orbit(
            jd,
            crate::catalog::observation_range(system)?,
            bodies[3],
        )?);
        Ok(Self {
            jd,
            bodies,
            orbits,
            jupiter_casters: vec![],
            eclipse_warnings: vec![],
            satellite_positions_checked: false,
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolarCamera {
    pub(crate) precise_target: Option<precise::Target>,
    pub(crate) fov: f64,
    pub(crate) frame: Option<[[f64; 3]; 3]>,
    pub(crate) frame_is_orbit: bool,
    pub target: Point,
    pub distance: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
}
impl Default for SolarCamera {
    fn default() -> Self {
        Self {
            precise_target: None,
            target: [0.; 3],
            distance: 100.,
            fov: 45.,
            frame: None,
            frame_is_orbit: false,
            yaw: 35.,
            pitch: 35.,
            roll: 0.,
        }
    }
}
impl SolarCamera {
    pub(crate) fn basis(self) -> [Point; 3] {
        if let Some(f) = self.frame {
            return f;
        }
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        let (sr, cr) = self.roll.to_radians().sin_cos();
        let right = [-sy, cy, 0.];
        let up = [-sp * cy, -sp * sy, cp];
        [
            plus(scale(right, cr), scale(up, sr)),
            minus(scale(up, cr), scale(right, sr)),
            [cp * cy, cp * sy, sp],
        ]
    }
    pub(crate) fn distance_range(self) -> std::ops::RangeInclusive<f64> {
        let min = if self.frame.is_some() && !self.frame_is_orbit {
            1e-12
        } else {
            5e-6
        };
        min..=1e40 * precise::AU_PER_PC
    }

    pub(crate) fn near_plane(self) -> f64 {
        if self.frame.is_some() && !self.frame_is_orbit {
            1e-12
        } else {
            self.distance * 1e-4
        }
    }
    pub(crate) fn project(self, pos: Point, rect: Rect) -> Option<(Pos2, f64)> {
        let [right, up, out] = self.basis();
        let rel = self.relative_au(pos);
        let depth = self.distance - dot(rel, out);
        if depth < self.near_plane() {
            return None;
        }
        let factor = f64::from(rect.height()) / (2. * (self.fov * 0.5).to_radians().tan() * depth);
        let xy = rect.center()
            + egui::vec2(
                (dot(rel, right) * factor) as f32,
                (-dot(rel, up) * factor) as f32,
            );
        xy.is_finite().then_some((xy, depth))
    }
    fn visible_segment(self, a: Point, b: Point, rect: Rect) -> Option<[Pos2; 2]> {
        let [(a, _), (b, _)] = self.project_segment(a, b, rect)?;
        clip_line(rect, a, b)
    }
    pub(crate) fn project_segment(
        self,
        a: Point,
        b: Point,
        rect: Rect,
    ) -> Option<[(Pos2, f64); 2]> {
        let [right, up, out] = self.basis();
        let cam = |p| {
            let d = self.relative_au(p);
            glam::DVec3::new(dot(d, right), dot(d, up), self.distance - dot(d, out))
        };
        let (mut a, mut b) = (cam(a), cam(b));
        let near = self.near_plane();
        if a.z < near && b.z < near {
            return None;
        }
        if (a.z < near) != (b.z < near) {
            let mut cut = a.lerp(b, (near - a.z) / (b.z - a.z));
            cut.z = near;
            if a.z < near {
                a = cut
            } else {
                b = cut
            }
        }
        let focal = f64::from(rect.height()) / (2. * (self.fov * 0.5).to_radians().tan());
        let px = |q: glam::DVec3| {
            (
                rect.center() + egui::vec2((q.x * focal / q.z) as f32, (-q.y * focal / q.z) as f32),
                q.z,
            )
        };
        let ends = [px(a), px(b)];
        ends.iter().all(|(p, _)| p.is_finite()).then_some(ends)
    }
}
struct Flight {
    body: usize,
    start: Instant,
    source: SolarCamera,
    duration: f64,
}
fn angle_lerp(a: f64, b: f64, f: f64) -> f64 {
    a + ((b - a + 180.).rem_euclid(360.) - 180.) * f
}
pub(crate) struct ViewSettings<'a> {
    pub data: &'a crate::catalog::SkyData,
    pub jd: f64,
    pub picking: crate::viewer::Picking,
    pub layers: &'a crate::layers::LayerOptions,
    pub surface_site: Option<&'a mut crate::camera_control::session::Site>,
    pub observer: [f64; 2],
    pub galaxies: &'a mut crate::galaxies::Browser,
    pub star_display: sky::Display,
    pub horizon_camera: Camera,
    pub terrain_mode: mitaka_core::terrain::Amplification,
}
#[derive(Clone, Copy, PartialEq)]
enum Tracking {
    None,
    Body,
    EarthMoon { following: bool },
}

impl Tracking {
    fn earth_moon(self) -> bool {
        matches!(self, Self::EarthMoon { .. })
    }
}

pub struct Solar {
    scene: Option<Scene>,
    pub camera: SolarCamera,
    pub selected: usize,
    pub layers: crate::planet_layers::PlanetLayers,
    pub orbits: bool,
    tracking: Tracking,
    flight: Option<Flight>,
    pub show_controls: bool,
    pub(crate) surfaces: sphere::Surfaces,
    eclipse_source: Option<Result<eclipse::Source, String>>,
    eclipse_overlay: eclipse::Overlay,
    surface_flight: Option<SurfaceFlight>,
    sky_background: crate::layers::background::solar::Background,
    pub(crate) horizon_overlay: Option<surface_flight::Overlay>,
    pub(crate) flight_site: Option<Site>,
    pub landed: Option<usize>,
    pub(crate) object_pass: Option<egui::layers::ShapeIdx>,
    pub sky_selection: Option<sky::Selection>,
    pub sky_pick: Option<sky::Selection>,
}
impl Default for Solar {
    fn default() -> Self {
        Self {
            scene: None,
            camera: Default::default(),
            selected: 0,
            layers: Default::default(),
            orbits: true,
            tracking: Tracking::None,
            flight: None,
            show_controls: false,
            surfaces: sphere::Surfaces::new(),
            eclipse_source: None,
            eclipse_overlay: Default::default(),
            surface_flight: None,
            horizon_overlay: None,
            sky_background: Default::default(),
            flight_site: None,
            landed: None,
            sky_selection: None,
            object_pass: None,
            sky_pick: None,
        }
    }
}
impl Solar {
    pub(super) fn render_warnings(&self) -> impl Iterator<Item = &str> {
        self.scene
            .iter()
            .flat_map(|s| s.eclipse_warnings.iter().map(String::as_str))
            .chain(self.surfaces.warnings())
    }

    pub(crate) fn set_selected_body(&mut self, body: usize) {
        self.selected = body;
        self.sky_selection = None;
    }

    pub fn prepare(&mut self, system: &Cf96Ephemeris, jd: f64) -> io::Result<()> {
        if self.scene.as_ref().is_none_or(|s| s.jd != jd) {
            self.scene = Some(Scene::load(system, jd)?);
        }
        Ok(())
    }
    pub(crate) fn prepare_visible_scene(
        &mut self,
        system: &Cf96Ephemeris,
        root: &std::path::Path,
        jd: f64,
    ) -> io::Result<()> {
        self.prepare(system, jd)?;
        if let Some(scene) = self
            .scene
            .as_mut()
            .filter(|s| !s.satellite_positions_checked)
        {
            let source = self
                .eclipse_source
                .get_or_insert_with(|| eclipse::Source::load(root).map_err(|e| e.to_string()));
            match source {
                Ok(source) => {
                    if let Err(error) = source.apply(scene, system) {
                        scene.eclipse_warnings.push(error.to_string());
                    }
                }
                Err(error) => scene.eclipse_warnings.push(error.clone()),
            }
            scene.satellite_positions_checked = true;
            // 衛星カタログが地球・月の位置を補正した後、実際に描く中点を追う。
            if self.tracking == (Tracking::EarthMoon { following: true }) {
                self.camera.target = scale(plus(scene.bodies[3], scene.bodies[10]), 0.5);
            }
        }
        Ok(())
    }
    // SolarSystemNavigation.mm は模式倍率を適用する前の地球・月位置で構図を決める。
    pub fn show_earth_moon(&mut self, earth: Point, moon: Point) {
        self.stop();
        self.selected = 3;
        let [x, y, z] = minus(moon, earth);
        self.camera = SolarCamera {
            target: scale(plus(earth, moon), 0.5),
            yaw: y.atan2(x).to_degrees() + 90.,
            pitch: 35.,
            distance: (2.6 * x.hypot(y).hypot(z)).max(0.001),
            ..Default::default()
        };
        self.tracking = Tracking::EarthMoon { following: true };
    }
    /// SolarSystemView.mm の keepCameraOutsideBodies。視線を保ったまま地表から離す。
    pub(crate) fn keep_earth_moon_camera_outside_bodies(&mut self) {
        if !self.tracking.earth_moon() {
            return;
        }
        let Some(scene) = &self.scene else {
            return;
        };
        let outward = self.camera.basis()[2];
        for body in [3, 10] {
            let radius = (RADII_KM[body] + 0.002) / KM_PER_AU;
            let offset = scale(self.camera.relative_au(scene.bodies[body]), -1.);
            let eye = plus(offset, scale(outward, self.camera.distance));
            if dot(eye, eye) <= radius * radius {
                let along = dot(offset, outward);
                let discriminant = along * along - dot(offset, offset) + radius * radius;
                self.camera.distance = -along + discriminant.max(0.).sqrt() + 1e-10;
            }
        }
    }

    pub fn approach(&mut self, body: usize) -> io::Result<()> {
        self.focus_body(body, true)
    }
    pub(crate) fn focus_body(&mut self, body: usize, approach: bool) -> io::Result<()> {
        let dest = self
            .body_point(body)
            .ok_or_else(|| io::Error::other("太陽系データがありません"))?;
        if approach {
            self.stop();
            self.camera.distance = Self::body_distance(body);
        }
        self.set_selected_body(body);
        self.tracking = Tracking::Body;
        self.camera.target = dest;
        Ok(())
    }
    pub fn begin_surface_flight(&mut self, ground: Site, jd: f64, ascend: bool) -> io::Result<()> {
        let center = self
            .body_point(ground.body)
            .ok_or_else(|| io::Error::other("太陽系データがありません"))?;
        let source = if ascend {
            None
        } else {
            self.flight_site
                .filter(|s| s.body == ground.body)
                .or_else(|| {
                    Site::from_camera(ground.body, center.into(), jd, self.camera, false).ok()
                })
                .map(|s| Site {
                    height: (s.height + s.terrain - ground.terrain).max(0.002),
                    terrain: ground.terrain,
                    ..s
                })
        };
        let flight = SurfaceFlight::new(ground, source, ascend);
        self.stop();
        self.selected = ground.body;
        flight.from.pose(center.into(), jd, &mut self.camera)?;
        self.flight_site = Some(flight.from);
        self.surface_flight = Some(flight);
        Ok(())
    }
    fn tick_surface(&mut self, jd: f64) -> io::Result<bool> {
        let Some(f) = &mut self.surface_flight else {
            return Ok(false);
        };
        let t = if f.duration == 0. {
            1.
        } else {
            (f.started.elapsed().as_secs_f64() / f.duration).min(1.)
        };
        f.progress = t;
        let ascend = f.ascend;
        let site = f.at(t);
        site.pose(
            self.body_point(site.body).unwrap().into(),
            jd,
            &mut self.camera,
        )?;
        self.flight_site = Some(site);
        if t >= 1. {
            if !ascend {
                self.landed = Some(site.body);
            }
            self.surface_flight = None;
        }
        Ok(true)
    }
    pub(crate) fn update_ground(&mut self, ground: Site, jd: f64) -> io::Result<()> {
        if let Some(mut site) = self
            .flight_site
            .filter(|s| s.at_location(ground.body, ground.lat, ground.lon))
        {
            site.update_terrain(ground.terrain);
            if let Some(f) = &mut self.surface_flight {
                f.update_terrain(site);
            }
            if self.surface_flight.is_some() || self.stationary_surface() {
                if let Some(center) = self.body_point(site.body) {
                    site.pose(center.into(), jd, &mut self.camera)?;
                }
            }
            self.flight_site = Some(site);
        }
        Ok(())
    }
    pub(crate) fn flying(&self) -> bool {
        self.flight.is_some() || self.surface_flight.is_some()
    }
    pub(crate) fn stationary_surface(&self) -> bool {
        // flight_site は離陸後も残り、次の着陸の開始位置として使われる。
        self.landed.is_some()
    }
    pub(crate) fn flight_duration(&mut self, seconds: f64) {
        if let Some(f) = &mut self.surface_flight {
            f.duration = seconds
        }
    }
    pub(crate) fn body_centers(&self) -> io::Result<&[Point; 11]> {
        self.scene
            .as_ref()
            .map(|s| &s.bodies)
            .ok_or_else(|| io::Error::other("太陽系の位置がありません"))
    }
    pub(crate) fn selection_details(
        &mut self,
        data: &crate::catalog::SkyData,
        jd: f64,
    ) -> io::Result<String> {
        match self.sky_selection {
            Some(sky::Selection::Star(hip)) => {
                if let Some(&i) = data.by_hip.get(&hip) {
                    return Ok(format!("HIP {hip}\nV 等級 {:.2}", data.stars[i].magnitude));
                }
            }
            Some(sky::Selection::Constellation(i)) => {
                if let Some(row) = data.constellations.get(i) {
                    let name = crate::layers::catalog::decode(&row.japanese_hiragana_bytes);
                    let name = if name.is_empty() || name == "*" {
                        crate::layers::catalog::decode(&row.abbreviation)
                    } else {
                        name
                    };
                    return Ok(format!("星座: {name}"));
                }
            }
            None => {}
        }
        self.prepare(&data.ephemeris, jd)?;
        let body = self.selected;
        let [x, y, z] = self.body_centers()?[body];
        let surface = if self.surfaces.has_texture(body, &data.root) {
            "表面画像あり"
        } else {
            "表面画像なし（色で表示）"
        };
        Ok(format!("{}\n太陽から {:.5} AU\n黄道 X {x:+.5} AU\n黄道 Y {y:+.5} AU\n黄道 Z {z:+.5} AU\n{surface}", NAMES[body], x.hypot(y).hypot(z)))
    }
    pub(crate) fn body_point(&self, id: usize) -> Option<[f64; 3]> {
        self.scene.as_ref()?.bodies.get(id).copied()
    }
    pub(crate) fn body_distance(id: usize) -> f64 {
        RADII_KM[id] * 6. / KM_PER_AU
    }
    pub fn start_flight(&mut self) {
        self.stop();
        self.flight = Some(Flight {
            body: self.selected,
            start: Instant::now(),
            source: self.camera,
            duration: 3.,
        });
    }
    fn tick_body_camera(&mut self, now: Instant) {
        let Some(scene) = &self.scene else { return };
        if let Some(flight) = &self.flight {
            let dest = scene.bodies[flight.body];
            let time = (now.duration_since(flight.start).as_secs_f64() / flight.duration).min(1.);
            let f = (1. - (time * std::f64::consts::PI).cos()) * 0.5;
            self.camera.target = plus(scale(flight.source.target, 1. - f), scale(dest, f));
            let end = RADII_KM[flight.body] / KM_PER_AU * 9.;
            self.camera.distance = ((1. - f) * flight.source.distance.ln() + f * end.ln()).exp();
            if time >= 1. {
                self.tracking = if self.selected == flight.body {
                    Tracking::Body
                } else {
                    Tracking::None
                };
                self.flight = None;
            }
        } else if self.tracking == Tracking::Body {
            self.camera.target = scene.bodies[self.selected];
        }
    }
    pub fn stop(&mut self) {
        self.tracking = Tracking::None;
        self.flight = None;
        self.surface_flight = None;
        self.flight_site = None;
        self.horizon_overlay = None;
        self.landed = None;
    }
    pub fn panel(&mut self, ctx: &egui::Context) -> bool {
        let mut earth_moon_requested = false;
        let mut open = self.show_controls;
        egui::Window::new("太陽系の天体と飛行")
            .open(&mut open)
            .show(ctx, |ui| {
                egui::ComboBox::from_label("天体")
                    .selected_text(NAMES[self.selected])
                    .show_ui(ui, |ui| {
                        for (i, name) in NAMES.iter().enumerate() {
                            if ui.selectable_label(self.selected == i, *name).clicked() {
                                if self.selected != i {
                                    self.stop();
                                }
                                self.set_selected_body(i);
                            }
                        }
                    });
                ui.horizontal(|ui| {
                    if ui.button("選択天体へ飛行").clicked() {
                        self.start_flight();
                    }
                    if ui.button("近接表示").clicked() {
                        let _ = self.approach(self.selected);
                    }
                    if ui.button("飛行・追従を停止").clicked() {
                        self.stop();
                    }
                });
                earth_moon_requested = ui.button("地球と月を接近表示").clicked();
                self.layers.panel(ui);
                ui.checkbox(&mut self.orbits, "惑星の軌跡");
                ui.checkbox(&mut self.surfaces.clouds, "地球の雲");
                ui.checkbox(&mut self.surfaces.lights, "都市光");
                ui.collapsing("食の影", |ui| {
                    let e = &mut self.surfaces.eclipse;
                    ui.checkbox(&mut e.shadows, "表面の影");
                    ui.checkbox(&mut e.borders, "本影・半影の境界線");
                    ui.checkbox(&mut e.umbra, "本影錐");
                    ui.checkbox(&mut e.penumbra, "半影錐");
                    if let Some(scene) = &self.scene {
                        for warning in &scene.eclipse_warnings {
                            ui.label(warning);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("大気");
                    for (mode, label) in [
                        (sphere::Air::None, "なし"),
                        (sphere::Air::Single, "単一散乱"),
                        (sphere::Air::Multiple, "多重散乱"),
                    ] {
                        ui.selectable_value(&mut self.surfaces.air, mode, label);
                    }
                });
                ui.add(
                    egui::DragValue::new(&mut self.surfaces.intensity)
                        .range(0.0..=f32::MAX as f64)
                        .prefix("大気の光量 "),
                );
                for warning in self.surfaces.warnings() {
                    ui.label(warning);
                }
                ui.label(format!("カメラ距離 {:.8} AU", self.camera.distance));
            });
        self.show_controls = open;
        earth_moon_requested
    }
    pub fn draw(&mut self, ui: &mut egui::Ui, settings: ViewSettings<'_>) -> io::Result<()> {
        self.object_pass = None;
        let ViewSettings {
            data,
            jd,
            picking,
            layers,
            surface_site,
            observer,
            galaxies,
            star_display,
            terrain_mode,
            horizon_camera,
        } = settings;
        let system = &data.ephemeris;
        let root = &data.root;

        self.prepare_visible_scene(system, root, jd)?;
        let (response, painter) =
            ui.allocate_painter(ui.available_size(), egui::Sense::click_and_drag());
        let rect = response.rect;
        let modifiers = ui.input(|i| i.modifiers);
        let observer_site = surface_site.filter(|site| site.body == self.selected);
        let has_site = observer_site.is_some();
        let on_surface = observer_site
            .as_ref()
            .is_some_and(|site| site.height <= 0.002000001);
        if let Some(site) = observer_site {
            let drag = response.drag_delta();
            let zoom = if response.hovered() {
                ui.input(surface_flight::height_factor)
            } else {
                1.
            };
            let look = response.dragged() && !modifiers.alt;
            if look || zoom != 1. {
                if look {
                    site.heading = (site.heading - f64::from(drag.x) * 0.35).rem_euclid(360.);
                    site.elevation = (site.elevation + f64::from(drag.y) * 0.35).clamp(-90., 90.);
                }
                site.height = (site.height * zoom).clamp(0.002, 1e9);
                site.pose(
                    self.body_point(site.body).unwrap().into(),
                    jd,
                    &mut self.camera,
                )?;
            }
        } else if response.dragged() {
            if !self.tracking.earth_moon() {
                self.stop();
            }
            let d = response.drag_delta();
            if modifiers.shift || response.dragged_by(egui::PointerButton::Secondary) {
                if self.tracking.earth_moon() {
                    self.tracking = Tracking::EarthMoon { following: false };
                }
                let [r, u, _] = self.camera.basis();
                let factor = 2. * self.camera.distance * (self.camera.fov * 0.5).to_radians().tan()
                    / f64::from(rect.height().max(1.));
                self.camera.pan_au(scale(
                    minus(scale(u, f64::from(d.y)), scale(r, f64::from(d.x))),
                    factor,
                ));
            } else if modifiers.alt {
                self.camera.roll_by(f64::from(d.x) * 0.35);
            } else {
                self.camera.orbit(f64::from(d.x), f64::from(d.y));
            }
        }
        if response.hovered() && !has_site {
            let factor = ui.input(|i| {
                (-i.smooth_scroll_delta.y * 0.008).clamp(-2., 2.).exp() / i.zoom_delta()
            });
            if (factor - 1.).abs() > 1e-6 {
                if self.flying() || self.flight_site.is_some() {
                    self.stop();
                }
                let min = if self.tracking.earth_moon() {
                    0.0002
                } else {
                    *self.camera.distance_range().start()
                };
                self.camera.distance = (self.camera.distance * f64::from(factor))
                    .clamp(min, 1e40 * precise::AU_PER_PC);
            }
        }
        if self.tick_surface(jd)? {
            ui.ctx().request_repaint();
        }
        self.keep_earth_moon_camera_outside_bodies();
        self.tick_body_camera(Instant::now());
        if self.flight.is_some() {
            ui.ctx().request_repaint();
        }
        let scene = self
            .scene
            .as_ref()
            .expect("current dates are loaded before use");
        self.sky_background.paint(
            &painter,
            rect,
            self.camera,
            &data.layers.backgrounds,
            layers.milky_way,
            response.dragged() || self.flight.is_some() || self.surface_flight.is_some(),
        )?;
        let surface_view = has_site || self.surface_flight.is_some() || self.landed.is_some();
        galaxies.paint(
            &painter,
            &response,
            self.camera,
            &layers.deep_sky,
            picking,
            surface_view,
        );
        let click = picking.pointer(&response);
        let sky = sky::Sky {
            data,
            layers,
            display: star_display,
            selected: self.sky_selection,
            apparent: has_site || self.flight_site.is_some(),
            preview: response.dragged() || self.flight.is_some(),
        };
        let sky_hits = sky.draw(&painter, rect, self.camera, click);
        self.surfaces.begin_frame();
        self.surfaces.mode = terrain_mode;
        self.surfaces.preview = response.dragged() || self.surface_flight.is_some();
        let nearest_terrain = [3, 4, 10, 1]
            .into_iter()
            .find(|&i| terrain::near(self.camera, scene.bodies[i], i));
        self.horizon_overlay = self
            .surface_flight
            .as_ref()
            .filter(|f| f.horizon)
            .and(self.flight_site)
            .and_then(|s| surface_flight::Overlay::new(s, self.camera, horizon_camera, rect));
        scales::paint(&painter, rect, self.camera, layers, observer, jd);
        let earth_moon = self.tracking.earth_moon();
        let moon_scale = if earth_moon {
            1.
        } else {
            self.layers.moon_orbit_scale()
        };
        if self.orbits && !surface_view {
            let stroke = Stroke::new(0.7_f32, Color32::from_rgb(59, 77, 100));
            for (i, path) in scene.orbits.iter().enumerate() {
                if earth_moon && i != 9 {
                    continue;
                }
                let display_position = |position| {
                    if i == 9 {
                        plus(
                            scene.bodies[3],
                            scale(minus(position, scene.bodies[3]), moon_scale),
                        )
                    } else {
                        position
                    }
                };
                for pair in path.windows(2) {
                    let [a, b] = [display_position(pair[0]), display_position(pair[1])];
                    if let Some(line) = self.camera.visible_segment(a, b, rect) {
                        painter.line_segment(line, stroke);
                    }
                }
            }
        }
        self.object_pass = (!earth_moon).then(|| painter.add(egui::Shape::Noop));
        let mut visible: Vec<_> = scene
            .bodies
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                if (earth_moon && !matches!(i, 3 | 10)) || (on_surface && i == self.selected) {
                    return None;
                }
                let p = if i == 10 {
                    plus(
                        scene.bodies[3],
                        scale(minus(*p, scene.bodies[3]), moon_scale),
                    )
                } else {
                    *p
                };
                self.camera
                    .project(p, rect)
                    .map(|(pos, depth)| (i, pos, depth))
            })
            .collect();
        visible.sort_by(|a, b| b.2.total_cmp(&a.2));
        let mut pick = None;
        let mut nearest = f32::INFINITY;
        for (i, pos, depth) in visible {
            let radius = (RADII_KM[i] / KM_PER_AU * f64::from(rect.height())
                / (2. * (self.camera.fov * 0.5).to_radians().tan() * depth))
                as f32;
            let physical = radius;
            let factor = self.layers.scales[usize::from(i == 0)];
            let radius = if earth_moon {
                physical.max(1.5)
            } else {
                (radius.max(if i == 0 { 5. } else { 2.6 }) * factor)
                    .clamp(1., rect.width().max(rect.height()) * 2.)
            };
            if !rect.expand(radius).contains(pos) {
                continue;
            }
            let tile =
                Rect::from_center_size(pos, egui::Vec2::splat(physical * 2.6 + 4.)).intersect(rect);
            let in_foreground = nearest_terrain == Some(i);
            let textured = !in_foreground
                && self.layers.visible
                && physical >= 2.
                && tile.is_positive()
                && self.surfaces.draw(
                    &painter,
                    root,
                    self.camera,
                    scene,
                    i,
                    sphere::Region {
                        viewport: rect,
                        tile,
                    },
                )?;
            if self.layers.visible && !textured && !in_foreground {
                painter.circle_filled(pos, radius, COLORS[i]);
                let focal =
                    f64::from(rect.height()) / (2. * (self.camera.fov * 0.5).to_radians().tan());
                self.surfaces.symbol(
                    pos,
                    radius,
                    depth * (f64::from(pos.distance(rect.center())) / focal).hypot(1.),
                );
            }
            if i == self.selected {
                painter.circle_stroke(pos, radius + 3., Stroke::new(1.0_f32, Color32::WHITE));
            }
            if self.layers.axes && i != 0 {
                let axes = if i == 10 {
                    mitaka_core::lunar::lunar_orientation(jd)?
                } else {
                    mitaka_core::rotation::planet_orientation(i - 1, jd)?
                };
                let arm = scale(axes[2], RADII_KM[i] * 3. / KM_PER_AU);
                let center = scene.bodies[i];
                if let (Some((a, _)), Some((b, _))) = (
                    self.camera.project(minus(center, arm), rect),
                    self.camera.project(plus(center, arm), rect),
                ) {
                    if let Some(line) = clip_line(rect, a, b) {
                        painter.line_segment(line, Stroke::new(1_f32, Color32::LIGHT_GREEN));
                    }
                }
            }
            if self.layers.labels {
                painter.text(
                    pos + egui::vec2(radius + 5., 0.),
                    egui::Align2::LEFT_CENTER,
                    NAMES[i],
                    egui::FontId::proportional(12.),
                    COLORS[i],
                );
            }
            if in_foreground || !self.layers.visible && !self.layers.labels {
                continue;
            }
            if let Some(click) = click {
                let dist = pos.distance(click);
                if dist <= radius.max(8.) && dist < nearest {
                    pick = Some(i);
                    nearest = dist;
                }
            }
        }
        if self.layers.visible {
            if let Some(foreground) = nearest_terrain.or(on_surface.then_some(self.selected)) {
                self.surfaces.draw(
                    &painter,
                    root,
                    self.camera,
                    scene,
                    foreground,
                    sphere::Region {
                        viewport: rect,
                        tile: rect,
                    },
                )?;
                if !on_surface
                    && click.is_some_and(|p| self.surfaces.body_depth_at(foreground, p).is_finite())
                {
                    pick = Some(foreground);
                }
            }
            self.eclipse_overlay
                .draw(&painter, rect, scene, self.camera, self.surfaces.eclipse)?;
        }
        self.sky_pick = None;
        if pick.is_none() || on_surface {
            if let Some(hit) = click.and_then(|p| sky_hits.pick(p, |q| self.surfaces.opaque_at(q)))
            {
                self.sky_pick = Some(hit);
                self.sky_selection = Some(hit);
                pick = None;
            }
        }
        if let Some(i) = pick {
            if !earth_moon {
                self.stop();
            }
            self.set_selected_body(i);
            ui.ctx().request_repaint();
        }
        Ok(())
    }
}
/// 広い視野から極端にズームしても、GPUへ巨大な線座標を渡さない。
pub(crate) fn clip_line(rect: Rect, a: Pos2, b: Pos2) -> Option<[Pos2; 2]> {
    let delta = b - a;
    let mut start = 0f32;
    let mut end = 1f32;
    for (p, q) in [
        (-delta.x, a.x - rect.left()),
        (delta.x, rect.right() - a.x),
        (-delta.y, a.y - rect.top()),
        (delta.y, rect.bottom() - a.y),
    ] {
        if p == 0. {
            if q < 0. {
                return None;
            }
        } else if p < 0. {
            start = start.max(q / p);
        } else {
            end = end.min(q / p);
        }
    }
    (start <= end).then_some([a + delta * start, a + delta * end])
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choosing_a_planet_in_the_panel_clears_the_previous_star() {
        let ctx = egui::Context::default();
        let mut solar = Solar {
            show_controls: true,
            sky_selection: Some(sky::Selection::Star(32349)),
            ..Default::default()
        };
        let mut frame = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 800.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    solar.panel(ctx);
                },
            )
        };
        frame(vec![]);
        for label in [NAMES[0], NAMES[4]] {
            let output = frame(vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .expect(label);
            for pressed in [true, false] {
                frame(vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ]);
            }
        }
        assert_eq!(solar.selected, 4);
        assert_eq!(solar.sky_selection, None);
    }

    #[test]
    fn flight_keeps_its_destination_when_the_browser_selection_changes() {
        let mut bodies = [[0.; 3]; 11];
        bodies[4] = [4., 0., 0.];
        bodies[10] = [0., 2., 0.];
        let mut solar = Solar {
            scene: Some(Scene {
                jd: crate::J2000,
                bodies,
                orbits: vec![],
                jupiter_casters: vec![],
                eclipse_warnings: vec![],
                satellite_positions_checked: true,
            }),
            selected: 10,
            ..Default::default()
        };
        solar.start_flight();
        let start = solar.flight.as_ref().unwrap().start;
        solar.selected = 4;
        solar.tick_body_camera(start + std::time::Duration::from_millis(1500));
        assert!(solar.flying());
        assert_eq!(solar.camera.target[0], 0.);
        assert!((solar.camera.target[1] - 1.).abs() < 1e-12);
        solar.tick_body_camera(start + std::time::Duration::from_secs(3));
        assert!(!solar.flying());
        assert_eq!(solar.camera.target, bodies[10]);
        let distance = RADII_KM[10] / KM_PER_AU * 9.;
        assert!((solar.camera.distance - distance).abs() < 1e-12);
        solar.tick_body_camera(start + std::time::Duration::from_secs(4));
        assert_eq!(solar.camera.target, bodies[10]);
        assert_eq!(solar.selected, 4);
    }

    #[test]
    fn orbit_stroke_clips_the_near_plane_in_either_direction() {
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.));
        let camera = SolarCamera {
            distance: 1.,
            yaw: 0.,
            pitch: 0.,
            ..Default::default()
        };
        let visible = [0., 0., 0.];
        let ahead = [0., 0.1, 0.];
        let behind = [2., 1., 0.];
        assert_eq!(
            camera.visible_segment(visible, ahead, rect),
            Some([
                camera.project(visible, rect).unwrap().0,
                camera.project(ahead, rect).unwrap().0
            ])
        );
        assert!(camera.visible_segment(behind, [3., 1., 0.], rect).is_none());
        let line = camera.visible_segment(visible, behind, rect).unwrap();
        let backwards = camera.visible_segment(behind, visible, rect).unwrap();
        assert_eq!(line[0], rect.center());
        assert!(line[1].distance(rect.right_center()) < 1.);
        assert!(line[0].distance(backwards[1]) < 1. && line[1].distance(backwards[0]) < 1.);
    }

    #[test]
    #[ignore = "利用者の CF96 暦表"]
    fn earth_orbit_crosses_the_view_from_the_moon() {
        let root = std::path::PathBuf::from(std::env::var_os("MITAKA_DATA_ROOT").unwrap());
        let eph = Cf96Ephemeris::load(&root.join("cf96.dat")).unwrap();
        let mut solar = Solar::default();
        solar.prepare_visible_scene(&eph, &root, 2451546.).unwrap();
        solar.approach(10).unwrap();
        solar.camera.yaw = 330.;
        solar.camera.pitch = 0.;
        let path = &solar.scene.as_ref().unwrap().orbits[2];
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.));
        // f9fe624 の project_solar_segment 出力を800×600の画面端で切った座標。
        for (a, b, expected) in [
            (90, 91, [Pos2::new(800., 395.976), Pos2::new(0., 323.662)]),
            (91, 90, [Pos2::new(0., 323.662), Pos2::new(800., 395.976)]),
        ] {
            let line = solar
                .camera
                .visible_segment(path[a], path[b], rect)
                .unwrap();
            for (actual, reference) in line.into_iter().zip(expected) {
                assert!(
                    actual.distance(reference) < 1.,
                    "{actual:?} vs {reference:?}"
                );
            }
        }
    }

    #[test]
    fn camera_projects_target_and_culls_behind_eye() {
        let c = SolarCamera::default();
        let rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(640., 480.));
        assert_eq!(c.project(c.target, rect), Some((rect.center(), 100.)));
        assert!(c.project(scale(c.basis()[2], 101.), rect).is_none());
    }
    #[test]
    fn earth_moon_composition_uses_physical_separation_and_distance_floor() {
        let mut solar = Solar::default();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(600., 400.));
        for separation in [0.0001, 0.0026] {
            let (earth, moon) = ([1., 0., 0.], [1., separation, 0.]);
            solar.show_earth_moon(earth, moon);
            assert_eq!(solar.camera.target, [1., separation / 2., 0.]);
            assert_eq!(solar.camera.distance, (separation * 2.6).max(0.001));
            for body in [earth, moon] {
                assert!(rect.contains(solar.camera.project(body, rect).unwrap().0));
            }
        }
        solar.stop();
        assert!(!solar.tracking.earth_moon());
    }

    #[test]
    fn earth_moon_zoom_and_orbit_keep_eye_above_both_surfaces() {
        let mut bodies = [[0.; 3]; 11];
        bodies[3] = [-0.0013, 0., 0.];
        bodies[10] = [0.0013, 0., 0.];
        let mut solar = Solar {
            scene: Some(Scene {
                jd: crate::J2000,
                bodies,
                orbits: vec![],
                jupiter_casters: vec![],
                eclipse_warnings: vec![],
                satellite_positions_checked: true,
            }),
            ..Default::default()
        };
        solar.show_earth_moon(bodies[3], bodies[10]);
        let initial = solar.camera.distance;
        solar.keep_earth_moon_camera_outside_bodies();
        assert_eq!(solar.camera.distance, initial);
        for (body, yaw) in [(3, 180.), (10, 0.)] {
            solar.camera.pitch = 0.;
            solar.camera.yaw = yaw;
            // 中点から天体中心までの距離では、ズーム下限0.0002 AUを超えていても衝突する。
            solar.camera.distance = 0.0013;
            solar.keep_earth_moon_camera_outside_bodies();
            let height = (solar.camera.distance - 0.0013) * KM_PER_AU - RADII_KM[body];
            assert!((0.002..0.02).contains(&height), "{body} height={height} km");
            assert_eq!(solar.camera.target, [0.; 3]);
            assert_eq!(solar.camera.yaw, yaw);
        }
    }
    #[test]
    #[ignore = "利用者の CF96 暦表"]
    fn earth_moon_camera_tracks_the_pair_across_dates() {
        let root = std::path::PathBuf::from(std::env::var_os("MITAKA_DATA_ROOT").unwrap());
        let eph = Cf96Ephemeris::load(&root.join("cf96.dat")).unwrap();
        let mut solar = Solar::default();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(600., 400.));
        solar.prepare_visible_scene(&eph, &root, 2451545.).unwrap();
        let centers = solar.body_centers().unwrap();
        solar.show_earth_moon(centers[3], centers[10]);
        let distance = solar.camera.distance;
        for days in [1., 7., 365.] {
            solar
                .prepare_visible_scene(&eph, &root, 2451545. + days)
                .unwrap();
            let centers = solar.body_centers().unwrap();
            assert_eq!(
                solar.camera.target,
                scale(plus(centers[3], centers[10]), 0.5)
            );
            assert_eq!(solar.camera.distance, distance);
            for body in [3, 10] {
                assert!(rect.contains(solar.camera.project(centers[body], rect).unwrap().0));
            }
        }
    }
    fn check_lunar_ends(path: &[Point], earth: Point, first: f64, last: f64) {
        assert_eq!(path.len(), 181);
        for (index, date) in [(0, first), (180, last)] {
            let relative = j2000_equatorial_to_ecliptic(lunar_position(date).unwrap()).unwrap();
            assert_eq!(path[index], plus(earth, relative));
        }
    }
    #[test]
    fn lunar_orbit_clips_endpoints_to_the_common_ephemeris_range() {
        let range = [2451500., 2451600.];
        let earth = [1.1, -0.4, 0.];
        for (jd, first, last) in [
            (2451500., 2451500., 2451513.6608305),
            (2451550., 2451536.3391695, 2451563.6608305),
            (2451600., 2451586.3391695, 2451600.),
        ] {
            check_lunar_ends(&lunar_orbit(jd, range, earth).unwrap(), earth, first, last);
        }
    }

    #[test]
    #[ignore = "利用者の CF96 暦表"]
    fn lunar_path_matches_native_solar_model_cases() {
        let root = std::path::PathBuf::from(std::env::var_os("MITAKA_DATA_ROOT").unwrap());
        let eph = Cf96Ephemeris::load(&root.join("cf96.dat")).unwrap();
        let [start, end] = crate::catalog::observation_range(&eph).unwrap();
        for jd in [start, (start + end) * 0.5, end] {
            let scene = Scene::load(&eph, jd).unwrap();
            check_lunar_ends(
                &scene.orbits[9],
                scene.bodies[3],
                start.max(jd - 27.321661 / 2.),
                end.min(jd + 27.321661 / 2.),
            );
        }
    }
    #[test]
    fn low_altitude_view_preserves_shortest_heading_arc() {
        assert_eq!(angle_lerp(179., -179., 0.5), 180.);
    }
    #[test]
    fn surface_flight_reaches_site_and_returns_to_orbit() {
        let jd = 2451545.;
        let mut bodies = [[0.; 3]; 11];
        bodies[3] = [1., 0., 0.];
        let mut solar = Solar {
            scene: Some(Scene {
                jd,
                bodies,
                jupiter_casters: vec![],
                eclipse_warnings: vec![],
                satellite_positions_checked: true,
                orbits: vec![],
            }),
            ..Solar::default()
        };
        for (body, orbit_radius) in [
            (3, RADII_KM[3] * (1. + 7.5 * 617.3 / 2000.)),
            (4, RADII_KM[4] * 9.),
        ] {
            for ascending in [false, true] {
                let ground = Site::ground(body, 35., 139., 8., Camera::default());
                solar.begin_surface_flight(ground, jd, ascending).unwrap();
                assert!(!solar.stationary_surface());
                solar.flight_duration(0.);
                assert!(solar.tick_surface(jd).unwrap());
                assert!(!solar.tick_surface(jd).unwrap());
                let s = solar.flight_site.unwrap();
                assert_eq!(s.body, body);
                let radius = if ascending {
                    orbit_radius
                } else {
                    RADII_KM[body] + 0.010
                };
                assert!((solar.camera.distance * KM_PER_AU - radius).abs() < 1e-8);
                assert_eq!(
                    solar.stationary_surface(),
                    !ascending,
                    "body={body}, ascending={ascending}"
                );
                assert_eq!(solar.landed, (!ascending).then_some(body));
            }
        }
    }
    #[test]
    fn clip_limits_wide_orbit_to_canvas() {
        let r = Rect::from_min_max(Pos2::ZERO, Pos2::new(10., 10.));
        assert_eq!(
            clip_line(r, Pos2::new(-10., 5.), Pos2::new(30., 5.)),
            Some([Pos2::new(0., 5.), Pos2::new(10., 5.)])
        );
    }
}
