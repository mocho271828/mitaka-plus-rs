use eframe::egui;
use image::{DynamicImage, ImageFormat, RgbImage};
use std::{
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;

pub struct Request {
    tag: egui::UserData,
    region: Option<(egui::Rect, f32, Instant)>,
}

pub struct Snapshot(RgbImage);

impl Request {
    pub fn new() -> Self {
        Self {
            tag: egui::UserData::new(()),
            region: None,
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context, crop: egui::Rect) -> io::Result<Option<Snapshot>> {
        if let Some((crop, scale, issued)) = self.region {
            let image = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot {
                        viewport_id,
                        user_data,
                        image,
                    } if *viewport_id == egui::ViewportId::ROOT && *user_data == self.tag => {
                        Some(Arc::clone(image))
                    }
                    _ => None,
                })
            });
            if let Some(image) = image {
                return Snapshot::crop(&image, crop, scale).map(Some);
            }
            if issued.elapsed() >= Duration::from_secs(10) {
                return Err(io::Error::other("画面の画像を取得できませんでした"));
            }
        } else {
            let scale = ctx.pixels_per_point();
            if !crop.is_positive() || !crop.is_finite() || !scale.is_finite() || scale <= 0. {
                return Err(io::Error::other("保存する表示範囲がありません"));
            }
            self.region = Some((crop, scale, Instant::now()));
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(self.tag.clone()));
        }
        ctx.request_repaint_after(Duration::from_millis(80));
        Ok(None)
    }
}

pub fn output_path(candidate: &Path, data: &Path) -> io::Result<PathBuf> {
    let parent = candidate
        .parent()
        .ok_or_else(|| io::Error::other("出力先を確認できません"))?
        .canonicalize()?;
    let target = parent.join(
        candidate
            .file_name()
            .ok_or_else(|| io::Error::other("ファイル名が必要です"))?,
    );
    let existing = match target.canonicalize() {
        Ok(path) => path,
        Err(e) if e.kind() == io::ErrorKind::NotFound => target.clone(),
        Err(e) => return Err(e),
    };
    let data = data.canonicalize()?;
    for p in [&existing, &target] {
        if p.starts_with(&data)
            || p.ancestors().any(|a| {
                let ext = a.extension().and_then(|e| e.to_str()).unwrap_or("");
                let component = a.file_name().and_then(|v| v.to_str()).unwrap_or("");
                ext.eq_ignore_ascii_case("app")
                    || a.join("Contents/Info.plist").is_file()
                    || (a.join("data/hip.dat").is_file() && a.join("data/cf96.dat").is_file())
                    || (a.join("hip.dat").is_file() && a.join("cf96.dat").is_file())
                    || ((component.eq_ignore_ascii_case("official")
                        || component.eq_ignore_ascii_case("reference"))
                        && a.parent()
                            .and_then(Path::file_name)
                            .is_some_and(|s| s.eq_ignore_ascii_case("sources")))
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "原本またはアプリのディレクトリ内には保存できません",
            ));
        }
    }
    Ok(target)
}
pub fn save(
    image: &egui::ColorImage,
    path: &Path,
    root: &Path,
    crop: egui::Rect,
    scale: f32,
) -> io::Result<()> {
    Snapshot::crop(image, crop, scale)?.save_selected(root, || Some(path.to_owned()))
}

impl Snapshot {
    fn crop(image: &egui::ColorImage, crop: egui::Rect, scale: f32) -> io::Result<Self> {
        let x = (crop.left() * scale)
            .round()
            .clamp(0., image.width() as f32) as usize;
        let y = (crop.top() * scale)
            .round()
            .clamp(0., image.height() as f32) as usize;
        let right = (crop.right() * scale)
            .round()
            .clamp(x as f32, image.width() as f32) as usize;
        let bottom = (crop.bottom() * scale)
            .round()
            .clamp(y as f32, image.height() as f32) as usize;
        if x == right || y == bottom {
            return Err(io::Error::other("画像サイズが不正です"));
        }
        let mut bytes = Vec::with_capacity((right - x) * (bottom - y) * 3);
        for row in y..bottom {
            for pixel in &image.pixels[row * image.width() + x..row * image.width() + right] {
                bytes.extend_from_slice(&[pixel.r(), pixel.g(), pixel.b()]);
            }
        }
        let rgb = RgbImage::from_raw((right - x) as u32, (bottom - y) as u32, bytes)
            .ok_or_else(|| io::Error::other("RGB画像が不正です"))?;
        Ok(Self(rgb))
    }
    pub fn save_selected(
        self,
        root: &Path,
        choose: impl FnOnce() -> Option<PathBuf>,
    ) -> io::Result<()> {
        let Some(path) = choose() else { return Ok(()) };
        let path = output_path(&path, root)?;
        let format = ImageFormat::from_path(&path).map_err(io::Error::other)?;
        if !matches!(
            format,
            ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Bmp
        ) {
            return Err(io::Error::other("保存形式は PNG・JPEG・BMP です"));
        }
        let mut temp = NamedTempFile::new_in(
            path.parent()
                .ok_or_else(|| io::Error::other("出力フォルダがありません"))?,
        )?;
        {
            let mut out = BufWriter::new(temp.as_file_mut());
            DynamicImage::ImageRgb8(self.0)
                .write_to(&mut out, format)
                .map_err(io::Error::other)?;
            out.flush()?;
        }
        temp.persist(path)?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn save_uses_only_the_requested_frame_and_its_region_before_choosing_path() {
        let ctx = egui::Context::default();
        let a = egui::Rect::from_min_max(egui::pos2(1., 2.), egui::pos2(4., 4.));
        let other = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("data");
        std::fs::create_dir(&root).unwrap();
        let out = dir.path().join("frame.png");
        let run = |request: &mut Request, region, events| {
            let mut result = None;
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    result = Some(request.poll(ctx, region));
                },
            );
            result.unwrap().unwrap()
        };
        let event = |tag: egui::UserData, color| egui::Event::Screenshot {
            viewport_id: egui::ViewportId::ROOT,
            user_data: tag,
            image: Arc::new(egui::ColorImage::new([8, 8], color)),
        };
        let mut first = Request::new();
        assert!(run(&mut first, a, vec![]).is_none());
        let red = event(first.tag.clone(), egui::Color32::RED);
        let mut next = Request::new();
        let blue = event(next.tag.clone(), egui::Color32::BLUE);
        let frame = run(&mut first, other, vec![blue.clone(), red.clone()]).unwrap();
        frame.save_selected(&root, || Some(out.clone())).unwrap();
        let saved = image::open(out).unwrap().into_rgb8();
        assert_eq!(saved.dimensions(), (3, 2));
        assert!(saved.pixels().all(|p| p.0 == [255, 0, 0]));
        assert!(run(&mut next, other, vec![red.clone()]).is_none());
        assert!(run(&mut next, other, vec![red]).is_none());
        let files_before = std::fs::read_dir(dir.path()).unwrap().count();
        run(&mut next, other, vec![blue])
            .unwrap()
            .save_selected(&root, || None)
            .unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), files_before);
    }

    #[test]
    fn missing_gpu_completion_reports_an_error_without_an_image() {
        let ctx = egui::Context::default();
        let mut req = Request::new();
        let rect = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(10., 10.));
        req.region = Some((rect, 1., Instant::now() - Duration::from_secs(11)));
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            assert!(req.poll(ctx, rect).is_err())
        });
    }
    #[test]
    fn output_excludes_original_and_preserves_prior_image_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let image = egui::ColorImage::new([4, 4], egui::Color32::RED);
        let crop = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(4., 4.));
        assert!(save(&image, &data.join("a.png"), &data, crop, 1.).is_err());
        for ext in ["png", "jpg", "bmp"] {
            let path = dir.path().join(format!("a.{ext}"));
            save(&image, &path, &data, crop, 1.).unwrap();
            assert_eq!(image::open(&path).unwrap().width(), 4);
            let old = std::fs::read(&path).unwrap();
            assert!(save(&image, &path, &data, egui::Rect::ZERO, 1.).is_err());
            assert_eq!(std::fs::read(path).unwrap(), old);
        }
    }
}
