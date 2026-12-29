//! Timeline : clips proportionnels à leur durée, transitions entre eux, ajout et déplacement par
//! glisser-déposer, durée réglée en tirant un bord.

use egui::{
    Align2, Color32, CursorIcon, DragAndDrop, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};

use super::sources::{Glisse, groupe};
use super::{Images, Interface, style};
use crate::modele::{
    DUREE_TRANSITION_MAX, DUREE_TRANSITION_MIN, Element, Source, Transition, borner_duree,
};

pub const HAUTEUR: f32 = 204.0;
const HAUTEUR_CLIP: f32 = 58.0;
const HAUTEUR_REGLE: f32 = 34.0;
const LARGEUR_MIN: f32 = 74.0;
const LARGEUR_TRANSITION: f32 = 104.0;
const ECART: f32 = 4.0;
const BORD: f32 = 7.0;

/// Clip dont on tire un bord. L'échelle est figée pendant le geste, sinon le clip fuirait sous la
/// souris quand tout le modèle est ajusté à la fenêtre.
#[derive(Clone, Copy)]
pub struct Etirement {
    element: u64,
    echelle: f32,
}

/// Place des clips en pixels, à partir du début de la piste.
struct Echelle {
    /// Début et fin de chaque clip, avec son instant de départ et sa durée.
    clips: Vec<(f32, f32, f64, f64)>,
    fin: f32,
}

impl Echelle {
    fn nouvelle(elements: &[Element], pixels: f32) -> Self {
        let (mut x, mut temps) = (0.0, 0.0);
        let mut clips = Vec::new();
        for element in elements {
            let largeur = (element.duree as f32 * pixels).max(LARGEUR_MIN);
            clips.push((x, x + largeur, temps, element.duree));
            x += largeur + 2.0 * ECART + LARGEUR_TRANSITION;
            temps += element.duree;
        }
        Self { clips, fin: x }
    }

    fn x(&self, rang: usize, temps: f64) -> f32 {
        self.clips.get(rang).map_or(0.0, |(debut, fin, depart, duree)| {
            let part = ((temps - depart) / duree).clamp(0.0, 1.0) as f32;
            debut + (fin - debut) * part
        })
    }

    /// Clip et instant dans ce clip à cette abscisse ; une transition renvoie au clip suivant.
    fn instant(&self, x: f32) -> Option<(usize, f64)> {
        let rang = self.clips.iter().position(|(_, fin, ..)| x <= *fin);
        let rang = rang.unwrap_or(self.clips.len().checked_sub(1)?);
        let (debut, fin, _, duree) = self.clips[rang];
        Some((rang, f64::from(((x - debut) / (fin - debut)).clamp(0.0, 1.0)) * duree))
    }

    /// Rang où insérer un élément déposé à cette abscisse.
    fn insertion(&self, x: f32) -> usize {
        self.clips.iter().filter(|(debut, fin, ..)| x > (debut + fin) / 2.0).count()
    }
}

/// Échelle qui fait tenir tout le modèle dans la largeur donnée.
fn ajuster(elements: &[Element], largeur: f32) -> f32 {
    let transitions = elements.len() as f32 * (2.0 * ECART + LARGEUR_TRANSITION);
    let mut libre = largeur - transitions;
    let mut total: f64 = elements.iter().map(|e| e.duree).sum();
    let mut pixels = libre / total.max(0.001) as f32;
    // Les clips trop courts gardent leur largeur minimale : les autres se partagent le reste.
    for _ in 0..elements.len() {
        let petits: Vec<&Element> =
            elements.iter().filter(|e| (e.duree as f32) * pixels < LARGEUR_MIN).collect();
        let reste = largeur - transitions - petits.len() as f32 * LARGEUR_MIN;
        let duree: f64 = elements.iter().map(|e| e.duree).sum::<f64>()
            - petits.iter().map(|e| e.duree).sum::<f64>();
        if reste == libre && duree == total || duree <= 0.0 || reste <= 0.0 {
            break;
        }
        (libre, total) = (reste, duree);
        pixels = libre / total as f32;
    }
    pixels.clamp(0.02, 60.0)
}

impl Interface {
    pub(super) fn zoom_actuel(&self, ctx: &egui::Context) -> f32 {
        self.zoom.unwrap_or_else(|| {
            ajuster(&self.document.modele.elements, ctx.content_rect().width() - 90.0)
        })
    }

    pub(super) fn timeline(&mut self, ui: &mut Ui, images: &Images) {
        let verrouille = self.verrouille();
        let marge = egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 0));
        egui::Panel::top("titre-timeline").exact_size(30.0).frame(marge).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(style::titre("Timeline"));
                ui.label(style::discret(if verrouille {
                    "Modèle au projecteur, verrouillé. Vous pouvez en ouvrir un autre."
                } else {
                    "Un dossier = un élément · durée par le bord"
                }));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let position =
                        self.canal().and_then(|c| c.position).map_or(0.0, |(_, temps)| temps);
                    ui.label(style::discret(format!(
                        "{} / {}",
                        style::horloge(position),
                        style::horloge(self.document.modele.duree_totale())
                    )));
                });
            });
        });
        let zone = ui.available_rect_before_wrap();
        ui.painter().text(
            pos2(zone.left() + 12.0, zone.top() + 8.0 + HAUTEUR_REGLE + HAUTEUR_CLIP / 2.0),
            Align2::LEFT_CENTER,
            "Piste",
            style::normal(12.0),
            style::TEXTE_2,
        );
        let piste = Rect::from_min_max(pos2(zone.left() + 58.0, zone.top() + 6.0), zone.max);
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(piste.with_max_x(zone.right() - 10.0)),
            |ui| {
                ui.spacing_mut().scroll = egui::style::ScrollStyle {
                    floating: false,
                    bar_width: 12.0,
                    handle_min_length: 36.0,
                    bar_inner_margin: 4.0,
                    bar_outer_margin: 2.0,
                    ..ui.spacing().scroll
                };
                egui::ScrollArea::horizontal()
                    .auto_shrink(false)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                    .scroll_source(egui::scroll_area::ScrollSource {
                        drag: egui::scroll_area::DragScroll::Never,
                        ..Default::default()
                    })
                    .show(ui, |ui| self.piste(ui, images, piste.width()));
            },
        );
    }

    fn piste(&mut self, ui: &mut Ui, images: &Images, largeur: f32) {
        let verrouille = self.verrouille();
        let elements = self.document.modele.elements.clone();
        let pixels = match self.etirement {
            Some(etirement) => etirement.echelle,
            None => self.zoom_actuel(ui.ctx()),
        };
        let echelle = Echelle::nouvelle(&elements, pixels);
        let taille = vec2(echelle.fin.max(largeur - 20.0), HAUTEUR_REGLE + HAUTEUR_CLIP + 8.0);
        let (cadre, _) = ui.allocate_exact_size(taille, Sense::hover());
        let origine = cadre.left();
        let haut = cadre.top() + HAUTEUR_REGLE;

        self.regle(ui, cadre, &echelle, pixels);
        for (rang, element) in elements.iter().enumerate() {
            let (debut, fin, ..) = echelle.clips[rang];
            let clip = Rect::from_min_max(
                pos2(origine + debut, haut),
                pos2(origine + fin, haut + HAUTEUR_CLIP),
            );
            self.clip(ui, images, element, clip, pixels);
            let boite = Rect::from_min_size(
                pos2(clip.right() + ECART, haut),
                vec2(LARGEUR_TRANSITION, HAUTEUR_CLIP),
            );
            self.transition(ui, element, boite, rang + 1 == elements.len());
        }
        self.depot(ui, cadre, haut, &echelle, verrouille);
        if elements.is_empty() {
            let vide = Rect::from_min_size(pos2(origine, haut), vec2(taille.x, HAUTEUR_CLIP));
            ui.painter().text(
                vide.center(),
                Align2::CENTER_CENTER,
                "Déposez ici une caméra, une image, une vidéo ou un dossier",
                style::normal(12.5),
                style::TEXTE_2,
            );
            ui.painter().rect_stroke(vide, 0.0, Stroke::new(1.0, style::TRAIT), StrokeKind::Inside);
        } else if let Some((rang, temps)) = self.canal().and_then(|canal| canal.position) {
            let x = origine + echelle.x(rang, temps);
            let trait_ = Stroke::new(1.5, style::ACCENT);
            ui.painter().vline(x, cadre.top() + 16.0..=haut + HAUTEUR_CLIP, trait_);
            style::triangle_bas(ui.painter(), pos2(x, cadre.top() + 18.0), style::ACCENT);
        }
    }

    fn regle(&mut self, ui: &mut Ui, cadre: Rect, echelle: &Echelle, pixels: f32) {
        let zone = Rect::from_min_size(cadre.min, vec2(cadre.width(), HAUTEUR_REGLE - 2.0));
        let reponse = ui.interact(zone, ui.scope_id().with("regle"), Sense::click_and_drag());
        if !self.verrouille()
            && (reponse.clicked() || reponse.dragged())
            && let Some(souris) = reponse.interact_pointer_pos()
            && let Some((rang, temps)) = echelle.instant(souris.x - cadre.left())
        {
            self.aller_a(rang, temps);
        }
        const PAS: [f64; 14] = [
            1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1800.0, 3600.0,
            7200.0,
        ];
        let pas = PAS.into_iter().find(|p| *p as f32 * pixels >= 58.0).unwrap_or(14400.0);
        for (rang, (debut, fin, depart, duree)) in echelle.clips.iter().enumerate() {
            let premier = (depart / pas).ceil() as u64;
            let dernier = ((depart + duree) / pas).floor() as u64;
            let mut libre = f32::MIN;
            for n in premier..=dernier.min(premier + 400) {
                let instant = n as f64 * pas;
                let x = echelle.x(rang, instant);
                if x < libre || (x > fin - 34.0 && x > debut + 1.0) {
                    continue;
                }
                libre = x + 44.0;
                let x = cadre.left() + x;
                let trait_ = Stroke::new(1.0, style::TRAIT);
                ui.painter().vline(x, cadre.top() + 18.0..=zone.bottom(), trait_);
                ui.painter().text(
                    pos2(x + 4.0, cadre.top() + 2.0),
                    Align2::LEFT_TOP,
                    style::horloge(instant),
                    style::normal(12.5),
                    style::TEXTE,
                );
            }
        }
    }

    fn clip(&mut self, ui: &mut Ui, images: &Images, element: &Element, cadre: Rect, pixels: f32) {
        let verrouille = self.verrouille();
        let id = Id::unique(("clip", element.id));
        let sens = if verrouille { Sense::click() } else { Sense::click_and_drag() };
        let corps = ui.interact(cadre, id, sens);
        if corps.clicked() || corps.drag_started() {
            self.selection = Some(element.id);
        }
        if corps.double_clicked() && !verrouille {
            self.ouvrir_proprietes(element.id);
        }
        if corps.dragged() && self.etirement.is_none() {
            corps.dnd_set_drag_payload(Glisse::Element(element.id));
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }

        let choisi = self.selection == Some(element.id);
        let peintre = ui.painter_at(cadre);
        let opacite = if corps.dragged() { 0.5 } else { 1.0 };
        let fond = if choisi { style::REMPLI } else { style::RELIEF };
        peintre.rect_filled(cadre, 0.0, fond.gamma_multiply(opacite));
        let image = match &element.source {
            Source::Camera { identifiant, .. } => images.cameras.get(identifiant).copied(),
            source => source
                .chemin()
                .map(std::path::Path::to_path_buf)
                .and_then(|chemin| self.vignette(&chemin).0),
        };
        let vignette =
            Rect::from_min_size(cadre.min + vec2(BORD + 6.0, 9.0), vec2(54.0, HAUTEUR_CLIP - 18.0));
        let large = cadre.width() > 130.0;
        if large {
            peintre.rect_filled(vignette, 0.0, Color32::BLACK);
            match image {
                Some(i) => style::image_entiere(&peintre, i.texture, i.taille, vignette),
                None => {
                    peintre.rect_filled(vignette, 0.0, style::REMPLI);
                    style::pictogramme(&peintre, groupe(&element.source), vignette.center(), 0.9);
                }
            }
        }
        let gauche = if large { vignette.right() + 8.0 } else { cadre.left() + BORD + 5.0 };
        let place = cadre.right() - BORD - 4.0 - gauche;
        let nom = self.nom_element(element);
        let introuvable = !matches!(element.source, Source::Camera { .. })
            && matches!(
                self.vignettes.demander(element.source.chemin().unwrap_or("".as_ref())),
                crate::bibliotheque::Vignette::Illisible
            );
        let couleur = if introuvable { style::ALERTE } else { style::TEXTE };
        style::texte_coupe(
            &peintre,
            pos2(gauche, cadre.top() + 12.0),
            &nom,
            style::gras(12.0),
            couleur,
            place,
        );
        let detail = if introuvable && large {
            format!("{} · introuvable", style::duree(element.duree))
        } else {
            style::duree(element.duree)
        };
        style::texte_coupe(
            &peintre,
            pos2(gauche, cadre.top() + 30.0),
            &detail,
            style::normal(11.0),
            style::TEXTE_2,
            place,
        );
        let bord = if choisi { style::ACCENT } else { style::TRAIT };
        peintre.rect_stroke(cadre, 0.0, Stroke::new(1.0, bord), StrokeKind::Inside);

        if !verrouille {
            self.bord(ui, element, cadre, pixels, -1.0);
            self.bord(ui, element, cadre, pixels, 1.0);
            corps.context_menu(|ui| {
                if ui.button("Propriétés").clicked() {
                    self.ouvrir_proprietes(element.id);
                }
                if ui.button("Supprimer").clicked() {
                    self.demander_suppression_timeline(element.id);
                }
            });
        }
    }

    /// Poignée de durée, à gauche (-1) ou à droite (1) du clip.
    fn bord(&mut self, ui: &mut Ui, element: &Element, clip: Rect, pixels: f32, cote: f32) {
        let x = if cote > 0.0 { clip.right() - BORD } else { clip.left() };
        let zone = Rect::from_min_size(pos2(x, clip.top()), vec2(BORD, clip.height()));
        let id = Id::unique(("bord", element.id, cote > 0.0));
        let reponse = ui.interact(zone, id, Sense::drag());
        let actif = reponse.hovered() || reponse.dragged();
        let couleur = if actif { style::ACCENT } else { style::TRAIT };
        ui.painter().rect_filled(zone.shrink2(vec2(1.5, 6.0)), 0.0, couleur);
        if actif {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if reponse.drag_started() {
            self.memoriser();
            self.selection = Some(element.id);
            self.etirement = Some(Etirement { element: element.id, echelle: pixels });
        }
        if let Some(etirement) = self.etirement.filter(|e| e.element == element.id)
            && reponse.dragged()
        {
            // Un clip élargi à sa taille minimale s'étire à la vitesse de sa propre largeur.
            let vitesse = etirement.echelle.max(0.02);
            let ajout = f64::from(reponse.drag_delta().x * cote / vitesse);
            if let Some(element) = self.element_mut(element.id) {
                element.duree = borner_duree(element.duree + ajout);
                if matches!(element.source, crate::modele::Source::Dossier(_)) {
                    element.duree_propre = true;
                }
            }
            let duree = self.element(element.id).map_or(0.0, |e| e.duree);
            reponse.show_tooltip_text(style::duree(duree));
        }
        if reponse.drag_stopped() {
            self.etirement = None;
            if let Some(element) = self.element_mut(element.id) {
                element.duree = borner_duree((element.duree * 10.0).round() / 10.0);
            }
        }
    }

    fn transition(&mut self, ui: &mut Ui, element: &Element, cadre: Rect, derniere: bool) {
        let base = self.preferences.duree_transition;
        let detail = match (element.transition, element.duree_transition) {
            (Transition::Coupe, _) => "sans durée".to_string(),
            (_, Some(propre)) => style::duree(propre),
            (_, None) => format!("{} · base", style::duree(base)),
        };
        let id = Id::unique(("transition", element.id));
        let reponse = ui.interact(cadre, id, Sense::click());
        let peintre = ui.painter_at(cadre);
        let fond = if reponse.hovered() { style::RELIEF } else { style::FOND };
        peintre.rect_filled(cadre, 0.0, fond);
        peintre.rect_stroke(cadre, 0.0, Stroke::new(1.0, style::TRAIT), StrokeKind::Inside);
        let place = LARGEUR_TRANSITION - 16.0;
        let titre = if derniere { "Retour au début" } else { "Transition" };
        for (y, texte, police, couleur) in [
            (7.0, titre, style::normal(9.5), style::TEXTE_2),
            (20.0, element.transition.nom(), style::gras(12.0), style::TEXTE),
            (38.0, detail.as_str(), style::normal(10.5), style::TEXTE_2),
        ] {
            let position = cadre.min + vec2(8.0, y);
            style::texte_coupe(&peintre, position, texte, police, couleur, place);
        }
        if self.verrouille() {
            return;
        }
        if reponse.clicked() {
            // Suppr viserait sinon un élément choisi plus tôt, loin de ce menu.
            self.selection = None;
        }
        let avant = self.instantane();
        let avant_transition = self.element(element.id).map(|e| (e.transition, e.duree_transition));
        egui::Popup::menu(&reponse)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(210.0);
                let Some(element) = self.element_mut(element.id) else { return };
                for transition in Transition::TOUTES {
                    ui.radio_value(&mut element.transition, transition, transition.nom());
                }
                if element.transition == Transition::Coupe {
                    return;
                }
                ui.separator();
                let mut propre = element.duree_transition.is_some();
                ui.radio_value(
                    &mut propre,
                    false,
                    format!("Durée de base ({})", style::duree(base)),
                );
                ui.horizontal(|ui| {
                    ui.radio_value(&mut propre, true, "Durée propre");
                    if propre {
                        let duree = element.duree_transition.get_or_insert(base);
                        style::champ_secondes(
                            ui,
                            duree,
                            DUREE_TRANSITION_MIN..=DUREE_TRANSITION_MAX,
                        );
                        ui.label(style::discret("s"));
                    } else {
                        element.duree_transition = None;
                    }
                });
            });
        let apres = self.element(element.id).map(|e| (e.transition, e.duree_transition));
        if avant_transition != apres {
            let cle = egui::Id::unique(("transition-historique", element.id));
            let deja = ui.ctx().data(|d| d.get_temp::<bool>(cle).unwrap_or(false));
            if !deja {
                if !self.verrouille() {
                    self.memoriser_instantane(avant);
                }
                ui.ctx().data_mut(|d| d.insert_temp(cle, true));
            }
        } else if !egui::Popup::is_any_open(ui.ctx()) {
            let cle = egui::Id::unique(("transition-historique", element.id));
            ui.ctx().data_mut(|d| d.remove::<bool>(cle));
        }
    }

    /// Repère d'insertion, puis dépôt de ce que l'on fait glisser.
    fn depot(&mut self, ui: &Ui, cadre: Rect, haut: f32, echelle: &Echelle, verrouille: bool) {
        let ctx = ui.ctx();
        if verrouille || !DragAndDrop::has_payload_of_type::<Glisse>(ctx) {
            return;
        }
        let zone = Rect::from_min_max(
            pos2(ui.clip_rect().left(), cadre.top() - 6.0),
            pos2(ui.clip_rect().right(), haut + HAUTEUR_CLIP + 16.0),
        );
        let Some(souris) = ctx.pointer_latest_pos().filter(|p| zone.contains(*p)) else {
            return;
        };
        let rang = echelle.insertion(souris.x - cadre.left());
        let x = match echelle.clips.get(rang) {
            Some((debut, ..)) => debut - ECART / 2.0,
            None if rang == 0 => 1.0,
            None => echelle.fin - ECART / 2.0,
        };
        let x = cadre.left() + x;
        ui.painter().vline(
            x,
            haut - 2.0..=haut + HAUTEUR_CLIP + 2.0,
            Stroke::new(3.0, style::ACCENT),
        );
        if ctx.input(|i| i.pointer.any_released())
            && let Some(glisse) = DragAndDrop::take_payload::<Glisse>(ctx)
        {
            match (*glisse).clone() {
                Glisse::Source(source) => self.inserer(source, rang),
                Glisse::Element(id) => self.deplacer(id, rang),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn elements(durees: &[f64]) -> Vec<Element> {
        durees
            .iter()
            .map(|duree| Element {
                duree: *duree,
                ..Element::nouveau(Source::Image { chemin: "a.png".into() }, Transition::Coupe)
            })
            .collect()
    }

    #[test]
    fn tout_le_modele_tient_dans_la_fenetre() {
        for durees in [&[10.0, 10.0][..], &[1.0, 300.0, 5.0], &[3600.0, 0.5]] {
            let elements = elements(durees);
            let echelle = Echelle::nouvelle(&elements, ajuster(&elements, 1200.0));
            assert!(echelle.fin <= 1201.0, "{durees:?} : {}", echelle.fin);
            assert!(echelle.fin > 1190.0, "{durees:?} : {}", echelle.fin);
        }
    }

    #[test]
    fn position_et_abscisse_se_correspondent() {
        let echelle = Echelle::nouvelle(&elements(&[10.0, 20.0]), 20.0);
        assert_eq!(echelle.x(0, 5.0), 100.0);
        let debut = echelle.clips[1].0;
        assert_eq!(echelle.x(1, 20.0), debut + 200.0);
        assert_eq!(echelle.instant(debut + 200.0), Some((1, 10.0)));
        // Sur la boîte de transition, on vise le début du clip suivant.
        assert_eq!(echelle.instant(debut - 10.0), Some((1, 0.0)));
        assert_eq!(echelle.insertion(90.0), 0);
        assert_eq!(echelle.insertion(110.0), 1);
        assert_eq!(echelle.insertion(5000.0), 2);
        assert_eq!(Echelle::nouvelle(&[], 20.0).instant(3.0), None);
    }
}
