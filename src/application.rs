//! Boucle principale : fenêtres de l'éditeur et du projecteur, écrans branchés, moteur.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::monitor::MonitorHandle;
use winit::window::{Fullscreen, Icon, Window, WindowAttributes, WindowId, WindowLevel};

use crate::ecrans::{self, Ecran};
use crate::gpu::{Gpu, Sortie};
use crate::interface::{Action, Image, Images, Interface};
use crate::moteur::{Apercu, Commande, Moteur, Publication};
use crate::preferences::Preferences;
use crate::veille::SansVeille;
use crate::verification::Verification;

const PERIODE_IMAGE: Duration = Duration::from_millis(33);
const PERIODE_ECRANS: Duration = Duration::from_millis(500);
/// L'aperçu n'a pas besoin de la pleine définition d'un projecteur 4K.
const APERCU_MAX: (u32, u32) = (1920, 1080);

pub fn lancer() -> Result<()> {
    let mut arguments = std::env::args_os().skip(1);
    let (mut verification, mut modele) = (None, None);
    while let Some(argument) = arguments.next() {
        if argument == "--verifier" {
            let rapport = arguments.next().context("chemin du compte rendu manquant")?;
            verification = Some(Verification::preparer(rapport.into())?);
        } else {
            modele = Some(PathBuf::from(argument));
        }
    }
    let boucle = EventLoop::new()?;
    boucle.run_app(&mut Lancement { application: None, verification, modele })?;
    Ok(())
}

struct Lancement {
    application: Option<Application>,
    verification: Option<Verification>,
    modele: Option<PathBuf>,
}

impl ApplicationHandler for Lancement {
    fn resumed(&mut self, boucle: &ActiveEventLoop) {
        if self.application.is_some() {
            return;
        }
        match Application::ouvrir(boucle) {
            Ok(mut application) => {
                if let Some(modele) = &self.modele {
                    application.interface.ouvrir(modele);
                }
                self.application = Some(application);
            }
            Err(erreur) => {
                log::error!("démarrage impossible : {erreur:#}");
                if self.verification.is_none() {
                    rfd::MessageDialog::new()
                        .set_level(rfd::MessageLevel::Error)
                        .set_title("FestiCam")
                        .set_description(format!("FestiCam ne peut pas démarrer : {erreur:#}."))
                        .show();
                }
                std::process::exit(1);
            }
        }
    }

    fn new_events(&mut self, _: &ActiveEventLoop, _: StartCause) {
        if let Some(application) = &self.application
            && Instant::now() >= application.prochaine_image
        {
            application.editeur.fenetre.request_redraw();
        }
    }

    fn window_event(&mut self, boucle: &ActiveEventLoop, id: WindowId, evenement: WindowEvent) {
        let Some(application) = &mut self.application else { return };
        if id == application.editeur.fenetre.id() {
            application.evenement_editeur(boucle, &evenement);
        } else if application.projecteur.as_ref().is_some_and(|p| p.fenetre.id() == id) {
            application.evenement_projecteur(&evenement);
        }
    }

    fn about_to_wait(&mut self, boucle: &ActiveEventLoop) {
        let Some(application) = &mut self.application else { return };
        application.suivre_ecrans(boucle);
        // Les fenêtres se ferment ici : les systèmes l'exigent dans le fil principal.
        while application.moteur.rendues.try_recv().is_ok() {}
        if let Some(verification) = &mut self.verification {
            verification.avancer(&mut application.interface, application.editeur.images, || {
                application.gpu.nom_carte()
            });
        }
        // Une fenêtre réduite ne reçoit plus de demande de dessin : la diffusion continue quand
        // même à suivre les événements.
        if Instant::now() > application.prochaine_image + Duration::from_millis(200) {
            application.dessiner(boucle);
        }
        boucle.set_control_flow(ControlFlow::WaitUntil(application.prochaine_image));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.application = None;
    }
}

struct Application {
    interface: Interface,
    moteur: Moteur,
    projecteur: Option<Projecteur>,
    veille: Option<SansVeille>,
    textures: HashMap<String, (u64, Image)>,
    editeur: Editeur,
    gpu: Gpu,
    /// Taille de l'image composée, telle que le moteur la connaît.
    taille: (u32, u32),
    dernier_controle: Option<Instant>,
    prochaine_image: Instant,
}

/// Fenêtre plein écran. Sa surface appartient au moteur, qui y dessine directement.
struct Projecteur {
    fenetre: Arc<Window>,
    ecran: Ecran,
}

struct Editeur {
    fenetre: Arc<Window>,
    sortie: Sortie,
    contexte: egui::Context,
    entree: egui_winit::State,
    rendu: egui_wgpu::Renderer,
    images: u64,
}

fn icone() -> Option<Icon> {
    let image = image::load_from_memory(include_bytes!("../assets/icones/festicam.png")).ok()?;
    let image = image.into_rgba8();
    let (largeur, hauteur) = image.dimensions();
    Icon::from_rgba(image.into_raw(), largeur, hauteur).ok()
}

/// Nom de l'application, pour que le bureau Linux associe ses fenêtres à son icône.
fn nommer(attributs: WindowAttributes) -> WindowAttributes {
    #[cfg(target_os = "linux")]
    let attributs = {
        use winit::platform::{wayland, x11};
        let attributs = x11::WindowAttributesExtX11::with_name(attributs, "festicam", "festicam");
        wayland::WindowAttributesExtWayland::with_name(attributs, "festicam", "festicam")
    };
    attributs
}

impl Application {
    fn ouvrir(boucle: &ActiveEventLoop) -> Result<Self> {
        #[cfg(target_os = "linux")]
        ecrans::suivre_branchements(boucle);
        let preferences = Preferences::charger();
        let fenetre = Arc::new(
            boucle.create_window(nommer(
                Window::default_attributes()
                    .with_title("FestiCam")
                    .with_window_icon(icone())
                    .with_min_inner_size(LogicalSize::new(960.0, 600.0))
                    .with_inner_size(LogicalSize::new(1280.0, 800.0)),
            ))?,
        );
        let ecrans = ecrans::lister(boucle);
        if let Some(voulu) = &preferences.ecran_editeur
            && let Some((_, moniteur)) = ecrans.iter().find(|(e, _)| e.nom == voulu.nom)
        {
            placer(&fenetre, moniteur);
        }
        let (gpu, surface) = Gpu::nouveau(boucle.owned_display_handle(), fenetre.clone())?;
        let taille = fenetre.inner_size();
        let sortie = Sortie::nouvelle(&gpu, surface, (taille.width, taille.height), false)?;
        let contexte = egui::Context::default();
        let entree = egui_winit::State::new(
            contexte.clone(),
            egui::ViewportId::ROOT,
            &fenetre,
            Some(fenetre.scale_factor() as f32),
            None,
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );
        let rendu = egui_wgpu::Renderer::new(&gpu.device, sortie.config.format, Default::default());
        let mut interface = Interface::nouvelle(&contexte, preferences);
        if let Err(erreur) = crate::medias::ffmpeg::version() {
            log::error!("FFmpeg : {erreur:#}");
            interface.prevenir("FFmpeg est introuvable : ni caméra ni vidéo ne peuvent être lues.");
        }
        Ok(Self {
            interface,
            moteur: Moteur::demarrer(gpu.clone()),
            projecteur: None,
            veille: None,
            textures: HashMap::new(),
            editeur: Editeur { fenetre, sortie, contexte, entree, rendu, images: 0 },
            gpu,
            taille: (0, 0),
            dernier_controle: None,
            prochaine_image: Instant::now(),
        })
    }

    fn evenement_editeur(&mut self, boucle: &ActiveEventLoop, evenement: &WindowEvent) {
        let editeur = &mut self.editeur;
        if editeur.entree.on_window_event(&editeur.fenetre, evenement).repaint {
            editeur.fenetre.request_redraw();
        }
        match evenement {
            WindowEvent::CloseRequested => self.interface.demander_fermeture(),
            WindowEvent::Resized(taille) => {
                editeur.sortie.redimensionner(&self.gpu, taille.width, taille.height);
            }
            WindowEvent::RedrawRequested => self.dessiner(boucle),
            _ => {}
        }
    }

    fn evenement_projecteur(&mut self, evenement: &WindowEvent) {
        match evenement {
            WindowEvent::CloseRequested => self.interface.arreter(),
            WindowEvent::Resized(taille) if taille.width > 0 && taille.height > 0 => {
                self.moteur.envoyer(Commande::TailleProjecteur(taille.width, taille.height));
                self.definir_taille((taille.width, taille.height));
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. }
                if event.state == ElementState::Pressed
                    && event.logical_key == Key::Named(NamedKey::Escape) =>
            {
                self.interface.arreter();
            }
            // Le clavier agit de la même façon depuis les deux fenêtres.
            WindowEvent::KeyboardInput { .. } | WindowEvent::ModifiersChanged(_) => {
                let editeur = &mut self.editeur;
                let _ = editeur.entree.on_window_event(&editeur.fenetre, evenement);
            }
            WindowEvent::Focused(true) => {
                // Un champ de l'éditeur ne doit pas recevoir ce qui est tapé ici.
                self.editeur.contexte.memory_mut(|memoire| {
                    if let Some(champ) = memoire.focused() {
                        memoire.surrender_focus(champ);
                    }
                });
            }
            _ => {}
        }
    }

    fn definir_taille(&mut self, taille: (u32, u32)) {
        let max = self.gpu.device.limits().max_texture_dimension_2d;
        let taille = (taille.0.clamp(1, max), taille.1.clamp(1, max));
        if self.taille != taille {
            self.taille = taille;
            self.moteur.envoyer(Commande::Taille(taille));
        }
    }

    // --- Écrans --------------------------------------------------------------------------------

    /// Repère les écrans branchés et débranchés, et suit celui du projecteur.
    fn suivre_ecrans(&mut self, boucle: &ActiveEventLoop) {
        if self.dernier_controle.is_some_and(|d| d.elapsed() < PERIODE_ECRANS) {
            return;
        }
        self.dernier_controle = Some(Instant::now());
        let presents = ecrans::lister(boucle);
        let ecrans: Vec<Ecran> = presents.iter().map(|(ecran, _)| ecran.clone()).collect();
        if ecrans != self.interface.ecrans {
            log::info!("écrans : {ecrans:?}");
        }
        self.interface.ecrans = ecrans;
        self.interface.ecran_editeur =
            self.editeur.fenetre.current_monitor().and_then(|moniteur| {
                presents.iter().find(|(_, m)| *m == moniteur).map(|(ecran, _)| ecran.clone())
            });

        let ecrans = &self.interface.ecrans;
        let Some((voulu, attente)) = self.interface.projecteur() else {
            let memorise = self.interface.preferences.ecran_projecteur.as_ref();
            let rang = ecrans::proposer(ecrans, memorise, self.interface.ecran_editeur.as_ref());
            if let Some(ecran) = ecrans.get(rang) {
                self.definir_taille(reduire((ecran.largeur, ecran.hauteur), APERCU_MAX));
            }
            return;
        };
        if let Some(restants) = attente {
            if let Some(rang) = ecrans::revenu(ecrans, voulu, restants) {
                let (ecran, moniteur) = &presents[rang];
                self.reprendre(boucle, ecran.clone(), moniteur);
            }
            return;
        }
        match ecrans::trouver(ecrans, voulu) {
            None => {
                self.projecteur = None;
                self.moteur.envoyer(Commande::Suspendre);
                self.interface.projecteur_perdu();
            }
            Some(rang) => {
                // L'écran a changé de place ou de définition : la fenêtre le suit.
                let (ecran, moniteur) = &presents[rang];
                if let Some(projecteur) = &mut self.projecteur
                    && projecteur.ecran != *ecran
                {
                    projecteur.ecran = ecran.clone();
                    projecteur.fenetre.set_fullscreen(None);
                    couvrir(&projecteur.fenetre, moniteur);
                }
            }
        }
    }

    fn ouvrir_projecteur(
        &mut self,
        boucle: &ActiveEventLoop,
        ecran: Ecran,
        moniteur: &MonitorHandle,
    ) -> Result<Box<Sortie>> {
        // Windows refuse d'attacher une surface à une fenêtre déjà plein écran et au premier plan :
        // elle y passe après. Sous X11, au contraire, une demande trop précoce se perd.
        let niveau = if cfg!(windows) { WindowLevel::Normal } else { WindowLevel::AlwaysOnTop };
        let attributs = nommer(Window::default_attributes())
            .with_title("FestiCam — projecteur")
            .with_window_icon(icone())
            .with_decorations(false)
            .with_active(false)
            .with_window_level(niveau)
            .with_position(moniteur.position())
            .with_inner_size(moniteur.size())
            .with_fullscreen(Some(Fullscreen::Borderless(Some(moniteur.clone()))));
        let fenetre = Arc::new(boucle.create_window(attributs)?);
        fenetre.set_cursor_visible(false);
        let surface = self.gpu.instance.create_surface(fenetre.clone())?;
        let sortie = Sortie::nouvelle(&self.gpu, surface, (ecran.largeur, ecran.hauteur), true)?;
        fenetre.set_window_level(WindowLevel::AlwaysOnTop);
        self.definir_taille((ecran.largeur, ecran.hauteur));
        self.projecteur = Some(Projecteur { fenetre, ecran });
        Ok(Box::new(sortie))
    }

    fn reprendre(&mut self, boucle: &ActiveEventLoop, ecran: Ecran, moniteur: &MonitorHandle) {
        match self.ouvrir_projecteur(boucle, ecran.clone(), moniteur) {
            Ok(fenetre) => {
                self.moteur.envoyer(Commande::Reprendre(fenetre));
                self.interface.projecteur_revenu(ecran);
            }
            Err(erreur) => log::warn!("projecteur pas encore prêt : {erreur:#}"),
        }
    }

    fn agir(&mut self, boucle: &ActiveEventLoop, action: Action) {
        match action {
            Action::Moteur(commande) => self.moteur.envoyer(commande),
            Action::Diffuser { ecran, programme, elements } => {
                let moniteur = ecrans::lister(boucle).into_iter().find(|(e, _)| e.nom == ecran.nom);
                let ouverture = match &moniteur {
                    Some((ecran, moniteur)) => {
                        self.ouvrir_projecteur(boucle, ecran.clone(), moniteur)
                    }
                    None => Err(anyhow::anyhow!("écran débranché")),
                };
                match ouverture {
                    Ok(fenetre) => {
                        self.moteur.envoyer(Commande::Diffuser { programme, elements, fenetre });
                        self.veille = Some(SansVeille::demander());
                    }
                    Err(erreur) => {
                        self.interface.arreter();
                        self.interface.prevenir(&format!("Diffusion impossible : {erreur:#}."));
                    }
                }
            }
            Action::Arreter => {
                self.moteur.envoyer(Commande::Arreter);
                self.projecteur = None;
                self.veille = None;
            }
            Action::PlacerEditeur(ecran) => {
                if let Some((_, moniteur)) =
                    ecrans::lister(boucle).iter().find(|(e, _)| e.nom == ecran.nom)
                {
                    placer(&self.editeur.fenetre, moniteur);
                }
            }
            Action::Quitter => boucle.exit(),
        }
    }

    // --- Dessin --------------------------------------------------------------------------------

    fn dessiner(&mut self, boucle: &ActiveEventLoop) {
        self.prochaine_image = Instant::now() + PERIODE_IMAGE;
        let publication = self.moteur.publication();
        let images = self.enregistrer_textures(&publication);
        let editeur = &mut self.editeur;
        let saisie = editeur.entree.take_egui_input(&editeur.fenetre);
        let mut actions = Vec::new();
        let mut publication = Some(publication);
        let interface = &mut self.interface;
        let resultat = editeur.contexte.run_ui(saisie, |ui| {
            // egui peut refaire une passe : les événements ne sont remis qu'à la première.
            let publication =
                publication.take().unwrap_or_else(|| interface.derniere_publication());
            actions.extend(interface.afficher(ui, publication, &images));
        });
        editeur.peindre(&self.gpu, resultat);
        let titre = self.interface.titre();
        if editeur.fenetre.title() != titre {
            editeur.fenetre.set_title(&titre);
        }
        for action in actions {
            self.agir(boucle, action);
        }
    }

    /// Donne à l'éditeur les images du moteur, sans les recopier.
    fn enregistrer_textures(&mut self, publication: &Publication) -> Images {
        let mut vues = HashSet::new();
        let mut texture = |cle: String, apercu: &Apercu| {
            vues.insert(cle.clone());
            let connue = self.textures.get(&cle);
            if let Some((version, image)) = connue
                && *version == apercu.version
            {
                return *image;
            }
            let (device, filtre) = (&self.gpu.device, wgpu::FilterMode::Linear);
            let rendu = &mut self.editeur.rendu;
            let id = match connue {
                Some((_, image)) => {
                    let id = image.texture;
                    rendu.update_egui_texture_from_wgpu_texture(device, &apercu.vue, filtre, id);
                    id
                }
                None => rendu.register_native_texture(device, &apercu.vue, filtre),
            };
            let taille = egui::vec2(apercu.taille.0 as f32, apercu.taille.1 as f32);
            let image = Image { texture: id, taille };
            self.textures.insert(cle, (apercu.version, image));
            image
        };
        let images = Images {
            apercu: publication.apercu.as_ref().map(|c| texture("apercu".into(), &c.image)),
            antenne: publication.antenne.as_ref().map(|c| texture("antenne".into(), &c.image)),
            cameras: publication
                .images_cameras
                .iter()
                .map(|(id, apercu)| (id.clone(), texture(format!("camera {id}"), apercu)))
                .collect(),
        };
        self.textures.retain(|cle, (_, image)| {
            let garder = vues.contains(cle);
            if !garder {
                self.editeur.rendu.free_texture(&image.texture);
            }
            garder
        });
        images
    }
}

/// Réduit sans déformer, pour tenir dans `max`.
fn reduire(taille: (u32, u32), max: (u32, u32)) -> (u32, u32) {
    let (l, h) = (f64::from(taille.0), f64::from(taille.1));
    let echelle = (f64::from(max.0) / l).min(f64::from(max.1) / h).min(1.0);
    (((l * echelle).round() as u32).max(1), ((h * echelle).round() as u32).max(1))
}

fn couvrir(fenetre: &Window, moniteur: &MonitorHandle) {
    fenetre.set_outer_position(moniteur.position());
    let _ = fenetre.request_inner_size(moniteur.size());
    fenetre.set_fullscreen(Some(Fullscreen::Borderless(Some(moniteur.clone()))));
}

/// Centre l'éditeur sur un écran, en le rétrécissant s'il est trop grand.
fn placer(fenetre: &Window, moniteur: &MonitorHandle) {
    fenetre.set_maximized(false);
    let (place, coin) = (moniteur.size(), moniteur.position());
    let actuelle = fenetre.outer_size();
    let taille = PhysicalSize::new(
        actuelle.width.min(place.width * 9 / 10),
        actuelle.height.min(place.height * 9 / 10),
    );
    if taille != actuelle {
        let _ = fenetre.request_inner_size(taille);
    }
    fenetre.set_outer_position(PhysicalPosition::new(
        coin.x + (place.width - taille.width) as i32 / 2,
        coin.y + (place.height - taille.height) as i32 / 2,
    ));
}

impl Editeur {
    fn peindre(&mut self, gpu: &Gpu, mut resultat: egui::FullOutput) {
        self.entree
            .handle_platform_output(&self.fenetre, std::mem::take(&mut resultat.platform_output));
        let echelle = resultat.pixels_per_point;
        let triangles = self.contexte.tessellate(std::mem::take(&mut resultat.shapes), echelle);
        let mut textures = std::mem::take(&mut resultat.textures_delta);
        for (id, morceaux) in textures.set.drain() {
            for morceau in &morceaux {
                self.rendu.update_texture(&gpu.device, &gpu.queue, id, morceau);
            }
        }
        self.presenter(gpu, &triangles, echelle);
        for id in textures.free.drain() {
            self.rendu.free_texture(&id);
        }
    }

    fn presenter(&mut self, gpu: &Gpu, triangles: &[egui::ClippedPrimitive], echelle: f32) {
        let Some(image) = self.sortie.image(gpu) else { return };
        let vue = image.texture.create_view(&Default::default());
        let ecran = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.sortie.config.width, self.sortie.config.height],
            pixels_per_point: echelle,
        };
        let mut encodeur = gpu.device.create_command_encoder(&Default::default());
        let mut commandes =
            self.rendu.update_buffers(&gpu.device, &gpu.queue, &mut encodeur, triangles, &ecran);
        {
            let mut passe = encodeur
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("éditeur"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &vue,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            self.rendu.render(&mut passe, triangles, &ecran);
        }
        commandes.push(encodeur.finish());
        gpu.envoyer(commandes);
        gpu.presenter(image);
        self.images += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apercu_a_la_forme_du_projecteur() {
        assert_eq!(reduire((3840, 2160), APERCU_MAX), (1920, 1080));
        assert_eq!(reduire((1280, 800), APERCU_MAX), (1280, 800));
        assert_eq!(reduire((1920, 1200), APERCU_MAX), (1728, 1080));
        assert_eq!(reduire((1080, 1920), APERCU_MAX), (608, 1080));
    }
}
