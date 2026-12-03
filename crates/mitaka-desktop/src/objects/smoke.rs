use super::Kind;
use crate::{projection::View, App};
use eframe::egui;

// 本番の egui 行とボタンへ別々に入力し、候補・選択・視点の三段階を確認する。
pub(crate) fn check_browser_selection(app: &mut App) -> std::io::Result<()> {
    let data = app.data.as_ref().unwrap();
    let star = &data.stars[data.by_hip.get(&32349).copied().unwrap_or(0)];
    let hip = star.hip;
    let coords = [f64::from(star.ra_deg), f64::from(star.dec_deg)];
    let query = format!("HIP {hip}");
    app.objects = Default::default();
    app.objects.open = true;
    app.objects.scope = Some(Kind::Stars);
    app.objects.query = hip.to_string();
    app.view = View::Sky;
    app.sky = Default::default();
    app.selected = None;
    let ctx = egui::Context::default();
    let frame = |app: &mut App, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200., 800.),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.object_panels(ctx),
        )
    };
    let click = |app: &mut App, label: &str| -> std::io::Result<()> {
        let timeout = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let pos = loop {
            let out = frame(app, vec![]);
            if let Some(pos) = out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().split(" · ").next() == Some(label) => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            }) {
                break pos;
            }
            if std::time::Instant::now() >= timeout {
                return Err(std::io::Error::other(format!(
                    "ブラウザに {label} がありません"
                )));
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        for pressed in [true, false] {
            frame(
                app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        Ok(())
    };
    let camera = |app: &App| [app.sky.longitude, app.sky.latitude, app.sky.zoom];
    let initial = camera(app);
    click(app, &query)?;
    if app.selected.is_some() || camera(app) != initial {
        return Err(std::io::Error::other(
            "候補行のクリックが選択または視点を変更しました",
        ));
    }
    click(app, "選択")?;
    if app.selected != Some(hip) || camera(app) != initial {
        return Err(std::io::Error::other("選択時に元の構図を保持できません"));
    }
    app.view = View::Horizon;
    click(app, "選択して中央に表示")?;
    let mut expected = crate::projection::Camera::default();
    expected.center(View::Sky, coords);
    if app.view != View::Sky
        || camera(app) != [expected.longitude, expected.latitude, expected.zoom]
    {
        return Err(std::io::Error::other("恒星を全天図の中央に表示できません"));
    }
    app.objects = Default::default();
    app.objects.open = true;
    app.objects.scope = Some(Kind::Planets);
    app.objects.query = "Earth".to_string();
    let distance = app.solar.camera.distance;
    click(app, "地球")?;
    if app.view != View::Sky || app.selected != Some(hip) {
        return Err(std::io::Error::other(
            "地球の候補行が恒星の選択を変更しました",
        ));
    }
    click(app, "選択")?;
    if app.view != View::Solar || app.solar.selected != 3 || app.solar.camera.distance != distance {
        return Err(std::io::Error::other(
            "地球の選択で太陽系の構図を維持できません",
        ));
    }
    Ok(())
}
