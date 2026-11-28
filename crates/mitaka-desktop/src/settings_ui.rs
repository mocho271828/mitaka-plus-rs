use crate::{App, J2000, UNIX_EPOCH_JD};
use chrono::Utc;
use eframe::egui;

use crate::layers::catalog::decode;

pub(super) struct ObserverInput {
    pub(super) latitude: f64,
    pub(super) longitude: f64,
    pub(super) id: Vec<u8>,
}
impl ObserverInput {
    fn panel(&mut self, ui: &mut egui::Ui, data: Option<&crate::catalog::SkyData>) {
        if let Some(data) = data {
            let title = data
                .layers
                .places
                .places
                .iter()
                .find(|p| p.id == self.id)
                .map(|p| decode(&p.name))
                .unwrap_or("緯度・経度を入力".into());
            egui::ComboBox::from_label("観測地点")
                .selected_text(title)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.id, vec![], "緯度・経度を入力");
                    for place in &data.layers.places.places {
                        let row = format!("{}  ({})", decode(&place.name), decode(&place.id));
                        if ui
                            .add_enabled(
                                place.earth(),
                                egui::SelectableLabel::new(self.id == place.id, row),
                            )
                            .clicked()
                        {
                            self.id = place.id.clone();
                            self.latitude = place.latitude;
                            self.longitude = place.longitude_signed();
                        }
                    }
                });
        }
    }
}

pub(super) fn magnitude_slider(
    ui: &mut egui::Ui,
    current: &mut f32,
    data: Option<&crate::catalog::SkyData>,
) -> egui::Response {
    let max = data.map_or(9., |data| data.magnitude_max(ui.ctx()));
    ui.add(
        egui::Slider::new(current, -1.5..=max)
            .clamping(egui::SliderClamping::Edits)
            .text("V 等級上限"),
    )
}

impl App {
    pub(super) fn submit_julian_input(&mut self) {
        let result = self
            .jd_input
            .trim()
            .parse::<f64>()
            .map_err(|_| "JD は数値で指定してください".to_owned())
            .and_then(|jd| self.apply_date(jd));
        match result {
            Ok(()) => self.playback.stop(),
            Err(message) => {
                self.jd_input = format!("{:.6}", self.jd);
                self.error = Some(message);
            }
        }
    }

    pub(super) fn apply_observer_input(&mut self) -> Result<(), &'static str> {
        let data = self.data.as_ref().ok_or("先に天文データを開いてください")?;
        let draft = self
            .observer_input
            .as_ref()
            .ok_or("観測地点を入力してください")?;
        self.motion.cancel_place();
        if !(-90. ..=90.).contains(&draft.latitude) || !(-180. ..=180.).contains(&draft.longitude) {
            return Err("観測地点の緯度・東経が範囲外です");
        }
        if !draft.id.is_empty()
            && !data
                .layers
                .places
                .places
                .iter()
                .any(|p| p.id == draft.id && p.earth())
        {
            return Err("地球上の登録地点を選択してください");
        }
        self.latitude = draft.latitude;
        self.longitude = draft.longitude;
        self.options.layers.observer.clone_from(&draft.id);
        self.view = crate::projection::View::Horizon;
        self.place_settings = false;
        self.observer_input = None;
        Ok(())
    }

    pub(super) fn settings_windows(&mut self, ctx: &egui::Context) {
        let mut open = self.time_settings;
        egui::Window::new("日時設定")
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("UTC");
                    ui.text_edit_singleline(&mut self.utc);
                    if ui.button("適用").clicked() {
                        if let Some(jd) = crate::parse_utc(&self.utc) {
                            self.set_date(jd);
                        } else {
                            self.error =
                                Some("UTC は YYYY-MM-DD HH:MM:SS で指定してください".into());
                        }
                    }
                });
                ui.add_enabled_ui(self.data.is_some() && !self.playback.is_running(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label("JD");
                        let entry = ui.text_edit_singleline(&mut self.jd_input);
                        let enter =
                            entry.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ui.button("JDを適用").clicked() || enter {
                            self.submit_julian_input();
                        }
                    });
                });
                ui.horizontal(|ui| {
                    if ui.button("前日").clicked() {
                        self.set_date(self.jd - 1.);
                    }
                    if ui.button("翌日").clicked() {
                        self.set_date(self.jd + 1.);
                    }
                    if ui.button("現在").clicked() {
                        self.set_date(UNIX_EPOCH_JD + Utc::now().timestamp() as f64 / 86400.);
                    }
                    if ui.button("J2000").clicked() {
                        self.set_date(J2000);
                    }
                });
                ui.separator();
                self.clock_controls(ui);
            });
        self.time_settings = open;
        let mut open = self.place_settings;
        let mut apply = false;
        egui::Window::new("観測地設定")
            .open(&mut open)
            .show(ctx, |ui| {
                let draft = self.observer_input.get_or_insert_with(|| ObserverInput {
                    latitude: self.latitude,
                    longitude: self.longitude,
                    id: self.options.layers.observer.clone(),
                });
                let lat =
                    ui.add(egui::Slider::new(&mut draft.latitude, -90. ..=90.).text("緯度 °"));
                let lon =
                    ui.add(egui::Slider::new(&mut draft.longitude, -180. ..=180.).text("東経 °"));
                if lat.changed() || lon.changed() {
                    draft.id.clear();
                }
                draft.panel(ui, self.data.as_ref());
                apply = ui
                    .add_enabled(self.data.is_some(), egui::Button::new("観測地を適用"))
                    .clicked();
            });
        self.place_settings = open;
        if apply {
            if let Err(e) = self.apply_observer_input() {
                self.error = Some(e.to_owned());
            }
        }
        if !self.place_settings {
            self.observer_input = None;
        }
        let mut open = self.settings;
        egui::Window::new("表示設定")
            .open(&mut open)
            .show(ctx, |ui| {
                self.solar.layers.panel(ui);
                let mut mode = self.terrain_amplification;
                egui::ComboBox::from_label("地形の起伏倍率")
                    .selected_text(format!("×{}", mode.factor()))
                    .show_ui(ui, |ui| {
                        for value in mitaka_core::terrain::Amplification::ALL {
                            ui.selectable_value(&mut mode, value, format!("×{}", value.factor()));
                        }
                    });
                if let Err(e) = self.set_terrain_mode(mode) {
                    self.error = Some(e.to_string());
                }
                self.picking.ui(ui);
                self.objects.display.ui(ui);
                self.options.layers.ui(ui, self.data.as_ref());
                magnitude_slider(ui, &mut self.options.magnitude, self.data.as_ref());
                ui.checkbox(&mut self.options.lines, "星座線");
                ui.checkbox(&mut self.options.labels, "星座略号");
                if let Some(data) = &self.data {
                    ui.label(format!(
                        "{}\n恒星 {} 件・星座 {} 件",
                        data.root.display(),
                        data.stars.len(),
                        data.constellations.len()
                    ));
                }
            });
        self.settings = open;
    }
}
