//! Wryの固定ページが報告するHTMLMediaElementの状態と、親が発行した型付き操作。
use serde_json::{json, Value};
use std::{collections::VecDeque, sync::Mutex};
#[derive(Default)]
pub struct Control {
    pub frames: Option<crate::frames::Frames>,
    state: Mutex<Inner>,
}
#[derive(Default)]
struct Inner {
    seconds: f64,
    duration: Option<f64>,
    playing: bool,
    ready: u8,
    queue: VecDeque<String>,
    reported: bool,
    failure: Option<&'static str>,
}
impl Control {
    pub fn new(frames: Option<crate::frames::Frames>) -> Self {
        Self {
            frames,
            ..Default::default()
        }
    }
    pub fn native(&self, v: &Value) -> Result<Value, &'static str> {
        let mut c = self.state.lock().map_err(|_| "control lock")?;
        if let Some(reason) = c.failure {
            return Err(reason);
        }
        let op = v["op"].as_str().ok_or("missing operation")?;
        let range = c.duration.and_then(|dur| self.frames?.verified(dur));
        if op != "status" {
            if !c.reported || c.ready == 0 {
                return Err("media is not ready");
            }
            let command = match op {
                "play" | "pause" => op.into(),
                "frame" => {
                    let (rate, total) =
                        range.ok_or("verified frame count unavailable for this media")?;
                    let n = v["frame"]
                        .as_f64()
                        .filter(|n| n.is_finite() && *n >= 0. && *n <= f64::from(total))
                        .ok_or("invalid frame index")?;
                    format!("seek {}", n.floor() / rate)
                }
                "seek" => {
                    let n = v["seconds"]
                        .as_f64()
                        .filter(|n| n.is_finite() && *n >= 0.)
                        .ok_or("invalid seek")?;
                    let total = c.duration.ok_or("media duration unavailable")?;
                    format!("seek {}", n.min(total))
                }
                _ => return Err("unsupported player command"),
            };
            if c.queue.len() >= 16 {
                return Err("media control queue is full");
            }
            c.queue.push_back(command);
        }
        Ok(json!({
            "ok": true,
            "reported": c.reported,
            "seconds": c.seconds,
            "duration": c.duration,
            "playing": c.playing,
            "ready": c.ready,
            "frame": range.map(|(rate, total)| (c.seconds * rate + 1e-7).floor().clamp(0., f64::from(total)) as u32),
            "frameLength": range.map(|(_, len)| len),
        }))
    }
    pub fn sync(&self, text: &str) -> Result<String, &'static str> {
        let mut fields = text.split_ascii_whitespace();
        let num = |f: Option<&str>| {
            f.and_then(|f| f.parse::<f64>().ok())
                .filter(|v| v.is_finite())
        };
        let elapsed = num(fields.next())
            .filter(|v| *v >= 0.)
            .ok_or("invalid media time")?;
        let duration = num(fields.next()).ok_or("invalid duration")?;
        let playing = match fields.next() {
            Some("1") => true,
            Some("0") => false,
            _ => return Err("invalid state"),
        };
        let ready = fields
            .next()
            .and_then(|n| n.parse::<u8>().ok())
            .filter(|v| *v <= 4)
            .ok_or("invalid readiness")?;
        // HTMLMediaElementの標準エラーコードを親の表示用に訳す。readyState=0だけでは失敗としない。
        let failure = match fields.next() {
            Some("0") => None,
            Some("1") => Some("再生できません: 読み込みが中断されました"),
            Some("2") => Some("再生できません: メディアの読み取りに失敗しました"),
            Some("3") => Some("再生できません: メディアをデコードできません"),
            Some("4") => Some("再生できません: 形式またはコーデックが未対応です"),
            _ => return Err("invalid media error code"),
        };
        if fields.next().is_some() {
            return Err("unexpected report");
        }
        let mut c = self.state.lock().map_err(|_| "control lock")?;
        if let Some(reason) = failure {
            c.failure = Some(reason);
            c.queue.clear();
            return Ok(String::new());
        }
        c.seconds = elapsed;
        c.duration = (duration >= 0.).then_some(duration);
        c.playing = playing;
        c.ready = ready;
        c.reported = true;
        Ok(c.queue.pop_front().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decoder_failure_belongs_to_the_selected_player() {
        let old = Control::new(None);
        let status = json!({"op":"status"});
        old.sync("0 -1 0 0 0").unwrap();
        assert_eq!(old.native(&status).unwrap()["ready"], 0);
        old.sync("0 -1 0 0 3").unwrap();
        assert_eq!(
            old.native(&status).unwrap_err(),
            "再生できません: メディアをデコードできません"
        );
        let next = Control::new(None);
        next.sync("1 6 1 4 0").unwrap();
        old.sync("0 -1 0 0 4").unwrap();
        assert_eq!(next.native(&status).unwrap()["playing"], true);
    }
}
