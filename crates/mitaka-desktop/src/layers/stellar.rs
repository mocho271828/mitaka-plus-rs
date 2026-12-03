//! Mitaka 1.3.1 の星座ID順序と Mitaka_plus f9fe624 star_labels.cpp / star_brightness.cpp。
use super::{LayerOptions, LayersCatalog};
use eframe::egui::{emath::remap_clamp, Color32, Painter, Pos2};
use mitaka_core::catalog::Star;
const ABBR: [&str; 88] = [
    "And", "Mon", "Sgr", "Del", "Ind", "Psc", "Lep", "Boo", "Hya", "Eri", "Tau", "CMa", "Lup",
    "UMa", "Vir", "Ari", "Ori", "Pic", "Cas", "Dor", "Cnc", "Com", "Cha", "Crv", "CrB", "Tuc",
    "Aur", "Cam", "Pav", "Cet", "Cep", "Cen", "Mic", "CMi", "Equ", "Vul", "UMi", "LMi", "Crt",
    "Lyr", "Cir", "Ara", "Sco", "Tri", "Leo", "Nor", "Sct", "Cae", "Scl", "Gru", "Men", "Lib",
    "Lac", "Hor", "Vol", "Pup", "Mus", "Cyg", "Oct", "Col", "Aps", "Gem", "Peg", "Ser", "Oph",
    "Her", "Per", "Vel", "Tel", "Phe", "Ant", "Aqr", "Hyi", "Cru", "PsA", "CrA", "TrA", "Sge",
    "Cap", "Lyn", "Pyx", "Dra", "Car", "CVn", "Ret", "For", "Sex", "Aql",
];
const GREEK: [char; 24] = [
    'α', 'β', 'γ', 'δ', 'ε', 'ζ', 'η', 'θ', 'ι', 'κ', 'λ', 'μ', 'ν', 'ξ', 'ο', 'π', 'ρ', 'σ', 'τ',
    'υ', 'φ', 'χ', 'ψ', 'ω',
];

fn star_tint(bv: f32, magnitude: f32) -> Color32 {
    // 青白と暖色を直接混ぜると中間が紫に寄るため、表示色は白を経由させる。
    const WHITE_BV: f32 = 0.3;
    let tint = if bv < WHITE_BV {
        Color32::from_rgb(191, 214, 255)
            .lerp_to_gamma(Color32::WHITE, remap_clamp(bv, -0.4..=WHITE_BV, 0.0..=1.0))
    } else {
        Color32::WHITE.lerp_to_gamma(
            Color32::from_rgb(255, 200, 156),
            remap_clamp(bv, WHITE_BV..=2.0, 0.0..=1.0),
        )
    };
    // 暗い星ほど色を見分けにくいので、微光星は無彩色に近づける。
    tint.lerp_to_gamma(
        Color32::from_gray(220),
        remap_clamp(magnitude, 1.0..=6.5, 0.0..=0.9),
    )
}

impl LayerOptions {
    pub(super) fn point_style(&self, mag: f32) -> (f32, f32) {
        let opacity = (1.2_f64 - f64::from(mag) * 0.07).clamp(0.3, 1.) / f64::from(self.brightness);
        let size = (2.8 - f64::from(mag) * 0.32).clamp(0.55, 3.6);
        (
            (size * opacity.max(1.).sqrt()).min(32.) as f32,
            opacity.min(1.) as f32,
        )
    }
    pub(crate) fn paint_star(&self, painter: &Painter, pos: Pos2, star: &Star, fade: f32) -> f32 {
        let (radius, opacity) = self.point_style(star.magnitude);
        let tint = star_tint(star.bv, star.magnitude);
        let color = Color32::from_rgba_unmultiplied(
            tint.r(),
            tint.g(),
            tint.b(),
            (opacity * fade * 255.) as u8,
        );
        painter.circle_filled(pos, radius, color);
        radius
    }
    pub fn name(&self, c: &LayersCatalog, s: &Star) -> String {
        let mut parts = vec![];
        if self.proper_names && self.includes_name(s.hip, c) {
            if let Some(n) = c.names.get(&s.hip) {
                parts.push(n.clone());
            }
        }
        let mut id = String::new();
        if self.flamsteed && s.flamsteed_number >= 0 {
            id.push_str(&s.flamsteed_number.to_string());
        }
        if self.bayer {
            if let Some(&g) = GREEK.get(s.bayer_id as usize) {
                id.push(g);
                if s.bayer_subscript >= 0 {
                    let sup = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
                    for d in s.bayer_subscript.to_string().bytes() {
                        id.push(sup[(d - b'0') as usize]);
                    }
                }
            }
        }
        if !id.is_empty() {
            if let Some(abbr) = ABBR.get(s.constellation_id as usize) {
                id.push_str(abbr);
            }
            if (33..=126).contains(&s.ads_component) {
                id.push(s.ads_component as u8 as char);
            }
            parts.push(id);
        }
        if self.hip {
            parts.push(format!("HIP {}", s.hip));
        }
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bright_star_tints_pass_through_white_without_a_magenta_cast() {
        let blue = star_tint(-0.3, 0.);
        let near_white = star_tint(0., 0.);
        let warm = star_tint(0.65, 0.);
        let orange = star_tint(1.5, 0.);
        assert!(blue.r() < blue.g() && blue.g() < blue.b());
        assert!(blue.r() < near_white.r() && near_white.r() < near_white.b());
        assert_eq!(star_tint(0.3, 0.), Color32::WHITE);
        assert!(warm.r() > warm.g() && warm.g() > warm.b());
        assert!(orange.b() < warm.b());
        assert_eq!(star_tint(-1., 0.), star_tint(-0.4, 0.));
        assert_eq!(star_tint(5.46, 0.), star_tint(2., 0.));
    }

    #[test]
    fn faint_stars_keep_only_a_trace_of_their_hue() {
        for bv in [-0.3, 1.5] {
            let spread = |mag| {
                let tint = star_tint(bv, mag);
                tint.r().abs_diff(tint.b())
            };
            assert!(spread(1.) > spread(4.) && spread(4.) > spread(6.5));
            assert!((1..=10).contains(&spread(6.5)));
        }
    }
}
