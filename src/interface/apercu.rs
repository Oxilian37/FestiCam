//! Aperçu live : l'image composée, et le passage à un autre modèle pendant la diffusion.

use egui::{Align, Align2, Color32, Layout, Sense, Stroke, StrokeKind, Ui, vec2};

use super::{But, Images, Interface, style};
use crate::moteur::Commande;

impl Interface {
    pub(super) fn apercu(&mut self, ui: &mut Ui, images: &Images) {
        let au_projecteur = self.verrouille();
        let prepare = self.en_diffusion() && !au_projecteur;
        let marge = egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 0));
        egui::Panel::top("titre-apercu").exact_size(32.0).frame(marge).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(style::titre("Aperçu live"));
                if let Some(nom) = self.canal().and_then(|canal| canal.a_l_ecran.as_ref()) {
                    let texte = egui::RichText::new(nom).size(11.5).color(style::TEXTE);
                    ui.add(egui::Label::new(texte).truncate());
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(style::discret(if prepare {
                        "Pas encore au projecteur"
                    } else {
                        "Même flux que le projecteur"
                    }));
                });
            });
        });
        egui::Panel::bottom("lecture")
            .exact_size(40.0)
            .frame(marge.fill(style::CADRE))
            .show(ui, |ui| self.barre_lecture(ui, prepare));

        let zone = ui.available_rect_before_wrap().shrink(10.0);
        let image = if au_projecteur { images.antenne } else { images.apercu };
        let forme = image.map_or(16.0 / 9.0, |i| i.taille.x / i.taille.y);
        let largeur = zone.width().min(zone.height() * forme);
        let ecran = egui::Rect::from_center_size(zone.center(), vec2(largeur, largeur / forme));
        ui.allocate_rect(zone, Sense::hover());
        let peintre = ui.painter();
        peintre.rect_filled(ecran, 0.0, Color32::BLACK);
        if self.document.modele.elements.is_empty() {
            peintre.text(
                ecran.center(),
                Align2::CENTER_CENTER,
                "Le modèle est vide",
                style::normal(13.0),
                style::TEXTE_2,
            );
        } else if let Some(image) = image {
            style::image_entiere(peintre, image.texture, image.taille, ecran);
        }
        peintre.rect_stroke(ecran, 0.0, Stroke::new(1.0, style::TRAIT), StrokeKind::Outside);
        if au_projecteur {
            let badge = egui::Rect::from_min_size(ecran.min + vec2(8.0, 8.0), vec2(36.0, 17.0));
            peintre.rect_filled(badge, 2.0, style::DIRECT);
            peintre.text(
                badge.center(),
                Align2::CENTER_CENTER,
                "LIVE",
                style::gras(10.5),
                Color32::WHITE,
            );
        }
    }

    fn barre_lecture(&mut self, ui: &mut Ui, prepare: bool) {
        ui.horizontal_centered(|ui| {
            let vide = self.document.modele.elements.is_empty();
            let en_marche = self.canal().is_some_and(|canal| canal.en_marche);
            if style::bouton_lecture(ui, en_marche, !self.verrouille() && !vide).clicked() {
                self.basculer_lecture();
            }
            let position = self.canal().and_then(|c| c.position).map_or(0.0, |(_, temps)| temps);
            ui.label(style::horloge(position));
            ui.label(style::discret(format!(
                "/ {}",
                style::horloge(self.document.modele.duree_totale())
            )));
            if prepare {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.passage(ui, vide));
            }
        });
    }

    /// Commandes du changement de modèle pendant la diffusion.
    fn passage(&mut self, ui: &mut Ui, vide: bool) {
        let suivant = self.antenne.as_ref().and_then(|a| a.suivant.as_ref());
        match suivant.map(|(document, immediat)| (document.id == self.document.id, *immediat)) {
            Some((true, immediat)) => {
                if ui.button("Annuler").clicked() {
                    self.annuler_passage();
                }
                if !immediat && ui.button("Passer tout de suite").clicked() {
                    self.verifier(But::Passer { immediat: true });
                }
                ui.label(style::discret(if immediat {
                    "Chargement…"
                } else {
                    "Passage à la fin de l’élément en cours…"
                }));
            }
            _ => {
                let manuel = self.en_manuel();
                if manuel {
                    ui.label(style::discret("Quittez le mode manuel pour changer de modèle"));
                }
                ui.add_enabled_ui(!vide && !manuel, |ui| {
                    if ui
                        .button("Tout de suite")
                        .on_hover_text("Passer à ce modèle sans attendre la fin de l’élément")
                        .clicked()
                    {
                        self.verifier(But::Passer { immediat: true });
                    }
                    if ui
                        .add(style::bouton_principal("Passer à ce modèle"))
                        .on_hover_text("À la fin de l’élément en cours au projecteur")
                        .clicked()
                    {
                        self.verifier(But::Passer { immediat: false });
                    }
                });
            }
        }
    }

    pub(super) fn aller_a(&mut self, rang: usize, temps: f64) {
        self.envoyer(Commande::AllerA(rang, temps));
    }
}
