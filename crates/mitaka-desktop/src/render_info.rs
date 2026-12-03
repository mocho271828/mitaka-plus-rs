use super::{egui, projection::View, solar, App};

impl App {
    pub(super) fn render_description(&self) -> String {
        let Some(data) = &self.data else {
            return self
                .error
                .as_deref()
                .unwrap_or("天文データを開いてください")
                .to_owned();
        };
        let mut description = match self.view {
            View::Sky => format!(
                "地球中心 · J2000 赤道座標 · 円筒投影\n中心の赤経 {:.3}°　赤緯 {:+.3}°\nHIP恒星 {} 件　星座 {} 件",
                self.sky.longitude,
                self.sky.latitude,
                data.stars.len(),
                data.constellations.len(),
            ),
            View::Horizon => format!(
                "地平座標 · 円筒投影 · 大気差補正なし\n観測地の緯度 {:+.2}°　東経 {:+.2}°\n中心方位 {:.3}°　高度 {:+.3}°　視野 {:.6}°",
                self.latitude,
                self.longitude,
                self.horizon.longitude,
                self.horizon.latitude,
                self.horizon_fov(),
            ),
            View::Solar => format!(
                "太陽中心 · J2000 黄道座標 · 透視投影\nカメラ距離 {:.8} AU　視野 {:.6}°",
                self.solar.camera.distance, self.solar.camera.fov,
            ),
            View::Surface => {
                let Some(surface) = &self.surface else {
                    return self.error.as_deref().unwrap_or("地表データがありません").to_owned();
                };
                format!(
                    "{}の局所地形 · 地表面の標高\n緯度 {:+.2}°　東経 {:+.2}°　中心標高 {:.2} m",
                    solar::NAMES[surface.body], surface.lat, surface.lon, surface.central_height,
                )
            }
        };
        if self.view == View::Solar {
            for note in self.solar.render_warnings() {
                description.push('\n');
                description.push_str(note);
            }
        } else if matches!(self.view, View::Sky | View::Horizon) {
            for note in &data.layers.warnings {
                description.push('\n');
                description.push_str(note);
            }
        }
        description
    }
    pub(super) fn render_info_panel(&mut self, ctx: &egui::Context) {
        if self.show_render_info {
            let mut open = true;
            egui::Window::new("描画の情報")
                .open(&mut open)
                .vscroll(true)
                .show(ctx, |ui| {
                    ui.label(self.render_description());
                });
            self.show_render_info = open;
        }
    }
}
