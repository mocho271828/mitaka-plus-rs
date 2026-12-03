//! 移植元は native/gui/src/{playback_clock,plus_time_step,calendar_time}.cpp。
use super::{utc_date, App, UNIX_EPOCH_JD};
use chrono::{Datelike, Months, NaiveDate, Utc};
use eframe::egui;
use std::time::{Duration, Instant};

const RATES: [f64; 6] = [1., 60., 3600., 86400., 864000., 2592000.];
const DAYS: [f64; 12] = [
    1. / 86400.,
    10. / 86400.,
    60. / 86400.,
    600. / 86400.,
    1. / 24.,
    1.,
    7.,
    31.,
    365.,
    3650.,
    36500.,
    0.,
];
const LABELS: [&str; 12] = [
    "1秒", "10秒", "1分", "10分", "1時間", "1日", "1週間", "1か月", "1年", "10年", "100年", "任意",
];

fn validate_plus_rate(jd: f64, bounds: [f64; 2], days_per_second: f64) -> Result<(), String> {
    if !(days_per_second * 86400.).is_finite() {
        return Err("再生速度の範囲外です".into());
    }
    if (days_per_second > 0. && jd >= bounds[1]) || (days_per_second < 0. && jd <= bounds[0]) {
        return Err("暦表の端からこの向きへ再生できません".into());
    }
    Ok(())
}

struct Clock {
    jd: f64,
    anchor: Instant,
    last: Instant,
    days_per_second: f64,
}

struct TimeAnimation {
    start: Instant,
    last: Instant,
    from: f64,
    to: f64,
    seconds: f64,
    smooth: bool,
}
impl TimeAnimation {
    fn sample(&self, now: Instant) -> (f64, bool) {
        let elapsed = now.saturating_duration_since(self.start).as_secs_f64();
        if self.seconds <= 0. || elapsed >= self.seconds {
            return (self.to, elapsed > self.seconds);
        }
        let t = elapsed / self.seconds;
        let weight = if self.smooth {
            (1. - (std::f64::consts::PI * t).cos()) * 0.5
        } else {
            t
        };
        (self.from + weight * (self.to - self.from), false)
    }
}

pub(super) struct Playback {
    animation: Option<TimeAnimation>,
    clock: Option<Clock>,
    pub realtime: bool,
    pub show: bool,
    pub rate: f64,
    pub plus_step: usize,
    pub plus_value: f64,
    pub plus_speed: i32,
    pub gui_step: usize,
    pub seconds: u32,
    pub offset: i32,
    month: Option<NaiveDate>,
    local_entry: Option<String>,
}
impl Default for Playback {
    fn default() -> Self {
        Self {
            clock: None,
            animation: None,
            realtime: false,
            show: true,
            rate: 3600.,
            plus_step: 4,
            plus_value: DAYS[4],
            plus_speed: 0,
            gui_step: 3,
            seconds: 3600,
            offset: 0,
            month: None,
            local_entry: None,
        }
    }
}
impl Playback {
    pub(super) fn is_running(&self) -> bool {
        self.clock.is_some() || self.animation.is_some() || self.realtime
    }
    pub(super) fn stop(&mut self) {
        self.clock = None;
        self.animation = None;
        self.realtime = false;
        self.plus_speed = 0;
    }
    fn start(&mut self, jd: f64, rate: f64) {
        self.realtime = false;
        let now = Instant::now();
        self.clock = (rate != 0. || self.plus_speed != 0).then_some(Clock {
            jd,
            anchor: now,
            last: now,
            days_per_second: rate,
        });
    }
    fn play_native(&mut self, jd: f64, direction: f64) {
        self.stop();
        self.rate = self.rate.abs().copysign(direction);
        self.start(jd, self.rate / 86400.);
    }
    fn set_native_magnitude(&mut self, jd: f64, magnitude: f64) {
        let resume = self.clock.is_some() && self.animation.is_none();
        self.stop();
        self.rate = magnitude.copysign(self.rate);
        if resume {
            self.start(jd, self.rate / 86400.);
        }
    }
    fn set_tracking(&mut self, enabled: bool) {
        if self.realtime != enabled {
            self.stop();
            self.realtime = enabled;
        }
    }

    fn set_plus_step(
        &mut self,
        jd: f64,
        bounds: [f64; 2],
        step: usize,
        value: f64,
    ) -> Result<(), String> {
        let rate = value * f64::from(self.plus_speed);
        validate_plus_rate(jd, bounds, rate)?;
        self.plus_step = step;
        self.plus_value = value;
        // 通常再生・時計追従・日時補間の間もPlusのステップを設定できる。
        if self.plus_speed != 0 {
            self.start(jd, rate);
        }
        Ok(())
    }
    fn reanchor(&mut self, now: Instant, jd: f64, bounds: [f64; 2]) {
        if let Some(clock) = &mut self.clock {
            if (clock.days_per_second > 0. && jd >= bounds[1])
                || (clock.days_per_second < 0. && jd <= bounds[0])
            {
                self.stop();
            } else {
                clock.jd = jd;
                clock.anchor = now;
                clock.last = now;
            }
        }
    }
    fn sample(&mut self, now: Instant, bounds: [f64; 2]) -> Option<f64> {
        if let Some(animation) = &mut self.animation {
            if now
                .checked_duration_since(animation.last)
                .is_none_or(|d| d > Duration::from_secs(1))
            {
                self.stop();
                return None;
            }
            animation.last = now;
            let (jd, done) = animation.sample(now);
            if done {
                self.animation = None;
            }
            self.reanchor(now, jd, bounds);
            return Some(jd);
        }
        let c = self.clock.as_mut()?;
        if now
            .checked_duration_since(c.last)
            .is_none_or(|d| d > Duration::from_secs(1))
        {
            self.stop();
            return None;
        }
        c.last = now;
        let jd = now
            .duration_since(c.anchor)
            .as_secs_f64()
            .mul_add(c.days_per_second, c.jd);
        let bounded = jd.clamp(bounds[0], bounds[1]);
        if (c.days_per_second > 0. && jd >= bounds[1])
            || (c.days_per_second < 0. && jd <= bounds[0])
        {
            self.stop()
        }
        Some(bounded)
    }
}

fn stepped(
    jd: f64,
    step: usize,
    custom: f64,
    sign: i32,
    offset: i32,
    rollover: bool,
) -> Result<f64, String> {
    let step_days = *DAYS.get(step).ok_or("日時ステップの範囲外です")?;
    if !(7..=10).contains(&step) {
        return Ok(jd + f64::from(sign) * if step == 11 { custom } else { step_days });
    }
    let offset_days = f64::from(offset) / 1440.;
    let local =
        mitaka_core::astronomy::gregorian_date_time(jd + offset_days).map_err(|e| e.to_string())?;
    let dt = NaiveDate::from_ymd_opt(local.year, local.month.into(), local.day.into())
        .ok_or("暦の範囲外です")?;
    let months = Months::new([1, 12, 120, 1200][step - 7]);
    let base = if rollover {
        dt.with_day(1).ok_or("月初を求められません")?
    } else {
        dt
    };
    let moved = if sign > 0 {
        base.checked_add_months(months)
    } else {
        base.checked_sub_months(months)
    }
    .ok_or("暦の範囲外です")?;
    Ok(jd + (moved - base).num_days() as f64)
}

impl App {
    pub(super) fn apply_local_date(&mut self, text: &str) -> Result<(), String> {
        let local = super::parse_utc(text).ok_or("年月日と時分秒を入力してください（小数秒可）")?;
        self.apply_date(local - f64::from(self.playback.offset) / 1440.)?;
        self.playback.stop();
        self.playback.local_entry = None;
        Ok(())
    }
    pub(super) fn apply_date(&mut self, jd: f64) -> Result<(), String> {
        super::update_observation_date(
            &mut self.jd,
            &mut self.utc,
            jd,
            self.data.as_ref().map(|data| data.date_range),
        )
        .map_err(str::to_owned)?;
        self.jd_input = format!("{jd:.6}");
        Ok(())
    }
    pub(super) fn animate_time(&mut self, msg: &serde_json::Value) -> Result<(), String> {
        let target = msg["target"].as_f64().ok_or("無効な日時です")?;
        let seconds = msg["duration"].as_f64().ok_or("補間時間が必要です")?;
        let smooth = msg["smooth"].as_bool().ok_or("補間曲線が必要です")?;
        let numeric = msg["numeric"].as_bool().ok_or("日時の形式が必要です")?;
        mitaka_core::astronomy::gregorian_date_time(target).map_err(|e| e.to_string())?;
        if let Some(data) = &self.data {
            data.validate_date(target).map_err(|e| e.to_string())?;
        }
        if numeric && target == self.jd {
            return Ok(());
        }
        self.playback.realtime = false;
        let now = Instant::now();
        if seconds <= 0. {
            self.apply_date(target)?;
            self.playback.animation = None;
            self.playback.reanchor(now, target, self.date_bounds());
            return Ok(());
        }
        self.playback.animation = Some(TimeAnimation {
            start: now,
            last: now,
            from: self.jd,
            to: target,
            seconds,
            smooth,
        });
        Ok(())
    }
    fn date_bounds(&self) -> [f64; 2] {
        self.data
            .as_ref()
            .map_or([37.5, 5373484.49], |d| d.date_range)
    }
    pub(super) fn clock_frame(&mut self, ctx: &egui::Context) {
        let bounds = self.date_bounds();
        let p = &mut self.playback;
        if !p.realtime && p.clock.is_none() && p.animation.is_none() {
            return;
        }
        let jd = if p.realtime {
            Some(UNIX_EPOCH_JD + Utc::now().timestamp_millis() as f64 / 86400000.)
        } else {
            p.sample(Instant::now(), bounds)
        };
        if let Some(jd) = jd {
            if let Err(e) = self.apply_date(jd) {
                self.playback.stop();
                self.error = Some(e);
                return;
            }
        }
        ctx.request_repaint_after(Duration::from_millis(33));
    }

    fn date_step(&mut self, plus: bool, sign: i32) -> Result<(), String> {
        let p = &self.playback;
        let jd = if plus {
            stepped(self.jd, p.plus_step, p.plus_value, sign, 0, true)?
        } else {
            stepped(
                self.jd,
                p.gui_step + 1,
                f64::from(p.seconds) / 86400.,
                sign,
                p.offset,
                false,
            )?
        };
        self.apply_date(jd)?;
        self.playback.stop();
        Ok(())
    }
    fn set_realtime(&mut self, enabled: bool) -> Result<(), String> {
        if enabled && !self.playback.realtime {
            let current = UNIX_EPOCH_JD + Utc::now().timestamp_millis() as f64 / 86400000.;
            self.apply_date(current)?;
        }
        self.playback.set_tracking(enabled);
        Ok(())
    }
    pub(super) fn time_action(&mut self, kind: u64, msg: &serde_json::Value) -> Result<(), String> {
        let n = || msg["number"].as_f64().ok_or("数値が必要です");
        let enabled = || msg["enabled"].as_bool().ok_or("真偽値が必要です");
        let bounds = self.date_bounds();
        let p = &mut self.playback;
        match kind {
            0 => {
                let jd = n()?;
                self.apply_date(jd)?;
                self.playback.stop();
                return Ok(());
            }
            2 => {
                p.stop();
                return Ok(());
            }
            19 => return self.set_realtime(enabled()?),
            20 => {
                p.show = enabled()?;
                return Ok(());
            }
            72 => {
                let v = n()?;
                if v.fract() != 0. || !(0. ..12.).contains(&v) {
                    return Err("不正な日時ステップです".into());
                }
                let step = v as usize;
                return p.set_plus_step(self.jd, bounds, step, DAYS[step]);
            }
            73 => {
                let v = n()?;
                return p.set_plus_step(self.jd, bounds, 11, v);
            }
            74 => {
                let v = n()?.trunc();
                if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&v) {
                    return Err("再生速度の範囲外です".into());
                }
                validate_plus_rate(self.jd, bounds, v * p.plus_value)?;
                p.plus_speed = v as i32;
            }
            75 => {
                return p.set_plus_step(
                    self.jd,
                    bounds,
                    p.plus_step.saturating_sub(1),
                    p.plus_value,
                )
            }
            76 => return p.set_plus_step(self.jd, bounds, (p.plus_step + 1).min(9), p.plus_value),
            77 | 78 => return self.date_step(true, if kind == 77 { 1 } else { -1 }),
            _ => return Err("未対応の時刻操作です".into()),
        }
        p.start(self.jd, p.plus_value * f64::from(p.plus_speed));
        Ok(())
    }
    pub(super) fn check_saved_rate(&mut self) -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("direction.json");
        let initial = self.playback.rate;
        for (sign, magnitude) in [(-1., 3600.), (-1., 60.), (1., 3600.)] {
            self.playback.play_native(self.jd, sign);
            self.playback.set_native_magnitude(self.jd, magnitude);
            self.save_session(&path)?;
            self.restore_session(&path)?;
            if self.playback.rate != sign * magnitude
                || self.playback.is_running()
                || self.playback.plus_speed != 0
            {
                return Err(std::io::Error::other(
                    "v9の再生方向または停止状態が一致しません",
                ));
            }
        }
        self.playback.rate = initial;
        self.save_session(&path)?;
        let before = std::fs::read(&path)?;
        let mut invalid: serde_json::Value = serde_json::from_slice(&before)?;
        invalid["plus_time"] = serde_json::json!({"step":11,"speed":1,"value_days":1e304});
        std::fs::write(&path, serde_json::to_vec(&invalid)?)?;
        if self.restore_session(&path).is_ok() {
            return Err(std::io::Error::other("換算速度が範囲外のv9を受理しました"));
        }
        self.save_session(&path)?;
        if std::fs::read(&path)? != before {
            return Err(std::io::Error::other(
                "v9の復元失敗後に表示状態が変わりました",
            ));
        }
        Ok(())
    }
    pub(super) fn clock_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (label, sign) in [("逆再生", -1.), ("順再生", 1.)] {
                if ui.button(label).clicked() {
                    self.playback.play_native(self.jd, sign);
                }
            }
            if ui.button("停止").clicked() {
                self.playback.stop();
            }
            egui::ComboBox::from_id_salt("rate")
                .selected_text(format!("{}倍", self.playback.rate.abs()))
                .show_ui(ui, |ui| {
                    for rate in RATES {
                        if ui
                            .selectable_label(self.playback.rate.abs() == rate, format!("{rate}倍"))
                            .clicked()
                        {
                            self.playback.set_native_magnitude(self.jd, rate);
                        }
                    }
                });
            let mut realtime = self.playback.realtime;
            if ui.checkbox(&mut realtime, "現在時刻に同期").changed() {
                if let Err(e) = self.set_realtime(realtime) {
                    self.error = Some(e);
                }
            }
        });
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("date step")
                .selected_text(LABELS[self.playback.gui_step + 1])
                .show_ui(ui, |ui| {
                    for (i, label) in LABELS[1..].iter().enumerate() {
                        ui.selectable_value(&mut self.playback.gui_step, i, *label);
                    }
                });
            if self.playback.gui_step == 10 {
                ui.add(
                    egui::DragValue::new(&mut self.playback.seconds)
                        .range(1..=2592000)
                        .suffix("秒"),
                );
            }
            for (label, sign) in [("前へ", -1), ("次へ", 1)] {
                if ui.button(label).clicked() {
                    if let Err(e) = self.date_step(false, sign) {
                        self.error = Some(e)
                    }
                }
            }
        });
        ui.collapsing("カレンダー", |ui| {
            ui.horizontal(|ui| {
                ui.label("UTC オフセット");
                ui.add(
                    egui::DragValue::new(&mut self.playback.offset)
                        .range(-840..=840)
                        .suffix("分"),
                );
            });
            let zone = &mut self.session.0["plus_time_zone"];
            let mut explicit = !zone.is_null();
            if ui.checkbox(&mut explicit, "Lua の地方時差を指定").changed() {
                *zone = if explicit {
                    serde_json::json!({"seconds_west_utc": -self.playback.offset*60})
                } else {
                    serde_json::Value::Null
                };
            }
            if let Some(mut west) = zone["seconds_west_utc"].as_i64() {
                if ui
                    .add(
                        egui::DragValue::new(&mut west)
                            .range(i32::MIN as i64..=i32::MAX as i64)
                            .prefix("UTC より西へ ")
                            .suffix(" 秒"),
                    )
                    .changed()
                {
                    zone["seconds_west_utc"] = west.into();
                }
            }
            let offset = f64::from(self.playback.offset) / 1440.;
            let Some(local) = utc_date(self.jd + offset) else {
                return;
            };
            ui.horizontal(|ui| {
                ui.label("固定時差での日時");
                let mut input = self
                    .playback
                    .local_entry
                    .clone()
                    .unwrap_or_else(|| super::calendar_text(local));
                let entry = ui.text_edit_singleline(&mut input);
                if entry.changed() {
                    self.playback.local_entry = Some(input.clone());
                }
                let enter = entry.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button("現地日時を適用").clicked() || enter {
                    if let Err(message) = self.apply_local_date(&input) {
                        self.error = Some(message);
                    }
                }
            });
            let month = self
                .playback
                .month
                .unwrap_or(local.date_naive())
                .with_day(1)
                .unwrap();
            ui.horizontal(|ui| {
                if ui.small_button("◀").clicked() {
                    self.playback.month = month.checked_sub_months(Months::new(1));
                }
                ui.label(month.format("%Y年%m月").to_string());
                if ui.small_button("▶").clicked() {
                    self.playback.month = month.checked_add_months(Months::new(1));
                }
            });
            egui::Grid::new("month").show(ui, |ui| {
                for name in ["日", "月", "火", "水", "木", "金", "土"] {
                    ui.label(name);
                }
                ui.end_row();
                let start = month.weekday().num_days_from_sunday() as i32;
                for slot in 0..42 {
                    let day = slot - start + 1;
                    if let Some(date) = month.with_day(day as u32) {
                        if ui
                            .selectable_label(date == local.date_naive(), day.to_string())
                            .clicked()
                        {
                            let days = (date - local.date_naive()).num_days();
                            self.set_date(self.jd + days as f64);
                            self.playback.local_entry = None;
                        }
                    } else {
                        ui.label("");
                    }
                    if slot % 7 == 6 {
                        ui.end_row();
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plus_rate_checks_the_direction_before_mutating_the_step() {
        let bounds = [100., 120.];
        for (jd, sign) in [(100., 1.), (120., -1.)] {
            let mut p = Playback {
                plus_speed: -2,
                ..Default::default()
            };
            p.set_plus_step(jd, bounds, 11, -sign).unwrap();
            assert!(p.set_plus_step(jd, bounds, 11, sign).is_err());
            assert_eq!(p.plus_value, -sign);
            assert_eq!(p.clock.unwrap().days_per_second, 2. * sign);
            assert!(validate_plus_rate(jd, bounds, 0.).is_ok());
        }
    }
    #[test]
    fn native_rate_preserves_direction_when_the_magnitude_changes() {
        let mut p = Playback::default();
        for direction in [-1., 1.] {
            p.play_native(100., direction);
            assert_eq!(p.rate, direction * 3600.);
            p.set_native_magnitude(100., 60.);
            let now = p.clock.as_ref().unwrap().anchor + Duration::from_millis(500);
            let jd = p.sample(now, [90., 110.]).unwrap();
            assert_eq!((jd - 100.).signum(), direction);
            assert_eq!(p.rate, 60. * direction);
            p.stop();
            p.set_native_magnitude(100., 3600.);
            assert_eq!(p.rate, 3600. * direction);
            assert!(!p.is_running());
        }
    }
    #[test]
    fn step_settings_leave_other_time_modes_running() {
        let mut p = Playback::default();
        p.start(100., -2.);
        let start = p.clock.as_ref().unwrap().anchor;
        p.set_tracking(false);
        p.set_plus_step(100., [90., 110.], 1, DAYS[1]).unwrap();
        assert_eq!(
            p.sample(start + Duration::from_millis(500), [90., 110.]),
            Some(99.)
        );
        p.set_tracking(true);
        p.set_plus_step(100., [90., 110.], 4, DAYS[4]).unwrap();
        assert!(p.realtime && p.clock.is_none());
        p.set_tracking(false);
        p.animation = Some(TimeAnimation {
            start,
            last: start,
            from: 100.,
            to: 110.,
            seconds: 5.,
            smooth: false,
        });
        p.set_plus_step(100., [90., 110.], 5, DAYS[5]).unwrap();
        assert!(p.animation.is_some());

        p.plus_speed = 2;
        p.set_plus_step(100., [90., 110.], 11, -1.).unwrap();
        assert_eq!(p.clock.as_ref().unwrap().days_per_second, -2.);
        assert!(p.set_plus_step(100., [90., 110.], 11, f64::MAX).is_err());
        assert_eq!(p.plus_value, -1.);
    }
    #[test]
    fn animation_preserves_endpoints_and_half_cosine() {
        let start = Instant::now();
        let a = TimeAnimation {
            start,
            last: start,
            from: 100.,
            to: 104.,
            seconds: 2.,
            smooth: true,
        };
        assert_eq!(a.sample(start), (100., false));
        assert!((a.sample(start + Duration::from_millis(500)).0 - 100.5857864376).abs() < 1e-8);
        assert_eq!(a.sample(start + Duration::from_secs(2)), (104., false));
        assert_eq!(a.sample(start + Duration::from_millis(2001)), (104., true));
    }
    #[test]
    fn animation_reanchors_signed_playback_and_keeps_stopped_clocks_stopped() {
        let begin = Instant::now();
        for (speed, rate) in [(2, 0.5), (-2, -0.5), (0, 1.), (0, 0.)] {
            let mut p = Playback {
                plus_speed: speed,
                ..Default::default()
            };
            p.start(100., rate);
            p.animation = Some(TimeAnimation {
                start: begin,
                last: begin,
                from: 100.,
                to: 104.,
                seconds: 0.5,
                smooth: false,
            });
            for (ms, expected) in [(250, 102.), (500, 104.), (750, 104.)] {
                assert_eq!(
                    p.sample(begin + Duration::from_millis(ms), [90., 110.]),
                    Some(expected)
                );
                assert_eq!(p.plus_speed, speed);
            }
            assert!(p.animation.is_none());
            assert_eq!(
                p.sample(begin + Duration::from_secs(1), [90., 110.]),
                (rate != 0.).then_some(104. + rate * 0.25)
            );
        }
    }
    #[test]
    fn clamps_gui_month_and_rolls_plus_month() {
        let jd = super::super::parse_utc("2024-01-31 12:00:00").unwrap();
        assert_eq!(stepped(jd, 7, 0., 1, 0, false).unwrap(), jd + 29.);
        assert_eq!(stepped(jd, 7, 0., 1, 0, true).unwrap(), jd + 31.);
    }
    #[test]
    fn fractional_calendar_steps_use_the_original_civil_day() {
        let near_midnight = |next: &str| super::super::parse_utc(next).unwrap() - 0.25 / 86400.;
        let jan = near_midnight("2024-02-01 00:00:00");
        assert_eq!(
            stepped(jan, 7, 0., 1, 0, true).unwrap(),
            near_midnight("2024-03-03 00:00:00")
        );
        assert_eq!(
            stepped(jan, 7, 0., 1, 0, false).unwrap(),
            near_midnight("2024-03-01 00:00:00")
        );
        let mar = near_midnight("2024-04-01 00:00:00");
        assert_eq!(
            stepped(mar, 7, 0., -1, 0, true).unwrap(),
            near_midnight("2024-03-03 00:00:00")
        );
        let leap = near_midnight("2024-03-01 00:00:00");
        assert_eq!(
            stepped(leap, 8, 0., 1, 0, true).unwrap(),
            near_midnight("2025-03-02 00:00:00")
        );
        assert_eq!(
            stepped(leap, 8, 0., 1, 0, false).unwrap(),
            near_midnight("2025-03-01 00:00:00")
        );
        // UTC+9 では既に3月1日なので、GUIの1か月送りは現地4月1日へ進む。
        assert_eq!(stepped(leap, 7, 0., 1, 540, false).unwrap(), leap + 31.);
    }

    #[test]
    fn clock_stops_on_sleep_and_at_range_edges() {
        let mut p = Playback::default();
        p.start(100., -1.);
        let anchor = p.clock.as_ref().unwrap().anchor;
        assert_eq!(
            p.sample(anchor + Duration::from_millis(500), [99.75, 101.]),
            Some(99.75)
        );
        assert!(p.clock.is_none());
        p.start(100., 1.);
        let a = p.clock.as_ref().unwrap().anchor;
        assert!(p.sample(a + Duration::from_secs(2), [0., 200.]).is_none());
        assert!(p.clock.is_none());
    }
}
