//! Mode manuel : pendant la diffusion, l'utilisateur choisit au clavier la source à montrer.

use egui::{Align, Layout, Ui};

use super::{Interface, style};
use crate::clavier::Raccourci;
use crate::lecture::Evenement;
use crate::modele::{Element, Source};
use crate::moteur::Commande;

#[derive(Default)]
pub struct Manuel {
    /// Source demandée, tant qu'elle n'est pas encore au projecteur.
    demandee: Option<Element>,
    a_l_ecran: Option<Element>,
    /// Le modèle va reprendre dès qu'il est prêt.
    retour: bool,
}

impl Interface {
    pub(super) fn en_manuel(&self) -> bool {
        self.antenne.as_ref().and_then(|a| a.manuel.as_ref()).is_some_and(|m| !m.retour)
    }

    /// Aucune source n'a encore été choisie : le projecteur garde un élément du modèle.
    fn avant_premiere_touche(&self) -> bool {
        self.antenne.as_ref().is_some_and(|antenne| {
            let montree = antenne.manuel.as_ref().and_then(|m| m.a_l_ecran.as_ref());
            montree.is_none_or(|m| antenne.document.modele.elements.iter().any(|e| e.id == m.id))
        })
    }

    /// Nom de la source choisie au clavier, si elle est au projecteur.
    pub(super) fn source_manuelle(&self) -> Option<String> {
        let manuel = self.antenne.as_ref()?.manuel.as_ref()?;
        manuel.a_l_ecran.as_ref().map(|element| self.nom_element(element))
    }

    pub(super) fn basculer_manuel(&mut self) {
        if self.antenne.as_ref().is_some_and(|a| a.manuel.is_none() && a.suivant.is_some()) {
            self.annuler_passage();
            self.message("Passage à l’autre modèle annulé par le mode manuel.", None);
        }
        let Some(antenne) = &mut self.antenne else { return };
        match &mut antenne.manuel {
            None => {
                antenne.manuel = Some(Manuel::default());
                self.envoyer(Commande::Garder);
            }
            Some(manuel) if manuel.retour => {
                manuel.retour = false;
                self.envoyer(Commande::AnnulerPassage);
            }
            Some(manuel) => {
                manuel.retour = true;
                manuel.demandee = None;
                self.envoyer(Commande::Revenir(self.preferences.transition));
            }
        }
    }

    /// Montre la source de cette touche, sauf si elle y est déjà.
    fn montrer_touche(&mut self, rang: usize) {
        let touche = &self.preferences.touches[rang];
        let mut element = Element::nouveau(touche.source.clone(), self.preferences.transition);
        element.cadrage = touche.cadrage;
        if let Source::Camera { identifiant, nom } = &mut element.source
            && let Some(connu) = self.preferences.nom_camera(identifiant)
        {
            *nom = connu.to_string();
        }
        let transition = self.preferences.transition;
        let Some(manuel) = self.antenne.as_mut().and_then(|a| a.manuel.as_mut()) else { return };
        let visee = manuel.demandee.as_ref().or(manuel.a_l_ecran.as_ref());
        if visee.is_some_and(|e| {
            meme_source(&e.source, &element.source) && e.cadrage == element.cadrage
        }) {
            return;
        }
        manuel.demandee = Some(element.clone());
        self.envoyer(Commande::Montrer { element, transition });
    }

    pub(super) fn touches_manuelles(&mut self, ctx: &egui::Context) {
        if !self.en_diffusion() {
            return;
        }
        let appuis: Vec<Raccourci> =
            ctx.input(|i| i.events.iter().filter_map(Raccourci::lire).collect());
        for appui in appuis {
            if self.preferences.raccourci_manuel.as_ref() == Some(&appui) {
                self.basculer_manuel();
            } else if self.en_manuel()
                && let Some(rang) = self
                    .preferences
                    .touches
                    .iter()
                    .position(|t| t.raccourci.as_ref() == Some(&appui))
            {
                self.montrer_touche(rang);
            }
        }
    }

    /// Met à jour l'état du mode manuel d'après ce que montre vraiment le projecteur.
    pub(super) fn suivre_manuel(&mut self) {
        let Some(canal) = &self.publication.antenne else { return };
        let Some(antenne) = &mut self.antenne else { return };
        let Some(manuel) = &mut antenne.manuel else { return };
        if manuel.retour && !canal.manuel {
            let quittee = manuel.a_l_ecran.take().map(|e| e.id);
            antenne.manuel = None;
            self.messages.retain(|m| m.element.is_none() || m.element != quittee);
        } else if canal.manuel && manuel.a_l_ecran.is_none() && manuel.demandee.is_none() {
            // Avant la première touche, l'élément en cours du modèle reste au projecteur.
            let mut elements = antenne.document.modele.elements.iter();
            manuel.a_l_ecran = elements.find(|e| e.id == canal.programme).cloned();
        } else if manuel.demandee.as_ref().is_some_and(|e| e.id == canal.programme) {
            let arrivee = manuel.demandee.take();
            let quittee = std::mem::replace(&mut manuel.a_l_ecran, arrivee).map(|e| e.id);
            self.messages.retain(|m| m.element.is_none() || m.element != quittee);
        }
    }

    /// Annonce ce qui concerne une source choisie au clavier. Renvoie faux pour le reste.
    pub(super) fn annoncer_manuel(&mut self, evenement: &Evenement) -> bool {
        let Some(manuel) = self.antenne.as_mut().and_then(|a| a.manuel.as_mut()) else {
            return false;
        };
        match evenement {
            Evenement::Saute { element, raison } => {
                let concerne = |e: &Option<Element>| e.clone().filter(|e| e.id == *element);
                if let Some(montree) = concerne(&manuel.a_l_ecran) {
                    let nom = self.nom_element(&montree);
                    let texte = if matches!(montree.source, Source::Camera { .. }) {
                        format!(
                            "« {nom} » : caméra {raison}. Sa dernière image reste au projecteur."
                        )
                    } else {
                        format!("« {nom} » : {raison}.")
                    };
                    self.message(texte, Some(*element));
                    return true;
                }
                let Some(demandee) = concerne(&manuel.demandee) else { return false };
                let nom = self.nom_element(&demandee);
                self.message(format!("« {nom} » n’est pas disponible : {raison}."), None);
                true
            }
            Evenement::FichierIgnore { element, fichier, raison } => {
                let sources = [&manuel.demandee, &manuel.a_l_ecran];
                let Some(source) = sources.into_iter().flatten().find(|e| e.id == *element) else {
                    return false;
                };
                let nom = source.source.nom();
                let texte = format!("« {fichier} », dans « {nom} », est sauté : {raison}.");
                self.message(texte, Some(*element));
                true
            }
            Evenement::ReleveImpossible if manuel.demandee.take().is_some() => true,
            Evenement::ReleveImpossible if manuel.retour => {
                manuel.retour = false;
                self.message(
                    "Rien n’est disponible dans le modèle. Le projecteur reste en manuel.",
                    None,
                );
                true
            }
            _ => false,
        }
    }

    // --- Dessin --------------------------------------------------------------------------------

    pub(super) fn bouton_manuel(&mut self, ui: &mut Ui) {
        let bouton = if self.en_manuel() {
            style::bouton_principal("Passage manuel")
        } else {
            egui::Button::new("Passage manuel")
        };
        let raccourci = self.preferences.raccourci_manuel.as_ref();
        let aide = raccourci.map_or("Raccourci à choisir dans Paramètres".into(), Raccourci::nom);
        if ui.add(bouton).on_hover_text(aide).clicked() {
            self.basculer_manuel();
        }
    }

    /// Rappel des touches, avec celle qui est au projecteur.
    pub(super) fn bande_manuelle(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(style::titre("Manuel"));
            let touches: Vec<_> = self
                .preferences
                .touches
                .iter()
                .filter_map(|t| Some((t.raccourci.as_ref()?.nom(), t.source.clone(), t.cadrage)))
                .collect();
            if touches.is_empty() {
                ui.label(style::discret("Aucune touche n’est encore associée à une source."));
                if ui.button("Choisir les touches").clicked() {
                    self.ouvrir_parametres();
                }
                return;
            }
            let manuel = self.antenne.as_ref().and_then(|a| a.manuel.as_ref());
            let montree =
                manuel.and_then(|m| m.a_l_ecran.as_ref()).map(|e| (e.source.clone(), e.cadrage));
            if self.avant_premiere_touche() {
                ui.label(style::discret("L’élément en cours reste. Appuyez sur une touche."));
            }
            ui.with_layout(Layout::left_to_right(Align::Center).with_main_wrap(true), |ui| {
                for (touche, source, cadrage) in touches {
                    let active = montree
                        .as_ref()
                        .is_some_and(|(s, c)| *c == cadrage && meme_source(s, &source));
                    let fond = if active { style::ACCENT } else { style::REMPLI };
                    egui::Frame::new()
                        .fill(fond)
                        .corner_radius(4)
                        .inner_margin(egui::Margin::symmetric(7, 2))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            ui.label(egui::RichText::new(touche).font(style::gras(12.0)));
                            let nom = self.nom_source(&source);
                            ui.label(egui::RichText::new(nom).size(12.0));
                        });
                }
            });
        });
    }
}

/// Le nom d'une caméra peut changer sans que ce soit une autre source.
fn meme_source(a: &Source, b: &Source) -> bool {
    match (a, b) {
        (Source::Camera { identifiant: a, .. }, Source::Camera { identifiant: b, .. }) => a == b,
        _ => a == b,
    }
}
