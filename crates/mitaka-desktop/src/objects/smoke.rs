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

pub(crate) fn check_deep_sky_details(app: &mut App, ctx: &egui::Context) -> std::io::Result<()> {
    use super::Catalog;
    use std::rc::Rc;
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let mut ngc = vec![];
    for (number, is_ngc, magnitude, photo) in
        [(100i16, 1, 7.5f32, 0), (101, 0, 8.5, 1), (102, 1, 0., 0)]
    {
        ngc.extend(number.to_le_bytes());
        ngc.push(is_ngc);
        ngc.extend(75f32.to_le_bytes());
        ngc.extend((-12f32).to_le_bytes());
        ngc.push(0);
        ngc.extend(3.5f32.to_le_bytes());
        ngc.extend(magnitude.to_le_bytes());
        ngc.push(photo);
    }
    std::fs::write(root.join("ngc.dat"), ngc)?;
    for file in ["SDSS_GAL.dat", "SDSS_QSO.dat"] {
        let raw: Vec<_> = [75f32, -12., 500., 0.5]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        std::fs::write(root.join(file), raw)?;
    }
    let ui_ctx = egui::Context::default();
    app.view = View::Sky;
    app.execute(crate::commands::Command::Info, ctx);
    let draw = |app: &mut App| {
        ui_ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200., 800.),
                )),
                ..Default::default()
            },
            |ctx| app.panels(ctx),
        )
    };
    draw(app);
    for (kind, index, title, fields) in [
        (Kind::Ngc, 0, "NGC 100", ["V 等級 7.50", "視直径 3.50"]),
        (Kind::Ngc, 1, "IC 101", ["写真 等級 8.50", "視直径 3.50"]),
        (Kind::Ngc, 2, "NGC 102", ["等級未記載", "視直径 3.50"]),
        (
            Kind::Galaxies,
            0,
            "SDSS 銀河 #1",
            ["500.00000 pc", "eClass 0.50000"],
        ),
        (
            Kind::Quasars,
            0,
            "SDSS クエーサー #1",
            ["500.00000 pc", "z 0.50000"],
        ),
    ] {
        let catalog = Rc::new(Catalog::load(kind, root)?);
        app.objects.select_scene(kind, index, catalog, false);
        app.objects.focus_next = true;
        app.object_panels(ctx);
        let output = draw(app);
        let details = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(text) if text.galley.text().starts_with(title) => {
                    Some(text.galley.text())
                }
                _ => None,
            })
            .unwrap_or_default();
        for text in [title, "赤経 75.", "赤緯 -12.", fields[0], fields[1]] {
            if !details.contains(text) {
                return Err(std::io::Error::other(format!(
                    "選択天体の情報に {text} がありません: {details}"
                )));
            }
        }
    }
    let hip = app.data.as_ref().unwrap().stars[0].hip;
    app.query = hip.to_string();
    app.search_star();
    let shows = |app: &mut App, needles: &[&str]| {
        draw(app).shapes.iter().any(|s| {
            matches!(&s.shape, egui::Shape::Text(t)
            if needles.iter().all(|v| t.galley.text().contains(v)))
        })
    };
    if app.selected != Some(hip)
        || app.objects.chart_details(app.jd).is_some()
        || !shows(app, &[&format!("HIP {hip}"), "V 等級"])
    {
        return Err(std::io::Error::other(
            "恒星の選択後に深宇宙天体の情報が残りました",
        ));
    }
    app.selected = None;
    if !shows(app, &["恒星をクリック"]) {
        return Err(std::io::Error::other("未選択の案内を表示できません"));
    }
    app.objects
        .inspect(app.data.as_ref().unwrap(), Kind::Planets, "Earth")?;
    app.object_panels(ctx);
    app.info = false;
    app.execute(crate::commands::Command::Info, ctx);
    if app.view != View::Solar
        || !shows(
            app,
            &["地球", "太陽から", "黄道 X", "黄道 Y", "黄道 Z", "表面画像"],
        )
    {
        return Err(std::io::Error::other(
            "太陽系で地球の選択情報を表示できません",
        ));
    }
    app.solar.sky_selection = Some(crate::solar::sky::Selection::Star(hip));
    if !shows(app, &[&format!("HIP {hip}")]) {
        return Err(std::io::Error::other(
            "太陽系で恒星の選択情報を表示できません",
        ));
    }
    app.camera_action(
        3,
        &serde_json::json!({"text":"Planet.Mars", "number":0, "duration":0}),
        ctx,
    )
    .map_err(std::io::Error::other)?;
    if !shows(app, &["火星", "太陽から"]) {
        return Err(std::io::Error::other(
            "Luaで選択した火星の情報が表示されません",
        ));
    }
    app.info = false;
    Ok(())
}
