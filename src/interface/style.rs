//! Couleurs, police, pictogrammes et petits champs communs à l'éditeur.

use std::ops::RangeInclusive;
use std::sync::Arc;

use egui::{Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Stroke, Ui, Vec2, pos2, vec2};

pub const FOND: Color32 = Color32::from_rgb(24, 24, 27);
pub const CADRE: Color32 = Color32::from_rgb(32, 32, 36);
pub const RELIEF: Color32 = Color32::from_rgb(41, 41, 46);
pub const REMPLI: Color32 = Color32::from_rgb(52, 52, 58);
pub const CASE: Color32 = Color32::from_rgb(80, 80, 90);
pub const TRAIT: Color32 = Color32::from_rgb(62, 62, 69);
pub const TEXTE: Color32 = Color32::from_rgb(232, 232, 236);
pub const TEXTE_2: Color32 = Color32::from_rgb(166, 166, 176);
pub const ACCENT: Color32 = Color32::from_rgb(64, 132, 246);
pub const ALERTE: Color32 = Color32::from_rgb(240, 178, 80);
pub const DIRECT: Color32 = Color32::from_rgb(214, 58, 58);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Groupe {
    Cameras,
    Images,
    Videos,
    Dossiers,
    Photomaton,
}

impl Groupe {
    pub const TOUS: [Self; 5] =
        [Self::Cameras, Self::Images, Self::Videos, Self::Dossiers, Self::Photomaton];

    pub fn nom(self) -> &'static str {
        match self {
            Self::Cameras => "Caméras",
            Self::Images => "Images",
            Self::Videos => "Vidéos",
            Self::Dossiers => "Dossiers",
            Self::Photomaton => "Photomaton",
        }
    }
}

pub fn gras(taille: f32) -> FontId {
    FontId::new(taille, FontFamily::Name("gras".into()))
}

pub fn normal(taille: f32) -> FontId {
    FontId::new(taille, FontFamily::Proportional)
}

pub fn installer(ctx: &egui::Context) {
    let mut polices = egui::FontDefinitions::empty();
    for (nom, octets, famille) in [
        (
            "inter",
            &include_bytes!("../../assets/polices/Inter-Regular.ttf")[..],
            FontFamily::Proportional,
        ),
        (
            "inter-gras",
            &include_bytes!("../../assets/polices/Inter-SemiBold.ttf")[..],
            FontFamily::Name("gras".into()),
        ),
    ] {
        polices.font_data.insert(nom.into(), Arc::new(egui::FontData::from_static(octets)));
        polices.families.insert(famille, vec![nom.into()]);
    }
    polices.families.insert(FontFamily::Monospace, vec!["inter".into()]);
    ctx.set_fonts(polices);
    ctx.set_theme(egui::Theme::Dark);
    ctx.global_style_mut(|style| {
        style.text_styles = [
            (egui::TextStyle::Small, normal(11.0)),
            (egui::TextStyle::Body, normal(13.0)),
            (egui::TextStyle::Button, normal(13.0)),
            (egui::TextStyle::Monospace, normal(13.0)),
            (egui::TextStyle::Heading, gras(15.0)),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(10.0, 4.0);
        style.interaction.selectable_labels = false;
        let v = &mut style.visuals;
        v.panel_fill = FOND;
        v.window_fill = CADRE;
        v.extreme_bg_color = FOND;
        v.window_stroke = Stroke::new(1.0, TRAIT);
        v.window_corner_radius = CornerRadius::ZERO;
        v.menu_corner_radius = CornerRadius::ZERO;
        v.selection.bg_fill = ACCENT;
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.widgets.noninteractive.fg_stroke.color = TEXTE;
        v.widgets.noninteractive.bg_stroke.color = TRAIT;
        for (etat, fond) in [
            (&mut v.widgets.inactive, RELIEF),
            (&mut v.widgets.hovered, REMPLI),
            (&mut v.widgets.active, REMPLI),
            (&mut v.widgets.open, REMPLI),
        ] {
            etat.bg_fill = fond;
            etat.weak_bg_fill = fond;
            etat.fg_stroke = Stroke::new(1.0, TEXTE);
            etat.bg_stroke = Stroke::new(1.0, TRAIT);
            etat.expansion = 0.0;
            etat.corner_radius = CornerRadius::ZERO;
        }
        // Fond des cases à cocher et des boutons radio.
        v.widgets.inactive.bg_fill = CASE;
        v.widgets.hovered.bg_fill = CASE;
    });
}

pub fn discret(texte: impl Into<String>) -> egui::RichText {
    egui::RichText::new(texte).size(12.0).color(TEXTE_2)
}

pub fn titre(texte: impl Into<String>) -> egui::RichText {
    egui::RichText::new(texte).font(gras(12.5)).color(TEXTE)
}

pub fn bouton_principal(texte: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(texte).font(gras(13.0)).color(Color32::WHITE))
        .fill(ACCENT)
}

pub fn pictogramme(peintre: &egui::Painter, groupe: Groupe, centre: Pos2, echelle: f32) {
    let trait_ = Stroke::new(1.4 * echelle.min(1.5), TEXTE_2);
    let p = |x: f32, y: f32| centre + vec2(x - 18.0, y - 12.0) * echelle;
    let cadre = |a: Pos2, b: Pos2| {
        peintre.rect_stroke(Rect::from_two_pos(a, b), 0.0, trait_, egui::StrokeKind::Middle);
    };
    let ligne = |points: &[(f32, f32)], ferme: bool| {
        let points = points.iter().map(|(x, y)| p(*x, *y)).collect();
        peintre.add(if ferme {
            egui::Shape::closed_line(points, trait_)
        } else {
            egui::Shape::line(points, trait_)
        });
    };
    match groupe {
        Groupe::Cameras => {
            cadre(p(2.0, 5.0), p(24.0, 19.0));
            peintre.circle_stroke(p(13.0, 12.0), 4.0 * echelle, trait_);
            ligne(&[(24.0, 9.0), (32.0, 6.0), (32.0, 18.0), (24.0, 15.0)], true);
        }
        Groupe::Images => {
            cadre(p(3.0, 3.0), p(33.0, 21.0));
            peintre.circle_stroke(p(12.0, 9.0), 2.2 * echelle, trait_);
            ligne(&[(6.0, 18.0), (14.0, 11.0), (19.0, 15.0), (23.0, 12.0), (30.0, 18.0)], false);
        }
        Groupe::Videos => {
            cadre(p(3.0, 4.0), p(33.0, 20.0));
            triangle(peintre, p(18.3, 12.0), 7.0 * echelle, TEXTE_2);
        }
        Groupe::Dossiers | Groupe::Photomaton => {
            ligne(
                &[
                    (4.0, 6.0),
                    (12.0, 6.0),
                    (14.0, 8.0),
                    (16.0, 10.0),
                    (32.0, 10.0),
                    (32.0, 20.0),
                    (4.0, 20.0),
                ],
                true,
            );
        }
    }
}

/// Carte de choix, avec un petit badge à gauche (CAM, TEL, MOD).
pub fn carte_choix_badge(
    ui: &mut Ui,
    choisi: bool,
    badge: Option<&str>,
    titre: &str,
    detail: &str,
) -> egui::Response {
    let largeur = ui.available_width();
    let (cadre, reponse) = ui.allocate_exact_size(vec2(largeur, 52.0), egui::Sense::click());
    let fond = if choisi { REMPLI } else { RELIEF };
    let bord = if choisi { ACCENT } else { TRAIT };
    ui.painter().rect_filled(cadre, 0.0, fond);
    ui.painter().rect_stroke(cadre, 0.0, Stroke::new(1.0, bord), egui::StrokeKind::Inside);
    let mut x = 12.0;
    if let Some(badge) = badge {
        let pastille =
            Rect::from_center_size(cadre.left_center() + vec2(28.0, 0.0), vec2(32.0, 22.0));
        ui.painter().rect_filled(pastille, 0.0, REMPLI);
        ui.painter().rect_stroke(pastille, 0.0, Stroke::new(1.0, TRAIT), egui::StrokeKind::Inside);
        ui.painter().text(
            pastille.center(),
            egui::Align2::CENTER_CENTER,
            badge,
            gras(10.0),
            TEXTE_2,
        );
        x = 52.0;
    }
    ui.painter().text(
        cadre.left_center() + vec2(x, -8.0),
        egui::Align2::LEFT_CENTER,
        titre,
        gras(13.0),
        TEXTE,
    );
    ui.painter().text(
        cadre.left_center() + vec2(x, 10.0),
        egui::Align2::LEFT_CENTER,
        detail,
        normal(11.5),
        TEXTE_2,
    );
    reponse
}

/// Rangée de choix exclusifs, le choix actif en bleu.
pub fn segments(ui: &mut Ui, choix: &[&str], actuel: usize) -> Option<usize> {
    let mut pris = None;
    let largeur = ui.available_width();
    let n = choix.len().max(1) as f32;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (rang, texte) in choix.iter().enumerate() {
            let actif = rang == actuel;
            let bouton = egui::Button::new(egui::RichText::new(*texte).color(if actif {
                Color32::WHITE
            } else {
                TEXTE
            }))
            .fill(if actif { ACCENT } else { RELIEF })
            .stroke(Stroke::new(1.0, if actif { ACCENT } else { TRAIT }))
            .corner_radius(0.0)
            .min_size(vec2((largeur / n).max(48.0), 26.0));
            if ui.add(bouton).clicked() {
                pris = Some(rang);
            }
        }
    });
    pris
}

/// Triangle de lecture.
pub fn triangle(peintre: &egui::Painter, centre: Pos2, cote: f32, couleur: Color32) {
    let demi = cote / 2.0;
    peintre.add(egui::Shape::convex_polygon(
        vec![
            centre + vec2(-demi * 0.8, -demi),
            centre + vec2(demi, 0.0),
            centre + vec2(-demi * 0.8, demi),
        ],
        couleur,
        Stroke::NONE,
    ));
}

/// Repère de la tête de lecture.
pub fn triangle_bas(peintre: &egui::Painter, centre: Pos2, couleur: Color32) {
    peintre.add(egui::Shape::convex_polygon(
        vec![centre + vec2(-7.0, -6.0), centre + vec2(7.0, -6.0), centre + vec2(0.0, 6.0)],
        couleur,
        Stroke::NONE,
    ));
}

/// Bouton rond de lecture ou de pause.
pub fn bouton_lecture(ui: &mut Ui, en_marche: bool, actif: bool) -> egui::Response {
    let sens = if actif { egui::Sense::click() } else { egui::Sense::hover() };
    let (cadre, reponse) = ui.allocate_exact_size(Vec2::splat(24.0), sens);
    let fond = if reponse.hovered() && actif { REMPLI } else { RELIEF };
    let couleur = if actif { TEXTE } else { TRAIT };
    let peintre = ui.painter();
    peintre.circle(cadre.center(), 11.5, fond, Stroke::new(1.0, TRAIT));
    if en_marche {
        for x in [-3.0, 3.0] {
            let barre = Rect::from_center_size(cadre.center() + vec2(x, 0.0), vec2(2.6, 9.0));
            peintre.rect_filled(barre, 0.0, couleur);
        }
    } else {
        triangle(peintre, cadre.center() + vec2(1.0, 0.0), 10.0, couleur);
    }
    reponse.on_hover_text(if en_marche { "Pause" } else { "Lecture" })
}

/// Croix de fermeture.
pub fn bouton_fermer(ui: &mut Ui) -> egui::Response {
    let (cadre, reponse) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::click());
    if reponse.hovered() {
        ui.painter().rect_filled(cadre, 0.0, REMPLI);
    }
    let c = cadre.center();
    for signe in [-1.0, 1.0] {
        ui.painter().line_segment(
            [c + vec2(-3.5, -3.5 * signe), c + vec2(3.5, 3.5 * signe)],
            Stroke::new(1.4, TEXTE_2),
        );
    }
    reponse.on_hover_text("Fermer")
}

/// Image entière dans un cadre, sur fond noir.
pub fn image_entiere(peintre: &egui::Painter, texture: egui::TextureId, taille: Vec2, cadre: Rect) {
    let echelle = (cadre.width() / taille.x).min(cadre.height() / taille.y);
    let place = Rect::from_center_size(cadre.center(), taille * echelle);
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    peintre.image(texture, place, uv, Color32::WHITE);
}

/// Durée en secondes, avec une virgule à l'affichage et la virgule ou le point à la saisie.
pub fn champ_secondes(
    ui: &mut Ui,
    valeur: &mut f64,
    bornes: RangeInclusive<f64>,
) -> egui::Response {
    ui.add(
        egui::DragValue::new(valeur)
            .range(bornes)
            .speed(0.1)
            .max_decimals(2)
            .custom_formatter(|n, _| nombre(n))
            .custom_parser(|texte| texte.trim().replace(',', ".").parse().ok()),
    )
}

/// « 3 », « 3,5 » ou « 3,25 ».
pub fn nombre(valeur: f64) -> String {
    let texte = format!("{valeur:.2}");
    texte.trim_end_matches('0').trim_end_matches('.').replace('.', ",")
}

/// Position dans le temps : « 01:05 », ou « 1:02:05 » au-delà d'une heure.
pub fn horloge(secondes: f64) -> String {
    let s = secondes.max(0.0) as u64;
    match s / 3600 {
        0 => format!("{:02}:{:02}", s / 60, s % 60),
        heures => format!("{heures}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// Durée d'un élément : « 12,4 s », « 2 min 5 s ».
pub fn duree(secondes: f64) -> String {
    if secondes < 60.0 {
        return format!("{} s", nombre((secondes * 10.0).round() / 10.0));
    }
    let s = secondes.round() as u64;
    let morceaux = [(s / 3600, "h"), (s / 60 % 60, "min"), (s % 60, "s")];
    let morceaux: Vec<String> =
        morceaux.iter().filter(|(n, _)| *n > 0).map(|(n, unite)| format!("{n} {unite}")).collect();
    morceaux.join(" ")
}

/// Texte coupé par « … » s'il dépasse la largeur donnée.
pub fn texte_coupe(
    peintre: &egui::Painter,
    position: Pos2,
    texte: &str,
    police: FontId,
    couleur: Color32,
    largeur: f32,
) {
    let mut mise = egui::text::LayoutJob::simple_singleline(texte.into(), police, couleur);
    mise.wrap = egui::text::TextWrapping::truncate_at_width(largeur.max(0.0));
    let mise = peintre.layout_job(mise);
    peintre.galley(position, mise, couleur);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ecriture_des_durees() {
        assert_eq!([duree(10.0), duree(12.44), duree(125.2)], ["10 s", "12,4 s", "2 min 5 s"]);
        assert_eq!([duree(3600.0), duree(59.99)], ["1 h", "60 s"]);
        assert_eq!([horloge(4.9), horloge(65.0), horloge(3725.0)], ["00:04", "01:05", "1:02:05"]);
        assert_eq!([nombre(3.0), nombre(0.25), nombre(20.0)], ["3", "0,25", "20"]);
    }
}
